use ebi_kaikei_lib::{
    application::{attachments, backup, initial_setup},
    database::open_database,
    domain::{
        book::BUSINESS_BOOK_ID,
        journal_entry::{DraftJournalEntry, JournalLine, Side},
        phase4::{CreateFixedAssetRequest, InventoryAdjustmentRequest},
    },
    repository::{journal_repository, phase4_repository},
};
use rusqlite::{params, Connection};

fn setup() -> (tempfile::TempDir, std::path::PathBuf, Connection) {
    let directory = tempfile::tempdir().expect("create temporary directory");
    let path = directory.path().join("ebi-kaikei.sqlite");
    let mut connection = open_database(&path).expect("open database");
    initial_setup::complete(&mut connection, "en").expect("complete setup");
    (directory, path, connection)
}

fn save_entry(
    connection: &mut Connection,
    date: &str,
    debit_account: &str,
    credit_account: &str,
    amount: i64,
    credit_tax_code: Option<&str>,
) -> String {
    journal_repository::save_draft(
        connection,
        BUSINESS_BOOK_ID,
        &DraftJournalEntry {
            transaction_date: date.to_owned(),
            description: "Phase 4 test entry".to_owned(),
            lines: vec![
                JournalLine {
                    account_id: debit_account.to_owned(),
                    side: Side::Debit,
                    amount_minor: amount,
                    memo: None,
                    tax_code_id: None,
                },
                JournalLine {
                    account_id: credit_account.to_owned(),
                    side: Side::Credit,
                    amount_minor: amount,
                    memo: None,
                    tax_code_id: credit_tax_code.map(str::to_owned),
                },
            ],
        },
    )
    .expect("save journal entry")
}

fn save_tax_entry(
    connection: &mut Connection,
    date: &str,
    account_id: &str,
    side: Side,
    balancing_account_id: &str,
    amount_minor: i64,
    tax_code_id: &str,
) -> String {
    let balancing_side = if side == Side::Debit {
        Side::Credit
    } else {
        Side::Debit
    };
    journal_repository::save_draft(
        connection,
        BUSINESS_BOOK_ID,
        &DraftJournalEntry {
            transaction_date: date.to_owned(),
            description: "Tax direction test".to_owned(),
            lines: vec![
                JournalLine {
                    account_id: account_id.to_owned(),
                    side,
                    amount_minor,
                    memo: None,
                    tax_code_id: Some(tax_code_id.to_owned()),
                },
                JournalLine {
                    account_id: balancing_account_id.to_owned(),
                    side: balancing_side,
                    amount_minor,
                    memo: None,
                    tax_code_id: None,
                },
            ],
        },
    )
    .expect("save taxed journal entry")
}

#[test]
fn tax_codes_are_effective_dated_and_posted_tax_is_summarized() {
    let (_directory, _path, mut connection) = setup();
    let codes =
        phase4_repository::list_tax_codes(&connection, "2026-08-13", "en").expect("list tax codes");
    assert!(codes.iter().any(|code| code.id == "jp-sales-10"));

    let entry_id = save_entry(
        &mut connection,
        "2026-08-13",
        "account-cash",
        "account-sales",
        11_000,
        Some("jp-sales-10"),
    );
    journal_repository::post_entry(&mut connection, BUSINESS_BOOK_ID, &entry_id)
        .expect("post test entry");

    let summary = phase4_repository::tax_summary(
        &connection,
        BUSINESS_BOOK_ID,
        "2026-01-01",
        "2026-12-31",
        "en",
    )
    .expect("summarize tax");
    assert_eq!(summary.rows.len(), 1);
    assert_eq!(summary.rows[0].gross_amount_minor, 11_000);
    assert_eq!(summary.rows[0].net_amount_minor, 10_000);
    assert_eq!(summary.output_tax_minor, 1_000);
    assert_eq!(summary.difference_minor, 1_000);
}

