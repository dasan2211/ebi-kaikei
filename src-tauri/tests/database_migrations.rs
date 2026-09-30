use ebi_kaikei_lib::{
    application::initial_setup,
    database::{open_database, LATEST_SCHEMA_VERSION},
};
use rusqlite::Connection;

#[test]
fn migration_creates_strict_accounting_tables_without_choosing_a_language() {
    let directory = tempfile::tempdir().expect("一時ディレクトリを作成");
    let path = directory.path().join("test.sqlite");
    let connection = open_database(&path).expect("DBを初期化");

    let foreign_keys: i64 = connection
        .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
        .expect("外部キー設定を取得");
    let account_count: i64 = connection
        .query_row("SELECT COUNT(*) FROM accounts", [], |row| row.get(0))
        .expect("勘定科目数を取得");
    let setup_status = initial_setup::status(&connection).expect("セットアップ状態を取得");
    let book_count: i64 = connection
        .query_row("SELECT COUNT(*) FROM books", [], |row| row.get(0))
        .expect("帳簿数を取得");

    let schema_version: i64 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("read schema version");
    let tax_code_count: i64 = connection
        .query_row("SELECT COUNT(*) FROM tax_codes", [], |row| row.get(0))
        .expect("read seeded tax codes");
    let taxable_book_count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM books WHERE consumption_tax_status = 'taxable'",
            [],
            |row| row.get(0),
        )
        .expect("read default consumption tax statuses");
    let book_id_is_required: i64 = connection
        .query_row(
            "SELECT \"notnull\" FROM pragma_table_info('journal_entries') WHERE name = 'book_id'",
            [],
            |row| row.get(0),
        )
        .expect("read journal entry book constraint");

    assert_eq!(foreign_keys, 1);
    assert_eq!(account_count, 0);
    assert_eq!(book_count, 2);
    assert_eq!(schema_version, LATEST_SCHEMA_VERSION);
    assert_eq!(tax_code_count, 7);
    assert_eq!(taxable_book_count, 2);
    assert_eq!(book_id_is_required, 1);
    assert!(!setup_status.completed);
    assert_eq!(setup_status.default_account_count, 36);
}

#[test]
fn japanese_setup_creates_year_end_accounts_in_one_transaction() {
    let directory = tempfile::tempdir().expect("一時ディレクトリを作成");
    let path = directory.path().join("test.sqlite");
    let mut connection = open_database(&path).expect("DBを初期化");

    let status = initial_setup::complete(&mut connection, "ja").expect("日本語でセットアップ");
    let names: Vec<String> = ["1250", "1300", "1500", "1590", "6130"]
        .into_iter()
        .map(|code| {
            connection
                .query_row("SELECT name FROM accounts WHERE code = ?1", [code], |row| {
                    row.get(0)
                })
                .expect("勘定科目名を取得")
        })
        .collect();
    let book_account_count: i64 = connection
        .query_row("SELECT COUNT(*) FROM book_accounts", [], |row| row.get(0))
        .expect("帳簿別勘定科目数を取得");
    let cash_over_short: String = connection
        .query_row(
            "SELECT name FROM accounts WHERE id = 'account-cash-over-short'",
            [],
            |row| row.get(0),
        )
        .expect("現金過不足科目を取得");

    assert!(status.completed);
    assert_eq!(status.locale.as_deref(), Some("ja"));
    assert_eq!(
        names,
        [
            "貸付金",
            "棚卸資産",
            "備品",
            "減価償却累計額（備品）",
            "減価償却費"
        ]
    );
    assert_eq!(cash_over_short, "現金過不足");
    assert_eq!(book_account_count, 72);
}

#[test]
fn english_setup_creates_english_account_names() {
    let directory = tempfile::tempdir().expect("一時ディレクトリを作成");
    let path = directory.path().join("test.sqlite");
    let mut connection = open_database(&path).expect("DBを初期化");

    initial_setup::complete(&mut connection, "en").expect("英語でセットアップ");
    let inventory: String = connection
        .query_row("SELECT name FROM accounts WHERE code = '1300'", [], |row| {
            row.get(0)
        })
        .expect("棚卸資産名を取得");
    let depreciation: String = connection
        .query_row("SELECT name FROM accounts WHERE code = '6130'", [], |row| {
            row.get(0)
        })
        .expect("減価償却費名を取得");
    let loans_receivable: String = connection
        .query_row("SELECT name FROM accounts WHERE code = '1250'", [], |row| {
            row.get(0)
        })
        .expect("貸付金名を取得");

    assert_eq!(inventory, "Inventory");
    assert_eq!(depreciation, "Depreciation expense");
    assert_eq!(loans_receivable, "Loans receivable");
}

#[test]
fn completed_setup_cannot_be_replaced_by_another_locale() {
    let directory = tempfile::tempdir().expect("一時ディレクトリを作成");
    let path = directory.path().join("test.sqlite");
    let mut connection = open_database(&path).expect("DBを初期化");

    initial_setup::complete(&mut connection, "ja").expect("日本語でセットアップ");
    let status = initial_setup::complete(&mut connection, "en").expect("再実行");
    let cash: String = connection
        .query_row("SELECT name FROM accounts WHERE code = '1000'", [], |row| {
            row.get(0)
        })
        .expect("現金科目を取得");

    assert_eq!(status.locale.as_deref(), Some("ja"));
    assert_eq!(cash, "現金");
}

