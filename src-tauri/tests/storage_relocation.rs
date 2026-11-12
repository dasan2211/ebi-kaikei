use ebi_kaikei_lib::{
    application::{
        automatic_backup,
        session::{Session, SessionOptions},
    },
    database::open_database,
};
use rusqlite::Connection;
use std::{fs, path::Path};
use tempfile::tempdir;

fn options() -> SessionOptions {
    SessionOptions::parse_args(std::iter::empty()).unwrap()
}

fn source_session(root: &Path) -> (Session, Connection) {
    let session = Session::acquire(root, &options()).unwrap();
    let connection = open_database(&session.database_path()).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE relocation_probe (value TEXT NOT NULL);
         INSERT INTO relocation_probe VALUES ('original');
         PRAGMA wal_checkpoint(TRUNCATE);
         INSERT INTO relocation_probe VALUES ('committed in WAL');",
        )
        .unwrap();
    (session, connection)
}

fn row_count(connection: &Connection) -> i64 {
    connection
        .query_row("SELECT count(*) FROM relocation_probe", [], |row| {
            row.get(0)
        })
        .unwrap()
}

#[test]
fn relocation_preserves_wal_managed_files_and_saved_default_backup_location() {
    let root = tempdir().unwrap();
    let destination = tempdir().unwrap();
    let (mut session, source) = source_session(root.path());
    let original_path = session.database_path();
    let source_directory = original_path.parent().unwrap();
    assert!(
        fs::metadata(original_path.with_file_name("accounting.sqlite-wal"))
            .unwrap()
            .len()
            > 0
    );
    fs::create_dir_all(source_directory.join("attachments")).unwrap();
    fs::write(
        source_directory.join("attachments/receipt.pdf"),
        b"receipt bytes",
    )
    .unwrap();
    fs::create_dir_all(source_directory.join("backups/snapshots")).unwrap();
    fs::write(
        source_directory.join("backups/snapshots/history.txt"),
        b"backup history",
    )
    .unwrap();
    let history_time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    fs::OpenOptions::new()
        .write(true)
        .open(source_directory.join("backups/snapshots/history.txt"))
        .unwrap()
        .set_modified(history_time)
        .unwrap();
    fs::write(
        source_directory.join("assistant-settings.json"),
        br#"{"model":"saved-model"}"#,
    )
    .unwrap();
    fs::write(
        source_directory.join("assistant-mcp-connection.json"),
        b"ephemeral secret",
    )
    .unwrap();
    fs::write(source_directory.join("unrelated.txt"), b"leave at source").unwrap();
    source.execute(
        "INSERT INTO app_settings (key, value, updated_at) VALUES ('automatic_backup_destination_directory', ?1, '2026-11-12T00:00:00Z')",
        [source_directory.join("backups").to_string_lossy().as_ref()],
    ).unwrap();
    session.schedule_relocation(destination.path()).unwrap();
    let relocated = session.apply_pending_relocation(&source).unwrap().unwrap();
    let target = destination.path().canonicalize().unwrap();
    assert_eq!(session.database_path(), target.join("accounting.sqlite"));
    assert_eq!(row_count(&relocated), 2);
    assert_eq!(row_count(&source), 2);
    assert_eq!(
        fs::read(target.join("attachments/receipt.pdf")).unwrap(),
        b"receipt bytes"
    );
    assert_eq!(
        fs::read(target.join("backups/snapshots/history.txt")).unwrap(),
        b"backup history"
    );
    assert_eq!(
        fs::metadata(target.join("backups/snapshots/history.txt"))
            .unwrap()
            .modified()
            .unwrap(),
        history_time
    );
    assert_eq!(
        fs::read(target.join("assistant-settings.json")).unwrap(),
        br#"{"model":"saved-model"}"#
    );
    assert!(!target.join("assistant-mcp-connection.json").exists());
    assert!(!target.join("unrelated.txt").exists());
    assert_eq!(
        Path::new(
            &automatic_backup::settings(&relocated, &session.database_path())
                .unwrap()
                .destination_directory
        ),
        target.join("backups")
    );
    // Both the original config root and selected data directory stay locked.
    assert!(Session::acquire(root.path(), &options()).is_err());
    assert!(Session::acquire(destination.path(), &options()).is_err());
    relocated
        .execute(
            "INSERT INTO relocation_probe VALUES ('new location only')",
            [],
        )
        .unwrap();
    assert_eq!(row_count(&source), 2);
    drop(relocated);
    drop(source);
    drop(session);
    let restarted = Session::acquire(root.path(), &options()).unwrap();
    assert_eq!(restarted.database_path(), target.join("accounting.sqlite"));
    assert_eq!(
        row_count(&open_database(&restarted.database_path()).unwrap()),
        3
    );
    assert_eq!(row_count(&Connection::open(original_path).unwrap()), 2);
}

