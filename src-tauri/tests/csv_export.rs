use ebi_kaikei_lib::{
    application::{csv_export, initial_setup, performance_data},
    database::open_database,
    domain::{
        book::{BUSINESS_BOOK_ID, MISCELLANEOUS_BOOK_ID},
        journal_entry::{DraftJournalEntry, JournalLine, Side},
        reports::{GeneralLedgerRequest, ReportPageRequest},
    },
    repository::journal_repository,
};

fn setup() -> (tempfile::TempDir, rusqlite::Connection) {
    let directory = tempfile::tempdir().expect("temporary directory");
    let mut connection =
        open_database(&directory.path().join("export.sqlite")).expect("open database");
    initial_setup::complete(&mut connection, "en").expect("complete setup");
    (directory, connection)
}

fn save_entry(
    connection: &mut rusqlite::Connection,
    book_id: &str,
    transaction_date: &str,
    description: &str,
) -> String {
    journal_repository::save_draft(
        connection,
        book_id,
        &DraftJournalEntry {
            transaction_date: transaction_date.to_owned(),
            description: description.to_owned(),
            lines: vec![
                JournalLine {
                    account_id: "account-cash".to_owned(),
                    side: Side::Debit,
                    amount_minor: 500,
                    memo: None,
                    tax_code_id: None,
                },
                JournalLine {
                    account_id: "account-sales".to_owned(),
                    side: Side::Credit,
                    amount_minor: 500,
                    memo: None,
                    tax_code_id: None,
                },
            ],
        },
    )
    .expect("save journal entry")
}

#[test]
fn streamed_ledger_csv_keeps_the_balance_of_hidden_rows_and_the_existing_csv_format() {
    let (directory, mut connection) = setup();
    for (date, description) in [
        ("2025-12-31", "opening"),
        ("2026-01-01", "hidden"),
        ("2026-01-02", "表示, \"見積\"\n入金"),
        ("2026-01-03", "表示2"),
        ("2026-02-01", "表示 outside the period"),
    ] {
        let id = save_entry(&mut connection, BUSINESS_BOOK_ID, date, description);
        journal_repository::post_entry(&mut connection, BUSINESS_BOOK_ID, &id).unwrap();
    }
    let id = save_entry(
        &mut connection,
        MISCELLANEOUS_BOOK_ID,
        "2026-01-01",
        "表示 other book",
    );
    journal_repository::post_entry(&mut connection, MISCELLANEOUS_BOOK_ID, &id).unwrap();
    save_entry(
        &mut connection,
        BUSINESS_BOOK_ID,
        "2026-01-01",
        "表示 draft",
    );
    let request = GeneralLedgerRequest {
        account_id: "account-cash".to_owned(),
        start_date: Some("2026-01-01".to_owned()),
        end_date: Some("2026-01-31".to_owned()),
        status: Some("posted".to_owned()),
        query: Some("表示".to_owned()),
        limit: Some(1),
        offset: Some(2),
    };
    let expected = csv_export::general_ledger(&connection, BUSINESS_BOOK_ID, &request).unwrap();
    let result = csv_export::write_to_directory(directory.path(), "general-ledger", |output| {
        csv_export::write_general_ledger(&connection, BUSINESS_BOOK_ID, &request, output)
    })
    .unwrap();
    let content = std::fs::read_to_string(result.path).unwrap();
    assert_eq!(result.row_count, 2);
    assert_eq!(content, expected.content);
    assert!(content.starts_with('\u{feff}'));
    assert!(content.contains(",posted,\"表示, \"\"見積\"\"\n入金\",1,500,0,1500,\r\n"));
    assert!(content.contains(",posted,表示2,1,500,0,2000,\r\n"));
    assert!(!content.contains("other book"));
    assert!(!content.contains("outside"));
    assert!(!content.contains("draft"));
}

