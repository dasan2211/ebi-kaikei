use ebi_kaikei_lib::{application::session::{Session, SessionOptions}, error::AppError};
use std::{
    ffi::OsString,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};
use tempfile::tempdir;

const CHILD_ROOT: &str = "EBI_KAIKEI_SESSION_CHILD_ROOT";
const CHILD_PROFILE: &str = "EBI_KAIKEI_SESSION_CHILD_PROFILE";
const CHILD_READY: &str = "EBI_KAIKEI_SESSION_LOCK_READY";

fn options(arguments: &[&str]) -> Result<SessionOptions, AppError> {
    SessionOptions::parse_args(arguments.iter().map(OsString::from))
}

fn spawn_lock_holder(root: &std::path::Path, profile: &str) -> Child {
    let mut child = Command::new(std::env::current_exe().expect("test executable path"))
        .args(["--exact", "child_process_lock_holder", "--nocapture"])
        .env(CHILD_ROOT, root)
        .env(CHILD_PROFILE, profile)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("child test process starts");
    let mut line = String::new();
    let mut stdout = BufReader::new(child.stdout.take().expect("child stdout"));
    stdout.read_line(&mut line).expect("read lock-ready signal");
    assert_eq!(line.trim(), CHILD_READY, "child must acquire its lock");
    child
}

fn stop_lock_holder(mut child: Child) {
    child.kill().expect("terminate lock holder");
    let status = child.wait().expect("wait for lock holder termination");
    assert!(!status.success(), "child should be terminated by the parent");
}

#[test]
fn child_process_lock_holder() {
    let (Some(root), Some(profile)) = (std::env::var_os(CHILD_ROOT), std::env::var_os(CHILD_PROFILE)) else {
        return;
    };
    let options = SessionOptions::parse_args([
        OsString::from("--test-profile"),
        profile,
    ])
    .expect("child profile is valid");
    let session = Session::acquire(root.as_ref(), &options).expect("child acquires session lock");
    println!("{CHILD_READY}");
    use std::io::Write;
    std::io::stdout().flush().expect("flush ready signal");
    loop {
        thread::sleep(Duration::from_secs(60));
        std::hint::black_box(&session);
    }
}

#[test]
fn normal_session_uses_canonical_app_data_directory_without_touching_a_profile() {
    let app_data = tempdir().expect("app data directory");
    let options = options(&[]).expect("normal options");

    let session = Session::acquire(app_data.path(), &options).expect("normal session");

    assert_eq!(session.directory(), app_data.path().canonicalize().unwrap());
    assert_eq!(session.database_path(), app_data.path().join("accounting.sqlite"));
    assert_eq!(session.test_profile(), None);
    assert!(!app_data.path().join("test-profiles").exists());
}

#[test]
fn profile_session_uses_an_isolated_profile_directory() {
    let app_data = tempdir().expect("app data directory");
    let options = options(&["--test-profile", "smoke_01"]).expect("profile options");

    let session = Session::acquire(app_data.path(), &options).expect("profile session");

    assert_eq!(session.test_profile(), Some("smoke_01"));
    assert_eq!(
        session.directory(),
        app_data.path().join("test-profiles/smoke_01").canonicalize().unwrap()
    );
    assert_eq!(
        session.database_path(),
        session.directory().join("accounting.sqlite")
    );
    assert!(!app_data.path().join("accounting.sqlite").exists());
}

#[test]
fn custom_profile_data_root_is_always_nested_under_test_profiles() {
    let app_data = tempdir().expect("app data directory");
    let custom_root = tempdir().expect("custom profile data root");
    let root = custom_root.path().to_string_lossy().into_owned();
    let options = options(&["--test-profile", "smoke", "--test-data-root", &root])
        .expect("custom root options");

    let session = Session::acquire(app_data.path(), &options).expect("custom-root session");

    assert_eq!(
        session.directory(),
        custom_root.path().join("test-profiles/smoke").canonicalize().unwrap()
    );
    assert!(!app_data.path().join("accounting.sqlite").exists());
}

#[test]
fn profile_arguments_reject_missing_repeated_invalid_and_unpaired_values() {
    let cases: &[&[&str]] = &[
        &["--test-profile"],
        &["--test-profile", ""],
        &["--test-profile", "../production"],
        &["--test-profile", "profile with spaces"],
        &["--test-profile", "profile", "--test-profile", "other"],
        &["--test-data-root"],
        &["--test-data-root", "C:\\temp"],
    ];

    for case in cases {
        assert!(options(case).is_err(), "arguments should be rejected: {case:?}");
    }
    assert!(options(&["--test-profile", &"x".repeat(65)]).is_err());
    assert!(options(&["--test-profile", "profile", "--test-data-root", "relative"]).is_err());
    assert!(options(&[
        "--test-profile",
        "profile",
        "--test-data-root",
        "C:\\temp",
        "--test-data-root",
        "D:\\temp"
    ])
    .is_err());
}

#[test]
fn same_profile_is_rejected_across_processes_and_another_profile_can_run() {
    let app_data = tempdir().expect("app data directory");
    let first = spawn_lock_holder(app_data.path(), "one");
    let same = options(&["--test-profile", "one"]).unwrap();
    let different = options(&["--test-profile", "two"]).unwrap();

    assert!(Session::acquire(app_data.path(), &same).is_err());
    let independent = Session::acquire(app_data.path(), &different)
        .expect("different profile should have an independent lock");
    drop(independent);
    stop_lock_holder(first);
}

#[test]
fn process_termination_releases_session_lock() {
    let app_data = tempdir().expect("app data directory");
    let child = spawn_lock_holder(app_data.path(), "restart");

    stop_lock_holder(child);

    let options = options(&["--test-profile", "restart"]).unwrap();
    let restarted = Session::acquire(app_data.path(), &options)
        .expect("lock is released when the owning process exits");
    assert!(restarted.database_path().starts_with(app_data.path()));
}

#[test]
fn lock_file_is_persistent_after_session_release() {
    let app_data = tempdir().expect("app data directory");
    let options = options(&[]).unwrap();
    let lock_path;
    {
        let session = Session::acquire(app_data.path(), &options).unwrap();
        lock_path = session.directory().join("accounting.lock");
        assert!(lock_path.is_file());
    }
    assert!(lock_path.is_file(), "the persistent lockfile must not be removed");
}