#[test]
fn relocation_preserves_an_external_custom_backup_destination() {
    let root = tempdir().unwrap();
    let destination = tempdir().unwrap();
    let external = tempdir().unwrap();
    let (mut session, source) = source_session(root.path());
    let custom_path = external.path().canonicalize().unwrap();
    fs::write(custom_path.join("keep.txt"), b"external backup history").unwrap();
    source.execute(
        "INSERT INTO app_settings (key, value, updated_at) VALUES ('automatic_backup_destination_directory', ?1, '2026-11-12T00:00:00Z')",
        [custom_path.to_string_lossy().as_ref()],
    ).unwrap();
    session.schedule_relocation(destination.path()).unwrap();
    let relocated = session.apply_pending_relocation(&source).unwrap().unwrap();
    assert_eq!(
        Path::new(
            &automatic_backup::settings(&relocated, &session.database_path())
                .unwrap()
                .destination_directory
        ),
        custom_path
    );
    assert_eq!(
        fs::read(custom_path.join("keep.txt")).unwrap(),
        b"external backup history"
    );
}

#[test]
fn writes_after_scheduling_are_included_when_the_next_session_applies_the_move() {
    let root = tempdir().unwrap();
    let destination = tempdir().unwrap();
    let (session, source) = source_session(root.path());
    session.schedule_relocation(destination.path()).unwrap();
    source
        .execute(
            "INSERT INTO relocation_probe VALUES ('saved after scheduling')",
            [],
        )
        .unwrap();
    drop(source);
    drop(session);
    let mut next_session = Session::acquire(root.path(), &options()).unwrap();
    let source = open_database(&next_session.database_path()).unwrap();
    let relocated = next_session
        .apply_pending_relocation(&source)
        .unwrap()
        .unwrap();
    assert_eq!(row_count(&relocated), 3);
}

#[test]
fn occupied_or_locked_pending_target_keeps_source_authoritative() {
    let root = tempdir().unwrap();
    let destination = tempdir().unwrap();
    let (mut session, source) = source_session(root.path());
    let original_path = session.database_path();
    session.schedule_relocation(destination.path()).unwrap();
    let other_session = Session::acquire(destination.path(), &options()).unwrap();
    assert!(session.apply_pending_relocation(&source).is_err());
    drop(other_session);
    fs::write(
        destination.path().join("keep.txt"),
        b"unrelated target data",
    )
    .unwrap();
    assert!(session.apply_pending_relocation(&source).is_err());
    assert_eq!(session.database_path(), original_path);
    assert_eq!(row_count(&source), 2);
    assert_eq!(
        fs::read(destination.path().join("keep.txt")).unwrap(),
        b"unrelated target data"
    );
    assert!(!destination.path().join("accounting.sqlite").exists());
}

#[test]
fn config_publication_failure_rolls_back_only_newly_copied_files() {
    let root = tempdir().unwrap();
    let destination = tempdir().unwrap();
    let (mut session, source) = source_session(root.path());
    let original_path = session.database_path();
    fs::create_dir(root.path().join("attachments")).unwrap();
    fs::write(root.path().join("attachments/receipt.pdf"), b"keep receipt").unwrap();
    session.schedule_relocation(destination.path()).unwrap();
    let config_path = root.path().join("database-location.json");
    fs::remove_file(&config_path).unwrap();
    fs::create_dir(&config_path).unwrap();
    assert!(session.apply_pending_relocation(&source).is_err());
    assert_eq!(session.database_path(), original_path);
    assert_eq!(row_count(&source), 2);
    assert_eq!(
        fs::read(root.path().join("attachments/receipt.pdf")).unwrap(),
        b"keep receipt"
    );
    assert!(!destination.path().join("accounting.sqlite").exists());
    assert!(!destination.path().join("attachments").exists());
    assert!(config_path.is_dir());
}

