use ebi_kaikei_lib::{
    application::{initial_setup, journal_cleanup},
    database::open_database,
    domain::{
        book::{BUSINESS_BOOK_ID, MISCELLANEOUS_BOOK_ID},
        journal_entry::{DraftJournalEntry, JournalLine, Side},
    },
    repository::journal_repository,
};

fn draft(amount: i64) -> DraftJournalEntry {
    DraftJournalEntry {
        transaction_date: "2026-09-30".into(),
        description: "Draft sale".into(),
        lines: vec![
            JournalLine {
                account_id: "account-cash".into(),
                side: Side::Debit,
                amount_minor: amount,
                memo: None,
                tax_code_id: None,
            },
            JournalLine {
                account_id: "account-sales".into(),
                side: Side::Credit,
                amount_minor: amount,
                memo: None,
                tax_code_id: None,
            },
        ],
    }
}

#[test]
fn resuming_updates_the_same_draft_and_preserves_links() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.sqlite");
    let mut db = open_database(&path).unwrap();
    initial_setup::complete(&mut db, "ja").unwrap();
    let id = journal_repository::save_draft(&mut db, BUSINESS_BOOK_ID, &draft(100)).unwrap();
    db.execute("INSERT INTO evidence_links(id,book_id,entry_id,external_url,title,created_at) VALUES('link',?1,?2,'https://example.com','invoice',CURRENT_TIMESTAMP)",rusqlite::params![BUSINESS_BOOK_ID,id]).unwrap();
    assert_eq!(
        journal_repository::get_draft(&db, BUSINESS_BOOK_ID, &id)
            .unwrap()
            .lines[0]
            .amount_minor,
        100
    );
    assert!(journal_repository::get_draft(&db, MISCELLANEOUS_BOOK_ID, &id).is_err());
    assert!(
        journal_repository::update_draft(&mut db, MISCELLANEOUS_BOOK_ID, &id, &draft(200)).is_err()
    );
    assert_eq!(
        journal_repository::update_draft(&mut db, BUSINESS_BOOK_ID, &id, &draft(200)).unwrap(),
        id
    );
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM journal_entries", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        db.query_row("SELECT entry_id FROM evidence_links", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        id
    );
    journal_repository::post_entry(&mut db, BUSINESS_BOOK_ID, &id).unwrap();
    assert!(journal_repository::update_draft(&mut db, BUSINESS_BOOK_ID, &id, &draft(300)).is_err());
    assert!(journal_cleanup::delete_draft(&mut db, &path, BUSINESS_BOOK_ID, &id).is_err());
}

#[test]
fn draft_post_revalidates_accounts_and_delete_is_scoped() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.sqlite");
    let mut db = open_database(&path).unwrap();
    initial_setup::complete(&mut db, "ja").unwrap();
    let id = journal_repository::save_draft(&mut db, BUSINESS_BOOK_ID, &draft(100)).unwrap();
    db.execute(
        "UPDATE book_accounts SET is_active=0 WHERE book_id=?1 AND account_id='account-cash'",
        [BUSINESS_BOOK_ID],
    )
    .unwrap();
    assert!(journal_repository::post_entry(&mut db, BUSINESS_BOOK_ID, &id).is_err());
    assert!(journal_cleanup::delete_draft(&mut db, &path, MISCELLANEOUS_BOOK_ID, &id).is_err());
    assert_eq!(
        journal_cleanup::delete_draft(&mut db, &path, BUSINESS_BOOK_ID, &id)
            .unwrap()
            .deleted_entry_count,
        1
    );
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM journal_lines", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}
