use crate::{
    application::{backup::backup_directory, session},
    error::{AppError, AppResult},
};
use rusqlite::{backup::Backup, Connection, OpenFlags, OptionalExtension};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub const CONFIG_FILE: &str = "database-location.json";
const CONFIG_LIMIT: u64 = 16 * 1024;
const LOCK_FILE: &str = "accounting.lock";
const LOCATION_MARKER: &str = ".ebi-kaikei-data-location";
const LOCATION_MARKER_CONTENTS: &[u8] = b"ebi-kaikei-data-location-v1";
const OWNED_STAGE_MARKER: &str = ".ebi-kaikei-relocation-owner";

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LocationSettings {
    #[serde(default)]
    pub active_directory: Option<PathBuf>,
    #[serde(default)]
    pub pending_directory: Option<PathBuf>,
    #[serde(default)]
    pub location_error: Option<String>,
}

pub fn load_settings(control_directory: &Path) -> AppResult<LocationSettings> {
    let path = control_directory.join(CONFIG_FILE);
    session::validate_private_file(&path, control_directory, CONFIG_FILE)?;
    let metadata = match fs::metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(LocationSettings::default());
        }
        Err(error) => return Err(error.into()),
    };
    if metadata.len() > CONFIG_LIMIT {
        return Err(invalid_settings());
    }
    let bytes = fs::read(path)?;
    let settings: LocationSettings =
        serde_json::from_slice(&bytes).map_err(|_| invalid_settings())?;
    if settings
        .active_directory
        .iter()
        .chain(settings.pending_directory.iter())
        .any(|directory| !directory.is_absolute())
    {
        return Err(invalid_settings());
    }
    Ok(settings)
}

pub fn save_settings(control_directory: &Path, settings: &LocationSettings) -> AppResult<()> {
    let path = control_directory.join(CONFIG_FILE);
    session::validate_private_file(&path, control_directory, CONFIG_FILE)?;
    let payload = serde_json::to_vec(settings)
        .map_err(|_| AppError::Validation("保存場所の設定を保存できません".into()))?;
    let temporary = control_directory.join(format!(".database-location-{}.tmp", Uuid::new_v4()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    if let Err(error) = file.write_all(&payload).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&temporary);
        return Err(error.into());
    }
    drop(file);
    if let Err(error) = fs::rename(&temporary, &path) {
        let _ = fs::remove_file(&temporary);
        return Err(error.into());
    }
    if let Ok(directory) = File::open(control_directory) {
        let _ = directory.sync_all();
    }
    Ok(())
}

pub fn canonical_directory(path: &Path) -> AppResult<PathBuf> {
    let metadata = fs::symlink_metadata(path).map_err(|error| {
        AppError::Validation(format!(
            "選択したフォルダーにアクセスできません。保存先とアクセス権を確認してください。 / Could not access the selected directory ({error})"
        ))
    })?;
    if !metadata.is_dir() || session::is_directory_link(path, &metadata) {
        return Err(AppError::Validation(
            "保存先にはリンクではない既存のフォルダーを選択してください。 / Select an existing directory, not a link.".into(),
        ));
    }
    let canonical = fs::canonicalize(path)?;
    if canonical == Path::new(r"\\?\") {
        return Err(invalid_settings());
    }
    Ok(canonical)
}

/// A selected folder may contain only the persistent lock and ownership marker
/// created by this application. The lock file contents remain untouched.
pub fn require_empty_destination(directory: &Path) -> AppResult<()> {
    let mut lock_seen = false;
    let mut marker_seen = false;
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let metadata = fs::symlink_metadata(entry.path())?;
        if entry.file_name() == LOCK_FILE && !lock_seen {
            if session::is_file_link(&entry.path(), &metadata) || !metadata.is_file() {
                return Err(destination_not_empty());
            }
            lock_seen = true;
        } else if entry.file_name() == LOCATION_MARKER && !marker_seen {
            if session::is_file_link(&entry.path(), &metadata)
                || !metadata.is_file()
                || fs::read(entry.path())? != LOCATION_MARKER_CONTENTS
            {
                return Err(destination_not_empty());
            }
            marker_seen = true;
        } else {
            return Err(destination_not_empty());
        }
    }
    Ok(())
}

