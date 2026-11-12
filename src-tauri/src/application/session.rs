use crate::error::{AppError, AppResult};
use std::{
    ffi::{OsStr, OsString},
    fs::{self, File, Metadata, OpenOptions},
    path::{Path, PathBuf},
    sync::Mutex,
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
    /// Stable application-data root that owns the profile lock, location
    /// pointer, and (for test profiles) isolated WebView storage.
    directory: PathBuf,
    database_path: PathBuf,
    test_profile: Option<String>,
    location_settings: Mutex<super::relocation::LocationSettings>,
    _lock_file: File,
    _data_lock_file: Option<File>,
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

        let lock_file = open_directory_lock(&directory)?;
        let location_settings = super::relocation::load_settings(&directory)?;
        let data_directory = match location_settings.active_directory.as_deref() {
            Some(configured) => super::relocation::canonical_directory(configured)?,
            None => directory.clone(),
        };
        let data_lock_file = if data_directory == directory {
            None
        } else {
            Some(open_directory_lock(&data_directory)?)
        };
        let database_path = data_directory.join(DATABASE_FILE);
        validate_private_file(&database_path, &data_directory, DATABASE_FILE)?;
        let requires_initialized_database =
            data_directory != directory || location_settings.pending_directory.is_some();
        let can_recover_missing_database = requires_initialized_database
            && super::backup::can_recover_missing_database(&database_path)?;
        if data_directory != directory && !database_path.is_file() && !can_recover_missing_database
        {
            return Err(AppError::Validation(
                "設定したデータベースの保存先を利用できません。元の場所へは切り替えず、データを変更していません。保存先を接続してから再起動するか、保存先の設定を修正してください。 / The configured database is unavailable. The app did not switch to an older database or modify data. Reconnect the selected location or repair the saved location setting before restarting.".into(),
            ));
        }
        if requires_initialized_database && !can_recover_missing_database {
            validate_initialized_database(&database_path)?;
        }
        Ok(Self {
            directory,
            database_path,
            test_profile: options.test_profile.clone(),
            location_settings: Mutex::new(location_settings),
            _lock_file: lock_file,
            _data_lock_file: data_lock_file,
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

    pub fn pending_database_path(&self) -> Option<PathBuf> {
        self.location_settings
            .lock()
            .ok()?
            .pending_directory
            .as_ref()
            .map(|directory| directory.join(DATABASE_FILE))
    }

    pub fn pending_relocation(&self) -> Option<PathBuf> {
        self.location_settings
            .lock()
            .ok()?
            .pending_directory
            .clone()
    }

    pub fn location_error(&self) -> Option<String> {
        self.location_settings.lock().ok()?.location_error.clone()
    }

    pub fn database_location_status(&self) -> (Option<String>, Option<String>) {
        self.location_settings
            .lock()
            .map(|settings| {
                (
                    settings.pending_directory.as_ref().map(|directory| {
                        super::storage::display_path(&directory.join(DATABASE_FILE))
                    }),
                    settings.location_error.clone(),
                )
            })
            .unwrap_or((None, None))
    }

    /// Validate a configured or pending source after interrupted restore
    /// recovery has had a chance to repair it, but before normal migrations run.
    pub fn validate_database_after_recovery(
        &self,
        connection: &rusqlite::Connection,
    ) -> AppResult<()> {
        let settings = self.location_settings.lock().map_err(|_| AppError::State)?;
        if settings.active_directory.is_some() || settings.pending_directory.is_some() {
            validate_initialized_connection(connection)?;
        }
        Ok(())
    }

    pub fn schedule_relocation(&self, destination: &Path) -> AppResult<PathBuf> {
        let destination = super::relocation::canonical_directory(destination)?;
        let current = self
            .database_path
            .parent()
            .expect("database path always has a directory");
        if destination == current
            || destination.starts_with(current)
            || current.starts_with(&destination)
            || destination == self.directory
            || destination.starts_with(&self.directory)
            || self.directory.starts_with(&destination)
        {
            return Err(AppError::Validation(
                "データベースの現在の保存先と重なるフォルダーは選択できません。 / Select a folder separate from the current database location.".into(),
            ));
        }

        super::relocation::require_empty_destination(&destination)?;
        let destination_lock = open_directory_lock(&destination)?;
        super::relocation::require_empty_locked_destination(&destination)?;
        super::relocation::mark_location(&destination)?;
        super::relocation::sync_directory(&destination)?;

        let mut settings = self.location_settings.lock().map_err(|_| AppError::State)?;
        let previous = settings.clone();
        settings.pending_directory = Some(destination.clone());
        settings.location_error = None;
        if let Err(error) = super::relocation::save_settings(&self.directory, &settings) {
            *settings = previous;
            drop(destination_lock);
            return Err(error);
        }
        Ok(destination)
    }

    pub fn cancel_relocation(&self) -> AppResult<()> {
        let mut settings = self.location_settings.lock().map_err(|_| AppError::State)?;
        let previous = settings.clone();
        settings.pending_directory = None;
        settings.location_error = None;
        if let Err(error) = super::relocation::save_settings(&self.directory, &settings) {
            *settings = previous;
            return Err(error);
        }
        Ok(())
    }

    /// Apply a selected destination after recovery has made the source
    /// database and managed attachment directory consistent at startup.
    pub fn apply_pending_relocation(
        &mut self,
        source: &rusqlite::Connection,
    ) -> AppResult<Option<rusqlite::Connection>> {
        let settings = self
            .location_settings
            .lock()
            .map_err(|_| AppError::State)?
            .clone();
        let Some(pending_directory) = settings.pending_directory.as_deref() else {
            return Ok(None);
        };
        let destination = super::relocation::canonical_directory(pending_directory)?;
        let current = self.database_path.parent().expect("database directory");
        if destination == current
            || destination.starts_with(current)
            || current.starts_with(&destination)
            || destination == self.directory
            || destination.starts_with(&self.directory)
            || self.directory.starts_with(&destination)
        {
            return Err(AppError::Validation(
                "保存先が現在の場所と重なるため、データを移動できません。 / The selected folder overlaps the current location, so the data could not be moved.".into(),
            ));
        }
        super::relocation::require_empty_destination(&destination)?;
        let destination_lock = open_directory_lock(&destination)?;
        super::relocation::require_empty_locked_destination(&destination)?;
        let new_connection = super::relocation::copy_database(
            source,
            &self.database_path,
            &destination,
            &self.directory,
            settings,
        )?;
        self.database_path = destination.join(DATABASE_FILE);
        self._data_lock_file = Some(destination_lock);
        let mut current_settings = self.location_settings.lock().map_err(|_| AppError::State)?;
        current_settings.active_directory = Some(destination);
        current_settings.pending_directory = None;
        current_settings.location_error = None;
        Ok(Some(new_connection))
    }

    pub fn record_relocation_error(&self, error: &str) {
        if let Ok(mut settings) = self.location_settings.lock() {
            settings.location_error = Some(error.to_owned());
            let _ = super::relocation::save_settings(&self.directory, &settings);
        }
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

fn open_directory_lock(directory: &Path) -> AppResult<File> {
    let lock_path = directory.join(LOCK_FILE);
    validate_private_file(&lock_path, directory, LOCK_FILE)?;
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
    validate_open_file(&lock_file, &lock_path, directory, LOCK_FILE)?;
    match lock_file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            return Err(AppError::Validation(
                "このデータ保存先は別の EBI Kaikei プロセスが使用中です。先にもう一方を終了するか、別の保存先を選択してください。 / This data directory is already in use by another EBI Kaikei process. Close the other process first or choose a different location.".into(),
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
    Ok(lock_file)
}

fn validate_initialized_database(path: &Path) -> AppResult<()> {
    use rusqlite::{Connection, OpenFlags};

    let invalid = || {
        AppError::Validation(
            "設定した保存先に初期化済みのEBI Kaikeiデータベースがありません。選択した保存先を確認してください。データを変更していません。 / The selected location does not contain an initialized EBI Kaikei database. Check the selected folder; no data was changed.".into(),
        )
    };
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(|_| invalid())?;
    validate_initialized_connection(&connection)
}

fn validate_initialized_connection(connection: &rusqlite::Connection) -> AppResult<()> {
    let invalid = || {
        AppError::Validation(
            "設定した保存先に初期化済みのEBI Kaikeiデータベースがありません。選択した保存先を確認してください。データを変更していません。 / The selected location does not contain an initialized EBI Kaikei database. Check the selected folder; no data was changed.".into(),
        )
    };
    let version: i64 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|_| invalid())?;
    if !(1..=crate::database::LATEST_SCHEMA_VERSION).contains(&version) {
        return Err(invalid());
    }
    let required_tables: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('accounts', 'journal_entries', 'app_settings')",
            [],
            |row| row.get(0),
        )
        .map_err(|_| invalid())?;
    if required_tables != 3 {
        return Err(invalid());
    }
    Ok(())
}

pub(super) fn validate_private_file(
    path: &Path,
    directory: &Path,
    file_name: &str,
) -> AppResult<()> {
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
    if !metadata.is_file() || has_multiple_hard_links_for_handle(file, &metadata) {
        return Err(profile_path_error());
    }
    let path_metadata = fs::symlink_metadata(path).map_err(|error| {
        session_io_error(
            "データ保存先のロックファイルを確認できません。保存先とアクセス権を確認してください。",
            "Could not inspect the data-directory lock file. Check the data root and permissions.",
            error,
        )
    })?;
    if path_metadata.file_type().is_symlink()
        || is_reparse_point(&path_metadata)
        || !path_metadata.is_file()
    {
        return Err(profile_path_error());
    }
    let resolved_path = fs::canonicalize(path).map_err(|error| {
        session_io_error(
            "データ保存先のロックファイルを確定できません。保存先とアクセス権を確認してください。",
            "Could not resolve the data-directory lock file. Check the data root and permissions.",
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

pub(super) fn is_file_link(path: &Path, metadata: &Metadata) -> bool {
    metadata.file_type().is_symlink()
        || is_reparse_point(metadata)
        || has_multiple_hard_links(path, metadata)
}

pub(super) fn is_directory_link(_path: &Path, metadata: &Metadata) -> bool {
    metadata.file_type().is_symlink() || is_reparse_point(metadata)
}

#[cfg(windows)]
fn is_reparse_point(metadata: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_metadata: &Metadata) -> bool {
    false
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

#[cfg(unix)]
fn has_multiple_hard_links_for_handle(file: &File, _metadata: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    file.metadata()
        .map_or(true, |metadata| metadata.nlink() > 1)
}

#[cfg(windows)]
fn has_multiple_hard_links_for_handle(file: &File, _metadata: &Metadata) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };

    // SAFETY: BY_HANDLE_FILE_INFORMATION is an output-only C struct, and the
    // valid handle remains owned by `file` for the duration of the call.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: `file.as_raw_handle()` is a live handle with the access granted
    // by the existing lock-file open, and `info` is a writable output buffer.
    let result = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
    result == 0 || info.nNumberOfLinks != 1
}

#[cfg(not(any(unix, windows)))]
fn has_multiple_hard_links_for_handle(_file: &File, _metadata: &Metadata) -> bool {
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
