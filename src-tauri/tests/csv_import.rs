use ebi_kaikei_lib::{
    application::{csv_export, csv_import, initial_setup},
    database::open_database,
    domain::{
        book::{BUSINESS_BOOK_ID, MISCELLANEOUS_BOOK_ID},
        journal_entry::{DraftJournalEntry, JournalLine, Side},
        reports::ReportPageRequest,
    },
    repository::journal_repository,
};

const HEADER: &str = "transaction_date,entry_id,status,description,line_number,side,account_code,account_name,amount_minor,memo\r\n";

fn setup() -> (tempfile::TempDir, rusqlite::Connection) {
    let directory = tempfile::tempdir().expect("temporary directory");
    let mut connection =
        open_database(&directory.path().join("import.sqlite")).expect("open database");
    initial_setup::complete(&mut connection, "en").expect("complete setup");
    (directory, connection)
}

#[test]
fn preview_and_import_create_balanced_drafts_atomically() {
    let (_directory, mut connection) = setup();
    let csv = format!(
        "{HEADER}2026-08-13,source-1,posted,\"Sale, online\",1,debit,1000,Cash,1500,store\r\n\
         2026-08-13,source-1,posted,\"Sale, online\",2,credit,4000,Sales,1500,\r\n"
    );

    let preview = csv_import::preview(&connection, BUSINESS_BOOK_ID, &csv).expect("preview import");
    assert_eq!(preview.entry_count, 1);
    assert_eq!(preview.line_count, 2);
    assert_eq!(preview.total_debit_minor, 1_500);
    assert_eq!(preview.total_credit_minor, 1_500);

    let result =
        csv_import::import(&mut connection, BUSINESS_BOOK_ID, &csv).expect("import journal CSV");
    assert_eq!(result.imported_entry_count, 1);
    let imported: (String, String, String) = connection
        .query_row(
            "SELECT status, source_type, source_id FROM journal_entries WHERE source_id = 'source-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("read imported entry");
    assert_eq!(
        imported,
        ("draft".into(), "csv_import".into(), "source-1".into())
    );

    let duplicate = csv_import::import(&mut connection, BUSINESS_BOOK_ID, &csv)
        .expect_err("reject duplicate import");
    assert!(duplicate.to_string().contains("already been imported"));
    let count: i64 = connection
        .query_row("SELECT COUNT(*) FROM journal_entries", [], |row| row.get(0))
        .expect("count entries");
    assert_eq!(count, 1);
}

#[test]
fn invalid_later_entries_do_not_partially_import() {
    let (_directory, mut connection) = setup();
    let csv = format!(
        "{HEADER}2026-08-13,valid,draft,Valid,1,debit,1000,Cash,100,\r\n\
         2026-08-13,valid,draft,Valid,2,credit,4000,Sales,100,\r\n\
         2026-08-14,invalid,draft,Invalid,1,debit,1000,Cash,200,\r\n\
         2026-08-14,invalid,draft,Invalid,2,credit,4000,Sales,100,\r\n"
    );

    csv_import::import(&mut connection, BUSINESS_BOOK_ID, &csv).expect_err("reject unbalanced CSV");
    let count: i64 = connection
        .query_row("SELECT COUNT(*) FROM journal_entries", [], |row| row.get(0))
        .expect("count entries");
    assert_eq!(count, 0);
}

#[test]
fn exported_journal_csv_can_be_imported_into_another_book() {
    let (_directory, mut connection) = setup();
    journal_repository::save_draft(
        &mut connection,
        BUSINESS_BOOK_ID,
        &DraftJournalEntry {
            transaction_date: "2026-08-13".to_owned(),
            description: "Round-trip sale".to_owned(),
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
    .expect("save source entry");
    let export = csv_export::journal_book(
        &connection,
        BUSINESS_BOOK_ID,
        &ReportPageRequest {
            start_date: None,
            end_date: None,
            status: None,
            query: None,
            limit: None,
            offset: None,
        },
    )
    .expect("export journal");

    let result = csv_import::import(&mut connection, MISCELLANEOUS_BOOK_ID, &export.content)
        .expect("import exported CSV");
    assert_eq!(result.imported_entry_count, 1);
    assert_eq!(result.imported_line_count, 2);
}

fn export_all(connection: &rusqlite::Connection) -> String {
    csv_export::journal_book(
        connection,
        BUSINESS_BOOK_ID,
        &ReportPageRequest {
            start_date: None,
            end_date: None,
            status: None,
            query: None,
            limit: None,
            offset: None,
        },
    )
    .expect("export all entries")
    .content
}

fn seed_manual_entry(connection: &mut rusqlite::Connection) -> String {
    journal_repository::save_draft(
        connection,
        BUSINESS_BOOK_ID,
        &DraftJournalEntry {
            transaction_date: "2026-08-13".into(),
            description: "Existing manual entry".into(),
            lines: vec![
                JournalLine {
                    account_id: "account-cash".into(),
                    side: Side::Debit,
                    amount_minor: 500,
                    memo: None,
                    tax_code_id: None,
                },
                JournalLine {
                    account_id: "account-sales".into(),
                    side: Side::Credit,
                    amount_minor: 500,
                    memo: None,
                    tax_code_id: None,
                },
            ],
        },
    )
    .expect("save manual entry")
}

#[test]
fn manual_export_cannot_be_imported_back_into_its_origin_book() {
    let (_directory, mut connection) = setup();
    seed_manual_entry(&mut connection);
    let csv = export_all(&connection);
    let error = csv_import::import(&mut connection, BUSINESS_BOOK_ID, &csv)
        .expect_err("reject the original manual entry ID");
    assert!(error.to_string().contains("already"));
    let count: i64 = connection
        .query_row("SELECT COUNT(*) FROM journal_entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn reexported_import_cannot_be_imported_back_into_its_origin_book() {
    let (_directory, mut connection) = setup();
    let csv = format!("{HEADER}2026-08-13,external-source,posted,Sale,1,debit,1000,Cash,500,\n2026-08-13,external-source,posted,Sale,2,credit,4000,Sales,500,\n");
    csv_import::import(&mut connection, BUSINESS_BOOK_ID, &csv).expect("first import");
    let reexport = export_all(&connection);
    assert!(csv_import::import(&mut connection, BUSINESS_BOOK_ID, &reexport).is_err());
    let count: i64 = connection
        .query_row("SELECT COUNT(*) FROM journal_entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn preview_rejects_existing_entry_ids_before_offering_import() {
    let (_directory, mut connection) = setup();
    seed_manual_entry(&mut connection);
    assert!(csv_import::preview(&connection, BUSINESS_BOOK_ID, &export_all(&connection)).is_err());
    let csv = format!("{HEADER}2026-08-13,external-source,posted,Sale,1,debit,1000,Cash,500,\n2026-08-13,external-source,posted,Sale,2,credit,4000,Sales,500,\n");
    csv_import::import(&mut connection, BUSINESS_BOOK_ID, &csv).expect("first import");
    assert!(csv_import::preview(&connection, BUSINESS_BOOK_ID, &csv).is_err());
}

#[test]
fn duplicate_manual_id_rolls_back_earlier_new_entries_in_the_same_import() {
    let (_directory, mut connection) = setup();
    let existing_id = seed_manual_entry(&mut connection);
    let csv = format!("{HEADER}2026-08-13,new-source,posted,New,1,debit,1000,Cash,200,\n2026-08-13,new-source,posted,New,2,credit,4000,Sales,200,\n2026-08-13,{existing_id},posted,Existing,1,debit,1000,Cash,500,\n2026-08-13,{existing_id},posted,Existing,2,credit,4000,Sales,500,\n");
    assert!(csv_import::import(&mut connection, BUSINESS_BOOK_ID, &csv).is_err());
    let count: i64 = connection
        .query_row("SELECT COUNT(*) FROM journal_entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn preview_rejects_totals_that_overflow_even_when_each_entry_is_balanced() {
    let (_directory, mut connection) = setup();
    let csv = format!(
        "{HEADER}2026-08-13,large-1,draft,Large one,1,debit,1000,Cash,6000000000000000000,\n\
         2026-08-13,large-1,draft,Large one,2,credit,4000,Sales,6000000000000000000,\n\
         2026-08-14,large-2,draft,Large two,1,debit,1000,Cash,6000000000000000000,\n\
         2026-08-14,large-2,draft,Large two,2,credit,4000,Sales,6000000000000000000,\n"
    );

    let error = csv_import::preview(&connection, BUSINESS_BOOK_ID, &csv)
        .expect_err("reject aggregate overflow");
    assert!(error.to_string().contains("overflow"));
    assert!(csv_import::import(&mut connection, BUSINESS_BOOK_ID, &csv).is_err());
    let count: i64 = connection
        .query_row("SELECT COUNT(*) FROM journal_entries", [], |row| row.get(0))
        .expect("count entries after rejected import");
    assert_eq!(count, 0);
}

#[test]
fn preview_rejects_csv_fields_and_column_counts_over_configured_limits() {
    let (_directory, connection) = setup();
    let oversized_description = "x".repeat(64 * 1024 + 1);
    let csv = format!(
        "{HEADER}2026-08-13,large,draft,{oversized_description},1,debit,1000,Cash,100,\n\
         2026-08-13,large,draft,{oversized_description},2,credit,4000,Sales,100,\n"
    );
    let error = csv_import::preview(&connection, BUSINESS_BOOK_ID, &csv)
        .expect_err("reject an oversized field");
    assert!(error.to_string().contains("field exceeds"));

    let extra_columns = (0..55)
        .map(|index| format!(",extra_{index}"))
        .collect::<String>();
    let header = format!("{}{extra_columns}", HEADER.trim_end());
    let extra_values = ",".repeat(55);
    let csv = format!(
        "{header}\n2026-08-13,entry,draft,Entry,1,debit,1000,Cash,100,{extra_values}\n\
         2026-08-13,entry,draft,Entry,2,credit,4000,Sales,100,{extra_values}\n"
    );
    let error = csv_import::preview(&connection, BUSINESS_BOOK_ID, &csv)
        .expect_err("reject excessive columns");
    assert!(error.to_string().contains("column limit"));
}

#[test]
fn preview_bounds_row_count_and_lines_per_entry() {
    let (_directory, connection) = setup();
    let too_many_rows = format!("{HEADER}{}", "\n".repeat(100_001));
    let error = csv_import::preview(&connection, BUSINESS_BOOK_ID, &too_many_rows)
        .expect_err("reject excessive row count");
    assert!(error.to_string().contains("row limit"));

    let mut too_many_lines = HEADER.to_owned();
    for line_number in 1..=1_001 {
        too_many_lines.push_str(&format!(
            "2026-08-13,large,draft,Large,{line_number},debit,1000,Cash,1,\n"
        ));
    }
    let error = csv_import::preview(&connection, BUSINESS_BOOK_ID, &too_many_lines)
        .expect_err("reject excessive lines per entry");
    assert!(error.to_string().contains("line limit"));
}
