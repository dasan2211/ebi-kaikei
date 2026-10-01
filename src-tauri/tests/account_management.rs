use ebi_kaikei_lib::{
    application::initial_setup,
    database::open_database,
    domain::{
        account::{AccountType, NormalSide, SaveAccountRequest},
        book::{BUSINESS_BOOK_ID, MISCELLANEOUS_BOOK_ID},
    },
    repository::{account_repository, book_repository},
};

#[test]
fn account_names_and_activation_are_local_to_the_selected_book() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = open_database(&dir.path().join("test.sqlite")).unwrap();
    initial_setup::complete(&mut db, "ja").unwrap();
    let request = SaveAccountRequest {
        id: Some("account-cash".into()),
        code: "1000".into(),
        name: "レジ現金".into(),
        account_type: AccountType::Asset,
        normal_side: NormalSide::Debit,
        parent_id: None,
        is_active: false,
    };
    account_repository::save(&mut db, BUSINESS_BOOK_ID, &request).unwrap();
    let local = account_repository::list_for_management(&db, BUSINESS_BOOK_ID)
        .unwrap()
        .into_iter()
        .find(|a| a.id == "account-cash")
        .unwrap();
    let other = account_repository::list_for_management(&db, MISCELLANEOUS_BOOK_ID)
        .unwrap()
        .into_iter()
        .find(|a| a.id == "account-cash")
        .unwrap();
    assert_eq!(local.name, "レジ現金");
    assert!(!local.is_active);
    assert_eq!(other.name, "現金");
    assert!(other.is_active);
    let mut invalid = request.clone();
    invalid.account_type = AccountType::Expense;
    assert!(account_repository::save(&mut db, BUSINESS_BOOK_ID, &invalid).is_err());
    db.execute(
        "UPDATE accounts SET is_active=0 WHERE id='account-cash'",
        [],
    )
    .unwrap();
    let mut enabled = request;
    enabled.is_active = true;
    account_repository::save(&mut db, BUSINESS_BOOK_ID, &enabled).unwrap();
    assert!(account_repository::list_active(&db, BUSINESS_BOOK_ID)
        .unwrap()
        .iter()
        .any(|a| a.id == "account-cash"));
    assert!(!account_repository::list_active(&db, MISCELLANEOUS_BOOK_ID)
        .unwrap()
        .iter()
        .any(|a| a.id == "account-cash"));
}

#[test]
fn custom_accounts_are_not_shared_with_existing_or_new_books() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = open_database(&dir.path().join("test.sqlite")).unwrap();
    initial_setup::complete(&mut db, "en").unwrap();
    let id = account_repository::save(
        &mut db,
        BUSINESS_BOOK_ID,
        &SaveAccountRequest {
            id: None,
            code: "9900".into(),
            name: "Travel supplies".into(),
            account_type: AccountType::Expense,
            normal_side: NormalSide::Debit,
            parent_id: None,
            is_active: true,
        },
    )
    .unwrap();
    assert!(
        account_repository::list_for_management(&db, BUSINESS_BOOK_ID)
            .unwrap()
            .iter()
            .any(|a| a.id == id)
    );
    assert!(
        !account_repository::list_for_management(&db, MISCELLANEOUS_BOOK_ID)
            .unwrap()
            .iter()
            .any(|a| a.id == id)
    );
    let state = book_repository::create(&mut db, "Another book").unwrap();
    assert!(
        !account_repository::list_for_management(&db, &state.active_book_id)
            .unwrap()
            .iter()
            .any(|a| a.id == id)
    );
}

#[test]
fn custom_structure_is_editable_until_used_and_parents_cannot_cycle() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = open_database(&dir.path().join("test.sqlite")).unwrap();
    initial_setup::complete(&mut db, "ja").unwrap();
    let mut request = SaveAccountRequest {
        id: None,
        code: "9910".into(),
        name: "Parent".into(),
        account_type: AccountType::Expense,
        normal_side: NormalSide::Debit,
        parent_id: None,
        is_active: true,
    };
    let parent = account_repository::save(&mut db, BUSINESS_BOOK_ID, &request).unwrap();
    request.id = Some(parent.clone());
    request.code = "9911".into();
    account_repository::save(&mut db, BUSINESS_BOOK_ID, &request).unwrap();
    assert!(account_repository::save(&mut db, MISCELLANEOUS_BOOK_ID, &request).is_err());
    request.id = None;
    request.code = "9912".into();
    request.parent_id = Some(parent.clone());
    let child = account_repository::save(&mut db, BUSINESS_BOOK_ID, &request).unwrap();
    request.id = Some(parent.clone());
    request.code = "9911".into();
    request.parent_id = Some(child);
    assert!(account_repository::save(&mut db, BUSINESS_BOOK_ID, &request).is_err());
    request.parent_id = Some(parent.clone());
    assert!(account_repository::save(&mut db, BUSINESS_BOOK_ID, &request).is_err());
    request.parent_id = None;
    db.execute("INSERT INTO journal_entries(id,book_id,transaction_date,description,status,source_type,created_at,updated_at) VALUES('used',?1,'2026-09-30','Used','draft','manual',CURRENT_TIMESTAMP,CURRENT_TIMESTAMP)",[BUSINESS_BOOK_ID]).unwrap();
    db.execute("INSERT INTO journal_lines(id,entry_id,line_number,account_id,side,amount_minor,created_at) VALUES('used-line','used',1,?1,'debit',1,CURRENT_TIMESTAMP)",[&parent]).unwrap();
    request.account_type = AccountType::Asset;
    assert!(account_repository::save(&mut db, BUSINESS_BOOK_ID, &request).is_err());
    let account = account_repository::list_for_management(&db, BUSINESS_BOOK_ID)
        .unwrap()
        .into_iter()
        .find(|a| a.id == parent)
        .unwrap();
    assert!(!account.can_edit_structure);
}