#[test]
fn database_rejects_invalid_journal_line_amount() {
    let directory = tempfile::tempdir().expect("一時ディレクトリを作成");
    let path = directory.path().join("test.sqlite");
    let mut connection = open_database(&path).expect("DBを初期化");
    initial_setup::complete(&mut connection, "ja").expect("セットアップ");

    connection
        .execute(
            "INSERT INTO journal_entries (id, transaction_date, description, status, source_type, created_at, updated_at, book_id) VALUES ('entry-1', '2026-07-16', 'test', 'draft', 'manual', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP, 'book-business-income')",
            [],
        )
        .expect("仕訳ヘッダーを作成");

    let result = connection.execute(
        "INSERT INTO journal_lines (id, entry_id, line_number, account_id, side, amount_minor, created_at) VALUES ('line-1', 'entry-1', 1, 'account-cash', 'debit', 0, CURRENT_TIMESTAMP)",
        [],
    );

    assert!(result.is_err());
}

#[test]
fn unsupported_legacy_schema_version_is_rejected() {
    let directory = tempfile::tempdir().expect("一時ディレクトリを作成");
    let path = directory.path().join("legacy.sqlite");
    {
        let connection = Connection::open(&path).expect("旧DBを作成");
        connection
            .execute_batch("PRAGMA user_version = 13;")
            .expect("旧スキーマバージョンを設定");
    }

    let error = match open_database(&path) {
        Ok(_) => panic!("旧スキーマが受け入れられました"),
        Err(error) => error,
    };
    let message = error.to_string();

    assert!(message.contains("version 13"));
    assert!(message.contains("保持"));
}

#[test]
fn historical_versions_migrate_without_losing_journals_or_settings() {
    let migrations = [
        include_str!("../src/database/migrations/legacy/0001_init.sql"),
        include_str!("../src/database/migrations/legacy/0002_initial_setup.sql"),
        include_str!("../src/database/migrations/legacy/0003_books_schema.sql"),
        include_str!("../src/database/migrations/legacy/0004_books_backfill.sql"),
    ];
    for version in 1..=4 {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("historical.sqlite");
        {
            let connection = Connection::open(&path).unwrap();
            for migration in &migrations[..version] {
                connection.execute_batch(migration).unwrap();
            }
            connection.execute_batch("INSERT INTO accounts VALUES ('legacy-cash', '9000', 'Legacy cash', 'asset', 'debit', NULL, 1, '2020-01-01', '2020-01-01');
                INSERT INTO accounts VALUES ('legacy-sales', '9001', 'Legacy sales', 'revenue', 'credit', NULL, 1, '2020-01-01', '2020-01-01');").unwrap();
            if version >= 2 {
                connection.execute_batch("INSERT INTO app_settings VALUES ('initial_setup_locale','en','2020-01-01');").unwrap();
            }
            if version >= 4 {
                connection.execute_batch("INSERT INTO book_accounts SELECT 'book-business-income', id, 1, '2020-01-01' FROM accounts;").unwrap();
            }
            let book_sql = if version >= 4 { ", book_id" } else { "" };
            let book_value = if version >= 4 {
                ", 'book-business-income'"
            } else {
                ""
            };
            connection.execute_batch(&format!("INSERT INTO journal_entries (id, transaction_date, description, status, source_type, created_at, updated_at{book_sql}) VALUES ('legacy-entry','2020-02-03','Preserved sale','posted','manual','2020-02-03','2020-02-03'{book_value});
                INSERT INTO journal_lines VALUES ('legacy-debit','legacy-entry',1,'legacy-cash','debit',11000,'preserved memo',NULL,NULL,'2020-02-03');
                INSERT INTO journal_lines VALUES ('legacy-credit','legacy-entry',2,'legacy-sales','credit',11000,NULL,NULL,NULL,'2020-02-03');")).unwrap();
        }
        let connection = open_database(&path).expect("historical schema migrates");
        let entry: (String, String) = connection
            .query_row(
                "SELECT description, book_id FROM journal_entries WHERE id='legacy-entry'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            entry,
            ("Preserved sale".into(), "book-business-income".into())
        );
        assert_eq!(
            connection
                .query_row(
                    "SELECT SUM(amount_minor) FROM journal_lines WHERE entry_id='legacy-entry'",
                    [],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            22000
        );
        assert_eq!(
            connection
                .query_row(
                    "SELECT memo FROM journal_lines WHERE id='legacy-debit'",
                    [],
                    |r| r.get::<_, String>(0)
                )
                .unwrap(),
            "preserved memo"
        );
        assert_eq!(
            connection
                .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            LATEST_SCHEMA_VERSION
        );
        assert_eq!(
            connection
                .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r
                    .get::<_, i64>(
                    0
                ))
                .unwrap(),
            0
        );
        if version >= 2 {
            assert_eq!(
                initial_setup::status(&connection)
                    .unwrap()
                    .locale
                    .as_deref(),
                Some("en")
            );
        }
        drop(connection);
        open_database(&path).expect("migration is idempotent");
    }
}

#[test]
fn unknown_legacy_columns_are_preserved_and_rejected() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("unknown.sqlite");
    {
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(include_str!("../src/database/migrations/0001_init.sql"))
            .unwrap();
        connection.execute_batch("ALTER TABLE journal_entries ADD COLUMN document_date TEXT; PRAGMA user_version=13;").unwrap();
    }
    assert!(open_database(&path).is_err());
    let connection = Connection::open(&path).unwrap();
    assert_eq!(
        connection
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        13
    );
    assert_eq!(connection.query_row("SELECT COUNT(*) FROM pragma_table_info('journal_entries') WHERE name='document_date'",[],|r|r.get::<_,i64>(0)).unwrap(),1);
}
