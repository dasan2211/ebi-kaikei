use ebi_kaikei_lib::{
    application::initial_setup,
    database::open_database,
    domain::{
        book::{BUSINESS_BOOK_ID, MISCELLANEOUS_BOOK_ID},
        journal_entry::{DraftJournalEntry, JournalLine, Side},
        reports::ReportPageRequest,
    },
    repository::{evidence_repository, journal_repository},
};

#[test]
fn evidence_search_and_paging_cover_items_beyond_the_first_500() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = open_database(&dir.path().join("db.sqlite")).unwrap();
    initial_setup::complete(&mut db, "en").unwrap();
    let entry = journal_repository::save_draft(
        &mut db,
        BUSINESS_BOOK_ID,
        &DraftJournalEntry {
            transaction_date: "2026-09-30".into(),
            description: "Invoice".into(),
            lines: vec![
                JournalLine {
                    account_id: "account-cash".into(),
                    side: Side::Debit,
                    amount_minor: 1,
                    memo: None,
                    tax_code_id: None,
                },
                JournalLine {
                    account_id: "account-sales".into(),
                    side: Side::Credit,
                    amount_minor: 1,
                    memo: None,
                    tax_code_id: None,
                },
            ],
        },
    )
    .unwrap();
    let tx = db.transaction().unwrap();
    for n in 0..501 {
        tx.execute("INSERT INTO evidence_links(id,book_id,entry_id,title,external_url,created_at) VALUES(?1,?2,?3,?4,'https://example.com/invoice',CURRENT_TIMESTAMP)",rusqlite::params![format!("id{n:04}"),BUSINESS_BOOK_ID,entry,if n==0{"Tail 100%"}else{"Other"}]).unwrap();
    }
    tx.commit().unwrap();
    let mut request = ReportPageRequest {
        start_date: None,
        end_date: None,
        status: None,
        query: None,
        limit: Some(500),
        offset: Some(500),
    };
    let page = evidence_repository::list_page(&db, BUSINESS_BOOK_ID, &request).unwrap();
    assert_eq!(page.total, 501);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].original_name, "Tail 100%");
    request.offset = Some(0);
    request.query = Some("100%".into());
    assert_eq!(
        evidence_repository::list_page(&db, BUSINESS_BOOK_ID, &request)
            .unwrap()
            .total,
        1
    );
    assert_eq!(
        evidence_repository::list_page(&db, MISCELLANEOUS_BOOK_ID, &request)
            .unwrap()
            .total,
        0
    );
    request.start_date = Some("2027-01-01".into());
    assert_eq!(
        evidence_repository::list_page(&db, BUSINESS_BOOK_ID, &request)
            .unwrap()
            .total,
        0
    );
}