#[test]
fn configured_missing_or_truncated_database_never_initializes_an_empty_replacement() {
    let root = tempdir().unwrap();
    let destination = tempdir().unwrap();
    let (mut session, source) = source_session(root.path());
    let original_path = session.database_path();
    session.schedule_relocation(destination.path()).unwrap();
    let relocated = session.apply_pending_relocation(&source).unwrap().unwrap();
    let active_path = session.database_path();
    drop(relocated);
    drop(source);
    drop(session);
    fs::remove_file(&active_path).unwrap();
    assert!(Session::acquire(root.path(), &options()).is_err());
    assert!(!active_path.exists());
    fs::write(&active_path, []).unwrap();
    assert!(Session::acquire(root.path(), &options()).is_err());
    assert_eq!(fs::metadata(&active_path).unwrap().len(), 0);
    fs::remove_file(&active_path).unwrap();
    let uninitialized = Connection::open(&active_path).unwrap();
    uninitialized
        .execute_batch("CREATE TABLE uninitialized_probe (value INTEGER);")
        .unwrap();
    drop(uninitialized);
    assert!(Session::acquire(root.path(), &options()).is_err());
    assert_eq!(row_count(&Connection::open(original_path).unwrap()), 2);
}

#[test]
fn relocation_settings_do_not_leak_into_test_profiles() {
    let root = tempdir().unwrap();
    let destination = tempdir().unwrap();
    let (mut session, source) = source_session(root.path());
    session.schedule_relocation(destination.path()).unwrap();
    let relocated = session.apply_pending_relocation(&source).unwrap().unwrap();
    let profile_options =
        SessionOptions::parse_args(["--test-profile".into(), "independent".into()]).unwrap();
    let profile = Session::acquire(root.path(), &profile_options).unwrap();
    assert_ne!(profile.database_path(), session.database_path());
    assert!(profile
        .database_path()
        .ends_with("test-profiles/independent/accounting.sqlite"));
    assert!(profile.pending_database_path().is_none());
    drop(relocated);
}

#[test]
fn pending_first_move_never_creates_a_replacement_for_a_lost_original_database() {
    let root = tempdir().unwrap();
    let destination = tempdir().unwrap();
    let (session, source) = source_session(root.path());
    let original_path = session.database_path();
    session.schedule_relocation(destination.path()).unwrap();
    drop(source);
    drop(session);
    fs::remove_file(&original_path).unwrap();
    assert!(Session::acquire(root.path(), &options()).is_err());
    assert!(!original_path.exists());
    assert!(!destination.path().join("accounting.sqlite").exists());
    fs::write(&original_path, []).unwrap();
    assert!(Session::acquire(root.path(), &options()).is_err());
    assert_eq!(fs::metadata(&original_path).unwrap().len(), 0);
    fs::remove_file(&original_path).unwrap();
    let uninitialized = Connection::open(&original_path).unwrap();
    uninitialized
        .execute_batch("CREATE TABLE uninitialized_probe (value INTEGER);")
        .unwrap();
    drop(uninitialized);
    assert!(Session::acquire(root.path(), &options()).is_err());
    assert!(!destination.path().join("accounting.sqlite").exists());
}

#[test]
fn linked_managed_files_abort_copy_without_modifying_source_or_external_file() {
    let root = tempdir().unwrap();
    let destination = tempdir().unwrap();
    let external = tempdir().unwrap();
    let (mut session, source) = source_session(root.path());
    let original_path = session.database_path();
    fs::write(external.path().join("keep.json"), b"external data").unwrap();
    fs::hard_link(
        external.path().join("keep.json"),
        root.path().join("assistant-settings.json"),
    )
    .unwrap();
    session.schedule_relocation(destination.path()).unwrap();
    assert!(session.apply_pending_relocation(&source).is_err());
    assert_eq!(session.database_path(), original_path);
    assert_eq!(row_count(&source), 2);
    assert_eq!(
        fs::read(external.path().join("keep.json")).unwrap(),
        b"external data"
    );
    assert!(!destination.path().join("accounting.sqlite").exists());
}
