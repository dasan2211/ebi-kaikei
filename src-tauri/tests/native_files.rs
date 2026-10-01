use ebi_kaikei_lib::{
    application::{initial_setup, native_files},
    database::open_database,
    domain::book::{BUSINESS_BOOK_ID, MISCELLANEOUS_BOOK_ID},
};

#[test]
fn selected_csv_is_scoped_and_changed_files_require_a_new_preview() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = open_database(&dir.path().join("db.sqlite")).unwrap();
    initial_setup::complete(&mut db, "en").unwrap();
    let path = dir.path().join("journal.csv");
    let content="transaction_date,entry_id,status,description,line_number,side,account_code,account_name,amount_minor,memo\n2026-09-30,source,draft,Sale,1,debit,1000,Cash,100,\n2026-09-30,source,draft,Sale,2,credit,4000,Sales,100,\n";
    std::fs::write(&path, content).unwrap();
    let (selection, preview) = native_files::prepare_csv(&db, BUSINESS_BOOK_ID, &path).unwrap();
    assert_eq!(preview.preview.entry_count, 1);
    assert!(native_files::import_selected_csv(
        &mut db,
        MISCELLANEOUS_BOOK_ID,
        &preview.token,
        &selection
    )
    .is_err());
    assert!(
        native_files::import_selected_csv(&mut db, BUSINESS_BOOK_ID, "wrong", &selection).is_err()
    );
    std::fs::write(&path, content.replace("100,", "200,")).unwrap();
    assert!(native_files::import_selected_csv(
        &mut db,
        BUSINESS_BOOK_ID,
        &preview.token,
        &selection
    )
    .unwrap_err()
    .to_string()
    .contains("changed"));
    std::fs::write(&path, content).unwrap();
    assert_eq!(
        native_files::import_selected_csv(&mut db, BUSINESS_BOOK_ID, &preview.token, &selection)
            .unwrap()
            .imported_entry_count,
        1
    );
}

#[test]
fn file_read_limit_is_enforced_before_loading_large_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("large.pdf");
    std::fs::write(&path, [0; 10]).unwrap();
    assert!(native_files::read_limited(&path, 9).is_err());
    assert_eq!(native_files::read_limited(&path, 10).unwrap().len(), 10);
}
