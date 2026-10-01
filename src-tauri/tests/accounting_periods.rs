use ebi_kaikei_lib::{
    application::{csv_import, initial_setup},
    database::open_database,
    domain::{
        book::BUSINESS_BOOK_ID,
        journal_entry::{DraftJournalEntry, JournalLine, Side, SimpleExpenseRequest},
        phase4::{CreateFixedAssetRequest, InventoryAdjustmentRequest},
    },
    repository::{journal_repository, period_repository, phase4_repository},
};
use rusqlite::{params, Connection};

const CSV_HEADER: &str =
    "transaction_date,entry_id,status,description,line_number,side,account_code,account_name,amount_minor,memo\n";

fn setup() -> (tempfile::TempDir, Connection) {
    let directory = tempfile::tempdir().expect("temporary directory");
    let mut connection =
        open_database(&directory.path().join("periods.sqlite")).expect("open database");
    initial_setup::complete(&mut connection, "en").expect("complete setup");
    (directory, connection)
}

fn entry(date: &str) -> DraftJournalEntry {
    DraftJournalEntry {
        transaction_date: date.to_owned(),
        description: "Period test entry".into(),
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
    }
}

fn save_posted(connection: &mut Connection, date: &str) -> String {
    let id = journal_repository::save_draft(connection, BUSINESS_BOOK_ID, &entry(date))
        .expect("save draft");
    journal_repository::post_entry(connection, BUSINESS_BOOK_ID, &id).expect("post entry");
    id
}

#[test]
fn periods_default_open_and_cannot_close_while_drafts_exist() {
    let (_directory, mut connection) = setup();
    let default = period_repository::get_period(&connection, BUSINESS_BOOK_ID, 2026)
        .expect("get default period");
    assert!(!default.is_closed);

    journal_repository::save_draft(&mut connection, BUSINESS_BOOK_ID, &entry("2026-08-13"))
        .expect("save draft");
    let error = period_repository::set_closed(&mut connection, BUSINESS_BOOK_ID, 2026, true)
        .expect_err("refuse closing a year with drafts");
    assert!(error.to_string().contains("draft"));
    assert!(
        !period_repository::get_period(&connection, BUSINESS_BOOK_ID, 2026)
            .expect("period remains open")
            .is_closed
    );
}

