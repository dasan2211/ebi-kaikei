use crate::{
    application::{
        assistant::{self, AssistantSettings, AssistantState, GeneratedInput},
        attachments,
        automatic_backup::{
            self, AutomaticBackupRunResult, AutomaticBackupSettings, AutomaticBackupSettingsInput,
        },
        backup::{self, BackupFile, RestoreResult},
        csv_export::{self, ExportedFile},
        csv_import::{self, CsvImportPreview, CsvImportResult},
        initial_setup::{self, SetupStatus},
        journal_cleanup::{self, JournalDeletionResult, JournalDeletionScope},
        storage::{self, DatabaseInfo},
    },
    database::Database,
    domain::{
        account::{Account, SaveAccountRequest},
        book::{BookState, ConsumptionTaxStatus},
        journal_entry::{
            DraftJournalEntry, JournalCorrectionResult, SimpleExpenseRequest, SimpleSaleRequest,
            SimpleSettlementRequest,
        },
        journal_template::{JournalTemplate, SaveJournalTemplateRequest},
        phase4::{
            Attachment, CreateFixedAssetRequest, DepreciationResult, FixedAsset,
            InventoryAdjustmentRequest, InventoryCount, TaxCode, TaxSummary,
        },
        reconciliation::{
            BalanceAdjustmentRequest, BalanceAdjustmentResult, BalanceReconciliation,
            BalanceReconciliationRequest,
        },
        reports::{
            DashboardSummary, GeneralLedgerPage, GeneralLedgerRequest, JournalBookPage,
            ReportPageRequest, TrialBalance,
        },
    },
    repository::{
        account_repository, book_repository, journal_repository, journal_template_repository,
        phase4_repository, reconciliation_repository, reports_repository,
    },
};
use tauri::{AppHandle, Manager, State};

async fn run_blocking<T, F>(task: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|error| format!("Background task failed: {error:?}"))?
}

#[tauri::command]
pub async fn get_assistant_settings(
    database: State<'_, Database>,
) -> Result<AssistantSettings, String> {
    let path = database.path.clone();
    run_blocking(move || assistant::get_settings(&path).map_err(|error| error.to_string())).await
}

