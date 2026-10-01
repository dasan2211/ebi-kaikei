use crate::{
    domain::period::AccountingPeriod,
    error::{AppError, AppResult},
};
use chrono::{Datelike, NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

pub fn get_period(
    connection: &Connection,
    book_id: &str,
    fiscal_year: i32,
) -> AppResult<AccountingPeriod> {
    validate_fiscal_year(fiscal_year)?;
    ensure_book_exists(connection, book_id)?;
    let is_closed = connection
        .query_row(
            "SELECT is_closed FROM accounting_periods WHERE book_id = ?1 AND fiscal_year = ?2",
            params![book_id, fiscal_year],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .unwrap_or(0)
        == 1;
    Ok(AccountingPeriod {
        book_id: book_id.to_owned(),
        fiscal_year,
        is_closed,
    })
}

pub fn set_closed(
    connection: &mut Connection,
    book_id: &str,
    fiscal_year: i32,
    is_closed: bool,
) -> AppResult<AccountingPeriod> {
    validate_fiscal_year(fiscal_year)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    ensure_book_exists(&transaction, book_id)?;
    if is_closed {
        let draft_count: i64 = transaction.query_row(
            "SELECT COUNT(*) FROM journal_entries
             WHERE book_id = ?1
               AND CAST(substr(transaction_date, 1, 4) AS INTEGER) = ?2
               AND status = 'draft'",
            params![book_id, fiscal_year],
            |row| row.get(0),
        )?;
        if draft_count != 0 {
            return Err(AppError::Validation(
                "The fiscal year cannot be closed while draft journal entries remain".into(),
            ));
        }
    }
    transaction.execute(
        "INSERT INTO accounting_periods (book_id, fiscal_year, is_closed, updated_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(book_id, fiscal_year) DO UPDATE SET
             is_closed = excluded.is_closed,
             updated_at = excluded.updated_at",
        params![
            book_id,
            fiscal_year,
            if is_closed { 1_i64 } else { 0_i64 },
            Utc::now().to_rfc3339()
        ],
    )?;
    transaction.commit()?;
    get_period(connection, book_id, fiscal_year)
}

pub fn ensure_open(
    connection: &Connection,
    book_id: &str,
    transaction_date: &str,
) -> AppResult<()> {
    let date = validate_transaction_date(transaction_date)?;
    let period = get_period(connection, book_id, date.year())?;
    if period.is_closed {
        return Err(AppError::Validation(format!(
            "The accounting period for {} is closed",
            date.year()
        )));
    }
    Ok(())
}

fn ensure_book_exists(connection: &Connection, book_id: &str) -> AppResult<()> {
    let exists: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM books WHERE id = ?1)",
        [book_id],
        |row| row.get(0),
    )?;
    if !exists {
        return Err(AppError::Validation(
            "The selected book does not exist".into(),
        ));
    }
    Ok(())
}

fn validate_fiscal_year(fiscal_year: i32) -> AppResult<()> {
    if !(1900..=9999).contains(&fiscal_year) {
        return Err(AppError::Validation(
            "Fiscal year must be from 1900 to 9999".into(),
        ));
    }
    Ok(())
}

fn validate_transaction_date(value: &str) -> AppResult<NaiveDate> {
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| {
        AppError::Validation("Transaction date must be a real YYYY-MM-DD date".into())
    })?;
    if date.format("%Y-%m-%d").to_string() != value || !(1900..=9999).contains(&date.year()) {
        return Err(AppError::Validation(
            "Transaction date must be from 1900 to 9999".into(),
        ));
    }
    Ok(date)
}