#[test]
fn closed_period_blocks_journal_mutations_and_generated_entries_until_reopened() {
    let (_directory, mut connection) = setup();
    let original = save_posted(&mut connection, "2026-08-13");
    let prior_year_entry = save_posted(&mut connection, "2025-08-13");
    let asset = phase4_repository::create_fixed_asset(
        &connection,
        BUSINESS_BOOK_ID,
        &CreateFixedAssetRequest {
            name: "Period asset".into(),
            asset_account_id: "account-equipment".into(),
            acquisition_date: "2025-06-01".into(),
            acquisition_cost_minor: 10_000,
            residual_value_minor: 0,
            useful_life_years: 5,
        },
    )
    .expect("create asset in open period");
    period_repository::set_closed(&mut connection, BUSINESS_BOOK_ID, 2026, true)
        .expect("close year without drafts");

    assert!(journal_repository::save_draft(
        &mut connection,
        BUSINESS_BOOK_ID,
        &entry("2026-09-01"),
    )
    .is_err());
    assert!(journal_repository::save_simple_expense_draft(
        &mut connection,
        BUSINESS_BOOK_ID,
        &SimpleExpenseRequest {
            transaction_date: "2026-09-01".into(),
            description: "Closed simple expense".into(),
            expense_account_id: "account-supplies".into(),
            payment_account_id: "account-cash".into(),
            amount_minor: 100,
            memo: None,
            tax_code_id: None,
        },
    )
    .is_err());
    assert!(
        journal_repository::reverse_entry(&mut connection, BUSINESS_BOOK_ID, &original, "en",)
            .is_err()
    );
    assert!(journal_repository::revise_entry(
        &mut connection,
        BUSINESS_BOOK_ID,
        &original,
        "en",
        &entry("2026-08-13"),
    )
    .is_err());
    let csv = format!(
        "{CSV_HEADER}2026-08-13,closed-import,draft,Closed import,1,debit,1000,Cash,100,\n\
         2026-08-13,closed-import,draft,Closed import,2,credit,4000,Sales,100,\n"
    );
    assert!(csv_import::import(&mut connection, BUSINESS_BOOK_ID, &csv).is_err());
    assert!(phase4_repository::post_depreciation(
        &mut connection,
        BUSINESS_BOOK_ID,
        &asset.id,
        2026,
    )
    .is_err());
    assert!(phase4_repository::post_inventory_adjustment(
        &mut connection,
        BUSINESS_BOOK_ID,
        &InventoryAdjustmentRequest {
            fiscal_year: 2026,
            count_date: "2026-12-31".into(),
            beginning_inventory_minor: 100,
            ending_inventory_minor: 150,
        },
    )
    .is_err());
    assert!(phase4_repository::create_fixed_asset(
        &connection,
        BUSINESS_BOOK_ID,
        &CreateFixedAssetRequest {
            name: "Closed year asset".into(),
            asset_account_id: "account-equipment".into(),
            acquisition_date: "2026-06-01".into(),
            acquisition_cost_minor: 10_000,
            residual_value_minor: 0,
            useful_life_years: 5,
        },
    )
    .is_err());

    let line_id: String = connection
        .query_row(
            "SELECT id FROM journal_lines WHERE entry_id = ?1 AND line_number = 1",
            [&original],
            |row| row.get(0),
        )
        .expect("find original line");
    assert!(connection
        .execute(
            "UPDATE journal_entries SET transaction_date = '2025-12-31' WHERE id = ?1",
            [&original],
        )
        .is_err());
    assert!(connection
        .execute(
            "UPDATE journal_entries SET transaction_date = '2026-12-31' WHERE id = ?1",
            [&prior_year_entry],
        )
        .is_err());
    assert!(connection
        .execute("DELETE FROM journal_entries WHERE id = ?1", [&original])
        .is_err());
    assert!(connection
        .execute(
            "UPDATE journal_lines SET memo = 'changed' WHERE id = ?1",
            [&line_id],
        )
        .is_err());
    assert!(connection
        .execute("DELETE FROM journal_lines WHERE id = ?1", [&line_id])
        .is_err());
    assert!(connection
        .execute(
            "INSERT INTO journal_lines
             (id, entry_id, line_number, account_id, side, amount_minor, created_at)
             VALUES ('closed-extra-line', ?1, 99, 'account-cash', 'debit', 1, CURRENT_TIMESTAMP)",
            [&original],
        )
        .is_err());

    let legacy_draft =
        journal_repository::save_draft(&mut connection, BUSINESS_BOOK_ID, &entry("2027-03-01"))
            .expect("create draft for posting trigger test");
    connection
        .execute(
            "INSERT INTO accounting_periods (book_id, fiscal_year, is_closed, updated_at)
             VALUES (?1, 2027, 1, CURRENT_TIMESTAMP)",
            [BUSINESS_BOOK_ID],
        )
        .expect("force closed state for existing-draft trigger test");
    assert!(
        journal_repository::post_entry(&mut connection, BUSINESS_BOOK_ID, &legacy_draft,).is_err()
    );
    period_repository::set_closed(&mut connection, BUSINESS_BOOK_ID, 2027, false)
        .expect("reopen draft test period");
    connection
        .execute("DELETE FROM journal_entries WHERE id = ?1", [&legacy_draft])
        .expect("delete test draft after reopening");

    period_repository::set_closed(&mut connection, BUSINESS_BOOK_ID, 2026, false)
        .expect("reopen year");
    assert!(
        !period_repository::get_period(&connection, BUSINESS_BOOK_ID, 2026)
            .expect("read reopened year")
            .is_closed
    );
    journal_repository::reverse_entry(&mut connection, BUSINESS_BOOK_ID, &original, "en")
        .expect("reverse after reopening");
    journal_repository::save_draft(&mut connection, BUSINESS_BOOK_ID, &entry("2026-09-01"))
        .expect("save after reopening");
    journal_repository::save_simple_expense_draft(
        &mut connection,
        BUSINESS_BOOK_ID,
        &SimpleExpenseRequest {
            transaction_date: "2026-09-01".into(),
            description: "Reopened simple expense".into(),
            expense_account_id: "account-supplies".into(),
            payment_account_id: "account-cash".into(),
            amount_minor: 100,
            memo: None,
            tax_code_id: None,
        },
    )
    .expect("save simple expense after reopening");
    phase4_repository::post_depreciation(&mut connection, BUSINESS_BOOK_ID, &asset.id, 2026)
        .expect("post depreciation after reopening");
    phase4_repository::post_inventory_adjustment(
        &mut connection,
        BUSINESS_BOOK_ID,
        &InventoryAdjustmentRequest {
            fiscal_year: 2026,
            count_date: "2026-12-31".into(),
            beginning_inventory_minor: 100,
            ending_inventory_minor: 150,
        },
    )
    .expect("post inventory adjustment after reopening");
    phase4_repository::create_fixed_asset(
        &connection,
        BUSINESS_BOOK_ID,
        &CreateFixedAssetRequest {
            name: "Reopened year asset".into(),
            asset_account_id: "account-equipment".into(),
            acquisition_date: "2026-06-01".into(),
            acquisition_cost_minor: 10_000,
            residual_value_minor: 0,
            useful_life_years: 5,
        },
    )
    .expect("create asset after reopening");
    assert!(csv_import::import(&mut connection, BUSINESS_BOOK_ID, &csv).is_ok());
}