#[tauri::command]
pub async fn save_assistant_settings(
    database: State<'_, Database>,
    settings: AssistantSettings,
) -> Result<AssistantSettings, String> {
    let path = database.path.clone();
    run_blocking(move || {
        assistant::save_settings(&path, settings).map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn preview_assisted_input(
    database: State<'_, Database>,
    assistant_state: State<'_, AssistantState>,
    book_id: String,
    format: String,
    content: String,
) -> Result<crate::application::assisted_input::AssistedInputPreview, String> {
    let database = database.inner().clone();
    let previews = assistant_state.previews.clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|error| error.to_string())?;
        let settings =
            assistant::get_settings(&database.path).map_err(|error| error.to_string())?;
        let format = match format.as_str() {
            "json" => crate::application::assisted_input::InputFormat::Json,
            "csv" => crate::application::assisted_input::InputFormat::Csv,
            _ => return Err("Input format must be json or csv".to_owned()),
        };
        previews
            .preview_for_database(
                &database,
                &connection,
                &book_id,
                format,
                &content,
                &settings.allowed_roots,
            )
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn commit_assisted_input(
    database: State<'_, Database>,
    assistant_state: State<'_, AssistantState>,
    book_id: String,
    token: String,
) -> Result<crate::application::assisted_input::AssistedInputResult, String> {
    let previews = assistant_state.previews.clone();
    let database = database.inner().clone();
    run_blocking(move || {
        let settings =
            assistant::get_settings(&database.path).map_err(|error| error.to_string())?;
        previews
            .commit_for_token(&book_id, &token, &settings.allowed_roots)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn generate_assisted_input(
    database: State<'_, Database>,
    book_id: String,
    prompt: String,
    evidence_paths: Vec<String>,
    send_evidence_contents: bool,
) -> Result<GeneratedInput, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        assistant::generate(
            &database,
            &book_id,
            &prompt,
            &evidence_paths,
            send_evidence_contents,
        )
        .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub fn get_assistant_bridge_status(
    assistant_state: State<'_, AssistantState>,
) -> crate::application::mcp_bridge::BridgeStatus {
    assistant_state.bridge.status()
}

#[tauri::command]
pub fn set_assistant_bridge_enabled(
    app: tauri::AppHandle,
    database: State<'_, Database>,
    assistant_state: State<'_, AssistantState>,
    enabled: bool,
) -> Result<crate::application::mcp_bridge::BridgeStatus, String> {
    if enabled {
        let app_data = database
            .path
            .parent()
            .ok_or_else(|| "App data directory is unavailable".to_owned())?;
        assistant_state.bridge.enable(app, app_data)
    } else {
        assistant_state.bridge.disable()
    }
}

#[tauri::command]
pub async fn get_accounting_period(
    database: State<'_, Database>,
    book_id: String,
    fiscal_year: i32,
) -> Result<crate::domain::period::AccountingPeriod, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access database".to_owned())?;
        crate::repository::period_repository::get_period(&connection, &book_id, fiscal_year)
            .map_err(|e| e.to_string())
    })
    .await
}
#[tauri::command]
pub async fn set_accounting_period(
    database: State<'_, Database>,
    book_id: String,
    fiscal_year: i32,
    is_closed: bool,
) -> Result<crate::domain::period::AccountingPeriod, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access database".to_owned())?;
        crate::repository::period_repository::set_closed(
            &mut connection,
            &book_id,
            fiscal_year,
            is_closed,
        )
        .map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn list_attachment_page(
    database: State<'_, Database>,
    book_id: String,
    request: ReportPageRequest,
) -> Result<crate::repository::evidence_repository::EvidencePage, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access database".to_owned())?;
        crate::repository::evidence_repository::list_page(&connection, &book_id, &request)
            .map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn select_journal_csv(
    database: State<'_, Database>,
    book_id: String,
) -> Result<Option<crate::application::native_files::CsvSelection>, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        {
            let _connection = database
                .connection
                .lock()
                .map_err(|error| error.to_string())?;
            *database
                .csv_selection
                .lock()
                .map_err(|_| "Unable to select CSV".to_owned())? = None;
        }
        let Some(path) = rfd::FileDialog::new()
            .add_filter("CSV", &["csv"])
            .pick_file()
        else {
            return Ok(None);
        };
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access database".to_owned())?;
        let (selection, preview) =
            crate::application::native_files::prepare_csv(&connection, &book_id, &path)
                .map_err(|e| e.to_string())?;
        *database
            .csv_selection
            .lock()
            .map_err(|_| "Unable to select CSV".to_owned())? = Some(selection);
        drop(connection);
        Ok(Some(preview))
    })
    .await
}

#[tauri::command]
pub async fn import_selected_journal_csv(
    database: State<'_, Database>,
    book_id: String,
    token: String,
) -> Result<CsvImportResult, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let selection = database
            .csv_selection
            .lock()
            .map_err(|_| "Unable to access selected CSV".to_owned())?
            .clone()
            .ok_or_else(|| "Select a CSV first".to_owned())?;
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access database".to_owned())?;
        let result = crate::application::native_files::import_selected_csv(
            &mut connection,
            &book_id,
            &token,
            &selection,
        )
        .map_err(|e| e.to_string())?;
        drop(connection);
        let mut current = database
            .csv_selection
            .lock()
            .map_err(|_| "Unable to access selected CSV".to_owned())?;
        if current.as_ref().is_some_and(|s| s.token == token) {
            *current = None;
        }
        Ok(result)
    })
    .await
}

