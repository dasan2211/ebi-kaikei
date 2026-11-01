use ebi_kaikei_lib::{
    application::{
        assisted_input::{InputFormat, PreviewStore},
        initial_setup,
    },
    database::{open_database, Database},
    domain::book::{BUSINESS_BOOK_ID, MISCELLANEOUS_BOOK_ID},
    repository::period_repository,
};
use rusqlite::params;
use serde_json::{json, Value};
use std::fs;

struct Fixture {
    directory: tempfile::TempDir,
    database: Database,
    store: PreviewStore,
    roots: Vec<String>,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("accounting.sqlite");
        let mut connection = open_database(&path).unwrap();
        initial_setup::complete(&mut connection, "en").unwrap();
        fs::create_dir(directory.path().join("invoices")).unwrap();
        let roots = vec![directory
            .path()
            .join("invoices")
            .to_string_lossy()
            .into_owned()];
        Self {
            directory,
            database: Database::new(connection, path),
            store: PreviewStore::default(),
            roots,
        }
    }

    fn file(&self, name: &str) -> String {
        let path = self.directory.path().join("invoices").join(name);
        fs::write(&path, b"%PDF-1.7\nTest invoice\n%%EOF\n").unwrap();
        path.to_string_lossy().into_owned()
    }

    fn preview(&self, value: &Value) -> Result<String, String> {
        let database = self.database.clone();
        let connection = database.connection.lock().unwrap();
        self.store
            .preview_for_database(
                &database,
                &connection,
                BUSINESS_BOOK_ID,
                InputFormat::Json,
                &value.to_string(),
                &self.roots,
            )
            .map(|preview| preview.token)
            .map_err(|error| error.to_string())
    }

    fn count(&self, table: &str) -> i64 {
        let database = self.database.clone();
        let connection = database.connection.lock().unwrap();
        // Table names are fixed test constants, never user input.
        connection
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
    }
}

fn input(paths: &[String]) -> Value {
    json!({"version":1,"entries":[{"sourceId":"safety-invoice-001","transactionDate":"2026-11-02","description":"Safety invoice",
        "lines":[{"accountCode":"1000","side":"debit","amountMinor":1280},{"accountCode":"4000","side":"credit","amountMinor":1280}],
        "attachmentPaths":paths,"questions":[]}]})
}

#[test]
fn a_preview_from_before_restore_stays_invalid_after_the_restore_finishes() {
    let fixture = Fixture::new();
    let token = fixture.preview(&input(&[])).unwrap();
    let guard = fixture.database.connection.begin_restore().unwrap();
    drop(guard);
    let error = fixture
        .store
        .commit_for_token(BUSINESS_BOOK_ID, &token, &fixture.roots)
        .unwrap_err();
    assert!(
        error.to_string().contains("changed")
            || error.to_string().contains("stale")
            || error.to_string().contains("new"),
        "{error}"
    );
    assert_eq!(fixture.count("journal_entries"), 0);
}

#[test]
fn changed_evidence_or_revoked_folder_permission_cannot_be_committed() {
    let fixture = Fixture::new();
    let path = fixture.file("invoice.pdf");
    let token = fixture
        .preview(&input(std::slice::from_ref(&path)))
        .unwrap();
    fs::write(&path, b"%PDF-1.7\nChanged invoice\n%%EOF\n").unwrap();
    assert!(fixture
        .store
        .commit_for_token(BUSINESS_BOOK_ID, &token, &fixture.roots)
        .is_err());
    assert_eq!(fixture.count("journal_entries"), 0);
    let token = fixture.preview(&input(&[path])).unwrap();
    assert!(fixture
        .store
        .commit_for_token(BUSINESS_BOOK_ID, &token, &[])
        .is_err());
    assert_eq!(fixture.count("attachments"), 0);
    assert_eq!(fixture.count("journal_entries"), 0);
}

#[test]
fn outside_folders_and_invalid_file_types_are_rejected_in_preview() {
    let fixture = Fixture::new();
    let outside = fixture.directory.path().join("outside.pdf");
    fs::write(&outside, b"%PDF-1.7\nOutside\n%%EOF\n").unwrap();
    assert!(fixture
        .preview(&input(&[outside.to_string_lossy().into_owned()]))
        .is_err());
    let wrong_type = fixture.file("unsupported.pdf");
    fs::write(&wrong_type, b"Not a PDF, regardless of its extension").unwrap();
    assert!(fixture.preview(&input(&[wrong_type])).is_err());
    assert_eq!(fixture.count("journal_entries"), 0);
}