pub fn require_empty_locked_destination(directory: &Path) -> AppResult<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let metadata = fs::symlink_metadata(entry.path())?;
        if entry.file_name() == LOCK_FILE {
            // The current Session already validated and owns this lock handle.
            // Inspect metadata without opening the locked file a second time.
            if !metadata.is_file() || metadata.file_type().is_symlink() {
                return Err(destination_not_empty());
            }
        } else if entry.file_name() == LOCATION_MARKER {
            if session::is_file_link(&entry.path(), &metadata)
                || !metadata.is_file()
                || fs::read(entry.path())? != LOCATION_MARKER_CONTENTS
            {
                return Err(destination_not_empty());
            }
        } else {
            return Err(destination_not_empty());
        }
    }
    Ok(())
}

pub fn mark_location(directory: &Path) -> AppResult<()> {
    let marker_path = directory.join(LOCATION_MARKER);
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&marker_path)
    {
        Ok(mut marker) => {
            marker.write_all(LOCATION_MARKER_CONTENTS)?;
            marker.sync_all()?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            let metadata = fs::symlink_metadata(&marker_path)?;
            if session::is_file_link(&marker_path, &metadata)
                || !metadata.is_file()
                || fs::read(&marker_path)? != LOCATION_MARKER_CONTENTS
            {
                return Err(destination_not_empty());
            }
        }
        Err(error) => return Err(error.into()),
    }
    sync_directory(directory)?;
    Ok(())
}

pub fn copy_database(
    source: &Connection,
    source_database_path: &Path,
    destination_directory: &Path,
    control_directory: &Path,
    mut next_settings: LocationSettings,
) -> AppResult<Connection> {
    require_empty_locked_destination(destination_directory)?;
    let stage_directory = destination_directory.join(format!(
        ".ebi-kaikei-relocation-{}.tmp",
        Uuid::new_v4().simple()
    ));
    fs::create_dir(&stage_directory)?;
    fs::write(
        stage_directory.join(OWNED_STAGE_MARKER),
        b"ebi-kaikei relocation stage v1",
    )?;

    if let Err(error) = copy_into_stage(source, source_database_path, &stage_directory) {
        let _ = fs::remove_dir_all(&stage_directory);
        return Err(error);
    }
    if let Err(error) = sync_directory_tree(&stage_directory) {
        let _ = fs::remove_dir_all(&stage_directory);
        return Err(error);
    }
    if let Err(error) = sync_directory(destination_directory) {
        let _ = fs::remove_dir_all(&stage_directory);
        return Err(error);
    }

    if let Err(error) =
        require_empty_destination_with_stage(destination_directory, &stage_directory)
    {
        let _ = fs::remove_dir_all(&stage_directory);
        return Err(error);
    }
    let owned_names = ["attachments", "backups", "assistant-settings.json"];
    let mut published = Vec::new();
    for name in owned_names
        .into_iter()
        .chain(std::iter::once("accounting.sqlite"))
    {
        let staged_path = stage_directory.join(name);
        if !staged_path.exists() {
            continue;
        }
        let final_path = destination_directory.join(name);
        if final_path.exists() {
            remove_published(destination_directory, &published);
            let _ = fs::remove_dir_all(&stage_directory);
            return Err(destination_not_empty());
        }
        if let Err(error) = fs::rename(&staged_path, &final_path) {
            remove_published(destination_directory, &published);
            let _ = fs::remove_dir_all(&stage_directory);
            return Err(error.into());
        }
        published.push(name.to_owned());
    }
    if let Err(error) = sync_directory(destination_directory) {
        remove_published(destination_directory, &published);
        let _ = fs::remove_dir_all(&stage_directory);
        return Err(error);
    }

    match crate::database::open_database(&destination_directory.join("accounting.sqlite")) {
        Ok(connection) => {
            next_settings.active_directory = Some(destination_directory.to_path_buf());
            next_settings.pending_directory = None;
            next_settings.location_error = None;
            if let Err(error) = save_settings(control_directory, &next_settings) {
                drop(connection);
                remove_published(destination_directory, &published);
                let _ = fs::remove_dir_all(&stage_directory);
                return Err(error);
            }
            let _ = fs::remove_dir_all(&stage_directory);
            Ok(connection)
        }
        Err(error) => {
            remove_published(destination_directory, &published);
            let _ = fs::remove_dir_all(&stage_directory);
            Err(error)
        }
    }
}