#[test]
fn tax_summary_nets_reversals_and_resolves_both_direction_by_account_type() {
    let (_directory, _path, mut connection) = setup();
    connection
        .execute(
            "UPDATE tax_codes SET direction = 'both' WHERE id = 'jp-sales-10'",
            [],
        )
        .expect("allow the same tax code for sales and purchases");

    let sale_id = save_tax_entry(
        &mut connection,
        "2026-08-13",
        "account-cash",
        Side::Debit,
        "account-sales",
        11_000,
        "jp-sales-10",
    );
    journal_repository::post_entry(&mut connection, BUSINESS_BOOK_ID, &sale_id).expect("post sale");
    journal_repository::reverse_entry(&mut connection, BUSINESS_BOOK_ID, &sale_id, "en")
        .expect("reverse sale");

    let purchase_id = save_tax_entry(
        &mut connection,
        "2026-08-14",
        "account-purchases",
        Side::Debit,
        "account-cash",
        11_000,
        "jp-sales-10",
    );
    journal_repository::post_entry(&mut connection, BUSINESS_BOOK_ID, &purchase_id)
        .expect("post purchase");

    let draft_id = save_tax_entry(
        &mut connection,
        "2026-08-15",
        "account-purchases",
        Side::Debit,
        "account-cash",
        5_500,
        "jp-sales-10",
    );
    assert!(!draft_id.is_empty());
    let untaxed_id = save_entry(
        &mut connection,
        "2026-08-16",
        "account-purchases",
        "account-cash",
        8_000,
        None,
    );
    journal_repository::post_entry(&mut connection, BUSINESS_BOOK_ID, &untaxed_id)
        .expect("post entry without a tax code");

    let summary = phase4_repository::tax_summary(
        &connection,
        BUSINESS_BOOK_ID,
        "2026-01-01",
        "2026-12-31",
        "en",
    )
    .expect("summarize tax");
    assert_eq!(summary.rows.len(), 2);
    let sales = summary
        .rows
        .iter()
        .find(|row| row.direction == "sales")
        .expect("sales row for both-direction code");
    let purchases = summary
        .rows
        .iter()
        .find(|row| row.direction == "purchase")
        .expect("purchase row for both-direction code");
    assert_eq!(sales.gross_amount_minor, 0);
    assert_eq!(sales.tax_amount_minor, 0);
    assert_eq!(purchases.gross_amount_minor, 11_000);
    assert_eq!(purchases.tax_amount_minor, 1_000);
    assert_eq!(summary.output_tax_minor, 0);
    assert_eq!(summary.input_tax_minor, 1_000);
}

