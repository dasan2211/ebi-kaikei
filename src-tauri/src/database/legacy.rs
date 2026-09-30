use super::BASELINE_MIGRATION;
use crate::error::{AppError, AppResult};
use rusqlite::Connection;

const HISTORICAL: [&str; 3] = [
    include_str!("migrations/legacy/0002_initial_setup.sql"),
    include_str!("migrations/legacy/0003_books_schema.sql"),
    include_str!("migrations/legacy/0004_books_backfill.sql"),
];

fn has_column(connection: &Connection, table: &str, column: &str) -> AppResult<bool> {
    Ok(connection.query_row(
        "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name = ?2",
        [table, column],
        |row| row.get::<_, i64>(0),
    )? == 1)
}

fn table_sql(name: &str) -> AppResult<&'static str> {
    let start = BASELINE_MIGRATION
        .find(&format!("CREATE TABLE {name} ("))
        .ok_or_else(|| AppError::State)?;
    let sql = &BASELINE_MIGRATION[start..];
    let end = sql.find(") STRICT;").ok_or_else(|| AppError::State)? + ") STRICT;".len();
    Ok(&sql[..end])
}

fn require_known_columns(
    connection: &Connection,
    table: &str,
    allowed: &[&str],
    version: i64,
) -> AppResult<()> {
    let mut statement = connection.prepare("SELECT name FROM pragma_table_info(?1)")?;
    let columns = statement.query_map([table], |row| row.get::<_, String>(0))?;
    for column in columns {
        if !allowed.contains(&column?.as_str()) {
            return Err(AppError::Validation(format!("スキーマ version {version} の追加列を認識できません。データは保持しています（{table}）")));
        }
    }
    Ok(())
}

/// Upgrade only recognizable accounting schemas. Never delete an unsupported DB.
pub(super) fn upgrade(connection: &mut Connection, version: i64) -> AppResult<()> {
    require_known_columns(
        connection,
        "journal_entries",
        &[
            "id",
            "transaction_date",
            "description",
            "status",
            "source_type",
            "source_id",
            "reversal_of_entry_id",
            "created_at",
            "updated_at",
            "posted_at",
            "book_id",
        ],
        version,
    )?;
    if has_column(connection, "books", "income_type")? {
        require_known_columns(
            connection,
            "books",
            &["id", "income_type", "is_active", "created_at", "updated_at"],
            version,
        )?;
    } else {
        require_known_columns(
            connection,
            "books",
            &[
                "id",
                "name",
                "is_active",
                "consumption_tax_status",
                "created_at",
                "updated_at",
            ],
            version,
        )?;
    }
    for (table, columns) in [
        (
            "accounts",
            &[
                "id",
                "code",
                "name",
                "account_type",
                "normal_side",
                "parent_id",
                "is_active",
                "created_at",
                "updated_at",
            ][..],
        ),
        (
            "journal_entries",
            &[
                "id",
                "transaction_date",
                "description",
                "status",
                "source_type",
                "source_id",
                "reversal_of_entry_id",
                "created_at",
                "updated_at",
                "posted_at",
            ][..],
        ),
        (
            "journal_lines",
            &[
                "id",
                "entry_id",
                "line_number",
                "account_id",
                "side",
                "amount_minor",
                "memo",
                "tax_code_id",
                "partner_id",
                "created_at",
            ][..],
        ),
    ] {
        for column in columns {
            if !has_column(connection, table, column)? {
                return Err(AppError::Validation(format!("スキーマ version {version} の構造を認識できません。データは保持しています（{table}.{column}）")));
            }
        }
    }
    if version > 4
        && (!has_column(connection, "journal_entries", "book_id")?
            || !(has_column(connection, "books", "name")?
                || has_column(connection, "books", "income_type")?))
    {
        return Err(AppError::Validation(format!(
            "スキーマ version {version} の構造を認識できません。データは保持しています"
        )));
    }
    connection.execute_batch("PRAGMA foreign_keys = OFF;")?;
    let result = (|| -> AppResult<()> {
        let tx = connection.transaction()?;
        if version < 4 {
            for sql in HISTORICAL.iter().skip((version - 1) as usize) {
                tx.execute_batch(sql)?;
            }
        }
        tx.execute_batch(
            "DROP TRIGGER IF EXISTS journal_entries_require_book;
            DROP TRIGGER IF EXISTS journal_entries_keep_book;
            DROP TRIGGER IF EXISTS journal_lines_require_book_account;
            DROP TRIGGER IF EXISTS journal_lines_validate_tax_code;",
        )?;
        if has_column(&tx, "books", "income_type")? {
            tx.execute_batch("CREATE TEMP TABLE migration_books AS SELECT id,
                CASE income_type WHEN 'business' THEN CASE WHEN (SELECT value FROM app_settings WHERE key='initial_setup_locale')='en' THEN 'Business income' ELSE '事業所得' END
                ELSE CASE WHEN (SELECT value FROM app_settings WHERE key='initial_setup_locale')='en' THEN 'Miscellaneous income' ELSE '雑所得' END END AS name,
                is_active, 'taxable' AS consumption_tax_status, created_at, updated_at FROM books;
                DROP TABLE books;")?;
            tx.execute_batch(table_sql("books")?)?;
            tx.execute_batch(
                "INSERT INTO books SELECT * FROM migration_books; DROP TABLE migration_books;",
            )?;
        } else if !has_column(&tx, "books", "consumption_tax_status")? {
            tx.execute_batch("ALTER TABLE books ADD COLUMN consumption_tax_status TEXT NOT NULL DEFAULT 'taxable' CHECK(consumption_tax_status IN ('taxable','exempt'));")?;
        }
        tx.execute_batch("CREATE TEMP TABLE migration_entries AS SELECT id,transaction_date,description,status,source_type,source_id,reversal_of_entry_id,created_at,updated_at,posted_at,book_id FROM journal_entries;
            DROP TABLE journal_entries;")?;
        tx.execute_batch(table_sql("journal_entries")?)?;
        tx.execute_batch("INSERT INTO journal_entries SELECT * FROM migration_entries; DROP TABLE migration_entries;")?;
        let additive = BASELINE_MIGRATION
            .replace("CREATE TABLE ", "CREATE TABLE IF NOT EXISTS ")
            .replace("CREATE INDEX ", "CREATE INDEX IF NOT EXISTS ")
            .replace("CREATE TRIGGER ", "CREATE TRIGGER IF NOT EXISTS ")
            .replace("INSERT INTO books", "INSERT OR IGNORE INTO books")
            .replace(
                "INSERT INTO app_settings",
                "INSERT OR IGNORE INTO app_settings",
            )
            .replace("INSERT INTO tax_codes", "INSERT OR IGNORE INTO tax_codes");
        tx.execute_batch(&additive)?;
        crate::application::initial_setup::ensure_missing_accounts(&tx)?;
        let violations: i64 =
            tx.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })?;
        if violations != 0 {
            return Err(AppError::Validation(
                "旧DBに外部キー不整合があります。移行を取り消し、データは保持しています".into(),
            ));
        }
        tx.commit()?;
        Ok(())
    })();
    connection.execute_batch("PRAGMA foreign_keys = ON;")?;
    result
}