fn copy_into_stage(
    source: &Connection,
    source_database_path: &Path,
    stage_directory: &Path,
) -> AppResult<()> {
    let staged_database = stage_directory.join("accounting.sqlite");
    {
        let mut destination = Connection::open_with_flags(
            &staged_database,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        )?;
        {
            let backup = Backup::new(source, &mut destination)?;
            backup.run_to_completion(100, std::time::Duration::from_millis(10), None)?;
        }
    }

    move_default_backup_setting(
        source,
        &staged_database,
        source_database_path,
        stage_directory,
    )?;

    for name in ["attachments", "backups"] {
        copy_tree_if_present(
            &source_database_path.parent().unwrap().join(name),
            &stage_directory.join(name),
        )?;
    }
    let staged_connection = crate::database::open_database(&staged_database)?;
    staged_connection
        .close()
        .map_err(|(_, error)| AppError::Database(error))?;
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(&staged_database)?
        .sync_all()?;
    let source_assistant_settings = source_database_path
        .parent()
        .unwrap()
        .join("assistant-settings.json");
    match fs::symlink_metadata(&source_assistant_settings) {
        Ok(_) => copy_single_file(
            &source_assistant_settings,
            &stage_directory.join("assistant-settings.json"),
        )?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

fn move_default_backup_setting(
    source: &Connection,
    staged_database: &Path,
    source_database_path: &Path,
    stage_directory: &Path,
) -> AppResult<()> {
    let previous_default = backup_directory(source_database_path)?;
    let source_value: Option<String> = source
        .query_row(
            "SELECT value FROM app_settings WHERE key = 'automatic_backup_destination_directory'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let Some(source_value) = source_value else {
        return Ok(());
    };
    if !same_directory(&source_value, &previous_default) {
        return Ok(());
    }
    let staged_connection = Connection::open(staged_database)?;
    let new_default = stage_directory
        .parent()
        .ok_or_else(|| AppError::Validation("Could not resolve the destination directory".into()))?
        .join("backups");
    staged_connection.execute(
        "UPDATE app_settings SET value = ?1 WHERE key = 'automatic_backup_destination_directory'",
        [new_default.to_string_lossy().as_ref()],
    )?;
    Ok(())
}

fn same_directory(value: &str, expected: &Path) -> bool {
    let selected = Path::new(value);
    selected == expected
        || (selected.is_absolute()
            && fs::canonicalize(selected)
                .ok()
                .zip(fs::canonicalize(expected).ok())
                .is_some_and(|(selected, expected)| selected == expected))
}

fn copy_tree_if_present(source: &Path, destination: &Path) -> AppResult<()> {
    let metadata = match fs::symlink_metadata(source) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
        Ok(metadata) => metadata,
    };
    if session::is_directory_link(source, &metadata) || !metadata.is_dir() {
        return Err(unsafe_managed_file(source));
    }
    fs::create_dir(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let source_path = entry.path();
        let destination_path = destination.join(entry.file_name());
        let metadata = fs::symlink_metadata(&source_path)?;
        if session::is_directory_link(&source_path, &metadata) {
            return Err(unsafe_managed_file(&source_path));
        }
        if metadata.is_dir() {
            copy_tree_if_present(&source_path, &destination_path)?;
        } else if metadata.is_file() && !session::is_file_link(&source_path, &metadata) {
            copy_single_file(&source_path, &destination_path)?;
        } else {
            return Err(unsafe_managed_file(&source_path));
        }
    }
    Ok(())
}

fn copy_single_file(source: &Path, destination: &Path) -> AppResult<()> {
    let metadata = fs::symlink_metadata(source)?;
    if session::is_file_link(source, &metadata) || !metadata.is_file() {
        return Err(unsafe_managed_file(source));
    }
    let modified = metadata.modified()?;
    let mut input = File::open(source)?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)?;
    std::io::copy(&mut input, &mut output)?;
    output.set_modified(modified)?;
    output.sync_all()?;
    Ok(())
}

