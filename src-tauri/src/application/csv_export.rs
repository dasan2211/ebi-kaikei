use crate::{
    domain::reports::{GeneralLedgerRequest, ReportPageRequest},
    error::AppResult,
    repository::reports_repository,
};
use chrono::Local;
use rusqlite::Connection;
use serde::Serialize;
use std::{
    fs,
    io::{BufWriter, Write},
    path::Path,
};
use uuid::Uuid;

pub struct CsvDocument {
    pub content: String,
    pub row_count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportedFile {
    pub path: String,
    pub file_name: String,
    pub row_count: usize,
}

pub fn journal_book(
    connection: &Connection,
    book_id: &str,
    request: &ReportPageRequest,
) -> AppResult<CsvDocument> {
    collect_document(|output| write_journal_book(connection, book_id, request, output))
}

pub fn general_ledger(
    connection: &Connection,
    book_id: &str,
    request: &GeneralLedgerRequest,
) -> AppResult<CsvDocument> {
    collect_document(|output| write_general_ledger(connection, book_id, request, output))
}

pub fn trial_balance(
    connection: &Connection,
    book_id: &str,
    request: &ReportPageRequest,
) -> AppResult<CsvDocument> {
    collect_document(|output| write_trial_balance(connection, book_id, request, output))
}

pub fn write_journal_book(
    connection: &Connection,
    book_id: &str,
    request: &ReportPageRequest,
    output: &mut dyn Write,
) -> AppResult<usize> {
    output.write_all("\u{feff}".as_bytes())?;
    push_row(
        output,
        &[
            "transaction_date",
            "entry_id",
            "status",
            "description",
            "line_number",
            "side",
            "account_code",
            "account_name",
            "amount_minor",
            "memo",
            "tax_code_id",
        ],
    )?;

    let mut row_count = 0;
    reports_repository::visit_journal_book_csv_rows(connection, book_id, request, |fields| {
        push_row(output, fields)?;
        row_count += 1;
        Ok(())
    })?;
    Ok(row_count)
}

pub fn write_general_ledger(
    connection: &Connection,
    book_id: &str,
    request: &GeneralLedgerRequest,
    output: &mut dyn Write,
) -> AppResult<usize> {
    output.write_all("\u{feff}".as_bytes())?;
    push_row(
        output,
        &[
            "transaction_date",
            "entry_id",
            "status",
            "description",
            "line_number",
            "debit_amount_minor",
            "credit_amount_minor",
            "balance_minor",
            "memo",
        ],
    )?;

    let mut row_count = 0;
    reports_repository::visit_general_ledger_csv_rows(connection, book_id, request, |row| {
        push_row(
            output,
            &[
                &row.transaction_date,
                &row.entry_id,
                &row.status,
                &row.description,
                &row.line_number.to_string(),
                &row.debit_amount_minor.to_string(),
                &row.credit_amount_minor.to_string(),
                &row.balance_minor.to_string(),
                row.memo.as_deref().unwrap_or_default(),
            ],
        )?;
        row_count += 1;
        Ok(())
    })?;
    Ok(row_count)
}

pub fn write_trial_balance(
    connection: &Connection,
    book_id: &str,
    request: &ReportPageRequest,
    output: &mut dyn Write,
) -> AppResult<usize> {
    output.write_all("\u{feff}".as_bytes())?;
    push_row(
        output,
        &[
            "account_code",
            "account_name",
            "account_type",
            "opening_debit_minor",
            "opening_credit_minor",
            "period_debit_minor",
            "period_credit_minor",
            "closing_debit_minor",
            "closing_credit_minor",
        ],
    )?;

    let mut row_count = 0;
    reports_repository::visit_trial_balance_csv_rows(connection, book_id, request, |row| {
        push_row(
            output,
            &[
                &row.account_code,
                &row.account_name,
                &row.account_type,
                &row.opening_debit_minor.to_string(),
                &row.opening_credit_minor.to_string(),
                &row.period_debit_minor.to_string(),
                &row.period_credit_minor.to_string(),
                &row.closing_debit_minor.to_string(),
                &row.closing_credit_minor.to_string(),
            ],
        )?;
        row_count += 1;
        Ok(())
    })?;
    Ok(row_count)
}

pub fn write_to_directory(
    directory: &Path,
    report_name: &str,
    write_csv: impl FnOnce(&mut dyn Write) -> AppResult<usize>,
) -> AppResult<ExportedFile> {
    fs::create_dir_all(directory)?;
    let timestamp = Local::now().format("%Y%m%d-%H%M%S");
    let unique_id = Uuid::new_v4().simple().to_string();
    let file_name = format!(
        "ebi-kaikei-{report_name}-{timestamp}-{}.csv",
        &unique_id[..8]
    );
    let path = directory.join(&file_name);
    let temporary_path = directory.join(format!(".{file_name}.tmp"));
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary_path)?;
    let write_result = {
        let mut output = BufWriter::new(file);
        write_csv(&mut output).and_then(|row_count| {
            output.flush()?;
            Ok(row_count)
        })
    };
    let publish_result = write_result.and_then(|row_count| {
        fs::rename(&temporary_path, &path)?;
        Ok(row_count)
    });
    if publish_result.is_err() {
        let _ = fs::remove_file(&temporary_path);
    }

    Ok(ExportedFile {
        path: path.to_string_lossy().into_owned(),
        file_name,
        row_count: publish_result?,
    })
}

fn collect_document(
    write_csv: impl FnOnce(&mut dyn Write) -> AppResult<usize>,
) -> AppResult<CsvDocument> {
    let mut bytes = Vec::new();
    let row_count = write_csv(&mut bytes)?;
    let content = String::from_utf8(bytes).expect("CSV formatting only writes UTF-8");
    Ok(CsvDocument { content, row_count })
}

fn push_row(output: &mut dyn Write, fields: &[&str]) -> AppResult<()> {
    for (index, field) in fields.iter().enumerate() {
        if index > 0 {
            output.write_all(b",")?;
        }
        if field.contains([',', '"', '\r', '\n']) {
            output.write_all(b"\"")?;
            output.write_all(field.replace('"', "\"\"").as_bytes())?;
            output.write_all(b"\"")?;
        } else {
            output.write_all(field.as_bytes())?;
        }
    }
    output.write_all(b"\r\n")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_fields_quote_delimiters_quotes_and_newlines() {
        let mut output = Vec::new();
        push_row(
            &mut output,
            &["plain", "comma,value", "say \"hello\"", "two\nlines"],
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "plain,\"comma,value\",\"say \"\"hello\"\"\",\"two\nlines\"\r\n"
        );
    }

    #[test]
    fn writing_a_document_uses_a_unique_csv_name() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let result = write_to_directory(directory.path(), "journal", |output| {
            output.write_all("\u{feff}header\r\n".as_bytes())?;
            Ok(3)
        })
        .expect("write CSV");

        assert!(directory.path().join(&result.file_name).is_file());
        assert!(result.file_name.starts_with("ebi-kaikei-journal-"));
        assert_eq!(result.row_count, 3);
    }
}