#[tauri::command]
pub async fn select_attachment_file(
    database: State<'_, Database>,
    book_id: String,
    entry_id: String,
) -> Result<Option<Attachment>, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Evidence", &["pdf", "png", "jpg", "jpeg", "webp"])
            .pick_file()
        else {
            return Ok(None);
        };
        let bytes = crate::application::native_files::read_limited(&path, 20 * 1024 * 1024)
            .map_err(|e| e.to_string())?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access database".to_owned())?;
        attachments::add(
            &connection,
            &database.path,
            &book_id,
            &entry_id,
            &name,
            &bytes,
        )
        .map(Some)
        .map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn get_draft_entry(
    database: State<'_, Database>,
    book_id: String,
    entry_id: String,
) -> Result<DraftJournalEntry, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let db = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        journal_repository::get_draft(&db, &book_id, &entry_id).map_err(|e| e.to_string())
    })
    .await
}
#[tauri::command]
pub async fn update_draft_entry(
    database: State<'_, Database>,
    book_id: String,
    entry_id: String,
    request: DraftJournalEntry,
) -> Result<String, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut db = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        journal_repository::update_draft(&mut db, &book_id, &entry_id, &request)
            .map_err(|e| e.to_string())
    })
    .await
}
#[tauri::command]
pub async fn delete_draft_entry(
    database: State<'_, Database>,
    book_id: String,
    entry_id: String,
) -> Result<JournalDeletionResult, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut db = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        journal_cleanup::delete_draft(&mut db, &database.path, &book_id, &entry_id)
            .map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn get_setup_status(database: State<'_, Database>) -> Result<SetupStatus, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        initial_setup::status(&connection).map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn complete_initial_setup(
    database: State<'_, Database>,
    locale: String,
) -> Result<SetupStatus, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        initial_setup::complete(&mut connection, &locale).map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn list_books(database: State<'_, Database>) -> Result<BookState, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        book_repository::state(&connection).map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn set_active_book(
    database: State<'_, Database>,
    book_id: String,
) -> Result<BookState, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        book_repository::set_active(&connection, &book_id).map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn create_book(database: State<'_, Database>, name: String) -> Result<BookState, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        book_repository::create(&mut connection, &name).map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn delete_book(
    database: State<'_, Database>,
    book_id: String,
) -> Result<BookState, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        book_repository::delete(&mut connection, &book_id).map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn delete_journal_entries(
    database: State<'_, Database>,
    book_id: String,
    scope: JournalDeletionScope,
    reference_date: String,
    fiscal_year: i32,
) -> Result<JournalDeletionResult, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let reference_date = chrono::NaiveDate::parse_from_str(&reference_date, "%Y-%m-%d")
            .map_err(|_| "基準日が正しくありません".to_owned())?;
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        journal_cleanup::delete(
            &mut connection,
            &database.path,
            &book_id,
            scope,
            reference_date,
            fiscal_year,
        )
        .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn set_book_consumption_tax_status(
    database: State<'_, Database>,
    book_id: String,
    consumption_tax_status: ConsumptionTaxStatus,
) -> Result<BookState, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        book_repository::set_consumption_tax_status(&connection, &book_id, consumption_tax_status)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn list_accounts(
    database: State<'_, Database>,
    book_id: String,
) -> Result<Vec<Account>, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        account_repository::list_active(&connection, &book_id).map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn save_draft_entry(
    database: State<'_, Database>,
    book_id: String,
    request: DraftJournalEntry,
) -> Result<String, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        journal_repository::save_draft(&mut connection, &book_id, &request)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn list_accounts_for_management(
    database: State<'_, Database>,
    book_id: String,
) -> Result<Vec<Account>, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        account_repository::list_for_management(&connection, &book_id)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn save_account(
    database: State<'_, Database>,
    book_id: String,
    request: SaveAccountRequest,
) -> Result<String, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        account_repository::save(&mut connection, &book_id, &request)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn save_simple_expense_draft(
    database: State<'_, Database>,
    book_id: String,
    request: SimpleExpenseRequest,
) -> Result<String, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        journal_repository::save_simple_expense_draft(&mut connection, &book_id, &request)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn save_simple_sale_draft(
    database: State<'_, Database>,
    book_id: String,
    request: SimpleSaleRequest,
) -> Result<String, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        journal_repository::save_simple_sale_draft(&mut connection, &book_id, &request)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn save_simple_settlement_draft(
    database: State<'_, Database>,
    book_id: String,
    request: SimpleSettlementRequest,
) -> Result<String, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        journal_repository::save_simple_settlement_draft(&mut connection, &book_id, &request)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn list_journal_templates(
    database: State<'_, Database>,
    book_id: String,
) -> Result<Vec<JournalTemplate>, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        journal_template_repository::list(&connection, &book_id).map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn save_journal_template(
    database: State<'_, Database>,
    book_id: String,
    request: SaveJournalTemplateRequest,
) -> Result<String, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        journal_template_repository::save(&mut connection, &book_id, &request)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn delete_journal_template(
    database: State<'_, Database>,
    book_id: String,
    template_id: String,
) -> Result<(), String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        journal_template_repository::delete(&connection, &book_id, &template_id)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn post_journal_entry(
    database: State<'_, Database>,
    book_id: String,
    entry_id: String,
) -> Result<(), String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        journal_repository::post_entry(&mut connection, &book_id, &entry_id)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn reverse_journal_entry(
    database: State<'_, Database>,
    book_id: String,
    entry_id: String,
    locale: String,
) -> Result<JournalCorrectionResult, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        journal_repository::reverse_entry(&mut connection, &book_id, &entry_id, &locale)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn revise_journal_entry(
    database: State<'_, Database>,
    book_id: String,
    entry_id: String,
    locale: String,
    request: DraftJournalEntry,
) -> Result<JournalCorrectionResult, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        journal_repository::revise_entry(&mut connection, &book_id, &entry_id, &locale, &request)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn get_dashboard_summary(
    database: State<'_, Database>,
    book_id: String,
    start_date: String,
    end_date: String,
) -> Result<DashboardSummary, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        reports_repository::get_dashboard_summary(&connection, &book_id, &start_date, &end_date)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn list_journal_book(
    database: State<'_, Database>,
    book_id: String,
    request: ReportPageRequest,
) -> Result<JournalBookPage, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        reports_repository::list_journal_book(&connection, &book_id, &request)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn list_general_ledger(
    database: State<'_, Database>,
    book_id: String,
    request: GeneralLedgerRequest,
) -> Result<GeneralLedgerPage, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        reports_repository::list_general_ledger(&connection, &book_id, &request)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn get_trial_balance(
    database: State<'_, Database>,
    book_id: String,
    request: ReportPageRequest,
) -> Result<TrialBalance, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        reports_repository::get_trial_balance(&connection, &book_id, &request)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn get_account_reconciliation(
    database: State<'_, Database>,
    book_id: String,
    request: BalanceReconciliationRequest,
) -> Result<BalanceReconciliation, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        reconciliation_repository::get_account_reconciliation(&connection, &book_id, &request)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn post_balance_adjustment(
    database: State<'_, Database>,
    book_id: String,
    request: BalanceAdjustmentRequest,
) -> Result<BalanceAdjustmentResult, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "内部状態を取得できませんでした".to_owned())?;
        reconciliation_repository::post_balance_adjustment(&mut connection, &book_id, &request)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn export_journal_book_csv(
    app: AppHandle,
    database: State<'_, Database>,
    book_id: String,
    request: ReportPageRequest,
) -> Result<ExportedFile, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let document = {
            let connection = database
                .connection
                .lock()
                .map_err(|_| "Unable to access internal state".to_owned())?;
            csv_export::journal_book(&connection, &book_id, &request)
                .map_err(|error| error.to_string())?
        };
        let directory = app
            .path()
            .download_dir()
            .map_err(|error| error.to_string())?;
        csv_export::write_to_directory(&directory, "journal", document)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn export_general_ledger_csv(
    app: AppHandle,
    database: State<'_, Database>,
    book_id: String,
    request: GeneralLedgerRequest,
) -> Result<ExportedFile, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let document = {
            let connection = database
                .connection
                .lock()
                .map_err(|_| "Unable to access internal state".to_owned())?;
            csv_export::general_ledger(&connection, &book_id, &request)
                .map_err(|error| error.to_string())?
        };
        let directory = app
            .path()
            .download_dir()
            .map_err(|error| error.to_string())?;
        csv_export::write_to_directory(&directory, "general-ledger", document)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn export_trial_balance_csv(
    app: AppHandle,
    database: State<'_, Database>,
    book_id: String,
    request: ReportPageRequest,
) -> Result<ExportedFile, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let document = {
            let connection = database
                .connection
                .lock()
                .map_err(|_| "Unable to access internal state".to_owned())?;
            csv_export::trial_balance(&connection, &book_id, &request)
                .map_err(|error| error.to_string())?
        };
        let directory = app
            .path()
            .download_dir()
            .map_err(|error| error.to_string())?;
        csv_export::write_to_directory(&directory, "trial-balance", document)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn get_database_info(
    database: State<'_, Database>,
    session: State<'_, crate::application::session::Session>,
) -> Result<DatabaseInfo, String> {
    let database = database.inner().clone();
    let (pending_path, location_error) = session.database_location_status();
    run_blocking(move || {
        let mut info = storage::database_info(&database.path).map_err(|error| error.to_string())?;
        info.test_profile = database.test_profile.clone();
        info.pending_path = pending_path;
        info.location_error = location_error;
        Ok(info)
    })
    .await
}

