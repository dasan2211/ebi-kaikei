use crate::error::{AppError, AppResult};
use serde::Serialize;
use std::{path::Path, process::Command};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseInfo {
    pub path: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub test_profile: Option<String>,
    pub pending_path: Option<String>,
    pub location_error: Option<String>,
}

pub fn database_info(path: &Path) -> AppResult<DatabaseInfo> {
    let metadata = std::fs::metadata(path)?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| AppError::Validation("データベースファイル名を取得できません".into()))?;

    Ok(DatabaseInfo {
        path: display_path(path),
        file_name: file_name.to_owned(),
        size_bytes: metadata.len(),
        test_profile: None,
        pending_path: None,
        location_error: None,
    })
}

/// Keep canonical paths for filesystem operations while hiding the Windows
/// verbatim-path marker from users of the desktop UI.
pub fn display_path(path: &Path) -> String {
    let value = path.to_string_lossy();
    if let Some(unc_path) = value.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc_path}");
    }
    if let Some(path) = value.strip_prefix(r"\\?\") {
        let bytes = path.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == 0x5c
        {
            return path.to_owned();
        }
    }
    value.into_owned()
}

pub fn reveal_database_file(path: &Path) -> AppResult<()> {
    std::fs::metadata(path)?;

    #[cfg(target_os = "windows")]
    {
        Command::new("explorer.exe")
            .arg(format!("/select,{}", display_path(path)))
            .spawn()?;
    }

    #[cfg(target_os = "linux")]
    {
        let directory = path
            .parent()
            .ok_or_else(|| AppError::Validation("データベースの保存先を取得できません".into()))?;
        Command::new("xdg-open").arg(directory).spawn()?;
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        return Err(AppError::Validation(
            "このOSではデータベースファイルを表示できません".into(),
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{database_info, display_path};
    use std::path::Path;

    #[test]
    fn windows_verbatim_drive_paths_are_readable() {
        assert_eq!(
            display_path(Path::new(r"\\?\C:\Users\user\accounting.sqlite")),
            r"C:\Users\user\accounting.sqlite"
        );
    }

    #[test]
    fn windows_verbatim_unc_paths_are_readable() {
        assert_eq!(
            display_path(Path::new(r"\\?\UNC\server\share\accounting.sqlite")),
            r"\\server\share\accounting.sqlite"
        );
    }

    #[test]
    fn database_info_returns_the_file_path_and_size() {
        let directory = tempfile::tempdir().expect("一時ディレクトリを作成");
        let path = directory.path().join("accounting.sqlite");
        std::fs::write(&path, b"ebi-kaikei").expect("テストファイルを作成");

        let info = database_info(&path).expect("データベース情報を取得");

        assert_eq!(info.file_name, "accounting.sqlite");
        assert_eq!(info.size_bytes, 10);
        assert!(info.path.ends_with("accounting.sqlite"));
    }
}