#[test]
fn fixed_asset_depreciation_posts_one_balanced_entry_per_year() {
    let (_directory, _path, mut connection) = setup();
    let asset = phase4_repository::create_fixed_asset(
        &connection,
        BUSINESS_BOOK_ID,
        &CreateFixedAssetRequest {
            name: "Workstation".to_owned(),
            asset_account_id: "account-equipment".to_owned(),
            acquisition_date: "2026-07-01".to_owned(),
            acquisition_cost_minor: 120_000,
            residual_value_minor: 0,
            useful_life_years: 5,
        },
    )
    .expect("create fixed asset");

    let result =
        phase4_repository::post_depreciation(&mut connection, BUSINESS_BOOK_ID, &asset.id, 2026)
            .expect("post depreciation");
    assert_eq!(result.amount_minor, 12_000);
    let (debit, credit, status): (i64, i64, String) = connection
        .query_row(
            "SELECT SUM(CASE WHEN jl.side = 'debit' THEN jl.amount_minor ELSE 0 END),
                    SUM(CASE WHEN jl.side = 'credit' THEN jl.amount_minor ELSE 0 END), je.status
             FROM journal_entries je INNER JOIN journal_lines jl ON jl.entry_id = je.id
             WHERE je.id = ?1 GROUP BY je.id",
            [&result.journal_entry_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("read generated entry");
    assert_eq!((debit, credit, status.as_str()), (12_000, 12_000, "posted"));
    assert!(phase4_repository::post_depreciation(
        &mut connection,
        BUSINESS_BOOK_ID,
        &asset.id,
        2026,
    )
    .is_err());
}

#[test]
fn reversing_depreciation_preserves_history_excludes_it_from_totals_and_allows_reposting() {
    let (_directory, _path, mut connection) = setup();
    let asset = phase4_repository::create_fixed_asset(
        &connection,
        BUSINESS_BOOK_ID,
        &CreateFixedAssetRequest {
            name: "Repostable workstation".to_owned(),
            asset_account_id: "account-equipment".to_owned(),
            acquisition_date: "2026-07-01".to_owned(),
            acquisition_cost_minor: 120_000,
            residual_value_minor: 0,
            useful_life_years: 5,
        },
    )
    .expect("create fixed asset");
    let first =
        phase4_repository::post_depreciation(&mut connection, BUSINESS_BOOK_ID, &asset.id, 2026)
            .expect("post original depreciation");

    journal_repository::reverse_entry(
        &mut connection,
        BUSINESS_BOOK_ID,
        &first.journal_entry_id,
        "en",
    )
    .expect("reverse depreciation entry");
    let after_reversal = phase4_repository::list_fixed_assets(&connection, BUSINESS_BOOK_ID)
        .expect("reload fixed assets")
        .into_iter()
        .find(|row| row.id == asset.id)
        .expect("fixed asset");
    assert_eq!(after_reversal.accumulated_depreciation_minor, 0);
    let history_count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM fixed_asset_depreciations WHERE asset_id = ?1",
            [&asset.id],
            |row| row.get(0),
        )
        .expect("read depreciation history");
    assert_eq!(history_count, 1);

    let reposted =
        phase4_repository::post_depreciation(&mut connection, BUSINESS_BOOK_ID, &asset.id, 2026)
            .expect("repost depreciation in same year after reversal");
    assert_ne!(reposted.journal_entry_id, first.journal_entry_id);
    let current = phase4_repository::list_fixed_assets(&connection, BUSINESS_BOOK_ID)
        .expect("reload reposted fixed asset")
        .into_iter()
        .find(|row| row.id == asset.id)
        .expect("fixed asset");
    assert_eq!(current.accumulated_depreciation_minor, 12_000);
}

#[test]
fn depreciation_backfill_respects_later_years_and_catchup() {
    let (_dir, _path, mut db) = setup();
    let asset = phase4_repository::create_fixed_asset(
        &db,
        BUSINESS_BOOK_ID,
        &CreateFixedAssetRequest {
            name: "Backfill".into(),
            asset_account_id: "account-equipment".into(),
            acquisition_date: "2026-07-01".into(),
            acquisition_cost_minor: 120_000,
            residual_value_minor: 0,
            useful_life_years: 5,
        },
    )
    .unwrap();
    let first =
        phase4_repository::post_depreciation(&mut db, BUSINESS_BOOK_ID, &asset.id, 2026).unwrap();
    assert_eq!(
        phase4_repository::post_depreciation(&mut db, BUSINESS_BOOK_ID, &asset.id, 2027)
            .unwrap()
            .amount_minor,
        24_000
    );
    journal_repository::reverse_entry(&mut db, BUSINESS_BOOK_ID, &first.journal_entry_id, "en")
        .unwrap();
    assert_eq!(
        phase4_repository::post_depreciation(&mut db, BUSINESS_BOOK_ID, &asset.id, 2026)
            .unwrap()
            .amount_minor,
        12_000
    );
    let other = phase4_repository::create_fixed_asset(
        &db,
        BUSINESS_BOOK_ID,
        &CreateFixedAssetRequest {
            name: "Catchup".into(),
            asset_account_id: "account-equipment".into(),
            acquisition_date: "2026-07-01".into(),
            acquisition_cost_minor: 120_000,
            residual_value_minor: 0,
            useful_life_years: 5,
        },
    )
    .unwrap();
    assert_eq!(
        phase4_repository::post_depreciation(&mut db, BUSINESS_BOOK_ID, &other.id, 2027)
            .unwrap()
            .amount_minor,
        36_000
    );
    assert!(
        phase4_repository::post_depreciation(&mut db, BUSINESS_BOOK_ID, &other.id, 2026).is_err()
    );
}

#[test]
fn phase4_entries_require_repost_flow_instead_of_generic_revision() {
    let (_directory, _path, mut connection) = setup();
    let asset = phase4_repository::create_fixed_asset(
        &connection,
        BUSINESS_BOOK_ID,
        &CreateFixedAssetRequest {
            name: "Correctable workstation".to_owned(),
            asset_account_id: "account-equipment".to_owned(),
            acquisition_date: "2026-07-01".to_owned(),
            acquisition_cost_minor: 120_000,
            residual_value_minor: 0,
            useful_life_years: 5,
        },
    )
    .expect("create fixed asset");
    let depreciation =
        phase4_repository::post_depreciation(&mut connection, BUSINESS_BOOK_ID, &asset.id, 2026)
            .expect("post depreciation");
    let replacement = DraftJournalEntry {
        transaction_date: "2026-12-31".to_owned(),
        description: "Corrected depreciation".to_owned(),
        lines: vec![
            JournalLine {
                account_id: "account-cash".to_owned(),
                side: Side::Debit,
                amount_minor: depreciation.amount_minor,
                memo: None,
                tax_code_id: None,
            },
            JournalLine {
                account_id: "account-sales".to_owned(),
                side: Side::Credit,
                amount_minor: depreciation.amount_minor,
                memo: None,
                tax_code_id: None,
            },
        ],
    };

    let error = journal_repository::revise_entry(
        &mut connection,
        BUSINESS_BOOK_ID,
        &depreciation.journal_entry_id,
        "ja",
        &replacement,
    )
    .expect_err("generic revision cannot detach fixed-asset ledger data");
    assert!(error.to_string().contains("決算画面"));
    let original_status: String = connection
        .query_row(
            "SELECT status FROM journal_entries WHERE id = ?1",
            [&depreciation.journal_entry_id],
            |row| row.get(0),
        )
        .expect("read original entry status");
    assert_eq!(original_status, "posted");

    let inventory = phase4_repository::post_inventory_adjustment(
        &mut connection,
        BUSINESS_BOOK_ID,
        &InventoryAdjustmentRequest {
            fiscal_year: 2026,
            count_date: "2026-12-31".to_owned(),
            beginning_inventory_minor: 20_000,
            ending_inventory_minor: 30_000,
        },
    )
    .expect("post inventory adjustment");
    let error = journal_repository::revise_entry(
        &mut connection,
        BUSINESS_BOOK_ID,
        &inventory.journal_entry_id,
        "ja",
        &replacement,
    )
    .expect_err("generic revision cannot detach inventory ledger data");
    assert!(error.to_string().contains("決算画面"));
    let inventory_status: String = connection
        .query_row(
            "SELECT status FROM journal_entries WHERE id = ?1",
            [&inventory.journal_entry_id],
            |row| row.get(0),
        )
        .expect("read inventory entry status");
    assert_eq!(inventory_status, "posted");
}

#[test]
fn reversing_inventory_count_preserves_history_and_allows_recounting_year() {
    let (_directory, _path, mut connection) = setup();
    let purchase_entry = save_entry(
        &mut connection,
        "2026-06-01",
        "account-purchases",
        "account-cash",
        100_000,
        None,
    );
    journal_repository::post_entry(&mut connection, BUSINESS_BOOK_ID, &purchase_entry)
        .expect("post purchase");
    let request = InventoryAdjustmentRequest {
        fiscal_year: 2026,
        count_date: "2026-12-31".to_owned(),
        beginning_inventory_minor: 20_000,
        ending_inventory_minor: 30_000,
    };
    let first =
        phase4_repository::post_inventory_adjustment(&mut connection, BUSINESS_BOOK_ID, &request)
            .expect("post original inventory count");
    journal_repository::reverse_entry(
        &mut connection,
        BUSINESS_BOOK_ID,
        &first.journal_entry_id,
        "en",
    )
    .expect("reverse inventory adjustment");

    assert!(
        phase4_repository::list_inventory_counts(&connection, BUSINESS_BOOK_ID)
            .expect("list current inventory counts")
            .is_empty()
    );
    let history_count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM inventory_counts WHERE book_id = ?1 AND fiscal_year = 2026",
            [BUSINESS_BOOK_ID],
            |row| row.get(0),
        )
        .expect("read inventory count history");
    assert_eq!(history_count, 1);

    let reposted =
        phase4_repository::post_inventory_adjustment(&mut connection, BUSINESS_BOOK_ID, &request)
            .expect("repost inventory count in same year after reversal");
    assert_ne!(reposted.journal_entry_id, first.journal_entry_id);
    assert_eq!(reposted.cost_of_goods_sold_minor, 90_000);
    let history_count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM inventory_counts WHERE book_id = ?1 AND fiscal_year = 2026",
            [BUSINESS_BOOK_ID],
            |row| row.get(0),
        )
        .expect("read updated inventory count history");
    assert_eq!(history_count, 2);
}

