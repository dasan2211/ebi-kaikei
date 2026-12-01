use crate::{
    database::{self, LATEST_SCHEMA_VERSION},
    error::{AppError, AppResult},
};
use chrono::{DateTime, Utc};
use rusqlite::{backup::Progress, Connection, OpenFlags, OptionalExtension, MAIN_DB};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[cfg(test)]
thread_local! {
    static BACKUP_VALIDATION_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

const BACKUP_PREFIX: &str = "ebi-kaikei-backup-";
const AUTOMATIC_BACKUP_PREFIX: &str = "ebi-kaikei-auto-backup-";
const PRE_RESTORE_PREFIX: &str = "ebi-kaikei-pre-restore-";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupFile {
    pub file_name: String,
    pub created_at: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreResult {
    pub restored_file_name: String,
    pub safety_backup_file_name: String,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RestorePhase {
    Prepared,
    Committed,
    RolledBack,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RestoreMarker {
    database_path: PathBuf,
    source_path: PathBuf,
    normalized_source_path: PathBuf,
    safety_backup_path: PathBuf,
    live_attachments_path: PathBuf,
    restore_stage_path: PathBuf,
    previous_attachments_path: PathBuf,
    had_previous_attachments: bool,
    phase: RestorePhase,
}

pub fn list(database_path: &Path) -> AppResult<Vec<BackupFile>> {
    list_snapshots_in_directory(&backup_directory(database_path)?)
}

pub fn list_in_directory(directory: &Path) -> AppResult<Vec<BackupFile>> {
    if !directory.exists() {
        return Ok(Vec::new());
    }

    let mut backups = fs::read_dir(directory)?
        .filter_map(Result::ok)
        .filter_map(|entry| backup_metadata(&entry.path()).transpose())
        .collect::<AppResult<Vec<_>>>()?;
    backups.sort_by(|left, right| right.created_at.cmp(&left.created_at));
    Ok(backups)
}

pub fn list_snapshots_in_directory(directory: &Path) -> AppResult<Vec<BackupFile>> {
    Ok(list_in_directory(directory)?
        .into_iter()
        .filter(|backup| {
            backup.file_name.starts_with(BACKUP_PREFIX)
                || backup.file_name.starts_with(PRE_RESTORE_PREFIX)
        })
        .collect())
}

pub fn list_automatic_in_directory(directory: &Path) -> AppResult<Vec<BackupFile>> {
    Ok(list_in_directory(directory)?
        .into_iter()
        .filter(|backup| backup.file_name.starts_with(AUTOMATIC_BACKUP_PREFIX))
        .collect())
}

pub fn snapshot_directory(root: &Path) -> PathBuf {
    root.join("snapshots")
}

pub fn automatic_directory(root: &Path) -> PathBuf {
    root.join("automatic")
}

pub fn is_automatic_file_name(file_name: &str) -> bool {
    file_name.starts_with(AUTOMATIC_BACKUP_PREFIX) && file_name.ends_with(".sqlite")
}

pub fn create(connection: &Connection, database_path: &Path) -> AppResult<BackupFile> {
    create_in_directory(connection, database_path, &backup_directory(database_path)?)
}

pub fn create_in_directory(
    connection: &Connection,
    database_path: &Path,
    directory: &Path,
) -> AppResult<BackupFile> {
    create_with_prefix(connection, database_path, directory, BACKUP_PREFIX)
}

pub fn create_automatic(
    connection: &Connection,
    database_path: &Path,
    directory: &Path,
) -> AppResult<BackupFile> {
    create_with_prefix(
        connection,
        database_path,
        directory,
        AUTOMATIC_BACKUP_PREFIX,
    )
}

pub fn restore(
    connection: &mut Connection,
    database_path: &Path,
    file_name: &str,
) -> AppResult<RestoreResult> {
    restore_from_directory(
        connection,
        database_path,
        &backup_directory(database_path)?,
        file_name,
    )
}

pub fn restore_from_directory(
    connection: &mut Connection,
    database_path: &Path,
    directory: &Path,
    file_name: &str,
) -> AppResult<RestoreResult> {
    restore_from_directories(connection, database_path, directory, directory, file_name)
}

pub fn restore_from_directories(
    connection: &mut Connection,
    database_path: &Path,
    source_directory: &Path,
    safety_snapshot_directory: &Path,
    file_name: &str,
) -> AppResult<RestoreResult> {
    recover_pending_restore(connection, database_path)?;
    if restore_marker_path(database_path)?.exists()
        || committed_restore_marker_path(database_path)?.exists()
    {
        return Err(AppError::Validation(
            "A previous restore still needs temporary-file cleanup".into(),
        ));
    }
    let source_path = checked_backup_path(source_directory, file_name)?;
    let mut normalized_source = normalize_backup_source(&source_path)?;
    validate_backup_bundle_with_attachments(
        &normalized_source.path,
        &backup_attachment_directory(&source_path),
    )?;
    let safety_backup = create_with_prefix(
        connection,
        database_path,
        safety_snapshot_directory,
        PRE_RESTORE_PREFIX,
    )?;

    let live_attachments = attachment_directory(database_path)?;
    let restore_stage = live_attachments
        .with_file_name(format!(".attachments-restore-{}", Uuid::new_v4().simple()));
    let previous_stage = live_attachments
        .with_file_name(format!(".attachments-previous-{}", Uuid::new_v4().simple()));
    if let Err(error) = copy_directory(&backup_attachment_directory(&source_path), &restore_stage) {
        let _ = fs::remove_dir_all(&restore_stage);
        return Err(error);
    }
    if let Err(error) =
        validate_backup_bundle_with_attachments(&normalized_source.path, &restore_stage)
    {
        let _ = fs::remove_dir_all(&restore_stage);
        return Err(error);
    }
    let marker = RestoreMarker {
        database_path: absolute_path(database_path)?,
        source_path: absolute_path(&source_path)?,
        normalized_source_path: absolute_path(&normalized_source.path)?,
        safety_backup_path: absolute_path(
            &safety_snapshot_directory.join(&safety_backup.file_name),
        )?,
        live_attachments_path: absolute_path(&live_attachments)?,
        restore_stage_path: absolute_path(&restore_stage)?,
        previous_attachments_path: absolute_path(&previous_stage)?,
        had_previous_attachments: live_attachments.exists(),
        phase: RestorePhase::Prepared,
    };
    if let Err(error) = write_restore_marker(database_path, &marker) {
        let _ = fs::remove_dir_all(&restore_stage);
        return Err(error);
    }

    let restore_result = (|| -> AppResult<()> {
        if marker.had_previous_attachments {
            fs::rename(&live_attachments, &previous_stage)?;
        }
        fs::rename(&restore_stage, &live_attachments)?;
        connection.restore(MAIN_DB, &normalized_source.path, None::<fn(Progress)>)?;
        connection.execute_batch(
            "PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL; PRAGMA busy_timeout = 5000;",
        )?;
        validate_connection(connection)?;
        Ok(())
    })();
    if let Err(error) = restore_result {
        return match recover_pending_restore(connection, database_path) {
            Ok(()) => Err(error),
            Err(rollback_error) => Err(AppError::Validation(format!(
                "Restore failed ({error}); recovery is pending ({rollback_error})"
            ))),
        };
    }

    let mut committed_marker = marker;
    committed_marker.phase = RestorePhase::Committed;
    if let Err(error) = write_restore_marker(database_path, &committed_marker) {
        return match recover_pending_restore(connection, database_path) {
            Ok(()) => Err(error),
            Err(rollback_error) => Err(AppError::Validation(format!(
                "Restore could not be committed ({error}); recovery is pending ({rollback_error})"
            ))),
        };
    }
    normalized_source.preserve_for_recovery = true;
    let warning = cleanup_committed_restore(database_path, &committed_marker)
        .err()
        .map(|error| {
            format!("Restore succeeded, but temporary cleanup will retry at startup: {error}")
        });
    if warning.is_none() {
        normalized_source.preserve_for_recovery = false;
    }

    Ok(RestoreResult {
        restored_file_name: file_name.to_owned(),
        safety_backup_file_name: safety_backup.file_name,
        warning,
    })
}

/// Recover an interrupted restore before exposing the database to normal use.
/// A prepared operation rolls back from its safety snapshot; a committed operation
/// only retries cleanup and keeps the newly restored database.
pub fn can_recover_missing_database(database_path: &Path) -> AppResult<bool> {
    let committed_path = committed_restore_marker_path(database_path)?;
    if checked_restore_marker_file(&committed_path)?.is_some() {
        // A committed restore must already have a usable live database. It only
        // needs cleanup, so it cannot justify creating a missing database.
        return Ok(false);
    }

    let prepared_path = restore_marker_path(database_path)?;
    let Some(bytes) = checked_restore_marker_file(&prepared_path)? else {
        return Ok(false);
    };
    let marker: RestoreMarker = serde_json::from_slice(&bytes).map_err(|error| {
        AppError::Validation(format!("Invalid restore recovery marker: {error}"))
    })?;
    validate_restore_marker(database_path, &marker)?;
    if !matches!(marker.phase, RestorePhase::Prepared) {
        return Ok(false);
    }
    let safety_metadata = fs::symlink_metadata(&marker.safety_backup_path)?;
    if super::session::is_file_link(&marker.safety_backup_path, &safety_metadata)
        || !safety_metadata.is_file()
    {
        return Err(AppError::Validation(
            "The restore safety database is not a regular private file".into(),
        ));
    }
    let normalized_safety = normalize_backup_source(&marker.safety_backup_path)?;
    let safety_attachments = backup_attachment_directory(&marker.safety_backup_path);
    validate_backup_bundle_with_attachments(&normalized_safety.path, &safety_attachments)?;
    Ok(true)
}

fn checked_restore_marker_file(path: &Path) -> AppResult<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if super::session::is_file_link(path, &metadata) || !metadata.is_file() => {
            Err(AppError::Validation(
                "Invalid restore recovery marker file".into(),
            ))
        }
        Ok(_) => Ok(Some(fs::read(path)?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub fn recover_pending_restore(connection: &mut Connection, database_path: &Path) -> AppResult<()> {
    let result = recover_pending_restore_inner(connection, database_path);
    if result.is_err() {
        // Pending recovery must not permit writes that a later retry could undo.
        let _ = connection.pragma_update(None, "query_only", true);
    }
    result
}

fn recover_pending_restore_inner(
    connection: &mut Connection,
    database_path: &Path,
) -> AppResult<()> {
    let committed_path = committed_restore_marker_path(database_path)?;
    let prepared_path = restore_marker_path(database_path)?;
    let marker_path = if committed_path.is_file() {
        committed_path
    } else if prepared_path.is_file() {
        prepared_path
    } else {
        return Ok(());
    };
    let marker: RestoreMarker =
        serde_json::from_slice(&fs::read(&marker_path)?).map_err(|error| {
            AppError::Validation(format!("Invalid restore recovery marker: {error}"))
        })?;
    validate_restore_marker(database_path, &marker)?;
    match marker.phase {
        RestorePhase::Committed | RestorePhase::RolledBack => {
            // Preserve the committed result even if cleanup remains blocked. The
            // marker stays in place and the next startup can retry the cleanup.
            let _ = cleanup_committed_restore(database_path, &marker);
            connection.pragma_update(None, "query_only", false)?;
            Ok(())
        }
        RestorePhase::Prepared => {
            let normalized_safety = normalize_backup_source(&marker.safety_backup_path)?;
            validate_backup_bundle_with_attachments(
                &normalized_safety.path,
                &backup_attachment_directory(&marker.safety_backup_path),
            )?;
            connection.pragma_update(None, "query_only", false)?;
            connection.restore(MAIN_DB, &normalized_safety.path, None::<fn(Progress)>)?;
            connection.execute_batch(
                "PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL; PRAGMA busy_timeout = 5000;",
            )?;
            validate_connection(connection)?;
            rollback_attachment_exchange(&marker)?;
            let mut completed_marker = marker;
            completed_marker.phase = RestorePhase::RolledBack;
            write_restore_marker(database_path, &completed_marker)?;
            // Cleanup may fail; the durable completion marker prevents repeating
            // the database rollback after normal work resumes.
            let _ = cleanup_committed_restore(database_path, &completed_marker);
            Ok(())
        }
    }
}

fn create_with_prefix(
    connection: &Connection,
    database_path: &Path,
    directory: &Path,
    prefix: &str,
) -> AppResult<BackupFile> {
    fs::create_dir_all(directory)?;
    // Nanoseconds keep lexical filename order deterministic even when several
    // backups are created within the same second (for example during tests).
    let timestamp = Utc::now().format("%Y%m%d-%H%M%S-%9f");
    let unique_id = Uuid::new_v4().simple().to_string();
    let file_name = format!("{prefix}{timestamp}-{}.sqlite", &unique_id[..8]);
    let final_path = directory.join(&file_name);
    let temporary_path = directory.join(format!(".{file_name}.tmp"));

    let temporary_attachments = directory.join(format!(".{file_name}.attachments.tmp"));
    let final_attachments = backup_attachment_directory(&final_path);
    let mut attachments_published = false;
    let mut database_published = false;
    let result = (|| {
        connection.backup(MAIN_DB, &temporary_path, None)?;
        copy_directory(
            &attachment_directory(database_path)?,
            &temporary_attachments,
        )?;
        {
            let staged =
                Connection::open_with_flags(&temporary_path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
            // Publish a standalone SQLite file without WAL or shared-memory sidecars.
            let mode: String =
                staged.pragma_update_and_check(None, "journal_mode", "DELETE", |row| row.get(0))?;
            if mode != "delete" {
                return Err(AppError::Validation(
                    "Could not finalize the backup database".into(),
                ));
            }
            validate_backup_bundle(&staged, &temporary_attachments)?;
        }

        // Publish the database last so backup listings never see an incomplete bundle.
        fs::rename(&temporary_attachments, &final_attachments)?;
        attachments_published = true;
        fs::rename(&temporary_path, &final_path)?;
        database_published = true;

        backup_metadata(&final_path)?.ok_or_else(|| {
            AppError::Validation("The backup file could not be read after creation".into())
        })
    })();

    if result.is_err() {
        let database_artifact = if database_published {
            &final_path
        } else {
            &temporary_path
        };
        let _ = remove_database_files(database_artifact);

        let attachment_artifact = if attachments_published {
            &final_attachments
        } else {
            &temporary_attachments
        };
        if attachment_artifact.exists() {
            let _ = fs::remove_dir_all(attachment_artifact);
        }
    }

    result
}

pub fn backup_directory(database_path: &Path) -> AppResult<PathBuf> {
    database_path
        .parent()
        .map(|parent| parent.join("backups"))
        .ok_or_else(|| AppError::Validation("The database directory is unavailable".into()))
}

fn attachment_directory(database_path: &Path) -> AppResult<PathBuf> {
    database_path
        .parent()
        .map(|parent| parent.join("attachments"))
        .ok_or_else(|| AppError::Validation("The database directory is unavailable".into()))
}

fn backup_attachment_directory(backup_path: &Path) -> PathBuf {
    backup_path.with_file_name(format!(
        "{}.attachments",
        backup_path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("backup.sqlite")
    ))
}

fn copy_directory(source: &Path, destination: &Path) -> AppResult<()> {
    if destination.exists() {
        fs::remove_dir_all(destination)?;
    }
    fs::create_dir_all(destination)?;
    if !source.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            fs::copy(entry.path(), destination.join(entry.file_name()))?;
        }
    }
    Ok(())
}

fn checked_backup_path(directory: &Path, file_name: &str) -> AppResult<PathBuf> {
    let candidate = Path::new(file_name);
    if candidate.file_name().and_then(|value| value.to_str()) != Some(file_name)
        || !file_name.ends_with(".sqlite")
        || !(file_name.starts_with(BACKUP_PREFIX)
            || file_name.starts_with(AUTOMATIC_BACKUP_PREFIX)
            || file_name.starts_with(PRE_RESTORE_PREFIX))
    {
        return Err(AppError::Validation("Invalid backup file name".into()));
    }
    let path = directory.join(file_name);
    if !path.is_file() {
        return Err(AppError::Validation(
            "The selected backup does not exist".into(),
        ));
    }
    Ok(path)
}

fn backup_metadata(path: &Path) -> AppResult<Option<BackupFile>> {
    let Some(file_name) = path.file_name().and_then(|value| value.to_str()) else {
        return Ok(None);
    };
    if !path.is_file()
        || !file_name.ends_with(".sqlite")
        || !(file_name.starts_with(BACKUP_PREFIX)
            || file_name.starts_with(AUTOMATIC_BACKUP_PREFIX)
            || file_name.starts_with(PRE_RESTORE_PREFIX))
    {
        return Ok(None);
    }
    let metadata = fs::metadata(path)?;
    let created_at = metadata
        .modified()
        .map(DateTime::<Utc>::from)
        .unwrap_or_else(|_| Utc::now())
        .to_rfc3339();
    Ok(Some(BackupFile {
        file_name: file_name.to_owned(),
        created_at,
        size_bytes: metadata.len(),
    }))
}

pub fn prune_automatic(directory: &Path, retention_count: usize) -> AppResult<()> {
    let mut paths = if directory.is_dir() {
        fs::read_dir(directory)?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file()
                    && path
                        .file_name()
                        .and_then(|value| value.to_str())
                        .is_some_and(|name| {
                            name.starts_with(AUTOMATIC_BACKUP_PREFIX) && name.ends_with(".sqlite")
                        })
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    paths.sort_by(|left, right| right.file_name().cmp(&left.file_name()));
    for path in paths.into_iter().skip(retention_count) {
        fs::remove_file(&path)?;
        let attachments = backup_attachment_directory(&path);
        if attachments.exists() {
            fs::remove_dir_all(attachments)?;
        }
    }
    Ok(())
}

fn validate_database(path: &Path) -> AppResult<()> {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    validate_connection(&connection)
}

fn validate_backup_bundle_with_attachments(path: &Path, attachments: &Path) -> AppResult<()> {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    validate_backup_bundle(&connection, attachments)
}

fn validate_backup_bundle(connection: &Connection, attachments: &Path) -> AppResult<()> {
    validate_connection(connection)?;
    if !attachments.is_dir() {
        return Err(AppError::Validation(
            "The backup attachment directory is missing".into(),
        ));
    }
    let mut statement = connection.prepare("SELECT storage_name, size_bytes FROM attachments")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, u64>(1)?))
    })?;
    for row in rows {
        let (storage_name, expected_size) = row?;
        if Path::new(&storage_name)
            .file_name()
            .and_then(|value| value.to_str())
            != Some(storage_name.as_str())
        {
            return Err(AppError::Validation(
                "The backup contains an invalid attachment path".into(),
            ));
        }
        let file = attachments.join(storage_name);
        if !file.is_file() || fs::metadata(file)?.len() != expected_size {
            return Err(AppError::Validation(
                "A backup attachment is missing or incomplete".into(),
            ));
        }
    }
    Ok(())
}

fn validate_connection(connection: &Connection) -> AppResult<()> {
    #[cfg(test)]
    BACKUP_VALIDATION_CALLS.with(|calls| calls.set(calls.get() + 1));

    let quick_check: String = connection.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    if quick_check != "ok" {
        return Err(AppError::Validation(format!(
            "SQLite integrity check failed: {quick_check}"
        )));
    }
    let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version != LATEST_SCHEMA_VERSION {
        return Err(AppError::Validation(format!(
            "Unsupported backup schema version: {version}"
        )));
    }
    const REQUIRED_TABLES: &[&str] = &[
        "accounts",
        "app_settings",
        "books",
        "book_accounts",
        "accounting_periods",
        "assisted_import_receipts",
        "tax_codes",
        "journal_entries",
        "journal_lines",
        "fixed_assets",
        "fixed_asset_depreciations",
        "inventory_counts",
        "attachments",
        "evidence_links",
        "journal_templates",
        "journal_template_lines",
    ];
    let mut statement =
        connection.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let table_names = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<std::collections::HashSet<_>, _>>()?;
    if REQUIRED_TABLES
        .iter()
        .any(|required| !table_names.contains(*required))
    {
        return Err(AppError::Validation(
            "The selected file is not an EBI Kaikei database".into(),
        ));
    }

    let foreign_key_violation = {
        let mut statement = connection.prepare("PRAGMA foreign_key_check")?;
        let mut rows = statement.query([])?;
        rows.next()?.is_some()
    };
    if foreign_key_violation {
        return Err(AppError::Validation(
            "The backup contains a foreign key violation".into(),
        ));
    }

    let unbalanced_entry: Option<String> = connection
        .query_row(
            "SELECT je.id
             FROM journal_entries je
             LEFT JOIN journal_lines jl ON jl.entry_id = je.id
             WHERE je.status IN ('posted', 'reversed')
             GROUP BY je.id
             HAVING COUNT(jl.id) < 2
                OR COALESCE(SUM(CASE WHEN jl.side = 'debit' THEN jl.amount_minor ELSE 0 END), 0)
                   != COALESCE(SUM(CASE WHEN jl.side = 'credit' THEN jl.amount_minor ELSE 0 END), 0)
             LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if unbalanced_entry.is_some() {
        return Err(AppError::Validation(
            "A posted or reversed journal entry is not balanced".into(),
        ));
    }
    Ok(())
}

struct NormalizedBackup {
    path: PathBuf,
    preserve_for_recovery: bool,
}

impl Drop for NormalizedBackup {
    fn drop(&mut self) {
        if !self.preserve_for_recovery {
            let _ = remove_database_files(&self.path);
        }
    }
}

fn normalize_backup_source(source_path: &Path) -> AppResult<NormalizedBackup> {
    let parent = source_path
        .parent()
        .ok_or_else(|| AppError::Validation("The backup directory is unavailable".into()))?;
    let path = parent.join(format!(
        ".ebi-kaikei-restore-{}.tmp.sqlite",
        Uuid::new_v4().simple()
    ));
    let normalized = NormalizedBackup {
        path,
        preserve_for_recovery: false,
    };
    fs::copy(source_path, &normalized.path)?;
    drop(database::open_database(&normalized.path)?);
    validate_database(&normalized.path)?;
    Ok(normalized)
}

fn restore_marker_path(database_path: &Path) -> AppResult<PathBuf> {
    marker_path_with_suffix(database_path, "pending")
}

fn committed_restore_marker_path(database_path: &Path) -> AppResult<PathBuf> {
    marker_path_with_suffix(database_path, "committed")
}

fn marker_path_with_suffix(database_path: &Path, suffix: &str) -> AppResult<PathBuf> {
    let parent = database_path
        .parent()
        .ok_or_else(|| AppError::Validation("The database directory is unavailable".into()))?;
    let name = database_path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| AppError::Validation("The database file name is unavailable".into()))?;
    Ok(parent.join(format!(".{name}.restore-{suffix}.json")))
}

fn absolute_path(path: &Path) -> AppResult<PathBuf> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

fn write_restore_marker(database_path: &Path, marker: &RestoreMarker) -> AppResult<()> {
    let marker_path = match marker.phase {
        RestorePhase::Prepared => restore_marker_path(database_path)?,
        RestorePhase::Committed | RestorePhase::RolledBack => {
            committed_restore_marker_path(database_path)?
        }
    };
    let temporary_path =
        marker_path.with_file_name(format!(".restore-marker-{}.tmp", Uuid::new_v4().simple()));
    let payload = serde_json::to_vec(marker).map_err(|error| {
        AppError::Validation(format!("Could not encode restore marker: {error}"))
    })?;
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .open(&temporary_path)?;
    file.write_all(&payload)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary_path, &marker_path)?;
    if let Some(parent) = marker_path.parent() {
        if let Ok(directory) = File::open(parent) {
            let _ = directory.sync_all();
        }
    }
    Ok(())
}

fn validate_restore_marker(database_path: &Path, marker: &RestoreMarker) -> AppResult<()> {
    let expected_database = absolute_path(database_path)?;
    let expected_attachments = absolute_path(&attachment_directory(database_path)?)?;
    let Some(expected_parent) = expected_attachments.parent() else {
        return Err(AppError::Validation(
            "Invalid attachment recovery path".into(),
        ));
    };
    let valid_stage_path = |path: &Path, prefix: &str| {
        path.parent() == Some(expected_parent)
            && path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(prefix))
    };
    let source_name = marker
        .source_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let safety_name = marker
        .safety_backup_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let normalized_name = marker
        .normalized_source_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if marker.database_path != expected_database
        || marker.live_attachments_path != expected_attachments
        || !valid_stage_path(&marker.restore_stage_path, ".attachments-restore-")
        || !valid_stage_path(&marker.previous_attachments_path, ".attachments-previous-")
        || !(source_name.starts_with(BACKUP_PREFIX)
            || source_name.starts_with(AUTOMATIC_BACKUP_PREFIX)
            || source_name.starts_with(PRE_RESTORE_PREFIX))
        || (matches!(marker.phase, RestorePhase::Prepared) && !marker.safety_backup_path.is_file())
        || !safety_name.starts_with(PRE_RESTORE_PREFIX)
        || marker.normalized_source_path.parent() != marker.source_path.parent()
        || !normalized_name.starts_with(".ebi-kaikei-restore-")
        || !normalized_name.ends_with(".tmp.sqlite")
    {
        return Err(AppError::Validation(
            "Restore recovery marker paths are invalid".into(),
        ));
    }
    Ok(())
}

