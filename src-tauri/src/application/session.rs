use crate::error::{AppError, AppResult};
use std::{
    ffi::{OsStr, OsString},
    fs::{self, File, Metadata, OpenOptions},
    path::{Path, PathBuf},
};

const PROFILE_DIRECTORY: &str = "test-profiles";
const DATABASE_FILE: &str = "accounting.sqlite";
const LOCK_FILE: &str = "accounting.lock";

#[derive(Debug, Clone, Default)]
pub struct SessionOptions {
    test_profile: Option<String>,
    test_data_root: Option<PathBuf>,
}

impl SessionOptions {
    /// Parse application arguments (without the executable name).
    /// Unknown arguments are left to the application framework.
    pub fn parse_args(args: impl IntoIterator<Item = OsString>) -> AppResult<Self> {
        let mut args = args.into_iter();
        let mut test_profile = None;
        let mut test_data_root = None;

        while let Some(argument) = args.next() {
            if argument == OsStr::new("--test-profile") {
                if test_profile.is_some() {
                    return Err(profile_arguments_error());
                }
                let Some(value) = args.next() else {
                    return Err(profile_arguments_error());
                };
                let Some(profile) = value.to_str() else {
                    return Err(profile_arguments_error());
                };
                if profile.starts_with("--")
                    || profile.is_empty()
                    || profile.len() > 64
                    || !profile
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
                {
                    return Err(profile_arguments_error());
                }
                test_profile = Some(profile.to_owned());
            } else if argument == OsStr::new("--test-data-root") {
                if test_data_root.is_some() {
                    return Err(profile_arguments_error());
                }
                let Some(value) = args.next() else {
                    return Err(profile_arguments_error());
                };
                let path = PathBuf::from(value);
                if !path.is_absolute() {
                    return Err(profile_arguments_error());
                }
                test_data_root = Some(path);
            } else if argument.to_str().is_some_and(|value| {
                value.starts_with("--test-profile") || value.starts_with("--test-data-root")
            }) {
                // Reject misspelled/equals-style forms explicitly. Silently
                // ignoring a test option could otherwise open production data.
                return Err(profile_arguments_error());
            }
        }

        if test_data_root.is_some() && test_profile.is_none() {
            return Err(profile_arguments_error());
        }

        Ok(Self {
            test_profile,
            test_data_root,
        })
    }
}

/// Owns the process-wide data-directory lock for the complete app lifetime.
/// The lock file is intentionally persistent: deleting a lock file can allow
/// another process to lock a different inode at the same path.
pub struct Session {
    directory: PathBuf,
    database_path: PathBuf,
    test_profile: Option<String>,
    _lock_file: File,
}