#[tauri::command]
pub async fn select_database_directory(
    database: State<'_, Database>,
) -> Result<Option<String>, String> {
    let initial_directory = database.path.parent().map(std::path::Path::to_path_buf);
    run_blocking(move || {
        let mut dialog = rfd::FileDialog::new()
            .set_title("データベースの保存先を選択 / Select database location");
        if let Some(directory) = initial_directory {
            dialog = dialog.set_directory(directory);
        }
        Ok(dialog
            .pick_folder()
            .map(|path| storage::display_path(&path)))
    })
    .await
}

#[tauri::command]
pub async fn schedule_database_relocation(
    database: State<'_, Database>,
    session: State<'_, crate::application::session::Session>,
    destination_directory: String,
) -> Result<DatabaseInfo, String> {
    let destination = std::path::PathBuf::from(destination_directory);
    session
        .schedule_relocation(&destination)
        .map_err(|error| error.to_string())?;
    let database = database.inner();
    let mut info = storage::database_info(&database.path).map_err(|error| error.to_string())?;
    info.test_profile = database.test_profile.clone();
    (info.pending_path, info.location_error) = session.database_location_status();
    Ok(info)
}

#[tauri::command]
pub async fn cancel_database_relocation(
    database: State<'_, Database>,
    session: State<'_, crate::application::session::Session>,
) -> Result<DatabaseInfo, String> {
    session
        .cancel_relocation()
        .map_err(|error| error.to_string())?;
    let database = database.inner();
    let mut info = storage::database_info(&database.path).map_err(|error| error.to_string())?;
    info.test_profile = database.test_profile.clone();
    (info.pending_path, info.location_error) = session.database_location_status();
    Ok(info)
}

