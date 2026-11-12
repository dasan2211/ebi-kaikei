use crate::{
    application::{attachments, csv_import, native_files},
    database::{Database, SharedConnection},
    domain::{
        journal_entry::{DraftJournalEntry, JournalLine, Side},
        phase4::Attachment,
    },
    error::{AppError, AppResult},
    repository::period_repository,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::OnceLock;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};
use uuid::Uuid;

const MAX_CONTENT_BYTES: usize = 2 * 1024 * 1024;
const MAX_ENTRIES: usize = 100;
const MAX_LINES: usize = 1_000;
const MAX_FILES: usize = 20;
const MAX_FILE_BYTES: usize = 20 * 1024 * 1024;
const MAX_TOTAL_FILE_BYTES: usize = 100 * 1024 * 1024;
const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;
const SOURCE_TYPE: &str = "assisted_import";

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputFormat {
    Json,
    Csv,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct InputEnvelope {
    version: u8,
    entries: Vec<InputEntry>,
    #[serde(default)]
    links: Vec<InputLink>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct InputEntry {
    source_id: String,
    transaction_date: String,
    description: String,
    lines: Vec<InputLine>,
    #[serde(default)]
    attachment_paths: Vec<String>,
    #[serde(default)]
    questions: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct InputLine {
    account_code: String,
    side: Side,
    amount_minor: i64,
    #[serde(default)]
    memo: Option<String>,
    #[serde(default)]
    tax_code_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct InputLink {
    source_id: String,
    entry_id: String,
    attachment_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewLine {
    pub account_code: String,
    pub account_name: String,
    pub side: Side,
    pub amount_minor: i64,
    pub memo: Option<String>,
    pub tax_code_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewEntry {
    pub source_id: String,
    pub transaction_date: String,
    pub description: String,
    pub lines: Vec<PreviewLine>,
    pub attachment_paths: Vec<String>,
    pub questions: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewLink {
    pub source_id: String,
    pub entry_id: String,
    pub description: String,
    pub attachment_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistedInputPreview {
    pub token: String,
    pub book_id: String,
    pub entries: Vec<PreviewEntry>,
    pub links: Vec<PreviewLink>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistedInputResult {
    pub entry_ids: Vec<String>,
    pub attachment_count: usize,
    pub reused: bool,
}

#[derive(Clone)]
struct EvidenceFile {
    path: PathBuf,
    original_name: String,
    sha256: String,
}

#[derive(Clone)]
struct PreparedEntry {
    source_id: String,
    hash: String,
    request: DraftJournalEntry,
    files: Vec<EvidenceFile>,
    questions: Vec<String>,
}

#[derive(Clone)]
struct PreparedLink {
    source_id: String,
    entry_id: String,
    hash: String,
    files: Vec<EvidenceFile>,
}

#[derive(Clone)]
struct PendingImport {
    book_id: String,
    entries: Vec<PreparedEntry>,
    links: Vec<PreparedLink>,
    connection: Option<std::sync::Arc<SharedConnection>>,
    database_path: Option<PathBuf>,
}

#[derive(Default)]
pub struct PreviewStore {
    pending: Mutex<HashMap<String, PendingImport>>,
}

impl PreviewStore {
    pub fn preview(
        &self,
        connection: &Connection,
        book_id: &str,
        format: InputFormat,
        content: &str,
        allowed_roots: &[String],
    ) -> AppResult<AssistedInputPreview> {
        if content.len() > MAX_CONTENT_BYTES {
            return Err(validation("Input must be 2 MiB or smaller"));
        }
        let (entries, links) = match format {
            InputFormat::Json => {
                let envelope: InputEnvelope = serde_json::from_str(content)
                    .map_err(|error| validation(format!("Invalid journal JSON: {error}")))?;
                if envelope.version != 1 {
                    return Err(validation("Only assisted input version 1 is supported"));
                }
                (envelope.entries, envelope.links)
            }
            InputFormat::Csv => {
                let parsed = csv_import::parse_and_validate(connection, book_id, content)?;
                let mut entries = Vec::with_capacity(parsed.len());
                for (source_id, draft) in parsed {
                    crate::repository::journal_repository::validate_csv_source_id(
                        connection, book_id, &source_id,
                    )?;
                    let mut lines = Vec::with_capacity(draft.lines.len());
                    for line in draft.lines {
                        let (code, _name) = connection.query_row(
                            "SELECT code, name FROM accounts WHERE id = ?1 AND is_active = 1",
                            [&line.account_id],
                            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                        )?;
                        lines.push(InputLine {
                            account_code: code,
                            side: line.side,
                            amount_minor: line.amount_minor,
                            memo: line.memo,
                            tax_code_id: line.tax_code_id,
                        });
                    }
                    entries.push(InputEntry {
                        source_id,
                        transaction_date: draft.transaction_date,
                        description: draft.description,
                        lines,
                        attachment_paths: Vec::new(),
                        questions: Vec::new(),
                    });
                }
                (entries, Vec::new())
            }
        };

        validate_counts(&entries, &links)?;
        let mut seen_ids = HashSet::new();
        let mut total_files = 0usize;
        let mut total_file_bytes = 0usize;
        let mut preview_entries = Vec::with_capacity(entries.len());
        let mut prepared_entries = Vec::with_capacity(entries.len());
        for entry in entries {
            validate_source_id(&entry.source_id, &mut seen_ids)?;
            crate::repository::journal_repository::validate_csv_source_id(
                connection,
                book_id,
                &entry.source_id,
            )?;
            if entry.description.trim().is_empty() || entry.description.len() > 1_000 {
                return Err(validation(
                    "Descriptions must contain 1 to 1,000 characters",
                ));
            }
            if entry.questions.len() > 20
                || entry.questions.iter().any(|question| question.len() > 500)
            {
                return Err(validation(
                    "Each entry may contain at most 20 questions of 500 characters",
                ));
            }
            let mut lines = Vec::with_capacity(entry.lines.len());
            let mut resolved_lines = Vec::with_capacity(entry.lines.len());
            for line in &entry.lines {
                if line.account_code.trim().is_empty()
                    || line.account_code.len() > 32
                    || line.memo.as_ref().is_some_and(|memo| memo.len() > 1_000)
                    || line.tax_code_id.as_ref().is_some_and(|id| id.len() > 128)
                {
                    return Err(validation(
                        "Account codes, memos, or tax code IDs exceed the supported length",
                    ));
                }
                if line.amount_minor <= 0 || line.amount_minor > MAX_SAFE_INTEGER {
                    return Err(validation("Amounts must be positive safe integers in yen"));
                }
                let account = connection
                    .query_row(
                        "SELECT a.id, a.code, COALESCE(ba.name_override, a.name)
                         FROM accounts a INNER JOIN book_accounts ba ON ba.account_id = a.id
                         WHERE ba.book_id = ?1 AND a.code = ?2 AND a.is_active = 1 AND ba.is_active = 1",
                        params![book_id, line.account_code.trim()],
                        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?)),
                    )
                    .optional()?
                    .ok_or_else(|| validation(format!("Account code {} is unavailable in this book", line.account_code)))?;
                let tax_code_exists: i64 = match &line.tax_code_id {
                    Some(id) => connection.query_row(
                        "SELECT EXISTS(SELECT 1 FROM tax_codes WHERE id = ?1 AND is_active = 1
                          AND valid_from <= ?2 AND (valid_to IS NULL OR valid_to >= ?2))",
                        params![id, entry.transaction_date],
                        |row| row.get(0),
                    )?,
                    None => 1,
                };
                if tax_code_exists == 0 {
                    return Err(validation(format!(
                        "Tax code {} is not active on {}",
                        line.tax_code_id.as_deref().unwrap_or_default(),
                        entry.transaction_date
                    )));
                }
                resolved_lines.push(PreviewLine {
                    account_code: account.1,
                    account_name: account.2,
                    side: line.side,
                    amount_minor: line.amount_minor,
                    memo: line.memo.clone(),
                    tax_code_id: line.tax_code_id.clone(),
                });
                lines.push(JournalLine {
                    account_id: account.0,
                    side: line.side,
                    amount_minor: line.amount_minor,
                    memo: line.memo.clone(),
                    tax_code_id: line.tax_code_id.clone(),
                });
            }
            let draft = DraftJournalEntry {
                transaction_date: entry.transaction_date.clone(),
                description: entry.description.clone(),
                lines,
            };
            draft.validate()?;
            period_repository::ensure_open(connection, book_id, &draft.transaction_date)?;
            let files = prepare_files(
                &entry.attachment_paths,
                allowed_roots,
                &mut total_files,
                &mut total_file_bytes,
            )?;
            let hash = hash_value(&(&entry.source_id, &draft, file_hashes(&files)))?;
            preview_entries.push(PreviewEntry {
                source_id: entry.source_id.clone(),
                transaction_date: entry.transaction_date,
                description: entry.description,
                lines: resolved_lines,
                attachment_paths: files
                    .iter()
                    .map(|file| file.path.to_string_lossy().into_owned())
                    .collect(),
                questions: entry.questions.clone(),
            });
            prepared_entries.push(PreparedEntry {
                source_id: entry.source_id,
                hash,
                request: draft,
                files,
                questions: entry.questions,
            });
        }

        let mut prepared_links = Vec::with_capacity(links.len());
        let mut preview_links = Vec::with_capacity(links.len());
        for link in links {
            validate_source_id(&link.source_id, &mut seen_ids)?;
            crate::repository::journal_repository::validate_csv_source_id(
                connection,
                book_id,
                &link.source_id,
            )?;
            if link.entry_id.trim().is_empty() || link.entry_id.len() > 128 {
                return Err(validation(
                    "Linked entry IDs must contain 1 to 128 characters",
                ));
            }
            let (status, description) = connection
                .query_row(
                    "SELECT status, description FROM journal_entries WHERE id = ?1 AND book_id = ?2",
                    params![link.entry_id, book_id],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )
                .optional()?
                .ok_or_else(|| validation("The evidence link refers to an entry outside this book"))?;
            if status != "draft" {
                return Err(validation(
                    "Evidence can only be linked to draft journal entries",
                ));
            }
            let files = prepare_files(
                &link.attachment_paths,
                allowed_roots,
                &mut total_files,
                &mut total_file_bytes,
            )?;
            let hash = hash_value(&(&link.source_id, &link.entry_id, file_hashes(&files)))?;
            preview_links.push(PreviewLink {
                source_id: link.source_id.clone(),
                entry_id: link.entry_id.clone(),
                description: description.clone(),
                attachment_paths: files
                    .iter()
                    .map(|file| file.path.to_string_lossy().into_owned())
                    .collect(),
            });
            prepared_links.push(PreparedLink {
                source_id: link.source_id,
                entry_id: link.entry_id,
                hash,
                files,
            });
        }
        if preview_entries.is_empty() && preview_links.is_empty() {
            return Err(validation(
                "Input must contain at least one journal entry or evidence link",
            ));
        }

        let mut warnings = Vec::new();
        if preview_entries
            .iter()
            .any(|entry| !entry.questions.is_empty())
        {
            warnings.push("Resolve the listed questions before saving these drafts".to_owned());
        }
        let token = Uuid::new_v4().to_string();
        let preview = AssistedInputPreview {
            token: token.clone(),
            book_id: book_id.to_owned(),
            entries: preview_entries,
            links: preview_links,
            warnings,
        };
        let pending = PendingImport {
            book_id: book_id.to_owned(),
            entries: prepared_entries,
            links: prepared_links,
            connection: None,
            database_path: None,
        };
        let mut store = self
            .pending
            .lock()
            .map_err(|_| validation("Preview store is unavailable"))?;
        if store.len() >= 16 {
            let oldest = store.keys().next().cloned();
            if let Some(oldest) = oldest {
                store.remove(&oldest);
            }
        }
        store.insert(token, pending);
        Ok(preview)
    }

    pub fn preview_for_database(
        &self,
        database: &Database,
        connection: &Connection,
        book_id: &str,
        format: InputFormat,
        content: &str,
        allowed_roots: &[String],
    ) -> AppResult<AssistedInputPreview> {
        let preview = self.preview(connection, book_id, format, content, allowed_roots)?;
        let mut pending = self
            .pending
            .lock()
            .map_err(|_| validation("Preview store is unavailable"))?;
        if let Some(request) = pending.get_mut(&preview.token) {
            request.connection = Some(std::sync::Arc::new(database.connection.clone()));
            request.database_path = Some(database.path.clone());
        }
        Ok(preview)
    }

    pub fn commit_for_token(
        &self,
        book_id: &str,
        token: &str,
        allowed_roots: &[String],
    ) -> AppResult<AssistedInputResult> {
        let pending = self
            .pending
            .lock()
            .map_err(|_| validation("Preview store is unavailable"))?
            .get(token)
            .cloned()
            .ok_or_else(|| validation("Preview expired; create a new preview"))?;
        let mut connection = pending
            .connection
            .as_ref()
            .ok_or_else(|| validation("Preview is not bound to an active app database"))?
            .lock()
            .map_err(|error| validation(error.to_string()))?;
        let database_path = pending
            .database_path
            .as_ref()
            .ok_or_else(|| validation("Preview is not bound to an active app database"))?;
        self.commit(
            &mut connection,
            database_path,
            book_id,
            token,
            allowed_roots,
        )
    }

    pub fn commit(
        &self,
        connection: &mut Connection,
        database_path: &Path,
        book_id: &str,
        token: &str,
        allowed_roots: &[String],
    ) -> AppResult<AssistedInputResult> {
        let pending = self
            .pending
            .lock()
            .map_err(|_| validation("Preview store is unavailable"))?
            .get(token)
            .cloned()
            .ok_or_else(|| validation("Preview expired; create a new preview"))?;
        if pending.book_id != book_id {
            return Err(validation("Preview belongs to a different book"));
        }
        if pending
            .entries
            .iter()
            .any(|entry| !entry.questions.is_empty())
        {
            return Err(validation(
                "Resolve the listed questions before saving these drafts",
            ));
        }
        for file in all_files(&pending) {
            let canonical = authorize_path(&file.path.to_string_lossy(), allowed_roots)?;
            if canonical != file.path {
                return Err(validation(
                    "An evidence file is no longer in an allowed directory",
                ));
            }
            let bytes = native_files::read_limited(&file.path, MAX_FILE_BYTES)?;
            if hex(&Sha256::digest(&bytes)) != file.sha256 {
                return Err(validation(
                    "An evidence file changed after preview; preview it again",
                ));
            }
            attachments::detect_file_type(&bytes)?;
        }
        commit_pending(connection, database_path, book_id, &pending)
    }
}

fn commit_pending(
    connection: &mut Connection,
    database_path: &Path,
    book_id: &str,
    pending: &PendingImport,
) -> AppResult<AssistedInputResult> {
    let mut copied_attachments: Vec<Attachment> = Vec::new();
    let result = (|| {
        let tx = connection.transaction()?;
        let mut entry_ids = Vec::new();
        let mut attachment_count = 0usize;
        let mut reused_count = 0usize;
        for entry in &pending.entries {
            entry.request.validate()?;
            let (entry_id, reused) = receipt(&tx, book_id, &entry.source_id, &entry.hash)?;
            if let Some(entry_id) = entry_id {
                entry_ids.push(entry_id);
                reused_count += 1;
                let count: i64 = tx.query_row("SELECT attachment_count FROM assisted_import_receipts WHERE book_id = ?1 AND source_id = ?2", params![book_id, entry.source_id], |row| row.get(0))?;
                attachment_count += count as usize;
                continue;
            }
            crate::repository::journal_repository::validate_import_source_id(
                &tx,
                book_id,
                &entry.source_id,
            )?;
            period_repository::ensure_open(&tx, book_id, &entry.request.transaction_date)?;
            validate_entry_references(&tx, book_id, &entry.request)?;
            let entry_id = insert_assisted_entry(&tx, book_id, &entry.source_id, &entry.request)?;
            let previous_count = copied_attachments.len();
            add_files(
                &tx,
                database_path,
                book_id,
                &entry_id,
                &entry.files,
                &mut copied_attachments,
            )?;
            attachment_count += copied_attachments.len() - previous_count;
            tx.execute(
                "INSERT INTO assisted_import_receipts (book_id, source_id, request_hash, entry_id, attachment_count, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, CURRENT_TIMESTAMP)",
                params![book_id, entry.source_id, entry.hash, entry_id, entry.files.len() as i64],
            )?;
            entry_ids.push(entry_id);
            let _ = reused;
        }
        for link in &pending.links {
            let (entry_id, _) = receipt(&tx, book_id, &link.source_id, &link.hash)?;
            if entry_id.is_some() {
                reused_count += 1;
                let count: i64 = tx.query_row("SELECT attachment_count FROM assisted_import_receipts WHERE book_id = ?1 AND source_id = ?2", params![book_id, link.source_id], |row| row.get(0))?;
                attachment_count += count as usize;
                continue;
            }
            crate::repository::journal_repository::validate_import_source_id(
                &tx,
                book_id,
                &link.source_id,
            )?;
            let is_draft: i64 = tx.query_row("SELECT EXISTS(SELECT 1 FROM journal_entries WHERE id = ?1 AND book_id = ?2 AND status = 'draft')", params![link.entry_id, book_id], |row| row.get(0))?;
            if is_draft == 0 {
                return Err(validation(
                    "Evidence can only be linked to a draft in this book",
                ));
            }
            let previous_count = copied_attachments.len();
            add_files(
                &tx,
                database_path,
                book_id,
                &link.entry_id,
                &link.files,
                &mut copied_attachments,
            )?;
            attachment_count += copied_attachments.len() - previous_count;
            tx.execute(
                "INSERT INTO assisted_import_receipts (book_id, source_id, request_hash, entry_id, attachment_count, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, CURRENT_TIMESTAMP)",
                params![book_id, link.source_id, link.hash, link.entry_id, link.files.len() as i64],
            )?;
        }
        tx.commit()?;
        Ok(AssistedInputResult {
            entry_ids,
            attachment_count,
            reused: reused_count == pending.entries.len() + pending.links.len(),
        })
    })();
    if result.is_err() {
        for attachment in copied_attachments.iter().rev() {
            attachments::remove_uncommitted(database_path, attachment);
        }
    }
    result
}

fn validate_entry_references(
    connection: &Connection,
    book_id: &str,
    entry: &DraftJournalEntry,
) -> AppResult<()> {
    for line in &entry.lines {
        let account_is_active: i64 = connection.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM book_accounts ba
                JOIN accounts a ON a.id = ba.account_id
                WHERE ba.book_id = ?1 AND ba.account_id = ?2
                  AND ba.is_active = 1 AND a.is_active = 1
            )",
            params![book_id, line.account_id],
            |row| row.get(0),
        )?;
        if account_is_active == 0 {
            return Err(validation(
                "A journal account became unavailable after preview",
            ));
        }
        if let Some(tax_code_id) = &line.tax_code_id {
            let tax_is_active: i64 = connection.query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM tax_codes WHERE id = ?1 AND is_active = 1
                      AND valid_from <= ?2 AND (valid_to IS NULL OR valid_to >= ?2)
                )",
                params![tax_code_id, entry.transaction_date],
                |row| row.get(0),
            )?;
            if tax_is_active == 0 {
                return Err(validation("A tax code became unavailable after preview"));
            }
        }
    }
    Ok(())
}

fn receipt(
    tx: &Transaction<'_>,
    book_id: &str,
    source_id: &str,
    request_hash: &str,
) -> AppResult<(Option<String>, bool)> {
    let stored = tx.query_row(
        "SELECT request_hash, entry_id FROM assisted_import_receipts WHERE book_id = ?1 AND source_id = ?2",
        params![book_id, source_id],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
    ).optional()?;
    if let Some((stored_hash, entry_id)) = stored {
        if stored_hash != request_hash {
            return Err(validation(
                "This source ID was already used for different content",
            ));
        }
        return Ok((Some(entry_id), true));
    }
    Ok((None, false))
}

fn insert_assisted_entry(
    tx: &Transaction<'_>,
    book_id: &str,
    source_id: &str,
    entry: &DraftJournalEntry,
) -> AppResult<String> {
    let id = Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    tx.execute(
        "INSERT INTO journal_entries (id, transaction_date, description, status, source_type, source_id, created_at, updated_at, book_id)
         VALUES (?1, ?2, ?3, 'draft', ?4, ?5, ?6, ?6, ?7)",
        params![id, entry.transaction_date, entry.description.trim(), SOURCE_TYPE, source_id, now, book_id],
    )?;
    for (index, line) in entry.lines.iter().enumerate() {
        tx.execute(
            "INSERT INTO journal_lines (id, entry_id, line_number, account_id, side, amount_minor, memo, tax_code_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![Uuid::new_v4().to_string(), id, index as i64 + 1, line.account_id, line.side.as_str(), line.amount_minor, line.memo, line.tax_code_id, now],
        )?;
    }
    Ok(id)
}

fn add_files(
    tx: &Transaction<'_>,
    database_path: &Path,
    book_id: &str,
    entry_id: &str,
    files: &[EvidenceFile],
    copied_attachments: &mut Vec<Attachment>,
) -> AppResult<()> {
    for file in files {
        let bytes = native_files::read_limited(&file.path, MAX_FILE_BYTES)?;
        if hex(&Sha256::digest(&bytes)) != file.sha256 {
            return Err(validation(
                "An evidence file changed after preview; preview it again",
            ));
        }
        attachments::detect_file_type(&bytes)?;
        let attachment = attachments::add(
            tx,
            database_path,
            book_id,
            entry_id,
            &file.original_name,
            &bytes,
        )?;
        copied_attachments.push(attachment);
    }
    Ok(())
}

fn prepare_files(
    paths: &[String],
    roots: &[String],
    total_count: &mut usize,
    total_bytes: &mut usize,
) -> AppResult<Vec<EvidenceFile>> {
    let mut files = Vec::with_capacity(paths.len());
    for raw_path in paths {
        *total_count += 1;
        if *total_count > MAX_FILES {
            return Err(validation(
                "At most 20 evidence files can be linked at once",
            ));
        }
        let path = authorize_path(raw_path, roots)?;
        let bytes = native_files::read_limited(&path, MAX_FILE_BYTES)?;
        attachments::detect_file_type(&bytes)?;
        *total_bytes = total_bytes
            .checked_add(bytes.len())
            .ok_or_else(|| validation("Evidence size limit exceeded"))?;
        if *total_bytes > MAX_TOTAL_FILE_BYTES {
            return Err(validation("Evidence files must total 100 MiB or less"));
        }
        let original_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| validation("Evidence filename is not valid UTF-8"))?
            .to_owned();
        let sha256 = hex(&Sha256::digest(&bytes));
        files.push(EvidenceFile {
            path,
            original_name,
            sha256,
        });
    }
    Ok(files)
}

pub fn authorize_path(raw_path: &str, roots: &[String]) -> AppResult<PathBuf> {
    if raw_path.len() > 4096 || raw_path.chars().any(char::is_control) {
        return Err(validation("Invalid evidence path"));
    }
    let path = PathBuf::from(raw_path);
    if !path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(validation(
            "Evidence path must be absolute and cannot contain parent-directory segments",
        ));
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            return Err(validation("Evidence must use a local Windows drive path"));
        };
        if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) {
            return Err(validation(
                "Network and device paths cannot be used as evidence",
            ));
        }
    }
    let canonical =
        fs::canonicalize(&path).map_err(|_| validation("Evidence file does not exist"))?;
    if !canonical.is_file() {
        return Err(validation("Evidence path must name a regular file"));
    }
    let allowed = roots.iter().any(|root| {
        fs::canonicalize(root).ok().is_some_and(|canonical_root| {
            canonical.starts_with(&canonical_root) && canonical != canonical_root
        })
    });
    if !allowed {
        return Err(validation(
            "Evidence file is outside the allowed directories",
        ));
    }
    Ok(canonical)
}