#[test]
fn inventory_adjustment_posts_periodic_inventory_and_calculates_cogs() {
    let (_directory, _path, mut connection) = setup();
    let purchase_entry = save_entry(
        &mut connection,
        "2026-06-01",
        "account-purchases",
        "account-cash",
        100_000,
        None,
    );
    connection
        .execute(
            "UPDATE journal_entries SET status = 'posted', posted_at = CURRENT_TIMESTAMP WHERE id = ?1",
            [&purchase_entry],
        )
        .expect("post purchase entry");

    let count = phase4_repository::post_inventory_adjustment(
        &mut connection,
        BUSINESS_BOOK_ID,
        &InventoryAdjustmentRequest {
            fiscal_year: 2026,
            count_date: "2026-12-31".to_owned(),
            beginning_inventory_minor: 20_000,
            ending_inventory_minor: 30_000,
        },
    )
    .expect("post inventory adjustment");
    assert_eq!(count.cost_of_goods_sold_minor, 90_000);
    let line_count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM journal_lines WHERE entry_id = ?1",
            [&count.journal_entry_id],
            |row| row.get(0),
        )
        .expect("count generated lines");
    assert_eq!(line_count, 4);
    assert!(phase4_repository::post_inventory_adjustment(
        &mut connection,
        BUSINESS_BOOK_ID,
        &InventoryAdjustmentRequest {
            fiscal_year: 2026,
            count_date: "2026-12-31".to_owned(),
            beginning_inventory_minor: 20_000,
            ending_inventory_minor: 30_000,
        },
    )
    .is_err());
}

