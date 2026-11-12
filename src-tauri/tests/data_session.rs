use ebi_kaikei_lib::{
    application::session::{Session, SessionOptions},
    error::AppError,
};
use std::{
    ffi::OsString,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::tempdir;

const CHILD_ROOT: &str = "EBI_KAIKEI_SESSION_CHILD_ROOT";
const CHILD_PROFILE: &str = "EBI_KAIKEI_SESSION_CHILD_PROFILE";
const CHILD_READY_FILE: &str = "EBI_KAIKEI_SESSION_READY_FILE";

fn options(arguments: &[&str]) -> Result<SessionOptions, AppError> {
    SessionOptions::parse_args(arguments.iter().map(OsString::from))
}

struct ChildGuard {
    child: Option<Child>,
}

impl ChildGuard {
    fn is_running(&mut self) -> bool {
        self.child
            .as_mut()
            .expect("child guard is armed")
            .try_wait()
            .expect("check child status")
            .is_none()
    }

    fn stop(mut self) {
        let mut child = self.child.take().expect("child guard is armed");
        child.kill().expect("terminate lock holder");
        let status = child.wait().expect("wait for lock holder termination");
        assert!(
            !status.success(),
            "child should be terminated by the parent"
        );
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let already_exited = child.try_wait().ok().flatten().is_some();
            if !already_exited {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

fn spawn_lock_holder(root: &std::path::Path, profile: &str) -> ChildGuard {
    let ready_file = root.join(format!("lock-ready-{profile}"));
    let child = Command::new(std::env::current_exe().expect("test executable path"))
        .args(["--exact", "child_process_lock_holder", "--nocapture"])
        .env(CHILD_ROOT, root)
        .env(CHILD_PROFILE, profile)
        .env(CHILD_READY_FILE, &ready_file)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("child test process starts");
    let mut child = ChildGuard { child: Some(child) };
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready_file.is_file() {
        assert!(
            child.is_running(),
            "child test process exited before acquiring its lock"
        );
        assert!(
            Instant::now() < deadline,
            "child did not acquire its lock in time"
        );
        thread::sleep(Duration::from_millis(10));
    }
    child
}

#[test]
fn child_process_lock_holder() {
    let (Some(root), Some(profile), Some(ready_file)) = (
        std::env::var_os(CHILD_ROOT),
        std::env::var_os(CHILD_PROFILE),
        std::env::var_os(CHILD_READY_FILE),
    ) else {
        return;
    };
    let options = SessionOptions::parse_args([OsString::from("--test-profile"), profile])
        .expect("child profile is valid");
    let session = Session::acquire(root.as_ref(), &options).expect("child acquires session lock");
    std::fs::write(ready_file, b"ready").expect("write lock-ready signal");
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
    assert_eq!(
        session.database_path(),
        app_data
            .path()
            .canonicalize()
            .unwrap()
            .join("accounting.sqlite")
    );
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
        app_data
            .path()
            .join("test-profiles/smoke_01")
            .canonicalize()
            .unwrap()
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
        custom_root
            .path()
            .join("test-profiles/smoke")
            .canonicalize()
            .unwrap()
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
        &["--test-profile=manual"],
        &["--test-data-root=C:\\temp"],
        &["--test-profile", "--framework-argument"],
        &["--test-profile", "profile", "--test-profile", "other"],
        &["--test-data-root"],
        &["--test-data-root", "C:\\temp"],
    ];

    for case in cases {
        assert!(
            options(case).is_err(),
            "arguments should be rejected: {case:?}"
        );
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
fn unrelated_framework_arguments_remain_available_to_the_app() {
    assert!(options(&["--framework-option", "value"]).is_ok());
}

#[test]
fn same_profile_is_rejected_across_processes_and_another_profile_can_run() {
    let app_data = tempdir().expect("app data directory");
    let first = spawn_lock_holder(app_data.path(), "one");
    let same = options(&["--test-profile", "one"]).unwrap();
    let different = options(&["--test-profile", "two"]).unwrap();

    let conflict = Session::acquire(app_data.path(), &same)
        .err()
        .expect("same profile must not be opened by another process")
        .to_string();
    assert!(conflict.contains("別の EBI Kaikei プロセス"));
    assert!(conflict.contains("another EBI Kaikei process"));
    let independent = Session::acquire(app_data.path(), &different)
        .expect("different profile should have an independent lock");
    drop(independent);
    first.stop();
}

#[test]
fn process_termination_releases_session_lock() {
    let app_data = tempdir().expect("app data directory");
    let child = spawn_lock_holder(app_data.path(), "restart");

    child.stop();

    let options = options(&["--test-profile", "restart"]).unwrap();
    let restarted = Session::acquire(app_data.path(), &options)
        .expect("lock is released when the owning process exits");
    assert!(restarted
        .database_path()
        .starts_with(app_data.path().canonicalize().unwrap()));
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
    assert!(
        lock_path.is_file(),
        "the persistent lockfile must not be removed"
    );
}

#[test]
fn profile_database_hard_link_to_normal_database_is_rejected_without_changing_data() {
    let app_data = tempdir().expect("app data directory");
    let production_database = app_data.path().join("accounting.sqlite");
    let marker = b"production database marker";
    std::fs::write(&production_database, marker).expect("write normal database marker");
    let profile_directory = app_data.path().join("test-profiles/manual");
    std::fs::create_dir_all(&profile_directory).expect("create profile directory");
    std::fs::hard_link(
        &production_database,
        profile_directory.join("accounting.sqlite"),
    )
    .expect("create a hard-linked profile database");
    let options = options(&["--test-profile", "manual"]).unwrap();

    let error = Session::acquire(app_data.path(), &options)
        .err()
        .expect("hard-linked production data must be rejected")
        .to_string();

    assert!(error.contains("隔離"));
    assert_eq!(std::fs::read(production_database).unwrap(), marker);
}

#[cfg(unix)]
#[test]
fn profile_database_symlink_to_normal_database_is_rejected_without_changing_data() {
    use std::os::unix::fs::symlink;

    let app_data = tempdir().expect("app data directory");
    let production_database = app_data.path().join("accounting.sqlite");
    let marker = b"production database marker";
    std::fs::write(&production_database, marker).expect("write normal database marker");
    let profile_directory = app_data.path().join("test-profiles/manual");
    std::fs::create_dir_all(&profile_directory).expect("create profile directory");
    symlink(
        &production_database,
        profile_directory.join("accounting.sqlite"),
    )
    .expect("symlink profile database to normal database");
    let options = options(&["--test-profile", "manual"]).unwrap();

    let error = Session::acquire(app_data.path(), &options)
        .err()
        .expect("symlinked production data must be rejected")
        .to_string();

    assert!(error.contains("隔離"));
    assert_eq!(std::fs::read(production_database).unwrap(), marker);
}

#[cfg(windows)]
#[test]
fn profile_database_symlink_to_normal_database_is_rejected_without_changing_data() {
    use std::{io::ErrorKind, os::windows::fs::symlink_file};

    let app_data = tempdir().expect("app data directory");
    let production_database = app_data.path().join("accounting.sqlite");
    let marker = b"production database marker";
    std::fs::write(&production_database, marker).expect("write normal database marker");
    let profile_directory = app_data.path().join("test-profiles/manual");
    std::fs::create_dir_all(&profile_directory).expect("create profile directory");
    match symlink_file(
        &production_database,
        profile_directory.join("accounting.sqlite"),
    ) {
        Ok(()) => {}
        Err(error)
            if error.kind() == ErrorKind::PermissionDenied
                || error.raw_os_error() == Some(1314) =>
        {
            return;
        }
        Err(error) => panic!("create database symlink: {error}"),
    }
    let options = options(&["--test-profile", "manual"]).unwrap();

    let error = Session::acquire(app_data.path(), &options)
        .err()
        .expect("symlinked production data must be rejected")
        .to_string();

    assert!(error.contains("隔離"));
    assert_eq!(std::fs::read(production_database).unwrap(), marker);
}

#[test]
fn profile_lock_hard_link_to_normal_database_is_rejected() {
    let app_data = tempdir().expect("app data directory");
    let production_database = app_data.path().join("accounting.sqlite");
    std::fs::write(&production_database, b"production database marker")
        .expect("write normal database marker");
    let profile_directory = app_data.path().join("test-profiles/manual");
    std::fs::create_dir_all(&profile_directory).expect("create profile directory");
    std::fs::hard_link(
        &production_database,
        profile_directory.join("accounting.lock"),
    )
    .expect("create a hard-linked profile lock");
    let options = options(&["--test-profile", "manual"]).unwrap();

    let error = Session::acquire(app_data.path(), &options)
        .err()
        .expect("hard-linked production data must not be locked as a session file")
        .to_string();

    assert!(error.contains("隔離"));
    assert_eq!(
        std::fs::read(production_database).unwrap(),
        b"production database marker"
    );
}

#[test]
fn profile_webview_storage_is_created_inside_its_profile() {
    let app_data = tempdir().expect("app data directory");
    let options = options(&["--test-profile", "manual"]).unwrap();
    let session = Session::acquire(app_data.path(), &options).expect("profile session");

    let webview_directory = session
        .webview_directory("main")
        .expect("isolated WebView directory");

    assert!(webview_directory.starts_with(session.directory()));
    assert_eq!(webview_directory, session.directory().join("webview/main"));
    assert!(!webview_directory.starts_with(app_data.path().join("webview")));
}

#[cfg(unix)]
#[test]
fn profile_webview_storage_symlink_to_normal_data_is_rejected() {
    use std::os::unix::fs::symlink;

    let app_data = tempdir().expect("app data directory");
    let normal_webview = app_data.path().join("normal-webview");
    std::fs::create_dir_all(&normal_webview).expect("create normal WebView directory");
    std::fs::write(normal_webview.join("local-storage-marker"), b"normal prefs")
        .expect("write normal WebView marker");
    let options = options(&["--test-profile", "manual"]).unwrap();
    let session = Session::acquire(app_data.path(), &options).expect("profile session");
    symlink(&normal_webview, session.directory().join("webview"))
        .expect("link profile WebView storage to normal data");

    let error = session
        .webview_directory("main")
        .map(|_| ())
        .expect_err("profile storage symlink must be rejected")
        .to_string();

    assert!(error.contains("隔離"));
    assert_eq!(
        std::fs::read(normal_webview.join("local-storage-marker")).unwrap(),
        b"normal prefs"
    );
}

#[test]
fn database_relocation_can_be_scheduled_without_moving_open_data() {
    let app_data = tempdir().expect("app data directory");
    let destination = tempdir().expect("selected data directory");
    let options = options(&[]).unwrap();
    let session = Session::acquire(app_data.path(), &options).unwrap();
    let original_database_path = session.database_path();

    let pending = session
        .schedule_relocation(destination.path())
        .expect("schedule the selected directory for next startup");

    assert_eq!(pending, destination.path().canonicalize().unwrap());
    assert_eq!(
        session.pending_relocation().as_deref(),
        Some(pending.as_path())
    );
    assert_eq!(session.database_path(), original_database_path);
    assert!(!destination.path().join("accounting.sqlite").exists());
}

#[test]
fn database_relocation_refuses_the_current_directory_and_occupied_targets() {
    let app_data = tempdir().expect("app data directory");
    let occupied = tempdir().expect("occupied destination");
    std::fs::write(occupied.path().join("keep.txt"), b"unrelated user data")
        .expect("create unrelated destination file");
    let session = Session::acquire(app_data.path(), &options(&[]).unwrap()).unwrap();

    assert!(session.schedule_relocation(session.directory()).is_err());
    assert!(session.schedule_relocation(occupied.path()).is_err());
    assert_eq!(
        std::fs::read(occupied.path().join("keep.txt")).unwrap(),
        b"unrelated user data"
    );
    assert!(session.pending_relocation().is_none());
}

#[cfg(windows)]
#[test]
fn profile_webview_storage_symlink_to_normal_data_is_rejected() {
    use std::{io::ErrorKind, os::windows::fs::symlink_dir};

    let app_data = tempdir().expect("app data directory");
    let normal_webview = app_data.path().join("normal-webview");
    std::fs::create_dir_all(&normal_webview).expect("create normal WebView directory");
    std::fs::write(normal_webview.join("local-storage-marker"), b"normal prefs")
        .expect("write normal WebView marker");
    let options = options(&["--test-profile", "manual"]).unwrap();
    let session = Session::acquire(app_data.path(), &options).expect("profile session");
    match symlink_dir(&normal_webview, session.directory().join("webview")) {
        Ok(()) => {}
        Err(error)
            if error.kind() == ErrorKind::PermissionDenied
                || error.raw_os_error() == Some(1314) =>
        {
            return;
        }
        Err(error) => panic!("create test symlink: {error}"),
    }

    let error = session
        .webview_directory("main")
        .expect_err("profile storage symlink must be rejected")
        .to_string();

    assert!(error.contains("隔離"));
    assert_eq!(
        std::fs::read(normal_webview.join("local-storage-marker")).unwrap(),
        b"normal prefs"
    );
}