#[test]
fn date_validation_handles_leap_years_and_period_api_checks_years() {
    let (_directory, mut connection) = setup();
    assert!(period_repository::ensure_open(&connection, BUSINESS_BOOK_ID, "2023-02-29").is_err());
    assert!(period_repository::get_period(&connection, BUSINESS_BOOK_ID, 1899).is_err());
    assert!(
        period_repository::set_closed(&mut connection, BUSINESS_BOOK_ID, 10_000, true).is_err()
    );

    journal_repository::save_draft(&mut connection, BUSINESS_BOOK_ID, &entry("2024-02-29"))
        .expect("accept leap day");
    let invalid = connection.execute(
        "INSERT INTO journal_entries
         (id, transaction_date, description, status, source_type, created_at, updated_at, book_id)
         VALUES ('invalid-date', '2023-02-29', 'Invalid date', 'draft', 'manual',
                 CURRENT_TIMESTAMP, CURRENT_TIMESTAMP, ?1)",
        [BUSINESS_BOOK_ID],
    );
    assert!(invalid.is_err());
    let out_of_range = connection.execute(
        "INSERT INTO journal_entries
         (id, transaction_date, description, status, source_type, created_at, updated_at, book_id)
         VALUES ('out-of-range-date', '1899-12-31', 'Invalid year', 'draft', 'manual',
                 CURRENT_TIMESTAMP, CURRENT_TIMESTAMP, ?1)",
        [BUSINESS_BOOK_ID],
    );
    assert!(out_of_range.is_err());
}

#[test]
fn reversal_can_preserve_inactive_accounts_and_tax_codes_without_widening_normal_inserts() {
    let (_directory, mut connection) = setup();
    let original = journal_repository::save_draft(
        &mut connection,
        BUSINESS_BOOK_ID,
        &DraftJournalEntry {
            transaction_date: "2026-08-13".into(),
            description: "Taxed purchase".into(),
            lines: vec![
                JournalLine {
                    account_id: "account-purchases".into(),
                    side: Side::Debit,
                    amount_minor: 100,
                    memo: Some("original memo".into()),
                    tax_code_id: Some("jp-purchase-10".into()),
                },
                JournalLine {
                    account_id: "account-cash".into(),
                    side: Side::Credit,
                    amount_minor: 100,
                    memo: None,
                    tax_code_id: None,
                },
            ],
        },
    )
    .expect("save original purchase");
    journal_repository::post_entry(&mut connection, BUSINESS_BOOK_ID, &original)
        .expect("post original purchase");
    connection
        .execute(
            "UPDATE book_accounts SET is_active = 0 WHERE book_id = ?1 AND account_id = 'account-purchases'",
            [BUSINESS_BOOK_ID],
        )
        .expect("disable account in book");
    connection
        .execute(
            "UPDATE accounts SET is_active = 0 WHERE id = 'account-purchases'",
            [],
        )
        .expect("disable account");
    connection
        .execute(
            "UPDATE tax_codes SET is_active = 0 WHERE id = 'jp-purchase-10'",
            [],
        )
        .expect("deactivate historical tax code");

    journal_repository::reverse_entry(&mut connection, BUSINESS_BOOK_ID, &original, "en")
        .expect("reverse with original inactive references");
    let reversal_count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM journal_entries
             WHERE reversal_of_entry_id = ?1 AND source_type = 'correction_reversal'",
            [&original],
            |row| row.get(0),
        )
        .expect("count reversal headers");
    assert_eq!(reversal_count, 1);

    connection
        .execute(
            "INSERT INTO journal_entries
             (id, transaction_date, description, status, source_type, created_at, updated_at, book_id)
             VALUES ('unrelated-entry', '2026-08-14', 'Unrelated', 'draft', 'manual',
                     CURRENT_TIMESTAMP, CURRENT_TIMESTAMP, ?1)",
            [BUSINESS_BOOK_ID],
        )
        .expect("insert unrelated draft header");
    let unrelated_line = connection.execute(
        "INSERT INTO journal_lines
         (id, entry_id, line_number, account_id, side, amount_minor, memo, tax_code_id, created_at)
         VALUES ('unrelated-line', 'unrelated-entry', 1, 'account-purchases', 'debit', 100,
                 'original memo', 'jp-purchase-10', CURRENT_TIMESTAMP)",
        [],
    );
    assert!(unrelated_line.is_err());

    let existing: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM journal_lines jl
             INNER JOIN journal_entries je ON je.id = jl.entry_id
             WHERE je.reversal_of_entry_id = ?1 AND jl.account_id = 'account-purchases'
               AND jl.side = 'credit' AND jl.tax_code_id = 'jp-purchase-10'",
            params![original],
            |row| row.get(0),
        )
        .expect("read reversal line");
    assert_eq!(existing, 1);
}
