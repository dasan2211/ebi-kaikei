pub mod application;
pub mod commands;
pub mod database;
pub mod domain;
pub mod error;
pub mod repository;

use database::{open_database, Database};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tauri::Manager;

fn report_startup_error(message: String) -> Box<dyn std::error::Error> {
    let _ = rfd::MessageDialog::new()
        .set_title("EBI Kaikei")
        .set_description(&message)
        .set_level(rfd::MessageLevel::Error)
        .show();
    Box::new(std::io::Error::other(message))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut context = tauri::generate_context!();
    let window_configs = context.config().app.windows.clone();
    for window in &mut context.config_mut().app.windows {
        window.create = false;
    }

    tauri::Builder::default()
        .setup(move |app| {
            let app_data_dir = app.path().app_data_dir()?;
            let options =
                match application::session::SessionOptions::parse_args(std::env::args_os().skip(1))
                {
                    Ok(options) => options,
                    Err(error) => return Err(report_startup_error(error.to_string())),
                };
            let mut session = match application::session::Session::acquire(&app_data_dir, &options)
            {
                Ok(session) => session,
                Err(error) => return Err(report_startup_error(error.to_string())),
            };
            let mut database_path = session.database_path();
            let existed_before_recovery = sqlite_file_presence(&database_path);
            let mut recovery_connection = match rusqlite::Connection::open(&database_path) {
                Ok(connection) => connection,
                Err(error) => {
                    cleanup_recovery_created_files(&database_path, &existed_before_recovery);
                    return Err(Box::<dyn std::error::Error>::from(error));
                }
            };
            let recovery_result = application::backup::recover_pending_restore(
                &mut recovery_connection,
                &database_path,
            )
            .and_then(|()| session.validate_database_after_recovery(&recovery_connection));
            if let Err(error) = recovery_result {
                drop(recovery_connection);
                cleanup_recovery_created_files(&database_path, &existed_before_recovery);
                return Err(Box::<dyn std::error::Error>::from(error.to_string()));
            }
            drop(recovery_connection);
            let mut connection = open_database(&database_path)
                .map_err(|error| Box::<dyn std::error::Error>::from(error.to_string()))?;
            application::attachments::recover_deletions(&connection, &database_path)
                .map_err(|error| Box::<dyn std::error::Error>::from(error.to_string()))?;
            match session.apply_pending_relocation(&connection) {
                Ok(Some(relocated_connection)) => {
                    connection = relocated_connection;
                    database_path = session.database_path();
                }
                Ok(None) => {}
                Err(error) => {
                    session.record_relocation_error(&error.to_string());
                }
            }
            let database = Database::new(connection, database_path)
                .with_test_profile(session.test_profile().map(str::to_owned));
            let mut windows_to_create = Vec::new();
            for window_config in window_configs.into_iter().filter(|window| window.create) {
                let data_directory = if session.test_profile().is_some() {
                    match session.webview_directory(&window_config.label) {
                        Ok(path) => Some(path),
                        Err(error) => return Err(report_startup_error(error.to_string())),
                    }
                } else {
                    None
                };
                windows_to_create.push((window_config, data_directory));
            }
            app.manage(session);
            app.manage(database);
            app.manage(application::assistant::AssistantState::default());

            for (window_config, data_directory) in windows_to_create {
                let mut builder =
                    tauri::WebviewWindowBuilder::from_config(app.handle(), &window_config)?;
                if let Some(data_directory) = data_directory {
                    builder = builder.data_directory(data_directory);
                }
                builder.build()?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_assistant_settings,
            commands::save_assistant_settings,
            commands::preview_assisted_input,
            commands::commit_assisted_input,
            commands::generate_assisted_input,
            commands::get_assistant_bridge_status,
            commands::set_assistant_bridge_enabled,
            commands::get_setup_status,
            commands::get_accounting_period,
            commands::set_accounting_period,
            commands::complete_initial_setup,
            commands::list_books,
            commands::create_book,
            commands::delete_book,
            commands::delete_journal_entries,
            commands::set_active_book,
            commands::set_book_consumption_tax_status,
            commands::list_accounts,
            commands::list_accounts_for_management,
            commands::save_account,
            commands::save_draft_entry,
            commands::get_draft_entry,
            commands::update_draft_entry,
            commands::delete_draft_entry,
            commands::save_simple_expense_draft,
            commands::save_simple_sale_draft,
            commands::save_simple_settlement_draft,
            commands::list_journal_templates,
            commands::save_journal_template,
            commands::delete_journal_template,
            commands::post_journal_entry,
            commands::reverse_journal_entry,
            commands::revise_journal_entry,
            commands::get_dashboard_summary,
            commands::list_journal_book,
            commands::list_general_ledger,
            commands::get_trial_balance,
            commands::get_account_reconciliation,
            commands::post_balance_adjustment,
            commands::export_journal_book_csv,
            commands::export_general_ledger_csv,
            commands::export_trial_balance_csv,
            commands::get_database_info,
            commands::select_database_directory,
            commands::schedule_database_relocation,
            commands::cancel_database_relocation,
            commands::reveal_database_file,
            commands::list_backups,
            commands::list_automatic_backups,
            commands::create_backup,
            commands::restore_backup,
            commands::get_automatic_backup_settings,
            commands::save_automatic_backup_settings,
            commands::run_automatic_backup,
            commands::select_backup_directory,
            commands::preview_journal_csv,
            commands::select_journal_csv,
            commands::import_selected_journal_csv,
            commands::select_attachment_file,
            commands::import_journal_csv,
            commands::list_tax_codes,
            commands::get_tax_summary,
            commands::list_fixed_assets,
            commands::create_fixed_asset,
            commands::post_fixed_asset_depreciation,
            commands::list_inventory_counts,
            commands::post_inventory_adjustment,
            commands::list_attachments,
            commands::list_attachment_page,
            commands::add_attachment,
            commands::add_evidence_link,
            commands::reveal_attachment,
            commands::open_evidence_link,
            commands::delete_attachment
        ])
        .run(context)
        .unwrap_or_else(|error| eprintln!("EBI Kaikei failed to start or stopped: {error}"));
}

fn sqlite_sidecar_paths(database_path: &Path) -> [PathBuf; 3] {
    ["-wal", "-shm", "-journal"].map(|suffix| {
        let mut path = database_path.as_os_str().to_os_string();
        path.push(suffix);
        PathBuf::from(path)
    })
}

fn sqlite_file_presence(database_path: &Path) -> (bool, [bool; 3]) {
    let sidecars = sqlite_sidecar_paths(database_path);
    (database_path.exists(), sidecars.map(|path| path.exists()))
}

fn cleanup_recovery_created_files(database_path: &Path, existed_before: &(bool, [bool; 3])) {
    if !existed_before.0 {
        let _ = fs::remove_file(database_path);
    }
    for (path, existed) in sqlite_sidecar_paths(database_path)
        .into_iter()
        .zip(existed_before.1)
    {
        if !existed {
            let _ = fs::remove_file(path);
        }
    }
}