fn validate_counts(entries: &[InputEntry], links: &[InputLink]) -> AppResult<()> {
    if entries.len() > MAX_ENTRIES {
        return Err(validation(
            "At most 100 journal entries can be imported at once",
        ));
    }
    if entries.iter().map(|entry| entry.lines.len()).sum::<usize>() > MAX_LINES {
        return Err(validation(
            "At most 1,000 journal lines can be imported at once",
        ));
    }
    if links.len() > MAX_ENTRIES {
        return Err(validation(
            "At most 100 existing-entry links can be imported at once",
        ));
    }
    if entries
        .iter()
        .map(|entry| entry.attachment_paths.len())
        .sum::<usize>()
        + links
            .iter()
            .map(|link| link.attachment_paths.len())
            .sum::<usize>()
        > MAX_FILES
    {
        return Err(validation(
            "At most 20 evidence files can be linked at once",
        ));
    }
    Ok(())
}

fn validate_source_id(source_id: &str, seen: &mut HashSet<String>) -> AppResult<()> {
    if source_id.is_empty()
        || source_id.len() > 128
        || source_id.chars().any(char::is_control)
        || !seen.insert(source_id.to_owned())
    {
        return Err(validation(
            "Source IDs must be unique, nonempty, and at most 128 bytes",
        ));
    }
    Ok(())
}

