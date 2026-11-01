use ebi_kaikei_lib::{
    application::{assisted_input, initial_setup},
    database::open_database,
    domain::{book::BUSINESS_BOOK_ID, journal_entry::Side},
};
use rusqlite::Connection;

fn setup() -> (tempfile::TempDir, Connection) {
    let directory = tempfile::tempdir().expect("temporary directory");
    let mut connection =
        open_database(&directory.path().join("assisted.sqlite")).expect("open test database");
    initial_setup::complete(&mut connection, "en").expect("complete setup");
    (directory, connection)
}

fn entry(source_id: &str, amount: i64, debit_account: &str) -> String {
    serde_json::json!({
        "version": 1,
        "entries": [{
            "sourceId": source_id,
            "transactionDate": "2026-08-13",
            "description": "Invoice 123",
            "lines": [
                {"accountCode": debit_account, "side": "debit", "amountMinor": amount},
                {"accountCode": "4000", "side": "credit", "amountMinor": amount}
            ]
        }]
    })
    .to_string()
}

#[test]
fn text_preview_resolves_codes_and_commit_creates_drafts_once() {
    let (_directory, mut connection) = setup();
    let preview = assisted_input::preview(
        &connection,
        BUSINESS_BOOK_ID,
        "json",
        &entry("invoice-123", 1500, "1000"),
        &[],
    )
    .expect("preview valid input");
    assert_eq!(preview.entries.len(), 1);
    assert_eq!(preview.entries[0].lines[0].account_name, "Cash");
    assert_eq!(preview.entries[0].lines[0].side, Side::Debit);

    let committed = assisted_input::commit(
        &mut connection,
        BUSINESS_BOOK_ID,
        preview.token.as_str(),
        &[],
    )
    .expect("commit preview");
    assert_eq!(committed.entry_ids.len(), 1);
    assert!(!committed.reused);
    let replay = assisted_input::commit(&mut connection, BUSINESS_BOOK_ID, &preview.token, &[])
        .expect("commit is idempotent");
    assert!(replay.reused);
    assert_eq!(replay.entry_ids, committed.entry_ids);
}

#[test]
fn unbalanced_or_unknown_json_fields_are_rejected_before_commit() {
    let (_directory, connection) = setup();
    let unbalanced = entry("bad", 1000, "1000");
    let value: serde_json::Value = serde_json::from_str(&unbalanced).expect("json");
    let mut value = value;
    value["entries"][0]["lines"][1]["amountMinor"] = serde_json::json!(999);
    assert!(assisted_input::preview(
        &connection,
        BUSINESS_BOOK_ID,
        "json",
        &value.to_string(),
        &[]
    )
    .is_err());

    let unknown =
        serde_json::json!({"version":1,"entries":[],"executeSql":"DELETE FROM books"}).to_string();
    assert!(assisted_input::preview(&connection, BUSINESS_BOOK_ID, "json", &unknown, &[]).is_err());
}

#[test]
fn later_invalid_entry_rejects_the_entire_batch() {
    let (_directory, connection) = setup();
    let mut value: serde_json::Value =
        serde_json::from_str(&entry("first", 1000, "1000")).expect("json");
    let second: serde_json::Value =
        serde_json::from_str(&entry("second", 1000, "does-not-exist")).expect("json");
    value["entries"]
        .as_array_mut()
        .expect("entries")
        .push(second["entries"][0].clone());
    assert!(assisted_input::preview(
        &connection,
        BUSINESS_BOOK_ID,
        "json",
        &value.to_string(),
        &[]
    )
    .is_err());
    let count: i64 = connection
        .query_row("SELECT COUNT(*) FROM journal_entries", [], |row| row.get(0))
        .expect("count");
    assert_eq!(count, 0);
}

#[test]
fn csv_text_input_uses_existing_account_code_format() {
    let (_directory, connection) = setup();
    let csv = concat!(
        "transaction_date,entry_id,status,description,line_number,side,account_code,account_name,amount_minor,memo\r\n",
        "2026-08-13,csv-invoice,draft,Invoice,1,debit,1000,Cash,1500,\r\n",
        "2026-08-13,csv-invoice,draft,Invoice,2,credit,4000,Sales,1500,\r\n"
    );
    let preview = assisted_input::preview(&connection, BUSINESS_BOOK_ID, "csv", csv, &[])
        .expect("preview CSV");
    assert_eq!(preview.entries.len(), 1);
    assert_eq!(preview.entries[0].source_id, "csv-invoice");
}