#[test]
fn failed_csv_generation_cleans_up_the_partial_file() {
    use std::io;

    let directory = tempfile::tempdir().unwrap();
    let result = csv_export::write_to_directory(directory.path(), "journal", |output| {
        output.write_all(b"partial CSV")?;
        Err(io::Error::other("interrupted report").into())
    });
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("interrupted report"));
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);
}

#[test]
fn exported_reports_keep_their_order_and_balance_across_the_old_page_boundary() {
    let (_directory, mut connection) = setup();
    performance_data::generate(&mut connection, BUSINESS_BOOK_ID, 510).unwrap();

    let request = ReportPageRequest {
        start_date: Some("2025-01-01".to_owned()),
        end_date: None,
        status: Some("posted".to_owned()),
        query: None,
        limit: Some(1),
        offset: Some(8),
    };
    let journal = csv_export::journal_book(&connection, BUSINESS_BOOK_ID, &request).unwrap();
    let journal_rows = journal.content.lines().skip(1).collect::<Vec<_>>();
    assert_eq!(journal.row_count, 1_020);
    assert_eq!(journal_rows.len(), 1_020);
    assert!(journal_rows[998].contains(",posted,Performance sample entry 11,1,debit,"));
    assert!(journal_rows[999].contains(",posted,Performance sample entry 11,2,credit,"));
    assert!(journal_rows[1000].contains(",posted,Performance sample entry 10,1,debit,"));

    let ledger = csv_export::general_ledger(
        &connection,
        BUSINESS_BOOK_ID,
        &GeneralLedgerRequest {
            account_id: "account-cash".to_owned(),
            start_date: request.start_date,
            end_date: request.end_date,
            status: request.status,
            query: request.query,
            limit: request.limit,
            offset: request.offset,
        },
    )
    .unwrap();
    let ledger_rows = ledger.content.lines().skip(1).collect::<Vec<_>>();
    assert_eq!(ledger.row_count, 510);
    assert_eq!(ledger_rows.len(), 510);
    assert!(ledger_rows[499]
        .ends_with(",posted,Performance sample entry 500,1,500,0,125250,generated debit"));
    assert!(ledger_rows[500]
        .ends_with(",posted,Performance sample entry 501,1,501,0,125751,generated debit"));
    assert!(ledger_rows[509]
        .ends_with(",posted,Performance sample entry 510,1,510,0,130305,generated debit"));
}

#[test]
fn journal_export_includes_all_filtered_entries_from_the_selected_book() {
    let (_directory, mut connection) = setup();
    save_entry(
        &mut connection,
        BUSINESS_BOOK_ID,
        "2026-04-01",
        "Export target one",
    );
    save_entry(
        &mut connection,
        BUSINESS_BOOK_ID,
        "2026-05-01",
        "Export target two",
    );
    save_entry(
        &mut connection,
        BUSINESS_BOOK_ID,
        "2025-12-31",
        "Export target outside period",
    );
    save_entry(
        &mut connection,
        MISCELLANEOUS_BOOK_ID,
        "2026-06-01",
        "Export target from another book",
    );

    let export = csv_export::journal_book(
        &connection,
        BUSINESS_BOOK_ID,
        &ReportPageRequest {
            start_date: Some("2026-01-01".to_owned()),
            end_date: Some("2026-12-31".to_owned()),
            status: Some("draft".to_owned()),
            query: Some("Export target".to_owned()),
            // CSV export must include every match, regardless of the current UI page.
            limit: Some(1),
            offset: Some(1),
        },
    )
    .expect("export journal CSV");

    assert!(export.content.starts_with('\u{feff}'));
    assert_eq!(export.row_count, 4);
    assert_eq!(export.content.lines().count(), 5);
    assert!(export.content.contains("Export target one"));
    assert!(export.content.contains("Export target two"));
    assert!(!export.content.contains("Export target outside period"));
    assert!(!export.content.contains("Export target from another book"));
}