fn file_hashes(files: &[EvidenceFile]) -> Vec<(&str, &str)> {
    files
        .iter()
        .map(|file| (file.path.to_str().unwrap_or_default(), file.sha256.as_str()))
        .collect()
}
fn hash_value<T: Serialize>(value: &T) -> AppResult<String> {
    let json = serde_json::to_vec(value)
        .map_err(|error| validation(format!("Could not hash import content: {error}")))?;
    Ok(hex(&Sha256::digest(json)))
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
fn all_files(pending: &PendingImport) -> Vec<EvidenceFile> {
    pending
        .entries
        .iter()
        .flat_map(|entry| entry.files.clone())
        .chain(pending.links.iter().flat_map(|link| link.files.clone()))
        .collect()
}
fn validation(message: impl Into<String>) -> AppError {
    AppError::Validation(message.into())
}

fn default_store() -> &'static PreviewStore {
    static STORE: OnceLock<PreviewStore> = OnceLock::new();
    STORE.get_or_init(PreviewStore::default)
}

pub fn preview(
    connection: &Connection,
    book_id: &str,
    format: &str,
    content: &str,
    allowed_roots: &[String],
) -> AppResult<AssistedInputPreview> {
    let format = match format {
        "json" => InputFormat::Json,
        "csv" => InputFormat::Csv,
        _ => return Err(validation("Input format must be json or csv")),
    };
    default_store().preview(connection, book_id, format, content, allowed_roots)
}

