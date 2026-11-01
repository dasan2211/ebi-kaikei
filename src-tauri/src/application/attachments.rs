use crate::{
    domain::phase4::Attachment,
    error::{AppError, AppResult},
};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use uuid::Uuid;

const MAX_ATTACHMENT_BYTES: usize = 20 * 1024 * 1024;

pub fn list(connection: &Connection, book_id: &str) -> AppResult<Vec<Attachment>> {
    let mut statement = connection.prepare(
        "SELECT evidence.id, evidence.entry_id, evidence.transaction_date,
                evidence.entry_description, evidence.source_type, evidence.original_name,
                evidence.media_type, evidence.size_bytes, evidence.external_url,
                evidence.created_at
         FROM (
             SELECT att.id, att.entry_id, je.transaction_date,
                    je.description AS entry_description, 'file' AS source_type,
                    att.original_name, att.media_type, att.size_bytes,
                    NULL AS external_url, att.created_at
             FROM attachments att
             INNER JOIN journal_entries je ON je.id = att.entry_id
             WHERE att.book_id = ?1
             UNION ALL
             SELECT link.id, link.entry_id, je.transaction_date,
                    je.description AS entry_description, 'url' AS source_type,
                    link.title AS original_name, NULL AS media_type, NULL AS size_bytes,
                    link.external_url, link.created_at
             FROM evidence_links link
             INNER JOIN journal_entries je ON je.id = link.entry_id
             WHERE link.book_id = ?1
         ) evidence
         ORDER BY evidence.created_at DESC, evidence.id DESC",
    )?;
    let rows = statement.query_map([book_id], |row| {
        Ok(Attachment {
            id: row.get(0)?,
            entry_id: row.get(1)?,
            transaction_date: row.get(2)?,
            entry_description: row.get(3)?,
            source_type: row.get(4)?,
            original_name: row.get(5)?,
            media_type: row.get(6)?,
            size_bytes: row.get(7)?,
            external_url: row.get(8)?,
            created_at: row.get(9)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn add_link(
    connection: &Connection,
    book_id: &str,
    entry_id: &str,
    title: &str,
    external_url: &str,
) -> AppResult<Attachment> {
    let title = validate_link_title(title)?;
    let external_url = validate_external_url(external_url)?;
    let entry_exists: i64 = connection.query_row(
        "SELECT COUNT(*) FROM journal_entries WHERE id = ?1 AND book_id = ?2",
        params![entry_id, book_id],
        |row| row.get(0),
    )?;
    if entry_exists != 1 {
        return Err(AppError::Validation(
            "The selected journal entry does not exist in this book".into(),
        ));
    }
    let id = Uuid::new_v4().to_string();
    let created_at = Utc::now().to_rfc3339();
    connection.execute(
        "INSERT INTO evidence_links (id, book_id, entry_id, title, external_url, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, book_id, entry_id, title, external_url, created_at],
    )?;
    find_link(connection, book_id, &id)
}

pub fn open_link(connection: &Connection, book_id: &str, attachment_id: &str) -> AppResult<()> {
    let external_url = connection
        .query_row(
            "SELECT external_url FROM evidence_links WHERE id = ?1 AND book_id = ?2",
            params![attachment_id, book_id],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .ok_or_else(|| AppError::Validation("The evidence URL does not exist".into()))?;
    let validated_url = validate_external_url(&external_url)?;
    open_external_url(&validated_url)
}

pub fn add(
    connection: &Connection,
    database_path: &Path,
    book_id: &str,
    entry_id: &str,
    original_name: &str,
    data: &[u8],
) -> AppResult<Attachment> {
    if data.is_empty() || data.len() > MAX_ATTACHMENT_BYTES {
        return Err(AppError::Validation(
            "Attachments must be between 1 byte and 20 MB".into(),
        ));
    }
    let safe_name = validate_original_name(original_name)?;
    let (media_type, extension) = detect_file_type(data)?;
    let entry_exists: i64 = connection.query_row(
        "SELECT COUNT(*) FROM journal_entries WHERE id = ?1 AND book_id = ?2",
        params![entry_id, book_id],
        |row| row.get(0),
    )?;
    if entry_exists != 1 {
        return Err(AppError::Validation(
            "The selected journal entry does not exist in this book".into(),
        ));
    }

    let directory = attachment_directory(database_path)?;
    fs::create_dir_all(&directory)?;
    let id = Uuid::new_v4().to_string();
    let storage_name = format!("{id}.{extension}");
    let final_path = directory.join(&storage_name);
    let temporary_path = directory.join(format!(".{storage_name}.tmp"));
    if let Err(error) = fs::write(&temporary_path, data) {
        let _ = fs::remove_file(&temporary_path);
        return Err(error.into());
    }
    if let Err(error) = fs::rename(&temporary_path, &final_path) {
        let _ = fs::remove_file(&temporary_path);
        return Err(error.into());
    }
    let created_at = Utc::now().to_rfc3339();
    if let Err(error) = connection.execute(
        "INSERT INTO attachments
         (id, book_id, entry_id, original_name, storage_name, media_type, size_bytes, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            book_id,
            entry_id,
            safe_name,
            storage_name,
            media_type,
            data.len() as i64,
            created_at
        ],
    ) {
        let _ = fs::remove_file(&final_path);
        return Err(error.into());
    }
    match find(connection, book_id, &id) {
        Ok(attachment) => Ok(attachment),
        Err(error) => {
            let _ = connection.execute(
                "DELETE FROM attachments WHERE id = ?1 AND book_id = ?2",
                params![id, book_id],
            );
            let _ = fs::remove_file(final_path);
            Err(error)
        }
    }
}

pub fn reveal(
    connection: &Connection,
    database_path: &Path,
    book_id: &str,
    attachment_id: &str,
) -> AppResult<()> {
    let storage_name = find_storage_name(connection, book_id, attachment_id)?
        .ok_or_else(|| AppError::Validation("The attachment file does not exist".into()))?;
    let path = attachment_directory(database_path)?.join(storage_name);
    if !path.is_file() {
        return Err(AppError::Validation(
            "The attachment file is missing".into(),
        ));
    }
    reveal_file(&path)
}

pub fn delete(
    connection: &mut Connection,
    database_path: &Path,
    book_id: &str,
    attachment_id: &str,
) -> AppResult<()> {
    let Some(storage_name) = find_storage_name(connection, book_id, attachment_id)? else {
        let deleted = connection.execute(
            "DELETE FROM evidence_links WHERE id = ?1 AND book_id = ?2",
            params![attachment_id, book_id],
        )?;
        if deleted != 1 {
            return Err(AppError::Validation(
                "The evidence record does not exist".into(),
            ));
        }
        return Ok(());
    };
    validate_storage_name(&storage_name)?;
    let path = attachment_directory(database_path)?.join(&storage_name);
    let staged_path = deletion_stage_path(&path);
    if path.is_file() {
        fs::rename(&path, &staged_path)?;
    }
    let mut file_stage = AttachmentDeleteStage::new(path, staged_path);
    let transaction = connection.transaction()?;
    let deleted = transaction.execute(
        "DELETE FROM attachments WHERE id = ?1 AND book_id = ?2",
        params![attachment_id, book_id],
    )?;
    if deleted != 1 {
        return Err(AppError::Validation("The attachment does not exist".into()));
    }
    transaction.commit()?;
    file_stage.finish();
    Ok(())
}

/// Reconcile attachment files left in the deleting stage by an interrupted delete.
/// Metadata is the commit record: retain the original file while metadata exists,
/// and finish removing a staged file after metadata has been deleted.
pub fn recover_deletions(connection: &Connection, database_path: &Path) -> AppResult<()> {
    let directory = attachment_directory(database_path)?;
    if !directory.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(&directory)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let staged_path = entry.path();
        let Some(file_name) = staged_path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let (storage_name, has_metadata) =
            if let Some(storage_name) = staged_deletion_storage_name(&staged_path) {
                let has_metadata: bool = connection.query_row(
                    "SELECT EXISTS(SELECT 1 FROM attachments WHERE storage_name = ?1)",
                    [&storage_name],
                    |row| row.get(0),
                )?;
                (Some(storage_name), has_metadata)
            } else if let Some(attachment_id) = legacy_deletion_attachment_id(file_name) {
                let storage_name = connection
                    .query_row(
                        "SELECT storage_name FROM attachments WHERE id = ?1",
                        [&attachment_id],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()?;
                let has_metadata = storage_name.is_some();
                (storage_name, has_metadata)
            } else {
                continue;
            };
        let Some(storage_name) = storage_name else {
            fs::remove_file(staged_path)?;
            continue;
        };
        validate_storage_name(&storage_name)?;
        let original_path = directory.join(&storage_name);
        if has_metadata {
            if original_path.exists() {
                fs::remove_file(staged_path)?;
            } else {
                fs::rename(staged_path, original_path)?;
            }
        } else {
            fs::remove_file(staged_path)?;
        }
    }
    Ok(())
}

struct AttachmentDeleteStage {
    original_path: PathBuf,
    staged_path: PathBuf,
    committed: bool,
}

impl AttachmentDeleteStage {
    fn new(original_path: PathBuf, staged_path: PathBuf) -> Self {
        Self {
            original_path,
            staged_path,
            committed: false,
        }
    }

    fn finish(&mut self) {
        self.committed = true;
        // A failed cleanup is safe to leave for recover_deletions at startup.
        let _ = fs::remove_file(&self.staged_path);
    }
}

impl Drop for AttachmentDeleteStage {
    fn drop(&mut self) {
        if !self.committed && self.staged_path.is_file() && !self.original_path.exists() {
            let _ = fs::rename(&self.staged_path, &self.original_path);
        }
    }
}

fn deletion_stage_path(path: &Path) -> PathBuf {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("attachment");
    path.with_file_name(format!(".{file_name}.deleting"))
}

fn staged_deletion_storage_name(path: &Path) -> Option<String> {
    let file_name = path.file_name()?.to_str()?;
    let staged_name = file_name.strip_prefix('.')?;
    let storage_name = if let Some(storage_name) = staged_name.strip_suffix(".deleting") {
        storage_name
    } else {
        let (storage_name, operation_id) = staged_name.split_once(".bulk-delete-")?;
        Uuid::parse_str(operation_id).ok()?;
        storage_name
    };
    if storage_name.is_empty()
        || Path::new(storage_name)
            .file_name()
            .and_then(|name| name.to_str())
            != Some(storage_name)
    {
        return None;
    }
    Some(storage_name.to_owned())
}

fn validate_storage_name(storage_name: &str) -> AppResult<()> {
    if storage_name.is_empty()
        || storage_name == "."
        || storage_name == ".."
        || Path::new(storage_name)
            .file_name()
            .and_then(|name| name.to_str())
            != Some(storage_name)
        || storage_name.contains(['/', '\\', '\0'])
    {
        return Err(AppError::Validation(
            "Invalid attachment storage path".into(),
        ));
    }
    Ok(())
}

fn legacy_deletion_attachment_id(file_name: &str) -> Option<String> {
    let attachment_id = file_name.strip_suffix(".deleting")?;
    Uuid::parse_str(attachment_id).ok()?;
    Some(attachment_id.to_owned())
}

fn find(connection: &Connection, book_id: &str, attachment_id: &str) -> AppResult<Attachment> {
    connection
        .query_row(
            "SELECT att.id, att.entry_id, je.transaction_date, je.description,
                    att.original_name, att.media_type, att.size_bytes, att.created_at
             FROM attachments att
             INNER JOIN journal_entries je ON je.id = att.entry_id
             WHERE att.book_id = ?1 AND att.id = ?2",
            params![book_id, attachment_id],
            |row| {
                Ok(Attachment {
                    id: row.get(0)?,
                    entry_id: row.get(1)?,
                    transaction_date: row.get(2)?,
                    entry_description: row.get(3)?,
                    source_type: "file".to_owned(),
                    original_name: row.get(4)?,
                    media_type: Some(row.get(5)?),
                    size_bytes: Some(row.get(6)?),
                    external_url: None,
                    created_at: row.get(7)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| AppError::Validation("The attachment does not exist".into()))
}

fn find_link(connection: &Connection, book_id: &str, attachment_id: &str) -> AppResult<Attachment> {
    connection
        .query_row(
            "SELECT link.id, link.entry_id, je.transaction_date, je.description,
                    link.title, link.external_url, link.created_at
             FROM evidence_links link
             INNER JOIN journal_entries je ON je.id = link.entry_id
             WHERE link.book_id = ?1 AND link.id = ?2",
            params![book_id, attachment_id],
            |row| {
                Ok(Attachment {
                    id: row.get(0)?,
                    entry_id: row.get(1)?,
                    transaction_date: row.get(2)?,
                    entry_description: row.get(3)?,
                    source_type: "url".to_owned(),
                    original_name: row.get(4)?,
                    media_type: None,
                    size_bytes: None,
                    external_url: Some(row.get(5)?),
                    created_at: row.get(6)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| AppError::Validation("The evidence URL does not exist".into()))
}

fn find_storage_name(
    connection: &Connection,
    book_id: &str,
    attachment_id: &str,
) -> AppResult<Option<String>> {
    Ok(connection
        .query_row(
            "SELECT storage_name FROM attachments WHERE id = ?1 AND book_id = ?2",
            params![attachment_id, book_id],
            |row| row.get(0),
        )
        .optional()?)
}

pub(crate) fn attachment_directory(database_path: &Path) -> AppResult<PathBuf> {
    database_path
        .parent()
        .map(|parent| parent.join("attachments"))
        .ok_or_else(|| AppError::Validation("The database directory is unavailable".into()))
}

pub(crate) fn remove_uncommitted(database_path: &Path, attachment: &Attachment) {
    let extension = match attachment.media_type.as_deref() {
        Some("application/pdf") => "pdf",
        Some("image/png") => "png",
        Some("image/jpeg") => "jpg",
        Some("image/webp") => "webp",
        _ => return,
    };
    if attachment.id.is_empty()
        || !attachment
            .id
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
    {
        return;
    }
    if let Ok(directory) = attachment_directory(database_path) {
        let _ = fs::remove_file(directory.join(format!("{}.{}", attachment.id, extension)));
    }
}

fn validate_original_name(original_name: &str) -> AppResult<String> {
    let trimmed = original_name.trim();
    let path = Path::new(trimmed);
    if trimmed.is_empty()
        || trimmed.chars().count() > 255
        || path.file_name().and_then(|value| value.to_str()) != Some(trimmed)
        || trimmed.contains(['/', '\\', '\0'])
    {
        return Err(AppError::Validation("Invalid attachment file name".into()));
    }
    Ok(trimmed.to_owned())
}

fn validate_link_title(title: &str) -> AppResult<String> {
    let trimmed = title.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 255 || trimmed.chars().any(char::is_control)
    {
        return Err(AppError::Validation("Invalid evidence URL title".into()));
    }
    Ok(trimmed.to_owned())
}

fn validate_external_url(external_url: &str) -> AppResult<String> {
    let trimmed = external_url.trim();
    let authority_and_path = trimmed
        .strip_prefix("https://")
        .ok_or_else(|| AppError::Validation("Evidence URLs must use HTTPS".into()))?;
    let authority = authority_and_path
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    if trimmed.len() > 2048
        || authority.is_empty()
        || authority.contains('@')
        || trimmed.contains(['\\', '\0'])
        || trimmed.chars().any(char::is_whitespace)
    {
        return Err(AppError::Validation("Invalid evidence URL".into()));
    }
    Ok(trimmed.to_owned())
}

pub(crate) fn detect_file_type(data: &[u8]) -> AppResult<(&'static str, &'static str)> {
    if data.starts_with(b"%PDF-") {
        return Ok(("application/pdf", "pdf"));
    }
    if data.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Ok(("image/png", "png"));
    }
    if data.starts_with(&[0xff, 0xd8, 0xff]) {
        return Ok(("image/jpeg", "jpg"));
    }
    if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        return Ok(("image/webp", "webp"));
    }
    Err(AppError::Validation(
        "Only PDF, PNG, JPEG, and WebP attachments are supported".into(),
    ))
}

#[cfg(target_os = "windows")]
fn reveal_file(path: &Path) -> AppResult<()> {
    Command::new("explorer")
        .arg(format!("/select,{}", path.display()))
        .spawn()?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn reveal_file(path: &Path) -> AppResult<()> {
    let directory = path
        .parent()
        .ok_or_else(|| AppError::Validation("Attachment directory is unavailable".into()))?;
    Command::new("xdg-open").arg(directory).spawn()?;
    Ok(())
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn reveal_file(_path: &Path) -> AppResult<()> {
    Err(AppError::Validation(
        "Showing attachments is unsupported on this platform".into(),
    ))
}

#[cfg(target_os = "windows")]
fn open_external_url(external_url: &str) -> AppResult<()> {
    Command::new("rundll32.exe")
        .arg("url.dll,FileProtocolHandler")
        .arg(external_url)
        .spawn()?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn open_external_url(external_url: &str) -> AppResult<()> {
    Command::new("xdg-open").arg(external_url).spawn()?;
    Ok(())
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn open_external_url(_external_url: &str) -> AppResult<()> {
    Err(AppError::Validation(
        "Opening evidence URLs is unsupported on this platform".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        application::initial_setup,
        database::open_database,
        domain::journal_entry::{DraftJournalEntry, JournalLine, Side},
        repository::journal_repository,
    };

    fn setup_attachment() -> (tempfile::TempDir, PathBuf, Connection, Attachment) {
        let directory = tempfile::tempdir().expect("temporary directory");
        let database_path = directory.path().join("accounting.sqlite");
        let mut connection = open_database(&database_path).expect("open database");
        initial_setup::complete(&mut connection, "en").expect("complete setup");
        let entry_id = journal_repository::save_draft(
            &mut connection,
            crate::domain::book::BUSINESS_BOOK_ID,
            &DraftJournalEntry {
                transaction_date: "2026-08-13".into(),
                description: "Receipt".into(),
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
        let attachment = add(
            &connection,
            &database_path,
            crate::domain::book::BUSINESS_BOOK_ID,
            &entry_id,
            "receipt.pdf",
            b"%PDF-1.7 receipt",
        )
        .expect("add attachment");
        (directory, database_path, connection, attachment)
    }

    #[test]
    fn delete_restores_the_file_when_the_database_delete_fails() {
        let (_directory, database_path, mut connection, attachment) = setup_attachment();
        connection
            .execute_batch(
                "CREATE TRIGGER reject_attachment_delete BEFORE DELETE ON attachments
                 BEGIN SELECT RAISE(FAIL, 'delete blocked'); END;",
            )
            .expect("install failing trigger");
        let storage_name: String = connection
            .query_row(
                "SELECT storage_name FROM attachments WHERE id = ?1",
                [&attachment.id],
                |row| row.get(0),
            )
            .expect("read storage name");

        assert!(delete(
            &mut connection,
            &database_path,
            crate::domain::book::BUSINESS_BOOK_ID,
            &attachment.id,
        )
        .is_err());

        assert_eq!(
            connection
                .query_row(
                    "SELECT COUNT(*) FROM attachments WHERE id = ?1",
                    [&attachment.id],
                    |row| row.get::<_, i64>(0),
                )
                .expect("check metadata"),
            1
        );
        assert!(attachment_directory(&database_path)
            .unwrap()
            .join(storage_name)
            .is_file());
    }

    #[test]
    fn recovery_restores_files_with_metadata_and_removes_orphaned_stages() {
        let (_directory, database_path, connection, attachment) = setup_attachment();
        let directory = attachment_directory(&database_path).unwrap();
        let storage_name: String = connection
            .query_row(
                "SELECT storage_name FROM attachments WHERE id = ?1",
                [&attachment.id],
                |row| row.get(0),
            )
            .expect("read storage name");
        let original = directory.join(&storage_name);
        let staged = directory.join(format!(".{storage_name}.deleting"));
        fs::rename(&original, &staged).expect("simulate interrupted delete");

        recover_deletions(&connection, &database_path).expect("recover pending delete");
        assert!(original.is_file());
        assert!(!staged.exists());

        let legacy_staged = original.with_extension("deleting");
        fs::rename(&original, &legacy_staged).expect("simulate older interrupted delete");
        recover_deletions(&connection, &database_path).expect("recover old staged filename");
        assert!(original.is_file());
        assert!(!legacy_staged.exists());

        let bulk_staged = directory.join(format!(".{storage_name}.bulk-delete-{}", Uuid::new_v4()));
        fs::rename(&original, &bulk_staged).expect("simulate older bulk delete stage");
        recover_deletions(&connection, &database_path).expect("recover old bulk staged filename");
        assert!(original.is_file());
        assert!(!bulk_staged.exists());

        fs::rename(&original, &staged).expect("stage again");
        connection
            .execute("DELETE FROM attachments WHERE id = ?1", [&attachment.id])
            .expect("remove metadata to simulate committed delete");
        recover_deletions(&connection, &database_path).expect("finish pending delete");
        assert!(!original.exists());
        assert!(!staged.exists());
    }

    #[test]
    fn file_type_detection_uses_content_not_the_extension() {
        assert_eq!(detect_file_type(b"%PDF-1.7 data").unwrap().1, "pdf");
        assert!(detect_file_type(b"not an image").is_err());
    }

    #[test]
    fn original_names_cannot_escape_the_attachment_directory() {
        assert!(validate_original_name("../receipt.pdf").is_err());
        assert!(validate_original_name("receipt.pdf").is_ok());
        assert!(validate_storage_name("../receipt.pdf").is_err());
        assert!(validate_storage_name("receipt.pdf").is_ok());
    }

    #[test]
    fn evidence_urls_require_https_without_embedded_credentials() {
        assert!(validate_external_url("https://example.com/receipt/1").is_ok());
        assert!(validate_external_url("http://example.com/receipt/1").is_err());
        assert!(validate_external_url("https://user:pass@example.com/receipt").is_err());
        assert!(validate_external_url("javascript:alert(1)").is_err());
    }
}