#[test]
fn attachment_content_is_stored_outside_sqlite_and_removed_with_metadata() {
    let (_directory, database_path, mut connection) = setup();
    let entry_id = save_entry(
        &mut connection,
        "2026-08-13",
        "account-equipment",
        "account-cash",
        10_000,
        None,
    );
    let attachment = attachments::add(
        &connection,
        &database_path,
        BUSINESS_BOOK_ID,
        &entry_id,
        "receipt.pdf",
        b"%PDF-1.7 test receipt",
    )
    .expect("add attachment");
    assert_eq!(attachment.media_type.as_deref(), Some("application/pdf"));
    assert_eq!(
        attachments::list(&connection, BUSINESS_BOOK_ID)
            .unwrap()
            .len(),
        1
    );
    let storage_name: String = connection
        .query_row(
            "SELECT storage_name FROM attachments WHERE id = ?1",
            [&attachment.id],
            |row| row.get(0),
        )
        .expect("read storage name");
    assert!(database_path
        .parent()
        .unwrap()
        .join("attachments")
        .join(&storage_name)
        .is_file());

    attachments::delete(
        &mut connection,
        &database_path,
        BUSINESS_BOOK_ID,
        &attachment.id,
    )
    .expect("delete attachment");
    let metadata_count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM attachments WHERE id = ?1",
            params![attachment.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(metadata_count, 0);
    assert!(!database_path
        .parent()
        .unwrap()
        .join("attachments")
        .join(storage_name)
        .exists());
}

#[test]
fn external_evidence_url_can_replace_a_local_attachment_record() {
    let (_directory, database_path, mut connection) = setup();
    let entry_id = save_entry(
        &mut connection,
        "2026-08-13",
        "account-equipment",
        "account-cash",
        10_000,
        None,
    );
    let evidence = attachments::add_link(
        &connection,
        BUSINESS_BOOK_ID,
        &entry_id,
        "Cloud receipt",
        "https://documents.example.com/receipts/2026-08",
    )
    .expect("add evidence URL");
    assert_eq!(evidence.source_type, "url");
    assert_eq!(evidence.size_bytes, None);
    assert_eq!(
        evidence.external_url.as_deref(),
        Some("https://documents.example.com/receipts/2026-08")
    );
    assert!(attachments::add_link(
        &connection,
        BUSINESS_BOOK_ID,
        &entry_id,
        "Unsafe receipt",
        "javascript:alert(1)",
    )
    .is_err());

    attachments::delete(
        &mut connection,
        &database_path,
        BUSINESS_BOOK_ID,
        &evidence.id,
    )
    .expect("delete evidence URL");
    let count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM evidence_links WHERE id = ?1",
            [evidence.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn backup_and_restore_include_attachment_files() {
    let (_directory, database_path, mut connection) = setup();
    let entry_id = save_entry(
        &mut connection,
        "2026-08-13",
        "account-equipment",
        "account-cash",
        10_000,
        None,
    );
    let attachment = attachments::add(
        &connection,
        &database_path,
        BUSINESS_BOOK_ID,
        &entry_id,
        "invoice.pdf",
        b"%PDF-1.7 invoice",
    )
    .expect("add attachment");
    let backup_file = backup::create(&connection, &database_path).expect("create backup");
    attachments::delete(
        &mut connection,
        &database_path,
        BUSINESS_BOOK_ID,
        &attachment.id,
    )
    .expect("delete live attachment");

    backup::restore(&mut connection, &database_path, &backup_file.file_name)
        .expect("restore backup with attachments");
    let restored = attachments::list(&connection, BUSINESS_BOOK_ID).expect("list restored files");
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].original_name, "invoice.pdf");
    let storage_name: String = connection
        .query_row(
            "SELECT storage_name FROM attachments WHERE id = ?1",
            [&attachment.id],
            |row| row.get(0),
        )
        .unwrap();
    assert!(database_path
        .parent()
        .unwrap()
        .join("attachments")
        .join(storage_name)
        .is_file());
}
