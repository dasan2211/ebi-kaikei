import { useCallback, useEffect, useRef, useState } from "react";
import { useI18n } from "../i18n/context";
import { getAccountingPeriod,setAccountingPeriod,type AccountingPeriod } from "../lib/tauri";
import { getStoredFontFamily, saveFontFamily } from "../lib/font-family";
import { todayLocalDate } from "../lib/local-date";
import { formatYen } from "../lib/money";
import { getStoredThemePreference, saveThemePreference } from "../lib/theme";
import { requestAutomaticBackupRefresh } from "../lib/automatic-backup";
import {
  createBackup,
  getAutomaticBackupSettings,
  getDatabaseInfo,
  selectDatabaseDirectory,
  scheduleDatabaseRelocation,
  cancelDatabaseRelocation,
  importSelectedJournalCsv,
  listAutomaticBackups,
  listBackups,
  selectJournalCsv,
  restoreBackup,
  revealDatabaseFile,
  saveAutomaticBackupSettings,
  selectBackupDirectory
} from "../lib/tauri";
import type { AutomaticBackupSettings, AutomaticBackupSettingsInput, AutomaticBackupStatus, BackupFile, CsvImportPreview, DatabaseInfo, FontFamily, JournalDeletionResult, JournalDeletionScope, ThemePreference } from "../types/settings";
import type { Book, ConsumptionTaxStatus } from "../types/book";


function formatFileSize(bytes: number, locale: string): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB"];
  let value = bytes / 1024;
  let unit = units[0];
  for (let index = 1; index < units.length && value >= 1024; index += 1) {
    value /= 1024;
    unit = units[index];
  }
  return `${new Intl.NumberFormat(locale, { maximumFractionDigits: 1 }).format(value)} ${unit}`;
}

function errorText(reason: unknown): string {
  return reason instanceof Error ? reason.message : String(reason);
}

function editableBackupSettings(settings: AutomaticBackupSettings | null | undefined): AutomaticBackupSettingsInput | null {
  if (!settings) return null;
  return {
    enabled: settings.enabled,
    intervalMinutes: settings.intervalMinutes,
    retentionCount: settings.retentionCount,
    destinationDirectory: settings.destinationDirectory
  };
}

type Props = {
  bookId: string;
  fiscalYear?: number;
  books?: Book[];
  activeBookId?: string;
  onBookCreate?: (name: string) => Promise<void>;
  onBookDelete?: (bookId: string) => Promise<void>;
  onJournalEntriesDelete?: (scope: JournalDeletionScope) => Promise<JournalDeletionResult>;
  consumptionTaxStatus?: ConsumptionTaxStatus;
  onConsumptionTaxStatusChange?: (status: ConsumptionTaxStatus) => Promise<void>;
  onRestoreBusyChange?: (isBusy: boolean) => void;
  onDatabaseRestored?: () => void;
  backupStatus?: AutomaticBackupStatus | null;
};

