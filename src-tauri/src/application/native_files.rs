use crate::{
    application::csv_import::{self, CsvImportPreview, CsvImportResult},
    error::{AppError, AppResult},
};
use rusqlite::Connection;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Clone)]
pub struct SelectedCsv {
    pub token: String,
    book_id: String,
    path: PathBuf,
    digest: [u8; 32],
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CsvSelection {
    pub token: String,
    pub file_name: String,
    pub preview: CsvImportPreview,
}

pub fn read_limited(path: &Path, limit: usize) -> AppResult<Vec<u8>> {
    let file = File::open(path)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() > limit as u64 {
        return Err(AppError::Validation(
            "The selected file exceeds the size limit".into(),
        ));
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(AppError::Validation(
            "The selected file exceeds the size limit".into(),
        ));
    }
    Ok(bytes)
}

pub fn prepare_csv(
    connection: &Connection,
    book_id: &str,
    path: &Path,
) -> AppResult<(SelectedCsv, CsvSelection)> {
    let bytes = read_limited(path, 50 * 1024 * 1024)?;
    let digest = Sha256::digest(&bytes).into();
    let content = String::from_utf8(bytes)
        .map_err(|_| AppError::Validation("CSV must use UTF-8 encoding".into()))?;
    let preview = csv_import::preview(connection, book_id, &content)?;
    let token = Uuid::new_v4().to_string();
    Ok((
        SelectedCsv {
            token: token.clone(),
            book_id: book_id.into(),
            path: path.into(),
            digest,
        },
        CsvSelection {
            token,
            file_name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            preview,
        },
    ))
}

pub fn import_selected_csv(
    connection: &mut Connection,
    book_id: &str,
    token: &str,
    selection: &SelectedCsv,
) -> AppResult<CsvImportResult> {
    if selection.token != token || selection.book_id != book_id {
        return Err(AppError::Validation(
            "Select and preview a CSV for this book first".into(),
        ));
    }
    let bytes = read_limited(&selection.path, 50 * 1024 * 1024)?;
    let digest: [u8; 32] = Sha256::digest(&bytes).into();
    if digest != selection.digest {
        return Err(AppError::Validation(
            "The CSV changed after preview. Select it again".into(),
        ));
    }
    let content = String::from_utf8(bytes)
        .map_err(|_| AppError::Validation("CSV must use UTF-8 encoding".into()))?;
    csv_import::import(connection, book_id, &content)
}
