use crate::error::{AppError, AppResult};
use rusqlite::Connection;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
mod connection_gate;
mod legacy;

pub use connection_gate::{ConnectionGateError, RestoreGuard, SharedConnection};

const BASELINE_MIGRATION: &str = include_str!("migrations/0001_init.sql");
pub const LATEST_SCHEMA_VERSION: i64 = 19;

#[derive(Clone)]
pub struct Database {
    pub connection: SharedConnection,
    pub path: PathBuf,
    pub test_profile: Option<String>,
    pub csv_selection: Arc<Mutex<Option<crate::application::native_files::SelectedCsv>>>,
}

impl Database {
    pub fn new(connection: Connection, path: PathBuf) -> Self {
        Self {
            connection: SharedConnection::new(connection),
            path,
            test_profile: None,
            csv_selection: Arc::new(Mutex::new(None)),
        }
    }

    pub fn with_test_profile(mut self, test_profile: Option<String>) -> Self {
        self.test_profile = test_profile;
        self
    }
}

pub fn open_database(path: &Path) -> AppResult<Connection> {
    let mut connection = Connection::open(path)?;
    connection.execute_batch(
        "PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL; PRAGMA busy_timeout = 5000;",
    )?;
    let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    match version {
        0 => apply_migration(&mut connection, BASELINE_MIGRATION)?,
        1..=13 => legacy::upgrade(&mut connection, version)?,
        14..=18 => {}
        LATEST_SCHEMA_VERSION => {}
        version => {
            return Err(AppError::Validation(format!(
                "未対応のデータベーススキーマです（version {version}）。データは保持しています。対応するアプリで開いてください"
            )));
        }
    }
    let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version < 15 {
        apply_migration(
            &mut connection,
            include_str!("migrations/0015_auxiliary_history.sql"),
        )?;
    }
    if version < 16 {
        apply_migration(
            &mut connection,
            include_str!("migrations/0016_account_names.sql"),
        )?;
    }
    if version < 17 {
        apply_migration(
            &mut connection,
            include_str!("migrations/0017_accounting_periods.sql"),
        )?;
    }
    let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version < 18 {
        apply_migration(
            &mut connection,
            include_str!("migrations/0018_assisted_import_receipts.sql"),
        )?;
    }
    if version < 19 {
        apply_migration(
            &mut connection,
            include_str!("migrations/0019_import_source_indexes.sql"),
        )?;
    }
    crate::application::initial_setup::ensure_missing_accounts(&connection)?;
    Ok(connection)
}

fn apply_migration(connection: &mut Connection, sql: &str) -> AppResult<()> {
    let transaction = connection.transaction()?;
    transaction.execute_batch(sql)?;
    transaction.commit()?;
    Ok(())
}