fn rollback_attachment_exchange(marker: &RestoreMarker) -> AppResult<()> {
    if marker.previous_attachments_path.exists() {
        if marker.live_attachments_path.exists() {
            fs::remove_dir_all(&marker.live_attachments_path)?;
        }
        fs::rename(
            &marker.previous_attachments_path,
            &marker.live_attachments_path,
        )?;
    } else if !marker.had_previous_attachments
        && !marker.restore_stage_path.exists()
        && marker.live_attachments_path.exists()
    {
        fs::remove_dir_all(&marker.live_attachments_path)?;
    }
    if marker.restore_stage_path.exists() {
        fs::remove_dir_all(&marker.restore_stage_path)?;
    }
    Ok(())
}

fn cleanup_committed_restore(database_path: &Path, marker: &RestoreMarker) -> AppResult<()> {
    if marker.previous_attachments_path.exists() {
        fs::remove_dir_all(&marker.previous_attachments_path)?;
    }
    if marker.restore_stage_path.exists() {
        fs::remove_dir_all(&marker.restore_stage_path)?;
    }
    remove_database_files(&marker.normalized_source_path)?;
    remove_restore_marker(database_path)
}

fn remove_database_files(path: &Path) -> AppResult<()> {
    let parent = path
        .parent()
        .ok_or_else(|| AppError::Validation("The database directory is unavailable".into()))?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| AppError::Validation("The database file name is unavailable".into()))?;
    for file_path in [
        path.to_path_buf(),
        parent.join(format!("{name}-wal")),
        parent.join(format!("{name}-shm")),
    ] {
        match fs::remove_file(file_path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn remove_restore_marker(database_path: &Path) -> AppResult<()> {
    for path in [
        restore_marker_path(database_path)?,
        committed_restore_marker_path(database_path)?,
    ] {
        if path.exists() {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn incomplete_recovery_blocks_writes_until_completion_can_be_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let database_path = dir.path().join("db.sqlite");
        let mut connection = open_database(&database_path).unwrap();
        initial_setup::complete(&mut connection, "en").unwrap();
        let backup_dir = backup_directory(&database_path).unwrap();
        let safety =
            create_with_prefix(&connection, &database_path, &backup_dir, PRE_RESTORE_PREFIX)
                .unwrap();
        let safety_path = backup_dir.join(safety.file_name);
        let live = attachment_directory(&database_path).unwrap();
        fs::create_dir_all(&live).unwrap();
        let marker = RestoreMarker {
            database_path: absolute_path(&database_path).unwrap(),
            source_path: safety_path.clone(),
            normalized_source_path: backup_dir.join(".ebi-kaikei-restore-blocked.tmp.sqlite"),
            safety_backup_path: safety_path,
            live_attachments_path: absolute_path(&live).unwrap(),
            restore_stage_path: dir.path().join(".attachments-restore-blocked"),
            previous_attachments_path: dir.path().join(".attachments-previous-blocked"),
            had_previous_attachments: true,
            phase: RestorePhase::Prepared,
        };
        write_restore_marker(&database_path, &marker).unwrap();
        let blocked = committed_restore_marker_path(&database_path).unwrap();
        fs::create_dir(&blocked).unwrap();
        assert!(recover_pending_restore(&mut connection, &database_path).is_err());
        assert!(connection
            .execute(
                "UPDATE accounts SET name='Must not save' WHERE id='account-cash'",
                []
            )
            .is_err());
        fs::remove_dir(blocked).unwrap();
        recover_pending_restore(&mut connection, &database_path).unwrap();
        connection
            .execute(
                "UPDATE accounts SET name='Recovered' WHERE id='account-cash'",
                [],
            )
            .unwrap();
    }

    #[test]
    fn completed_rollback_never_reverts_later_writes_when_cleanup_fails() {
        let dir = tempfile::tempdir().unwrap();
        let database_path = dir.path().join("db.sqlite");
        let mut connection = open_database(&database_path).unwrap();
        initial_setup::complete(&mut connection, "en").unwrap();
        let backup_dir = backup_directory(&database_path).unwrap();
        let safety =
            create_with_prefix(&connection, &database_path, &backup_dir, PRE_RESTORE_PREFIX)
                .unwrap();
        let safety_path = backup_dir.join(safety.file_name);
        let live = attachment_directory(&database_path).unwrap();
        fs::create_dir_all(&live).unwrap();
        let normalized = backup_dir.join(".ebi-kaikei-restore-cleanup.tmp.sqlite");
        fs::create_dir_all(&normalized).unwrap();
        let marker = RestoreMarker {
            database_path: absolute_path(&database_path).unwrap(),
            source_path: safety_path.clone(),
            normalized_source_path: normalized,
            safety_backup_path: safety_path.clone(),
            live_attachments_path: absolute_path(&live).unwrap(),
            restore_stage_path: dir.path().join(".attachments-restore-cleanup"),
            previous_attachments_path: dir.path().join(".attachments-previous-cleanup"),
            had_previous_attachments: true,
            phase: RestorePhase::Prepared,
        };
        write_restore_marker(&database_path, &marker).unwrap();
        connection
            .execute(
                "UPDATE accounts SET name='Interrupted' WHERE id='account-cash'",
                [],
            )
            .unwrap();
        recover_pending_restore(&mut connection, &database_path).unwrap();
        connection
            .execute(
                "UPDATE accounts SET name='Later write' WHERE id='account-cash'",
                [],
            )
            .unwrap();
        fs::remove_file(safety_path).unwrap();
        recover_pending_restore(&mut connection, &database_path).unwrap();
        assert_eq!(
            connection
                .query_row(
                    "SELECT name FROM accounts WHERE id='account-cash'",
                    [],
                    |r| r.get::<_, String>(0)
                )
                .unwrap(),
            "Later write"
        );
    }

    #[test]
    fn committed_cleanup_does_not_require_the_external_safety_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let database_path = dir.path().join("db.sqlite");
        let mut connection = open_database(&database_path).unwrap();
        initial_setup::complete(&mut connection, "en").unwrap();
        let backup_dir = backup_directory(&database_path).unwrap();
        fs::create_dir_all(&backup_dir).unwrap();
        let live = attachment_directory(&database_path).unwrap();
        let missing = backup_dir.join("ebi-kaikei-pre-restore-missing.sqlite");
        let marker = RestoreMarker {
            database_path: absolute_path(&database_path).unwrap(),
            source_path: missing.clone(),
            normalized_source_path: backup_dir.join(".ebi-kaikei-restore-missing.tmp.sqlite"),
            safety_backup_path: missing,
            live_attachments_path: absolute_path(&live).unwrap(),
            restore_stage_path: dir.path().join(".attachments-restore-missing"),
            previous_attachments_path: dir.path().join(".attachments-previous-missing"),
            had_previous_attachments: false,
            phase: RestorePhase::Committed,
        };
        write_restore_marker(&database_path, &marker).unwrap();
        recover_pending_restore(&mut connection, &database_path).unwrap();
    }
    use super::*;
    use crate::{
        application::attachments,
        application::initial_setup,
        database::open_database,
        domain::book::BUSINESS_BOOK_ID,
        domain::journal_entry::{DraftJournalEntry, JournalLine, Side},
        repository::journal_repository,
    };

    fn downgrade_backup_to_schema_16(path: &Path) {
        Connection::open(path)
            .expect("open backup for prior-schema simulation")
            .execute_batch(
                "DROP TRIGGER journal_entries_validate_date_insert;
                 DROP TRIGGER journal_entries_validate_date_update;
                 DROP TRIGGER journal_entries_require_open_period_insert;
                 DROP TRIGGER journal_entries_require_open_period_update;
                 DROP TRIGGER journal_entries_require_open_period_delete;
                 DROP TRIGGER journal_lines_require_open_period_insert;
                 DROP TRIGGER journal_lines_require_open_period_update;
                 DROP TRIGGER journal_lines_require_open_period_delete;
                 DROP TRIGGER journal_lines_require_book_account;
                 DROP TRIGGER journal_lines_validate_tax_code;
                 DROP TABLE assisted_import_receipts;
                 DROP TABLE accounting_periods;
                  DROP INDEX IF EXISTS idx_entries_book_csv_source_id;
                  DROP INDEX IF EXISTS idx_entries_book_assisted_source_id;
                  CREATE INDEX idx_lines_entry ON journal_lines(entry_id, line_number);
                 CREATE TRIGGER journal_lines_require_book_account
                 BEFORE INSERT ON journal_lines
                 WHEN NOT EXISTS (
                     SELECT 1 FROM journal_entries je
                     INNER JOIN book_accounts ba ON ba.book_id = je.book_id
                     WHERE je.id = NEW.entry_id AND ba.account_id = NEW.account_id AND ba.is_active = 1
                 )
                 BEGIN SELECT RAISE(ABORT, 'account is not enabled for this book'); END;
                 CREATE TRIGGER journal_lines_validate_tax_code
                 BEFORE INSERT ON journal_lines
                 WHEN NEW.tax_code_id IS NOT NULL AND NOT EXISTS (
                     SELECT 1 FROM tax_codes tc
                     INNER JOIN journal_entries je ON je.id = NEW.entry_id
                     WHERE tc.id = NEW.tax_code_id AND tc.is_active = 1
                       AND tc.valid_from <= je.transaction_date
                       AND (tc.valid_to IS NULL OR tc.valid_to >= je.transaction_date)
                 )
                 BEGIN SELECT RAISE(ABORT, 'tax code is not effective on the transaction date'); END;
                 PRAGMA user_version = 16;",
            )
            .expect("mark backup as schema 16");
    }

    fn add_backup_test_attachment(
        connection: &mut Connection,
        database_path: &Path,
        bytes: &[u8],
    ) -> PathBuf {
        let entry_id = journal_repository::save_draft(
            connection,
            BUSINESS_BOOK_ID,
            &DraftJournalEntry {
                transaction_date: "2026-06-01".into(),
                description: "Attachment backup test".into(),
                lines: vec![
                    JournalLine {
                        account_id: "account-cash".into(),
                        side: Side::Debit,
                        amount_minor: 100,
                        memo: None,
                        tax_code_id: None,
                    },
                    JournalLine {
                        account_id: "account-sales".into(),
                        side: Side::Credit,
                        amount_minor: 100,
                        memo: None,
                        tax_code_id: None,
                    },
                ],
            },
        )
        .expect("save attachment test entry");
        attachments::add(
            connection,
            database_path,
            BUSINESS_BOOK_ID,
            &entry_id,
            "receipt.pdf",
            bytes,
        )
        .expect("add attachment");
        let storage_name: String = connection
            .query_row(
                "SELECT storage_name FROM attachments WHERE entry_id = ?1",
                [&entry_id],
                |row| row.get(0),
            )
            .expect("get attachment storage name");
        attachment_directory(database_path)
            .expect("attachment directory")
            .join(storage_name)
    }

    #[test]
    fn backup_validates_the_complete_staged_bundle_once_before_publishing() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let database_path = directory.path().join("accounting.sqlite");
        let mut connection = open_database(&database_path).expect("open database");
        initial_setup::complete(&mut connection, "en").expect("complete setup");
        let attachment_bytes = b"%PDF-1.4\nbackup test\n%%EOF";
        let attachment_path =
            add_backup_test_attachment(&mut connection, &database_path, attachment_bytes);
        assert!(attachment_path.is_file());

        let backup_directory = directory.path().join("backups");
        BACKUP_VALIDATION_CALLS.with(|calls| calls.set(0));
        let backup = create_in_directory(&connection, &database_path, &backup_directory)
            .expect("create complete backup");
        let validation_calls = BACKUP_VALIDATION_CALLS.with(std::cell::Cell::get);

        assert_eq!(validation_calls, 1);
        let backup_path = backup_directory.join(&backup.file_name);
        let backup_attachments = backup_attachment_directory(&backup_path);
        assert_eq!(
            fs::read(backup_attachments.join(attachment_path.file_name().unwrap()))
                .expect("read backed-up attachment"),
            attachment_bytes
        );
        assert_eq!(fs::read_dir(&backup_directory).unwrap().count(), 2);
        validate_backup_bundle_with_attachments(&backup_path, &backup_attachments)
            .expect("validate published backup");
    }

    #[test]
    fn backup_rejects_missing_or_truncated_attachments_without_publishing_files() {
        for attachment_state in ["missing", "truncated"] {
            let directory = tempfile::tempdir().expect("temporary directory");
            let database_path = directory.path().join("accounting.sqlite");
            let mut connection = open_database(&database_path).expect("open database");
            initial_setup::complete(&mut connection, "en").expect("complete setup");
            let attachment_path = add_backup_test_attachment(
                &mut connection,
                &database_path,
                b"%PDF-1.4\nbackup test\n%%EOF",
            );
            match attachment_state {
                "missing" => fs::remove_file(&attachment_path).expect("remove attachment"),
                "truncated" => fs::write(&attachment_path, b"short").expect("truncate attachment"),
                _ => unreachable!(),
            }

            let backup_directory = directory.path().join("backups");
            BACKUP_VALIDATION_CALLS.with(|calls| calls.set(0));
            let result = create_in_directory(&connection, &database_path, &backup_directory);
            let validation_calls = BACKUP_VALIDATION_CALLS.with(std::cell::Cell::get);

            assert!(
                result.is_err(),
                "{attachment_state} attachment should fail validation"
            );
            assert_eq!(validation_calls, 1);
            assert!(list_in_directory(&backup_directory)
                .expect("list published backups")
                .is_empty());
            let remaining_files = fs::read_dir(&backup_directory)
                .expect("read backup directory")
                .map(|entry| entry.expect("backup directory entry").file_name())
                .collect::<Vec<_>>();
            assert!(
                remaining_files.is_empty(),
                "remaining files: {remaining_files:?}"
            );
        }
    }

    #[test]
    fn backup_and_restore_replace_the_live_database_safely() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let database_path = directory.path().join("accounting.sqlite");
        let mut connection = open_database(&database_path).expect("open database");
        initial_setup::complete(&mut connection, "en").expect("complete setup");

        connection
            .execute(
                "UPDATE accounts SET name = 'Before backup' WHERE id = 'account-cash'",
                [],
            )
            .expect("change account");
        let backup = create(&connection, &database_path).expect("create backup");
        connection
            .execute(
                "UPDATE accounts SET name = 'After backup' WHERE id = 'account-cash'",
                [],
            )
            .expect("change account again");

        let result =
            restore(&mut connection, &database_path, &backup.file_name).expect("restore backup");
        let name: String = connection
            .query_row(
                "SELECT name FROM accounts WHERE id = 'account-cash'",
                [],
                |row| row.get(0),
            )
            .expect("read restored account");

        assert_eq!(name, "Before backup");
        assert!(result
            .safety_backup_file_name
            .starts_with(PRE_RESTORE_PREFIX));
        assert_eq!(list(&database_path).expect("list backups").len(), 2);
    }

    #[test]
    fn restore_rejects_paths_outside_the_backup_directory() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let database_path = directory.path().join("accounting.sqlite");
        let mut connection = open_database(&database_path).expect("open database");
        let error = restore(&mut connection, &database_path, "../outside.sqlite")
            .expect_err("reject traversal");
        assert!(error.to_string().contains("Invalid backup file name"));
    }

    #[test]
    fn backup_validation_rejects_unbalanced_posted_entries() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let database_path = directory.path().join("accounting.sqlite");
        let mut connection = open_database(&database_path).expect("open database");
        initial_setup::complete(&mut connection, "en").expect("complete setup");
        let entry_id = journal_repository::save_draft(
            &mut connection,
            crate::domain::book::BUSINESS_BOOK_ID,
            &DraftJournalEntry {
                transaction_date: "2026-08-13".into(),
                description: "Balanced entry".into(),
                lines: vec![
                    JournalLine {
                        account_id: "account-cash".into(),
                        side: Side::Debit,
                        amount_minor: 100,
                        memo: None,
                        tax_code_id: None,
                    },
                    JournalLine {
                        account_id: "account-sales".into(),
                        side: Side::Credit,
                        amount_minor: 100,
                        memo: None,
                        tax_code_id: None,
                    },
                ],
            },
        )
        .expect("save entry");
        journal_repository::post_entry(
            &mut connection,
            crate::domain::book::BUSINESS_BOOK_ID,
            &entry_id,
        )
        .expect("post entry");
        connection
            .execute(
                "UPDATE journal_lines SET amount_minor = 101
                 WHERE entry_id = ?1 AND side = 'debit'",
                [&entry_id],
            )
            .expect("corrupt posted entry");

        assert!(validate_connection(&connection)
            .expect_err("reject unbalanced posted entry")
            .to_string()
            .contains("balance"));

        connection
            .execute(
                "UPDATE journal_lines SET amount_minor = 100
                 WHERE entry_id = ?1 AND side = 'debit'",
                [&entry_id],
            )
            .expect("repair entry");
        connection
            .execute(
                "UPDATE journal_entries SET status = 'reversed' WHERE id = ?1",
                [&entry_id],
            )
            .expect("mark entry reversed");
        connection
            .execute(
                "UPDATE journal_lines SET amount_minor = 101
                 WHERE entry_id = ?1 AND side = 'debit'",
                [&entry_id],
            )
            .expect("corrupt reversed entry");
        assert!(validate_connection(&connection)
            .expect_err("reject unbalanced reversed entry")
            .to_string()
            .contains("balance"));
    }

    #[test]
    fn backup_validation_checks_foreign_keys_and_all_core_tables() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let database_path = directory.path().join("accounting.sqlite");
        let mut connection = open_database(&database_path).expect("open database");
        initial_setup::complete(&mut connection, "en").expect("complete setup");
        connection
            .execute_batch("PRAGMA foreign_keys = OFF;")
            .expect("disable foreign keys");
        connection
            .execute(
                "UPDATE accounts SET parent_id = 'missing-parent' WHERE id = 'account-cash'",
                [],
            )
            .expect("create foreign key violation");
        assert!(validate_connection(&connection)
            .expect_err("reject foreign key violation")
            .to_string()
            .contains("foreign key"));
        drop(connection);

        let missing_table_path = directory.path().join("missing-table.sqlite");
        fs::copy(&database_path, &missing_table_path).expect("copy database");
        let missing_table = Connection::open(&missing_table_path).expect("open copy");
        missing_table
            .execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE tax_codes;")
            .expect("remove a required table");
        assert!(validate_database(&missing_table_path)
            .expect_err("reject missing required table")
            .to_string()
            .contains("not an EBI Kaikei database"));
    }

    #[test]
    fn restore_migrates_a_copy_and_leaves_older_backup_unchanged() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let database_path = directory.path().join("accounting.sqlite");
        let mut connection = open_database(&database_path).expect("open database");
        initial_setup::complete(&mut connection, "en").expect("complete setup");
        let backups = directory.path().join("backups");
        let backup =
            create_in_directory(&connection, &database_path, &backups).expect("create backup");
        let backup_path = backups.join(&backup.file_name);
        downgrade_backup_to_schema_16(&backup_path);

        restore_from_directories(
            &mut connection,
            &database_path,
            &backups,
            &backups,
            &backup.file_name,
        )
        .expect("restore and migrate backup copy");

        let source_version: i64 =
            Connection::open_with_flags(&backup_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
                .expect("reopen source backup")
                .query_row("PRAGMA user_version", [], |row| row.get(0))
                .expect("read source version");
        let restored_version: i64 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("read restored version");
        assert_eq!(source_version, 16);
        assert_eq!(restored_version, LATEST_SCHEMA_VERSION);
    }

    #[test]
    fn pending_restore_recovery_restores_the_safety_database_and_old_attachments() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let database_path = directory.path().join("accounting.sqlite");
        let mut connection = open_database(&database_path).expect("open database");
        initial_setup::complete(&mut connection, "en").expect("complete setup");
        let attachments = crate::application::attachments::attachment_directory(&database_path)
            .expect("attachment directory");
        fs::create_dir_all(&attachments).expect("create attachment directory");
        fs::write(attachments.join("old.pdf"), b"old attachment").expect("write old file");
        let backups = directory.path().join("backups");
        let safety = create_with_prefix(&connection, &database_path, &backups, PRE_RESTORE_PREFIX)
            .expect("create safety snapshot");
        let safety_path = backups.join(&safety.file_name);
        downgrade_backup_to_schema_16(&safety_path);
        let source = create_in_directory(&connection, &database_path, &backups)
            .expect("create source backup");
        let source_path = backups.join(&source.file_name);
        let normalized_source_path = backups.join(".ebi-kaikei-restore-interrupted.tmp.sqlite");
        fs::copy(&source_path, &normalized_source_path).expect("copy source backup");

        let restore_stage = attachments.with_file_name(".attachments-restore-interrupted");
        let previous_stage = attachments.with_file_name(".attachments-previous-interrupted");
        fs::rename(&attachments, &previous_stage).expect("stage old attachments");
        fs::create_dir_all(&attachments).expect("install replacement directory");
        fs::write(attachments.join("new.pdf"), b"new attachment").expect("write new file");
        connection
            .execute(
                "UPDATE accounts SET name = 'Interrupted restore' WHERE id = 'account-cash'",
                [],
            )
            .expect("simulate partial database restore");
        let marker = RestoreMarker {
            database_path: absolute_path(&database_path).unwrap(),
            source_path: absolute_path(&source_path).unwrap(),
            normalized_source_path: absolute_path(&normalized_source_path).unwrap(),
            safety_backup_path: absolute_path(&backups.join(&safety.file_name)).unwrap(),
            live_attachments_path: absolute_path(&attachments).unwrap(),
            restore_stage_path: absolute_path(&restore_stage).unwrap(),
            previous_attachments_path: absolute_path(&previous_stage).unwrap(),
            had_previous_attachments: true,
            phase: RestorePhase::Prepared,
        };
        assert!(
            validate_restore_marker(&database_path, &marker).is_ok(),
            "invalid recovery marker: {marker:#?}"
        );
        write_restore_marker(&database_path, &marker).expect("write recovery marker");
        assert!(can_recover_missing_database(&database_path)
            .expect("validate prepared restore and legacy safety snapshot"));

        recover_pending_restore(&mut connection, &database_path).expect("recover pending restore");

        let name: String = connection
            .query_row(
                "SELECT name FROM accounts WHERE id = 'account-cash'",
                [],
                |row| row.get(0),
            )
            .expect("read recovered account");
        assert_ne!(name, "Interrupted restore");
        assert!(attachments.join("old.pdf").is_file());
        assert!(!attachments.join("new.pdf").exists());
        assert!(!restore_marker_path(&database_path).unwrap().exists());
        assert!(!normalized_source_path.exists());
        let safety_version: i64 =
            Connection::open_with_flags(&safety_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
                .expect("reopen original safety backup")
                .query_row("PRAGMA user_version", [], |row| row.get(0))
                .expect("read original safety version");
        assert_eq!(safety_version, 16);
    }

    #[test]
    fn relocated_prepared_restore_repairs_missing_or_zero_byte_live_database_before_validation() {
        use crate::application::{
            relocation::{save_settings, LocationSettings},
            session::{Session, SessionOptions},
        };

        for zero_byte_live_database in [false, true] {
            let control = tempfile::tempdir().expect("control directory");
            let data = tempfile::tempdir().expect("relocated data directory");
            let data_directory = data
                .path()
                .canonicalize()
                .expect("canonical data directory");
            let database_path = data_directory.join("accounting.sqlite");
            let mut connection = open_database(&database_path).expect("open database");
            initial_setup::complete(&mut connection, "en").expect("complete setup");
            let original_name: String = connection
                .query_row(
                    "SELECT name FROM accounts WHERE id = 'account-cash'",
                    [],
                    |row| row.get(0),
                )
                .expect("read original account");
            let attachments = attachment_directory(&database_path).expect("attachments path");
            fs::create_dir_all(&attachments).expect("create attachment directory");
            fs::write(attachments.join("old.pdf"), b"old attachment").expect("write attachment");
            let backups = backup_directory(&database_path).expect("backup directory");
            let safety =
                create_with_prefix(&connection, &database_path, &backups, PRE_RESTORE_PREFIX)
                    .expect("create safety snapshot");
            let source = create_in_directory(&connection, &database_path, &backups)
                .expect("create source backup");
            let normalized_source_path =
                backups.join(".ebi-kaikei-restore-recovery-test.tmp.sqlite");
            fs::copy(backups.join(&source.file_name), &normalized_source_path)
                .expect("copy normalized source");
            let marker = RestoreMarker {
                database_path: absolute_path(&database_path).expect("absolute database path"),
                source_path: absolute_path(&backups.join(&source.file_name))
                    .expect("absolute source path"),
                normalized_source_path: absolute_path(&normalized_source_path)
                    .expect("absolute normalized source path"),
                safety_backup_path: absolute_path(&backups.join(&safety.file_name))
                    .expect("absolute safety path"),
                live_attachments_path: absolute_path(&attachments)
                    .expect("absolute live attachment path"),
                restore_stage_path: data_directory.join(".attachments-restore-recovery-test"),
                previous_attachments_path: data_directory
                    .join(".attachments-previous-recovery-test"),
                had_previous_attachments: true,
                phase: RestorePhase::Prepared,
            };
            write_restore_marker(&database_path, &marker).expect("write prepared marker");
            drop(connection);
            if zero_byte_live_database {
                fs::write(&database_path, []).expect("write empty live database");
            } else {
                fs::remove_file(&database_path).expect("remove live database");
            }

            save_settings(
                control.path(),
                &LocationSettings {
                    active_directory: Some(data_directory),
                    ..Default::default()
                },
            )
            .expect("configure relocated data directory");
            let session = Session::acquire(control.path(), &SessionOptions::default())
                .expect("defer preflight only for recoverable prepared restore");
            let mut recovered = Connection::open(&database_path).expect("open recovery target");
            recover_pending_restore(&mut recovered, &database_path)
                .expect("recover prepared restore");
            session
                .validate_database_after_recovery(&recovered)
                .expect("validate repaired database before migrations");
            let recovered_name: String = recovered
                .query_row(
                    "SELECT name FROM accounts WHERE id = 'account-cash'",
                    [],
                    |row| row.get(0),
                )
                .expect("read recovered account");
            assert_eq!(recovered_name, original_name);
        }
    }
}