#[tauri::command]
pub async fn reveal_database_file(database: State<'_, Database>) -> Result<(), String> {
    let database = database.inner().clone();
    run_blocking(move || {
        storage::reveal_database_file(&database.path).map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn list_backups(database: State<'_, Database>) -> Result<Vec<BackupFile>, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        let settings = automatic_backup::settings(&connection, &database.path)
            .map_err(|error| error.to_string())?;
        let root = std::path::Path::new(&settings.destination_directory);
        let mut snapshots = backup::list_snapshots_in_directory(&backup::snapshot_directory(root))
            .map_err(|error| error.to_string())?;
        // Keep snapshots created before the automatic/manual split visible.
        snapshots
            .extend(backup::list_snapshots_in_directory(root).map_err(|error| error.to_string())?);
        snapshots.sort_by(|left, right| right.created_at.cmp(&left.created_at));
        Ok(snapshots)
    })
    .await
}

#[tauri::command]
pub async fn list_automatic_backups(
    database: State<'_, Database>,
) -> Result<Vec<BackupFile>, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        let settings = automatic_backup::settings(&connection, &database.path)
            .map_err(|error| error.to_string())?;
        let directory =
            backup::automatic_directory(std::path::Path::new(&settings.destination_directory));
        backup::list_automatic_in_directory(&directory).map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn create_backup(database: State<'_, Database>) -> Result<BackupFile, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        let settings = automatic_backup::settings(&connection, &database.path)
            .map_err(|error| error.to_string())?;
        let directory =
            backup::snapshot_directory(std::path::Path::new(&settings.destination_directory));
        backup::create_in_directory(&connection, &database.path, &directory)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn restore_backup(
    database: State<'_, Database>,
    file_name: String,
) -> Result<RestoreResult, String> {
    let database = database.inner().clone();
    let restore_guard = database
        .connection
        .begin_restore()
        .map_err(|error| error.to_string())?;
    run_blocking(move || {
        let mut connection = restore_guard
            .lock_connection()
            .map_err(|error| error.to_string())?;
        *database
            .csv_selection
            .lock()
            .map_err(|_| "Unable to clear selected CSV before restore".to_owned())? = None;
        let settings = automatic_backup::settings(&connection, &database.path)
            .map_err(|error| error.to_string())?;
        let root = std::path::Path::new(&settings.destination_directory);
        let snapshots = backup::snapshot_directory(root);
        let automatic = backup::automatic_directory(root);
        let source_directory = if backup::is_automatic_file_name(&file_name) {
            &automatic
        } else if snapshots.join(&file_name).is_file() {
            &snapshots
        } else {
            root
        };
        backup::restore_from_directories(
            &mut connection,
            &database.path,
            source_directory,
            &snapshots,
            &file_name,
        )
        .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn get_automatic_backup_settings(
    database: State<'_, Database>,
) -> Result<AutomaticBackupSettings, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        automatic_backup::settings(&connection, &database.path).map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn save_automatic_backup_settings(
    database: State<'_, Database>,
    settings: AutomaticBackupSettingsInput,
) -> Result<AutomaticBackupSettings, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        automatic_backup::save_settings(&connection, &database.path, &settings)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn run_automatic_backup(
    database: State<'_, Database>,
) -> Result<AutomaticBackupRunResult, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        automatic_backup::run_if_due_at(&connection, &database.path, chrono::Utc::now())
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn select_backup_directory(
    initial_directory: Option<String>,
) -> Result<Option<String>, String> {
    run_blocking(move || {
        Ok({
            let mut dialog = rfd::FileDialog::new();
            if let Some(path) = initial_directory.filter(|path| std::path::Path::new(path).is_dir())
            {
                dialog = dialog.set_directory(path);
            }
            dialog
                .pick_folder()
                .map(|path| path.to_string_lossy().into_owned())
        })
    })
    .await
}

#[tauri::command]
pub async fn preview_journal_csv(
    database: State<'_, Database>,
    book_id: String,
    csv_content: String,
) -> Result<CsvImportPreview, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        csv_import::preview(&connection, &book_id, &csv_content).map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn import_journal_csv(
    database: State<'_, Database>,
    book_id: String,
    csv_content: String,
) -> Result<CsvImportResult, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        csv_import::import(&mut connection, &book_id, &csv_content)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn list_tax_codes(
    database: State<'_, Database>,
    date: String,
    locale: String,
) -> Result<Vec<TaxCode>, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        phase4_repository::list_tax_codes(&connection, &date, &locale)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn get_tax_summary(
    database: State<'_, Database>,
    book_id: String,
    start_date: String,
    end_date: String,
    locale: String,
) -> Result<TaxSummary, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        phase4_repository::tax_summary(&connection, &book_id, &start_date, &end_date, &locale)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn list_fixed_assets(
    database: State<'_, Database>,
    book_id: String,
) -> Result<Vec<FixedAsset>, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        phase4_repository::list_fixed_assets(&connection, &book_id)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn create_fixed_asset(
    database: State<'_, Database>,
    book_id: String,
    request: CreateFixedAssetRequest,
) -> Result<FixedAsset, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        phase4_repository::create_fixed_asset(&connection, &book_id, &request)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn post_fixed_asset_depreciation(
    database: State<'_, Database>,
    book_id: String,
    asset_id: String,
    fiscal_year: i64,
) -> Result<DepreciationResult, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        phase4_repository::post_depreciation(&mut connection, &book_id, &asset_id, fiscal_year)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn list_inventory_counts(
    database: State<'_, Database>,
    book_id: String,
) -> Result<Vec<InventoryCount>, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        phase4_repository::list_inventory_counts(&connection, &book_id)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn post_inventory_adjustment(
    database: State<'_, Database>,
    book_id: String,
    request: InventoryAdjustmentRequest,
) -> Result<InventoryCount, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        phase4_repository::post_inventory_adjustment(&mut connection, &book_id, &request)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn list_attachments(
    database: State<'_, Database>,
    book_id: String,
) -> Result<Vec<Attachment>, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        attachments::list(&connection, &book_id).map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn add_attachment(
    database: State<'_, Database>,
    book_id: String,
    entry_id: String,
    original_name: String,
    data: Vec<u8>,
) -> Result<Attachment, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        attachments::add(
            &connection,
            &database.path,
            &book_id,
            &entry_id,
            &original_name,
            &data,
        )
        .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn add_evidence_link(
    database: State<'_, Database>,
    book_id: String,
    entry_id: String,
    title: String,
    external_url: String,
) -> Result<Attachment, String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        attachments::add_link(&connection, &book_id, &entry_id, &title, &external_url)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn open_evidence_link(
    database: State<'_, Database>,
    book_id: String,
    attachment_id: String,
) -> Result<(), String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        attachments::open_link(&connection, &book_id, &attachment_id)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn reveal_attachment(
    database: State<'_, Database>,
    book_id: String,
    attachment_id: String,
) -> Result<(), String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        attachments::reveal(&connection, &database.path, &book_id, &attachment_id)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn delete_attachment(
    database: State<'_, Database>,
    book_id: String,
    attachment_id: String,
) -> Result<(), String> {
    let database = database.inner().clone();
    run_blocking(move || {
        let mut connection = database
            .connection
            .lock()
            .map_err(|_| "Unable to access internal state".to_owned())?;
        attachments::delete(&mut connection, &database.path, &book_id, &attachment_id)
            .map_err(|error| error.to_string())
    })
    .await
}
