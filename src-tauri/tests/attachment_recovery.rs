use ebi_kaikei_lib::{
    application::{attachments, initial_setup},
    database::open_database,
    domain::{
        book::BUSINESS_BOOK_ID,
        journal_entry::{DraftJournalEntry, JournalLine, Side},
    },
    repository::journal_repository,
};

#[test]
fn failed_metadata_delete_restores_the_attachment_file() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let database_path = directory.path().join("accounting.sqlite");
    let mut connection = open_database(&database_path).expect("open database");
    initial_setup::complete(&mut connection, "en").expect("complete setup");
    let entry_id = journal_repository::save_draft(
        &mut connection,
        BUSINESS_BOOK_ID,
        &DraftJournalEntry {
            transaction_date: "2026-08-13".into(),
            description: "Receipt".into(),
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
        },
    )
    .expect("save entry");
    let attachment = attachments::add(
        &connection,
        &database_path,
        BUSINESS_BOOK_ID,
        &entry_id,
        "receipt.pdf",
        b"%PDF-1.7 receipt",
    )
    .expect("add attachment");
    let storage_name: String = connection
        .query_row(
            "SELECT storage_name FROM attachments WHERE id = ?1",
            [&attachment.id],
            |row| row.get(0),
        )
        .expect("read storage name");
    connection
        .execute_batch(
            "CREATE TRIGGER reject_attachment_delete BEFORE DELETE ON attachments
             BEGIN SELECT RAISE(FAIL, 'delete blocked'); END;",
        )
        .expect("install failing trigger");

    assert!(attachments::delete(
        &mut connection,
        &database_path,
        BUSINESS_BOOK_ID,
        &attachment.id,
    )
    .is_err());
    assert_eq!(
        connection
            .query_row(
                "SELECT COUNT(*) FROM attachments WHERE id = ?1",
                [&attachment.id],
                |row| row.get::<_, i64>(0),
            )
            .expect("check metadata"),
        1
    );
    assert!(database_path
        .parent()
        .expect("database parent")
        .join("attachments")
        .join(storage_name)
        .is_file());
}