fn require_empty_destination_with_stage(destination: &Path, stage: &Path) -> AppResult<()> {
    let marker_path = destination.join(LOCATION_MARKER);
    for entry in fs::read_dir(destination)? {
        let entry = entry?;
        if entry.file_name() == LOCK_FILE {
            let metadata = fs::symlink_metadata(entry.path())?;
            if !metadata.is_file() || metadata.file_type().is_symlink() {
                return Err(destination_not_empty());
            }
        } else if entry.path() == marker_path {
            let metadata = fs::symlink_metadata(entry.path())?;
            if !metadata.is_file()
                || session::is_file_link(&entry.path(), &metadata)
                || fs::read(entry.path())? != LOCATION_MARKER_CONTENTS
            {
                return Err(destination_not_empty());
            }
        } else if entry.path() != stage {
            return Err(destination_not_empty());
        }
    }
    Ok(())
}

fn remove_published(destination: &Path, published: &[String]) {
    for name in published.iter().rev() {
        let path = destination.join(name);
        if path.is_dir() {
            let _ = fs::remove_dir_all(path);
        } else {
            let _ = fs::remove_file(path);
        }
    }
}

fn sync_directory_tree(directory: &Path) -> AppResult<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let metadata = fs::symlink_metadata(entry.path())?;
        if metadata.is_dir() && !session::is_directory_link(&entry.path(), &metadata) {
            sync_directory_tree(&entry.path())?;
        }
    }
    sync_directory(directory)
}

#[cfg(unix)]
pub(crate) fn sync_directory(directory: &Path) -> AppResult<()> {
    File::open(directory)?.sync_all()?;
    Ok(())
}

#[cfg(not(unix))]
pub(crate) fn sync_directory(_directory: &Path) -> AppResult<()> {
    // Windows does not allow opening a directory for File::sync_all. Files are
    // flushed individually, and the data directory is not activated until all
    // files have been atomically published.
    Ok(())
}

fn invalid_settings() -> AppError {
    AppError::Validation(
        "データベースの保存場所設定を読み取れません。元のデータは変更していません。 / Could not read the database location settings. The original data is unchanged.".into(),
    )
}

fn destination_not_empty() -> AppError {
    AppError::Validation(
        "選択したフォルダーが空ではないか、別のアプリが使用中です。空のフォルダーを選択してください。 / The selected folder is not empty or is being used by another app. Choose an empty folder.".into(),
    )
}

fn unsafe_managed_file(path: &Path) -> AppError {
    AppError::Validation(format!(
        "保存データ内のリンクまたは特殊ファイルを安全に移動できません: {} / A linked or special file in the managed data could not be moved safely.",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::{canonical_directory, require_empty_destination};
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn accepts_an_existing_empty_directory() {
        let directory = tempdir().unwrap();
        assert_eq!(
            canonical_directory(directory.path()).unwrap(),
            fs::canonicalize(directory.path()).unwrap()
        );
        require_empty_destination(directory.path()).unwrap();
    }

    #[test]
    fn rejects_an_occupied_directory_without_changing_contents() {
        let directory = tempdir().unwrap();
        fs::write(directory.path().join("keep.txt"), b"keep").unwrap();
        assert!(require_empty_destination(directory.path()).is_err());
        assert_eq!(
            fs::read(directory.path().join("keep.txt")).unwrap(),
            b"keep"
        );
    }
}