export function SettingsPage({ bookId, fiscalYear = Number(todayLocalDate().slice(0, 4)), books = [], activeBookId = bookId, onBookCreate, onBookDelete, onJournalEntriesDelete, consumptionTaxStatus = "taxable", onConsumptionTaxStatusChange, onRestoreBusyChange, onDatabaseRestored, backupStatus = null }: Props) {
  const { locale, setLocale, t } = useI18n();
  const [database, setDatabase] = useState<DatabaseInfo | null>(null);
  const [databaseError, setDatabaseError] = useState<string | null>(null);
  const [databaseMessage, setDatabaseMessage] = useState<string | null>(null);
  const [revealing, setRevealing] = useState(false);
  const [databaseLocationBusy, setDatabaseLocationBusy] = useState(false);
  const [databaseLocationError, setDatabaseLocationError] = useState<string | null>(null);
  const [backups, setBackups] = useState<BackupFile[]>([]);
  const [automaticBackups, setAutomaticBackups] = useState<BackupFile[]>([]);
  const [backupError, setBackupError] = useState<string | null>(null);
  const [backupMessage, setBackupMessage] = useState<string | null>(null);
  const [backupBusy, setBackupBusy] = useState<string | null>(null);
  const [isRestoringDatabase, setIsRestoringDatabase] = useState(false);
  const [automaticBackup, setAutomaticBackup] = useState<AutomaticBackupSettingsInput | null>(() => editableBackupSettings(backupStatus?.settings));
  const [automaticBackupBusy, setAutomaticBackupBusy] = useState(false);
  const [savedBackupDestination, setSavedBackupDestination] = useState<string | null>(backupStatus?.settings?.destinationDirectory ?? null);
  const editableAutomaticBackup = automaticBackup ?? editableBackupSettings(backupStatus?.settings);
  const backupOperationBusy = backupBusy !== null || automaticBackupBusy;
  const backupDestinationChanged = Boolean(editableAutomaticBackup && savedBackupDestination !== null && editableAutomaticBackup.destinationDirectory !== savedBackupDestination);
  const runtimeLastBackupAt = backupStatus?.settings?.lastBackupAt ?? null;
  const runtimeBackupError = backupStatus?.error ?? null;
  const automaticHistoryRequest = useRef(0);
  const [importFileName, setImportFileName] = useState("");
  const [importToken, setImportToken] = useState("");
  const [loadedPeriod,setPeriod]=useState<AccountingPeriod|null>(null);
  const period=loadedPeriod?.bookId===bookId && loadedPeriod.fiscalYear===fiscalYear ? loadedPeriod : null;
  const [periodBusy,setPeriodBusy]=useState(false);
  const [periodError,setPeriodError]=useState<string|null>(null);
  useEffect(()=>{
    let active=true;
    getAccountingPeriod(bookId,fiscalYear).then((next)=>{if(active){setPeriod(next);setPeriodError(null);}}).catch((reason)=>{if(active)setPeriodError(errorText(reason));});
    return ()=>{active=false;};
  },[bookId,fiscalYear]);
  async function togglePeriod() {
    if(!period || periodBusy || !window.confirm(t(period.isClosed?"settings.period.confirm_reopen":"settings.period.confirm_close",{year:fiscalYear}))) return;
    setPeriodBusy(true);setPeriodError(null);
    try{setPeriod(await setAccountingPeriod(bookId,fiscalYear,!period.isClosed));}catch(reason){setPeriodError(errorText(reason));}finally{setPeriodBusy(false);}
  }
  const [importPreview, setImportPreview] = useState<CsvImportPreview | null>(null);
  const [importError, setImportError] = useState<string | null>(null);
  const [importMessage, setImportMessage] = useState<string | null>(null);
  const [importBusy, setImportBusy] = useState(false);
  const [taxStatusBusy, setTaxStatusBusy] = useState(false);
  const [taxStatusError, setTaxStatusError] = useState<string | null>(null);
  const [taxStatusMessage, setTaxStatusMessage] = useState<string | null>(null);
  const [themePreference, setThemePreference] = useState<ThemePreference>(getStoredThemePreference);
  const [fontFamily, setFontFamily] = useState<FontFamily>(getStoredFontFamily);
  const [newBookName, setNewBookName] = useState("");
  const [bookBusy, setBookBusy] = useState(false);
  const [bookCreateError, setBookCreateError] = useState<string | null>(null);
  const [bookMessage, setBookMessage] = useState<string | null>(null);
  const [bookToDelete, setBookToDelete] = useState<Book | null>(null);
  const [bookDeleteConfirmation, setBookDeleteConfirmation] = useState("");
  const [bookDeleteBusy, setBookDeleteBusy] = useState(false);
  const [bookDeleteError, setBookDeleteError] = useState<string | null>(null);
  const [journalDeletionScope, setJournalDeletionScope] = useState<JournalDeletionScope | null>(null);
  const [journalDeletionConfirmation, setJournalDeletionConfirmation] = useState("");
  const [journalDeletionBusy, setJournalDeletionBusy] = useState(false);
  const [journalDeletionError, setJournalDeletionError] = useState<string | null>(null);
  const [journalDeletionMessage, setJournalDeletionMessage] = useState<string | null>(null);

  const refreshAutomaticBackups = useCallback(async () => {
    const requestId = ++automaticHistoryRequest.current;
    const items = await listAutomaticBackups();
    if (requestId === automaticHistoryRequest.current) setAutomaticBackups(items);
  }, []);

  useEffect(() => {
    let active = true;
    getDatabaseInfo()
      .then((info) => { if (active) setDatabase(info); })
      .catch((reason: unknown) => { if (active) setDatabaseError(errorText(reason)); });
    listBackups()
      .then((items) => { if (active) setBackups(items); })
      .catch((reason: unknown) => { if (active) setBackupError(errorText(reason)); });
    refreshAutomaticBackups()
      .catch((reason: unknown) => { if (active) setBackupError(errorText(reason)); });
    getAutomaticBackupSettings()
      .then((settings) => {
        if (!active) return;
        setAutomaticBackup((current) => current ?? editableBackupSettings(settings));
        setSavedBackupDestination((current) => current ?? settings.destinationDirectory);
      })
      .catch((reason: unknown) => { if (active) setBackupError(errorText(reason)); });
    return () => { active = false; automaticHistoryRequest.current += 1; };
  }, [refreshAutomaticBackups]);

  useEffect(() => {
    if (!backupStatus) return;
    void refreshAutomaticBackups().catch((reason: unknown) => setBackupError(errorText(reason)));
  }, [backupStatus, refreshAutomaticBackups]);

  async function handleReveal() {
    setRevealing(true);
    setDatabaseError(null);
    setDatabaseMessage(null);
    try {
      await revealDatabaseFile();
      setDatabaseMessage(t("settings.database.revealed"));
    } catch (reason) {
      setDatabaseError(errorText(reason));
    } finally {
      setRevealing(false);
    }
  }

  async function handleChangeDatabaseLocation() {
    setDatabaseLocationBusy(true);
    setDatabaseLocationError(null);
    setDatabaseMessage(null);
    try {
      const destination = await selectDatabaseDirectory();
      if (!destination || !window.confirm(t("settings.database.confirm_location_change", { directory: destination }))) return;
      setDatabase(await scheduleDatabaseRelocation(destination));
    } catch (reason) {
      setDatabaseLocationError(errorText(reason));
    } finally {
      setDatabaseLocationBusy(false);
    }
  }

  async function handleCancelDatabaseLocation() {
    setDatabaseLocationBusy(true);
    setDatabaseLocationError(null);
    try {
      setDatabase(await cancelDatabaseRelocation());
    } catch (reason) {
      setDatabaseLocationError(errorText(reason));
    } finally {
      setDatabaseLocationBusy(false);
    }
  }

  async function handleCreateBackup() {
    if (backupOperationBusy || !savedBackupDestination || backupDestinationChanged) return;
    setBackupBusy("create");
    setBackupError(null);
    setBackupMessage(null);
    try {
      const backup = await createBackup();
      setBackups((current) => [backup, ...current]);
      setBackupMessage(t("settings.backup.created", { fileName: backup.fileName }));
    } catch (reason) {
      setBackupError(errorText(reason));
    } finally {
      setBackupBusy(null);
    }
  }

  async function handleRestore(fileName: string) {
    if (backupOperationBusy) return;
    if (!window.confirm(t("settings.backup.confirm_restore", { fileName }))) return;
    setBackupBusy(fileName);
    setBackupError(null);
    setBackupMessage(null);
    setIsRestoringDatabase(true);
    onRestoreBusyChange?.(true);
    let restoreSucceeded = false;
    try {
      const result = await restoreBackup(fileName);
      setBackupMessage(t("settings.backup.restored", {
        fileName: result.restoredFileName,
        safetyBackup: result.safetyBackupFileName
      }));
      if (result.warning) window.alert(result.warning);
      restoreSucceeded = true;
    } catch (reason) {
      setBackupError(t("settings.backup.restore_error", { error: errorText(reason) }));
    } finally {
      setIsRestoringDatabase(false);
      onRestoreBusyChange?.(false);
      setBackupBusy(null);
    }
    if (restoreSucceeded) onDatabaseRestored?.();
  }

  async function handleChooseBackupDestination() {
    if (!editableAutomaticBackup || backupOperationBusy) return;
    setAutomaticBackupBusy(true);
    setBackupError(null);
    try {
      const destination = await selectBackupDirectory(editableAutomaticBackup.destinationDirectory);
      if (destination) {
        setAutomaticBackup((current) => ({ ...(current ?? editableAutomaticBackup), destinationDirectory: destination }));
      }
    } catch (reason) {
      setBackupError(errorText(reason));
    } finally {
      setAutomaticBackupBusy(false);
    }
  }

  async function handleSaveAutomaticBackup() {
    if (!editableAutomaticBackup || backupOperationBusy) return;
    setAutomaticBackupBusy(true);
    setBackupError(null);
    setBackupMessage(null);
    try {
      const saved = await saveAutomaticBackupSettings(editableAutomaticBackup);
      setAutomaticBackup(editableBackupSettings(saved));
      setSavedBackupDestination(saved.destinationDirectory);
      requestAutomaticBackupRefresh();
      setBackups(await listBackups());
      await refreshAutomaticBackups();
      setBackupMessage(t("settings.backup.automatic_saved"));
    } catch (reason) {
      setBackupError(errorText(reason));
    } finally {
      setAutomaticBackupBusy(false);
    }
  }

  async function handleCsvFile() {
    setImportFileName("");setImportToken("");setImportPreview(null);setImportError(null);setImportMessage(null);
    setImportBusy(true);
    try {
      const selection=await selectJournalCsv(bookId);
      if(selection) {setImportFileName(selection.fileName);setImportToken(selection.token);setImportPreview(selection.preview);}
    } catch(reason) {setImportError(errorText(reason));}
    finally {setImportBusy(false);}
  }
  async function handleImport() {
    if (!importToken || !importPreview) return;
    setImportBusy(true);
    setImportError(null);
    setImportMessage(null);
    try {
      const result = await importSelectedJournalCsv(bookId, importToken);
      setImportMessage(t("settings.import.imported", {
        entries: result.importedEntryCount,
        lines: result.importedLineCount
      }));
      setImportToken("");
      setImportPreview(null);
      setImportFileName("");
    } catch (reason) {
      setImportError(errorText(reason));
    } finally {
      setImportBusy(false);
    }
  }

  async function handleTaxStatusChange(status: ConsumptionTaxStatus) {
    if (status === consumptionTaxStatus) return;
    setTaxStatusBusy(true);
    setTaxStatusError(null);
    setTaxStatusMessage(null);
    try {
      await onConsumptionTaxStatusChange?.(status);
      setTaxStatusMessage(t("settings.consumption_tax.saved"));
    } catch (reason) {
      setTaxStatusError(errorText(reason));
    } finally {
      setTaxStatusBusy(false);
    }
  }

  function handleFontFamilyChange(nextFontFamily: FontFamily) {
    saveFontFamily(nextFontFamily);
    setFontFamily(nextFontFamily);
  }

  function handleThemeChange(nextTheme: ThemePreference) {
    saveThemePreference(nextTheme);
    setThemePreference(nextTheme);
  }

  async function handleBookCreate(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const name = newBookName.trim();
    if (!name || !onBookCreate) return;
    setBookBusy(true);
    setBookCreateError(null);
    setBookMessage(null);
    try {
      await onBookCreate(name);
      setNewBookName("");
      setBookMessage(t("settings.books.created", { name }));
    } catch (reason) {
      setBookCreateError(errorText(reason));
    } finally {
      setBookBusy(false);
    }
  }

  function openBookDeleteDialog(book: Book) {
    setBookToDelete(book);
    setBookDeleteConfirmation("");
    setBookDeleteError(null);
    setBookMessage(null);
  }

  async function handleBookDelete() {
    if (!bookToDelete || bookDeleteConfirmation !== bookToDelete.name || !onBookDelete) return;
    setBookDeleteBusy(true);
    setBookDeleteError(null);
    try {
      const deletedName = bookToDelete.name;
      await onBookDelete(bookToDelete.id);
      setBookToDelete(null);
      setBookDeleteConfirmation("");
      setBookMessage(t("settings.books.deleted", { name: deletedName }));
    } catch (reason) {
      setBookDeleteError(errorText(reason));
    } finally {
      setBookDeleteBusy(false);
    }
  }

  const activeBookName = books.find((book) => book.id === bookId)?.name ?? "";

  function journalDeletionScopeLabel(scope: JournalDeletionScope): string {
    if (scope === "current_month") return t("settings.journal_deletion.current_month");
    if (scope === "fiscal_year") return t("settings.journal_deletion.fiscal_year", { year: fiscalYear });
    return t("settings.journal_deletion.all");
  }

  function openJournalDeletionDialog(scope: JournalDeletionScope) {
    if (!activeBookName || !onJournalEntriesDelete) return;
    setJournalDeletionScope(scope);
    setJournalDeletionConfirmation("");
    setJournalDeletionError(null);
    setJournalDeletionMessage(null);
  }

  async function handleJournalEntriesDelete() {
    if (!journalDeletionScope || journalDeletionConfirmation !== activeBookName || !onJournalEntriesDelete) return;
    setJournalDeletionBusy(true);
    setJournalDeletionError(null);
    try {
      const result = await onJournalEntriesDelete(journalDeletionScope);
      setJournalDeletionScope(null);
      setJournalDeletionConfirmation("");
      setJournalDeletionMessage(t(
        result.failedAttachmentFileCount > 0
          ? "settings.journal_deletion.deleted_with_file_warning"
          : "settings.journal_deletion.deleted",
        {
          entries: result.deletedEntryCount,
          attachments: result.deletedAttachmentCount,
          failedFiles: result.failedAttachmentFileCount
        }
      ));
    } catch (reason) {
      setJournalDeletionError(errorText(reason));
    } finally {
      setJournalDeletionBusy(false);
    }
  }

  return (
    <section className="page" aria-labelledby="settings-title" inert={isRestoringDatabase} aria-busy={isRestoringDatabase}>
      <div className="page-heading">
        <div><p className="kicker">{t("settings.kicker")}</p><h1 id="settings-title">{t("settings.title")}</h1><p>{t("settings.subtitle")}</p></div>
      </div>

      <div className="settings-grid">
        <article className="settings-card">
          <header className="settings-card-header"><div><h2>{t("settings.period.title",{year:fiscalYear})}</h2><small>{t("settings.period.description")}</small></div></header>
          <div className="settings-action-row"><p role="status">{period?t(period.isClosed?"settings.period.closed":"settings.period.open"):t("common.loading")}</p><button className="secondary-button" type="button" disabled={!period||periodBusy} onClick={()=>void togglePeriod()}>{t(periodBusy?"common.processing":period?.isClosed?"settings.period.reopen":"settings.period.close")}</button></div>
          {periodError?<p className="error-banner" role="alert">{periodError}</p>:null}
        </article>
        <article className="settings-card">
          <header className="settings-card-header">
            <span className="settings-glyph" aria-hidden="true">BK</span>
            <div><p>{t("settings.books.kicker")}</p><h2>{t("settings.books.title")}</h2><small>{t("settings.books.description")}</small></div>
          </header>
          <div className="book-settings-list" aria-label={t("settings.books.list_label")}>
            {books.map((book) => (
              <div className="book-settings-row" key={book.id}>
                <div className="book-settings-name">
                  <strong>{book.name}</strong>
                  {book.id === activeBookId ? <span>{t("settings.books.current")}</span> : null}
                </div>
                <button
                  className="book-delete-button"
                  type="button"
                  aria-label={t("settings.books.delete_label", { name: book.name })}
                  title={books.length <= 1 ? t("settings.books.last_book") : t("settings.books.delete_label", { name: book.name })}
                  disabled={books.length <= 1 || bookDeleteBusy || !onBookDelete}
                  onClick={() => openBookDeleteDialog(book)}
                >
                  {t("settings.books.delete")}
                </button>
              </div>
            ))}
          </div>
          <form className="settings-action-row book-create-form" onSubmit={handleBookCreate}>
            <label>
              <strong>{t("settings.books.name")}</strong>
              <small>{t("settings.books.name_help")}</small>
            </label>
            <div>
              <input aria-label={t("settings.books.name")} maxLength={100} value={newBookName} disabled={bookBusy} onChange={(event) => setNewBookName(event.target.value)} />
              <button className="primary-button" type="submit" disabled={bookBusy || !newBookName.trim() || !onBookCreate}>{t(bookBusy ? "settings.books.creating" : "settings.books.create")}</button>
            </div>
          </form>
          {bookCreateError ? <p className="error-banner" role="alert">{t("settings.books.error", { error: bookCreateError })}</p> : null}
          {bookMessage ? <p className="settings-message" role="status">{bookMessage}</p> : null}
        </article>

        {bookToDelete ? (
          <div className="modal-backdrop" role="presentation">
            <div className="delete-dialog book-delete-dialog" role="dialog" aria-modal="true" aria-labelledby="book-delete-title" aria-describedby="book-delete-description">
              <span className="delete-dialog-mark" aria-hidden="true">!</span>
              <h2 id="book-delete-title">{t("settings.books.delete_title")}</h2>
              <p id="book-delete-description">{t("settings.books.delete_description", { name: bookToDelete.name })}</p>
              <p className="correction-notice">{t("settings.books.delete_empty_only")}</p>
              <label className="book-delete-confirmation">
                <span>{t("settings.books.confirm_name", { name: bookToDelete.name })}</span>
                <input
                  autoFocus
                  aria-label={t("settings.books.confirm_name", { name: bookToDelete.name })}
                  value={bookDeleteConfirmation}
                  disabled={bookDeleteBusy}
                  onChange={(event) => setBookDeleteConfirmation(event.target.value)}
                />
              </label>
              {bookDeleteError ? <p className="dialog-error" role="alert">{t("settings.books.delete_error", { error: bookDeleteError })}</p> : null}
              <div className="correction-dialog-actions">
                <button className="secondary-button" type="button" disabled={bookDeleteBusy} onClick={() => setBookToDelete(null)}>{t("common.cancel")}</button>
                <button className="danger-button" type="button" disabled={bookDeleteBusy || bookDeleteConfirmation !== bookToDelete.name} onClick={handleBookDelete}>{t(bookDeleteBusy ? "settings.books.deleting" : "settings.books.confirm_delete")}</button>
              </div>
            </div>
          </div>
        ) : null}

        <article className="settings-card journal-deletion-card">
          <header className="settings-card-header">
            <span className="settings-glyph danger-glyph" aria-hidden="true">!</span>
            <div><p>{t("settings.journal_deletion.kicker")}</p><h2>{t("settings.journal_deletion.title")}</h2><small>{t("settings.journal_deletion.description", { name: activeBookName })}</small></div>
          </header>
          <div className="journal-deletion-actions">
            <button className="book-delete-button" type="button" disabled={!onJournalEntriesDelete || !activeBookName || journalDeletionBusy} onClick={() => openJournalDeletionDialog("current_month")}>{t("settings.journal_deletion.current_month")}</button>
            <button className="book-delete-button" type="button" disabled={!onJournalEntriesDelete || !activeBookName || journalDeletionBusy} onClick={() => openJournalDeletionDialog("fiscal_year")}>{t("settings.journal_deletion.fiscal_year", { year: fiscalYear })}</button>
            <button className="book-delete-button" type="button" disabled={!onJournalEntriesDelete || !activeBookName || journalDeletionBusy} onClick={() => openJournalDeletionDialog("all")}>{t("settings.journal_deletion.all")}</button>
          </div>
          <p className="journal-deletion-note">{t("settings.journal_deletion.note")}</p>
          {journalDeletionMessage ? <p className="settings-message" role="status">{journalDeletionMessage}</p> : null}
        </article>

        {journalDeletionScope ? (
          <div className="modal-backdrop" role="presentation">
            <div className="delete-dialog book-delete-dialog" role="dialog" aria-modal="true" aria-labelledby="journal-deletion-title" aria-describedby="journal-deletion-description">
              <span className="delete-dialog-mark" aria-hidden="true">!</span>
              <h2 id="journal-deletion-title">{t("settings.journal_deletion.dialog_title")}</h2>
              <p id="journal-deletion-description">{t("settings.journal_deletion.dialog_description", { name: activeBookName, scope: journalDeletionScopeLabel(journalDeletionScope) })}</p>
              <p className="correction-notice">{t("settings.journal_deletion.warning")}</p>
              <label className="book-delete-confirmation">
                <span>{t("settings.journal_deletion.confirm_name", { name: activeBookName })}</span>
                <input autoFocus aria-label={t("settings.journal_deletion.confirm_name", { name: activeBookName })} value={journalDeletionConfirmation} disabled={journalDeletionBusy} onChange={(event) => setJournalDeletionConfirmation(event.target.value)} />
              </label>
              {journalDeletionError ? <p className="dialog-error" role="alert">{t("settings.journal_deletion.error", { error: journalDeletionError })}</p> : null}
              <div className="correction-dialog-actions">
                <button className="secondary-button" type="button" disabled={journalDeletionBusy} onClick={() => setJournalDeletionScope(null)}>{t("common.cancel")}</button>
                <button className="danger-button" type="button" disabled={journalDeletionBusy || journalDeletionConfirmation !== activeBookName} onClick={handleJournalEntriesDelete}>{t(journalDeletionBusy ? "settings.journal_deletion.deleting" : "settings.journal_deletion.confirm_delete")}</button>
              </div>
            </div>
          </div>
        ) : null}

        <article className="settings-card">
          <header className="settings-card-header">
            <span className="settings-glyph" aria-hidden="true">Aa</span>
            <div><p>{t("settings.appearance.kicker")}</p><h2>{t("settings.appearance.title")}</h2><small>{t("settings.appearance.description")}</small></div>
          </header>
          <div className="settings-action-row appearance-setting-row">
            <p><strong>{t("language.label")}</strong><small>{t("settings.appearance.language_help")}</small></p>
            <label>
              <span className="sr-only">{t("language.label")}</span>
              <select aria-label={t("language.label")} value={locale} onChange={(event) => setLocale(event.target.value as "ja" | "en")}>
                <option value="ja">{t("language.ja")}</option>
                <option value="en">{t("language.en")}</option>
              </select>
            </label>
          </div>
          <div className="settings-action-row appearance-setting-row">
            <p><strong>{t("settings.appearance.theme")}</strong><small>{t("settings.appearance.theme_help")}</small></p>
            <label>
              <span className="sr-only">{t("settings.appearance.theme")}</span>
              <select aria-label={t("settings.appearance.theme")} value={themePreference} onChange={(event) => handleThemeChange(event.target.value as ThemePreference)}>
                <option value="system">{t("settings.appearance.theme_system")}</option>
                <option value="dark">{t("settings.appearance.theme_dark")}</option>
                <option value="light">{t("settings.appearance.theme_light")}</option>
              </select>
            </label>
          </div>
          <div className="settings-action-row appearance-setting-row">
            <p><strong>{t("settings.appearance.font_family")}</strong><small>{t("settings.appearance.help")}</small></p>
            <label>
              <span className="sr-only">{t("settings.appearance.font_family")}</span>
              <select aria-label={t("settings.appearance.font_family")} value={fontFamily} onChange={(event) => handleFontFamilyChange(event.target.value as FontFamily)}>
                <option value="gothic">{t("settings.appearance.gothic")}</option>
                <option value="mincho">{t("settings.appearance.mincho")}</option>
              </select>
            </label>
          </div>
        </article>

        <article className="settings-card">
          <header className="settings-card-header">
            <span className="settings-glyph" aria-hidden="true">TX</span>
            <div><p>{t("settings.consumption_tax.kicker")}</p><h2>{t("settings.consumption_tax.title")}</h2><small>{t("settings.consumption_tax.description")}</small></div>
          </header>
          <div className="settings-action-row">
            <p><strong>{t("settings.consumption_tax.business_status")}</strong><small>{t("settings.consumption_tax.input_behavior")}</small></p>
            <label>
              <span className="sr-only">{t("settings.consumption_tax.business_status")}</span>
              <select aria-label={t("settings.consumption_tax.business_status")} value={consumptionTaxStatus} disabled={taxStatusBusy} onChange={(event) => handleTaxStatusChange(event.target.value as ConsumptionTaxStatus)}>
                <option value="taxable">{t("settings.consumption_tax.taxable")}</option>
                <option value="exempt">{t("settings.consumption_tax.exempt")}</option>
              </select>
            </label>
          </div>
          {taxStatusError ? <p className="error-banner" role="alert">{t("settings.consumption_tax.error", { error: taxStatusError })}</p> : null}
          {taxStatusMessage ? <p className="settings-message" role="status">{taxStatusMessage}</p> : null}
        </article>

        <article className="settings-card">
          <header className="settings-card-header">
            <span className="settings-glyph" aria-hidden="true">DB</span>
            <div><p>{t("settings.database.kicker")}</p><h2>{t("settings.database.title")}</h2><small>{t("settings.database.description")}</small></div>
          </header>
          {databaseError ? <p className="error-banner" role="alert">{t("settings.database.error", { error: databaseError })}</p> : null}
          {databaseLocationError || database?.locationError ? <p className="error-banner" role="alert">{t("settings.database.change_error", { error: databaseLocationError ?? database?.locationError ?? "" })}</p> : null}
          {!database && !databaseError ? <p className="settings-loading" role="status">{t("settings.database.loading")}</p> : null}
          {database ? (
            <div className="database-details">
              <div><span>{t("settings.database.file_name")}</span><strong>{database.fileName}</strong></div>
              <div><span>{t("settings.database.size")}</span><strong>{formatFileSize(database.sizeBytes, locale)}</strong></div>
              <div className="database-path"><span>{t("settings.database.path")}</span><code>{database.path}</code></div>
              {database.pendingPath ? <div className="database-path"><span>{t("settings.database.pending_location")}</span><code>{database.pendingPath}</code></div> : null}
            </div>
          ) : null}
          <div className="settings-action-row">
            <p><strong>{t("settings.database.warning_title")}</strong><small>{t("settings.database.warning")}</small></p>
            <button className="primary-button" type="button" disabled={!database || revealing || databaseLocationBusy} onClick={handleReveal}>
              <span aria-hidden="true">↗</span>{t(revealing ? "settings.database.opening" : "settings.database.reveal")}
            </button>
          </div>
          <div className="settings-action-row database-location-row">
            <p><small>{t("settings.database.change_note")}</small></p>
            <div className="database-location-actions">
              <button className="secondary-button" type="button" disabled={!database || revealing || databaseLocationBusy} onClick={() => void handleChangeDatabaseLocation()}>{t(databaseLocationBusy ? "settings.database.changing_location" : "settings.database.change_location")}</button>
              {database?.pendingPath ? <button className="secondary-button" type="button" disabled={databaseLocationBusy} onClick={() => void handleCancelDatabaseLocation()}>{t("settings.database.cancel_location_change")}</button> : null}
            </div>
          </div>
          {database?.pendingPath ? <p className="settings-message" role="status">{t("settings.database.pending_note")}</p> : null}
          {databaseMessage ? <p className="settings-message" role="status">{databaseMessage}</p> : null}
        </article>

        <article className="settings-card">
          <header className="settings-card-header">
            <span className="settings-glyph" aria-hidden="true">BK</span>
            <div><p>{t("settings.backup.kicker")}</p><h2>{t("settings.backup.title")}</h2><small>{t("settings.backup.description")}</small></div>
          </header>
          <div className="settings-action-row">
            <p><small>{t("settings.backup.manual_description")}</small>{backupDestinationChanged ? <small role="status">{t("settings.backup.save_destination_first")}</small> : null}</p>
            <button className="primary-button" type="button" disabled={backupOperationBusy || !savedBackupDestination || backupDestinationChanged} aria-busy={backupBusy === "create"} onClick={handleCreateBackup}>
              {t(backupBusy === "create" ? "settings.backup.creating" : "settings.backup.now")}
            </button>
          </div>
          {backupError ? <p className="error-banner" role="alert">{t("settings.backup.error", { error: backupError })}</p> : null}
          {backupMessage ? <p className="settings-message" role="status">{backupMessage}</p> : null}
          {!editableAutomaticBackup && !backupError ? <p className="settings-loading" role="status">{t("settings.backup.loading_automatic")}</p> : null}
          {editableAutomaticBackup ? (
            <div className="automatic-backup-settings">
              <div className="automatic-backup-heading">
                <div><strong>{t("settings.backup.automatic_title")}</strong><small>{t("settings.backup.automatic_description")}</small></div>
                <label className="automatic-backup-toggle">
                  <input type="checkbox" aria-label={t("settings.backup.automatic_enabled")} checked={editableAutomaticBackup.enabled} disabled={backupOperationBusy} onChange={(event) => setAutomaticBackup({ ...editableAutomaticBackup, enabled: event.target.checked })} />
                  <span>{t(editableAutomaticBackup.enabled ? "settings.backup.enabled" : "settings.backup.disabled")}</span>
                </label>
              </div>
              <div className="automatic-backup-fields">
                <label>
                  <span>{t("settings.backup.interval")}</span>
                  <select aria-label={t("settings.backup.interval")} value={editableAutomaticBackup.intervalMinutes} disabled={backupOperationBusy} onChange={(event) => setAutomaticBackup({ ...editableAutomaticBackup, intervalMinutes: Number(event.target.value) })}>
                    {[15, 30, 60, 180, 360, 720, 1440].map((minutes) => <option key={minutes} value={minutes}>{t(`settings.backup.interval_${minutes}`)}</option>)}
                  </select>
                </label>
                <label>
                  <span>{t("settings.backup.retention_count")}</span>
                  <select aria-label={t("settings.backup.retention_count")} value={editableAutomaticBackup.retentionCount} disabled={backupOperationBusy} onChange={(event) => setAutomaticBackup({ ...editableAutomaticBackup, retentionCount: Number(event.target.value) })}>
                    {[1, 3, 5, 10, 20, 30, 50, 100].map((count) => <option key={count} value={count}>{t("settings.backup.retention_option", { count })}</option>)}
                  </select>
                </label>
              </div>
              <div className="backup-destination-row">
                <div><span>{t("settings.backup.destination")}</span><code>{editableAutomaticBackup.destinationDirectory}</code></div>
                <button className="secondary-button" type="button" disabled={backupOperationBusy} onClick={handleChooseBackupDestination}>{t("settings.backup.choose_destination")}</button>
              </div>
              <div className="automatic-backup-footer">
                <div>
                  {backupStatus ? runtimeLastBackupAt ? <small>{t("settings.backup.last_success", { date: new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: "short" }).format(new Date(runtimeLastBackupAt)) })}</small> : <small>{t("settings.backup.never_run")}</small> : <small>{t("settings.backup.loading_automatic")}</small>}
                  {runtimeBackupError ? <small className="automatic-backup-error" role="alert">{t("settings.backup.last_error", { error: runtimeBackupError })}</small> : null}
                </div>
                <button className="primary-button" type="button" disabled={backupOperationBusy} onClick={handleSaveAutomaticBackup}>{t(automaticBackupBusy ? "settings.backup.saving_automatic" : "settings.backup.save_automatic")}</button>
              </div>
            </div>
          ) : null}
          <div className="backup-section-heading">
            <strong>{t("settings.backup.automatic_history")}</strong>
            <small>{t("settings.backup.automatic_history_description")}</small>
          </div>
          <div className="backup-list" aria-label={t("settings.backup.automatic_list_label")}>
            {automaticBackups.length === 0 ? <p className="settings-loading">{t("settings.backup.automatic_empty")}</p> : automaticBackups.map((backup) => (
              <div className="backup-row" key={backup.fileName}>
                <div><strong>{backup.fileName}</strong><small>{new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: "short" }).format(new Date(backup.createdAt))} · {formatFileSize(backup.sizeBytes, locale)}</small></div>
                <button className="secondary-button" type="button" disabled={backupOperationBusy} onClick={() => handleRestore(backup.fileName)}>
                  {backupBusy === backup.fileName ? t("settings.backup.restoring") : t("settings.backup.restore")}
                </button>
              </div>
            ))}
          </div>
          <div className="backup-section-heading">
            <strong>{t("settings.backup.snapshot_title")}</strong><small>{t("settings.backup.snapshot_description")}</small>
          </div>
          <div className="backup-list" aria-label={t("settings.backup.snapshot_list_label")}>
            {backups.length === 0 ? <p className="settings-loading">{t("settings.backup.empty")}</p> : backups.map((backup) => (
              <div className="backup-row" key={backup.fileName}>
                <div><strong>{backup.fileName}</strong><small>{new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: "short" }).format(new Date(backup.createdAt))} · {formatFileSize(backup.sizeBytes, locale)}</small></div>
                <button className="secondary-button" type="button" disabled={backupOperationBusy} onClick={() => handleRestore(backup.fileName)}>
                  {backupBusy === backup.fileName ? t("settings.backup.restoring") : t("settings.backup.restore")}
                </button>
              </div>
            ))}
          </div>
        </article>

        <article className="settings-card">
          <header className="settings-card-header">
            <span className="settings-glyph" aria-hidden="true">CSV</span>
            <div><p>{t("settings.import.kicker")}</p><h2>{t("settings.import.title")}</h2><small>{t("settings.import.description")}</small></div>
          </header>
          <div className="csv-import-body">
            <button className="secondary-button csv-file-picker" type="button" disabled={importBusy} onClick={() => void handleCsvFile()}>{t("settings.import.file")}</button>
            {importFileName ? <p className="selected-file">{importFileName}</p> : null}
            {importBusy && !importPreview ? <p className="settings-loading" role="status">{t("settings.import.previewing")}</p> : null}
            {importError ? <p className="error-banner" role="alert">{t("settings.import.error", { error: importError })}</p> : null}
            {importPreview ? (
              <div className="import-preview" aria-label={t("settings.import.preview_label")}>
                <div><span>{t("settings.import.entries")}</span><strong>{importPreview.entryCount}</strong></div>
                <div><span>{t("settings.import.lines")}</span><strong>{importPreview.lineCount}</strong></div>
                <div><span>{t("common.debit")}</span><strong>{formatYen(importPreview.totalDebitMinor)}</strong></div>
                <div><span>{t("common.credit")}</span><strong>{formatYen(importPreview.totalCreditMinor)}</strong></div>
              </div>
            ) : null}
          </div>
          <div className="settings-action-row">
            <p><strong>{t("settings.import.draft_title")}</strong><small>{t("settings.import.draft_description")}</small></p>
            <button className="primary-button" type="button" disabled={!importPreview || importBusy} onClick={handleImport}>
              {t(importBusy && importPreview ? "settings.import.importing" : "settings.import.import")}
            </button>
          </div>
          {importMessage ? <p className="settings-message" role="status">{importMessage}</p> : null}
        </article>
      </div>
    </section>
  );
}