pub fn commit(
    connection: &mut Connection,
    book_id: &str,
    token: &str,
    allowed_roots: &[String],
) -> AppResult<AssistedInputResult> {
    let database_path =
        connection.query_row("PRAGMA database_list", [], |row| row.get::<_, String>(2))?;
    default_store().commit(
        connection,
        Path::new(&database_path),
        book_id,
        token,
        allowed_roots,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        application::initial_setup, database::open_database, domain::book::BUSINESS_BOOK_ID,
    };

    fn setup() -> (tempfile::TempDir, Connection) {
        let directory = tempfile::tempdir().unwrap();
        let mut connection = open_database(&directory.path().join("assistant.sqlite")).unwrap();
        initial_setup::complete(&mut connection, "en").unwrap();
        (directory, connection)
    }

    #[test]
    fn authorize_path_requires_a_canonical_allowed_root() {
        let directory = tempfile::tempdir().unwrap();
        let outside = tempfile::NamedTempFile::new().unwrap();
        assert!(authorize_path(
            outside.path().to_str().unwrap(),
            &[directory.path().to_string_lossy().into_owned()]
        )
        .is_err());
        let inside = directory.path().join("invoice.pdf");
        fs::write(&inside, b"%PDF-1.7").unwrap();
        assert_eq!(
            authorize_path(
                inside.to_str().unwrap(),
                &[directory.path().to_string_lossy().into_owned()]
            )
            .unwrap(),
            inside.canonicalize().unwrap()
        );
    }

    #[test]
    fn questions_prevent_commit_and_closed_period_fails_preview() {
        let (_directory, mut connection) = setup();
        let store = PreviewStore::default();
        let json = serde_json::json!({"version":1,"entries":[{"sourceId":"needs-review","transactionDate":"2026-08-13","description":"Invoice","questions":["Which account?"],"lines":[{"accountCode":"1000","side":"debit","amountMinor":200},{"accountCode":"4000","side":"credit","amountMinor":200}]}]}).to_string();
        let preview = store
            .preview(&connection, BUSINESS_BOOK_ID, InputFormat::Json, &json, &[])
            .unwrap();
        assert!(!preview.warnings.is_empty());
        assert!(store
            .commit(
                &mut connection,
                Path::new("db.sqlite"),
                BUSINESS_BOOK_ID,
                &preview.token,
                &[]
            )
            .is_err());
    }
}