impl Session {
    /// Resolve and lock the selected data directory before opening SQLite or
    /// running any database recovery.
    pub fn acquire(normal_app_data: &Path, options: &SessionOptions) -> AppResult<Self> {
        let root = options.test_data_root.as_deref().unwrap_or(normal_app_data);
        let (create_root_ja, create_root_en) = if options.test_profile.is_some() {
            (
                "テスト用データ保存先を作成できません。指定した保存先とアクセス権を確認してください。",
                "Could not create the test data directory. Check the selected directory and permissions.",
            )
        } else {
            (
                "データ保存先を作成できません。保存先とアクセス権を確認してください。",
                "Could not create the data directory. Check the directory and permissions.",
            )
        };
        fs::create_dir_all(root)
            .map_err(|error| session_io_error(create_root_ja, create_root_en, error))?;
        let canonical_root = fs::canonicalize(root).map_err(|error| {
            session_io_error(
                "データ保存先を確定できません。保存先とアクセス権を確認してください。",
                "Could not resolve the data directory. Check the directory and permissions.",
                error,
            )
        })?;

        let directory = match options.test_profile.as_deref() {
            Some(profile) => {
                let expected_profiles_root = canonical_root.join(PROFILE_DIRECTORY);
                fs::create_dir_all(&expected_profiles_root).map_err(|error| {
                    session_io_error(
                        "テスト用データ保存先を作成できません。保存先とアクセス権を確認してください。",
                        "Could not create the test data directory. Check the selected directory and permissions.",
                        error,
                    )
                })?;
                let profiles_root = fs::canonicalize(&expected_profiles_root).map_err(|error| {
                    session_io_error(
                        "テスト用データ保存先を確定できません。保存先とアクセス権を確認してください。",
                        "Could not resolve the test data directory. Check the directory and permissions.",
                        error,
                    )
                })?;
                if profiles_root != expected_profiles_root {
                    return Err(profile_path_error());
                }

                let expected_directory = profiles_root.join(profile);
                fs::create_dir_all(&expected_directory).map_err(|error| {
                    session_io_error(
                        "テスト用プロファイルを作成できません。保存先とアクセス権を確認してください。",
                        "Could not create the test profile. Check the selected directory and permissions.",
                        error,
                    )
                })?;
                let directory = fs::canonicalize(&expected_directory).map_err(|error| {
                    session_io_error(
                        "テスト用プロファイルを確定できません。保存先とアクセス権を確認してください。",
                        "Could not resolve the test profile. Check the selected directory and permissions.",
                        error,
                    )
                })?;
                if directory.parent() != Some(profiles_root.as_path())
                    || directory.file_name() != Some(OsStr::new(profile))
                {
                    return Err(profile_path_error());
                }
                directory
            }
            None => canonical_root,
        };

        let lock_path = directory.join(LOCK_FILE);
        validate_private_file(&lock_path, &directory, LOCK_FILE)?;
        let lock_file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|error| {
                session_io_error(
                    "データ保存先を使用できません。別のアプリが使用中でないか、保存先とアクセス権を確認してください。",
                    "Could not open the data-directory lock. Check whether another app is using it and verify the directory permissions.",
                    error,
                )
            })?;

        validate_open_file(&lock_file, &lock_path, &directory, LOCK_FILE)?;

        match lock_file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(AppError::Validation(
                    "このデータ保存先は別の EBI Kaikei プロセスが使用中です。先にもう一方を終了するか、別のテストプロファイルを指定してください。 / This data directory is already in use by another EBI Kaikei process. Close the other process first or select a different test profile.".into(),
                ));
            }
            Err(std::fs::TryLockError::Error(error)) => {
                return Err(session_io_error(
                    "データ保存先をロックできません。アクセス権と保存先の状態を確認してください。",
                    "Could not lock the data directory. Check the directory permissions and storage status.",
                    error,
                ));
            }
        }

        let database_path = directory.join(DATABASE_FILE);
        validate_private_file(&database_path, &directory, DATABASE_FILE)?;
        Ok(Self {
            directory,
            database_path,
            test_profile: options.test_profile.clone(),
            _lock_file: lock_file,
        })
    }

    pub fn database_path(&self) -> PathBuf {
        self.database_path.clone()
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn test_profile(&self) -> Option<&str> {
        self.test_profile.as_deref()
    }

    /// Create and validate an isolated per-window WebView data directory.
    pub fn webview_directory(&self, label: &str) -> AppResult<PathBuf> {
        if self.test_profile.is_none()
            || label.is_empty()
            || label.len() > 64
            || !label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        {
            return Err(profile_path_error());
        }

        let webview_root = ensure_private_directory(&self.directory, "webview")?;
        ensure_private_directory(&webview_root, label)
    }
}