#[test]
fn a_later_attachment_failure_rolls_back_earlier_copies_and_the_entire_batch() {
    let fixture = Fixture::new();
    let token = fixture
        .preview(&input(&[
            fixture.file("first.pdf"),
            fixture.file("second.pdf"),
        ]))
        .unwrap();
    {
        let connection = fixture.database.connection.lock().unwrap();
        connection.execute_batch("CREATE TRIGGER fail_second_evidence BEFORE INSERT ON attachments WHEN NEW.original_name = 'second.pdf' BEGIN SELECT RAISE(ABORT, 'injected evidence failure'); END;").unwrap();
    }
    let error = fixture
        .store
        .commit_for_token(BUSINESS_BOOK_ID, &token, &fixture.roots)
        .unwrap_err();
    assert!(
        error.to_string().contains("injected evidence failure"),
        "The test must reach the second attachment insert: {error}"
    );
    assert_eq!(fixture.count("journal_entries"), 0);
    assert_eq!(fixture.count("attachments"), 0);
    assert_eq!(fixture.count("assisted_import_receipts"), 0);
    let copied = fixture.directory.path().join("attachments");
    assert!(!copied.exists() || fs::read_dir(copied).unwrap().count() == 0);
}

#[test]
fn commit_rechecks_account_availability_and_closed_periods() {
    let fixture = Fixture::new();
    let token = fixture.preview(&input(&[])).unwrap();
    {
        let connection = fixture.database.connection.lock().unwrap();
        connection.execute("UPDATE book_accounts SET is_active = 0 WHERE book_id = ?1 AND account_id = 'account-cash'", [BUSINESS_BOOK_ID]).unwrap();
    }
    assert!(fixture
        .store
        .commit_for_token(BUSINESS_BOOK_ID, &token, &fixture.roots)
        .is_err());
    assert_eq!(fixture.count("journal_entries"), 0);
    {
        let mut connection = fixture.database.connection.lock().unwrap();
        connection.execute("UPDATE book_accounts SET is_active = 1 WHERE book_id = ?1 AND account_id = 'account-cash'", [BUSINESS_BOOK_ID]).unwrap();
        period_repository::set_closed(&mut connection, BUSINESS_BOOK_ID, 2026, true).unwrap();
    }
    assert!(fixture
        .store
        .commit_for_token(BUSINESS_BOOK_ID, &token, &fixture.roots)
        .is_err());
    assert_eq!(fixture.count("journal_entries"), 0);
}

#[test]
fn book_binding_questions_and_conflicting_source_ids_are_enforced_in_rust() {
    let fixture = Fixture::new();
    let token = fixture.preview(&input(&[])).unwrap();
    assert!(fixture
        .store
        .commit_for_token(MISCELLANEOUS_BOOK_ID, &token, &fixture.roots)
        .is_err());
    let mut uncertain = input(&[]);
    uncertain["entries"][0]["questions"] = json!(["Which payment account?"]);
    let uncertain_token = fixture.preview(&uncertain).unwrap();
    assert!(fixture
        .store
        .commit_for_token(BUSINESS_BOOK_ID, &uncertain_token, &fixture.roots)
        .is_err());
    fixture
        .store
        .commit_for_token(BUSINESS_BOOK_ID, &token, &fixture.roots)
        .unwrap();
    let mut changed = input(&[]);
    changed["entries"][0]["description"] = json!("Conflicting source content");
    let conflict = fixture.preview(&changed).and_then(|next| {
        fixture
            .store
            .commit_for_token(BUSINESS_BOOK_ID, &next, &fixture.roots)
            .map(|_| ())
            .map_err(|error| error.to_string())
    });
    assert!(conflict.is_err());
    assert_eq!(fixture.count("journal_entries"), 1);
    let connection = fixture.database.connection.lock().unwrap();
    let saved: String = connection
        .query_row(
            "SELECT description FROM journal_entries WHERE book_id = ?1",
            params![BUSINESS_BOOK_ID],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(saved, "Safety invoice");
}

#[cfg(unix)]
#[test]
fn symlinks_cannot_escape_an_allowed_folder() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new();
    let outside = fixture.directory.path().join("outside.pdf");
    fs::write(&outside, b"%PDF-1.7\nOutside\n%%EOF\n").unwrap();
    let link = fixture.directory.path().join("invoices").join("link.pdf");
    symlink(&outside, &link).unwrap();
    assert!(fixture
        .preview(&input(&[link.to_string_lossy().into_owned()]))
        .is_err());
}