fn ensure_private_directory(parent: &Path, name: &str) -> AppResult<PathBuf> {
    let expected_path = parent.join(name);
    match fs::symlink_metadata(&expected_path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err(profile_path_error());
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(session_io_error(
                "隔離されたWebView保存先を確認できません。保存先とアクセス権を確認してください。",
                "Could not inspect the isolated WebView directory. Check the data root and permissions.",
                error,
            ));
        }
    }

    fs::create_dir_all(&expected_path).map_err(|error| {
        session_io_error(
            "隔離されたWebView保存先を作成できません。保存先とアクセス権を確認してください。",
            "Could not create the isolated WebView directory. Check the data root and permissions.",
            error,
        )
    })?;
    let resolved_path = fs::canonicalize(&expected_path).map_err(|error| {
        session_io_error(
            "隔離されたWebView保存先を確定できません。保存先とアクセス権を確認してください。",
            "Could not resolve the isolated WebView directory. Check the data root and permissions.",
            error,
        )
    })?;
    if resolved_path != expected_path || resolved_path.parent() != Some(parent) {
        return Err(profile_path_error());
    }
    Ok(resolved_path)
}

fn validate_private_file(path: &Path, directory: &Path, file_name: &str) -> AppResult<()> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(session_io_error(
                "データ保存先のファイルを確認できません。保存先とアクセス権を確認してください。",
                "Could not inspect a data-directory file. Check the data root and permissions.",
                error,
            ));
        }
    };
    if metadata.file_type().is_symlink()
        || !metadata.is_file()
        || has_multiple_hard_links(path, &metadata)
    {
        return Err(profile_path_error());
    }

    let resolved_path = fs::canonicalize(path).map_err(|error| {
        session_io_error(
            "データ保存先のファイルを確定できません。保存先とアクセス権を確認してください。",
            "Could not resolve a data-directory file. Check the data root and permissions.",
            error,
        )
    })?;
    if resolved_path.parent() != Some(directory)
        || resolved_path.file_name() != Some(OsStr::new(file_name))
    {
        return Err(profile_path_error());
    }
    Ok(())
}

fn validate_open_file(
    file: &File,
    path: &Path,
    directory: &Path,
    file_name: &str,
) -> AppResult<()> {
    let metadata = file.metadata().map_err(|error| {
        session_io_error(
            "データ保存先のロックファイルを確認できません。保存先とアクセス権を確認してください。",
            "Could not inspect the data-directory lock file. Check the data root and permissions.",
            error,
        )
    })?;
    if !metadata.is_file() || has_multiple_hard_links(path, &metadata) {
        return Err(profile_path_error());
    }
    validate_private_file(path, directory, file_name)
}

#[cfg(unix)]
fn has_multiple_hard_links(_path: &Path, metadata: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    metadata.nlink() > 1
}

#[cfg(windows)]
fn has_multiple_hard_links(path: &Path, _metadata: &Metadata) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };

    let Ok(file) = File::open(path) else {
        return true;
    };
    // SAFETY: BY_HANDLE_FILE_INFORMATION is an output-only C struct, and the
    // valid handle remains owned by `file` for the duration of the call.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: `file.as_raw_handle()` is a live file handle and `info` is a
    // writable pointer to the API's required output structure.
    let result = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
    result == 0 || info.nNumberOfLinks != 1
}

#[cfg(not(any(unix, windows)))]
fn has_multiple_hard_links(_path: &Path, _metadata: &Metadata) -> bool {
    // This desktop app currently targets Windows and Linux. On a future
    // platform without a standard link-count API, fail closed for existing
    // database/lock files rather than risk sharing production data.
    true
}

fn profile_arguments_error() -> AppError {
    AppError::Validation(
        "テスト起動オプションが正しくありません。--test-profile NAME（英数字・_・-、1～64文字）を指定し、必要な場合だけ --test-data-root に絶対パスを指定してください。 / Invalid test startup options. Use --test-profile NAME (1–64 ASCII letters, digits, _ or -); --test-data-root requires an absolute path and a profile.".into(),
    )
}

fn profile_path_error() -> AppError {
    AppError::Validation(
        "テスト用プロファイルの保存先が隔離領域の外を指しています。別の保存先を指定してください。 / The test profile resolves outside its isolated directory. Choose another data root.".into(),
    )
}

fn session_io_error(japanese: &str, english: &str, error: std::io::Error) -> AppError {
    AppError::Validation(format!("{japanese} / {english} ({error})"))
}
