import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { AppShell, type PageId } from "./components/AppShell";
import { BackupStatus, DatabaseProfileBanner } from "./components/BackupStatus";
import { LOCALE_STORAGE_KEY, useI18n } from "./i18n/context";
import { I18nProvider } from "./i18n/I18nProvider";
import type { Locale } from "./i18n/i18n";
import { todayLocalDate } from "./lib/local-date";
import { requestAutomaticBackupRefresh, startAutomaticBackupScheduler } from "./lib/automatic-backup";
import { completeInitialSetup, createBook, deleteBook, deleteJournalEntries, getDatabaseInfo, getSetupStatus, listBooks, setActiveBook, setBookConsumptionTaxStatus, type SetupStatus } from "./lib/tauri";
import { AccountsPage } from "./pages/AccountsPage";
import { DashboardPage } from "./pages/DashboardPage";
import { InitialSetupPage } from "./pages/InitialSetupPage";
import { JournalEntryPage } from "./pages/JournalEntryPage";
import { JournalBookPage } from "./pages/JournalBookPage";
import type { BookState, ConsumptionTaxStatus } from "./types/book";
import type { AutomaticBackupStatus, DatabaseInfo, JournalDeletionResult, JournalDeletionScope } from "./types/settings";

const FISCAL_YEAR_STORAGE_KEY = "ebi-kaikei.fiscal-year";
const GeneralLedgerPage=lazy(()=>import("./pages/GeneralLedgerPage").then((module)=>({default:module.GeneralLedgerPage})));
const TrialBalancePage=lazy(()=>import("./pages/TrialBalancePage").then((module)=>({default:module.TrialBalancePage})));
const SettingsPage=lazy(()=>import("./pages/SettingsPage").then((module)=>({default:module.SettingsPage})));
const ClosingOperationsPage=lazy(()=>import("./pages/ClosingOperationsPage").then((module)=>({default:module.ClosingOperationsPage})));
const AttachmentsPage=lazy(()=>import("./pages/AttachmentsPage").then((module)=>({default:module.AttachmentsPage})));
const AssistantPage=lazy(()=>import("./pages/AssistantPage").then((module)=>({default:module.AssistantPage})));

function initialFiscalYear(): number {
  const stored = Number(window.localStorage.getItem(FISCAL_YEAR_STORAGE_KEY));
  if (Number.isInteger(stored) && stored >= 1900 && stored <= 9999) return stored;
  return Number(todayLocalDate().slice(0, 4));
}

function AppContent() {
  const { setLocale, t } = useI18n();
  const [page, setPage] = useState<PageId>("dashboard");
  const [setupStatus, setSetupStatus] = useState<SetupStatus | null>(null);
  const [setupError, setSetupError] = useState<string | null>(null);
  const [isSavingSetup, setIsSavingSetup] = useState(false);
  const [bookState, setBookState] = useState<BookState | null>(null);
  const [bookError, setBookError] = useState<string | null>(null);
  const [databaseInfo, setDatabaseInfo] = useState<DatabaseInfo | null>(null);
  const [backupStatus, setBackupStatus] = useState<AutomaticBackupStatus | null>(null);
  const [isSwitchingBook, setIsSwitchingBook] = useState(false);
  const [fiscalYear, setFiscalYear] = useState(initialFiscalYear);
  const [isRestoringDatabase, setIsRestoringDatabase] = useState(false);
  const isRestoringDatabaseRef = useRef(false);
  const allowRestoredDatabaseReloadRef = useRef(false);
  const databaseInfoRequestRef = useRef(0);
  const [draftEntryId,setDraftEntryId]=useState<string|undefined>();
  const editorState=useRef({dirty:false,saving:false});
  const updateEditorState=useCallback((state:{dirty:boolean;saving:boolean})=>{editorState.current=state;},[]);
  const handleRestoreBusyChange=useCallback((isBusy:boolean)=>{
    const wasBusy = isRestoringDatabaseRef.current;
    isRestoringDatabaseRef.current=isBusy;
    setIsRestoringDatabase(isBusy);
    if (isBusy) setBackupStatus(null);
    else if (wasBusy) requestAutomaticBackupRefresh();
  },[]);
  const canLeave=useCallback(()=>{
    if (isRestoringDatabaseRef.current) return false;
    if (editorState.current.saving) return false;
    if (editorState.current.dirty && !window.confirm(t("journal.unsaved_confirm"))) return false;
    editorState.current={dirty:false,saving:false};return true;
  },[t]);
  const navigate=useCallback((next:PageId)=>{
    if (next!==page && !canLeave()) return;
    if (next === "journal" && page !== "journal-book") setDraftEntryId(undefined);
    setPage(next);
  },[page,canLeave]);
  useEffect(()=>{
    const beforeUnload=(event:BeforeUnloadEvent)=>{
      if (allowRestoredDatabaseReloadRef.current) {
        allowRestoredDatabaseReloadRef.current = false;
        return;
      }
      if(isRestoringDatabaseRef.current || editorState.current.dirty || editorState.current.saving){event.preventDefault();event.returnValue="";}
    };
    window.addEventListener("beforeunload",beforeUnload);
    let active=true;let unlisten:(()=>void)|undefined;
    if(isTauri()) void getCurrentWindow().onCloseRequested((event)=>{if(!canLeave()) event.preventDefault();}).then((cleanup)=>{if(active) unlisten=cleanup;else cleanup();});
    return ()=>{active=false;window.removeEventListener("beforeunload",beforeUnload);unlisten?.();};
  },[canLeave]);

  useEffect(() => {
    let active = true;
    const requestId = ++databaseInfoRequestRef.current;
    getDatabaseInfo()
      .then((info) => {
        if (active && requestId === databaseInfoRequestRef.current) setDatabaseInfo(info);
      })
      .catch(() => {
        // Test profile information is advisory; database startup should not depend on it.
      });
    return () => {
      active = false;
      databaseInfoRequestRef.current += 1;
    };
  }, []);

  useEffect(() => {
    let active = true;
    getSetupStatus()
      .then((status) => {
        if (!active) return;
        setSetupStatus(status);
        if (status.completed && status.locale && !window.localStorage.getItem(LOCALE_STORAGE_KEY)) setLocale(status.locale);
      })
      .catch((error: unknown) => {
        if (active) setSetupError(error instanceof Error ? error.message : String(error));
      });
    return () => {
      active = false;
    };
  }, [setLocale]);

  useEffect(() => {
    if (!setupStatus?.completed) return;
    let active = true;
    listBooks()
      .then((state) => {
        if (active) setBookState(state);
      })
      .catch((error: unknown) => {
        if (active) setBookError(error instanceof Error ? error.message : String(error));
      });
    return () => {
      active = false;
    };
  }, [setupStatus?.completed]);

  const publishAutomaticBackupStatus = useCallback((status: AutomaticBackupStatus) => {
    if (!isRestoringDatabaseRef.current) setBackupStatus(status);
  }, []);
  useEffect(() => {
    if (!setupStatus?.completed) return;
    return startAutomaticBackupScheduler(undefined, publishAutomaticBackupStatus);
  }, [setupStatus?.completed, publishAutomaticBackupStatus]);

  const handleDatabaseRestored = useCallback(() => {
    isRestoringDatabaseRef.current = true;
    allowRestoredDatabaseReloadRef.current = true;
    setBackupStatus(null);
    setDatabaseInfo(null);
    databaseInfoRequestRef.current += 1;
    window.location.reload();
  }, []);

  const handleSetupComplete = useCallback(async (locale: Locale) => {
    setIsSavingSetup(true);
    setSetupError(null);
    try {
      const status = await completeInitialSetup(locale);
      setLocale(locale);
      setSetupStatus(status);
    } catch (error) {
      setSetupError(error instanceof Error ? error.message : String(error));
    } finally {
      setIsSavingSetup(false);
    }
  }, [setLocale]);

  const handleBookChange = useCallback(async (bookId: string) => {
    if (!canLeave()) return;
    setDraftEntryId(undefined);
    setIsSwitchingBook(true);
    setBookError(null);
    try {
      setBookState(await setActiveBook(bookId));
    } catch (error) {
      setBookError(error instanceof Error ? error.message : String(error));
    } finally {
      setIsSwitchingBook(false);
    }
  }, [canLeave]);

  const handleBookCreate = useCallback(async (name: string) => {
    setBookError(null);
    try {
      setBookState(await createBook(name));
    } catch (error) {
      setBookError(error instanceof Error ? error.message : String(error));
      throw error;
    }
  }, []);

  const handleBookDelete = useCallback(async (bookId: string) => {
    setBookError(null);
    try {
      setBookState(await deleteBook(bookId));
    } catch (error) {
      setBookError(error instanceof Error ? error.message : String(error));
      throw error;
    }
  }, []);

  const handleJournalEntriesDelete = useCallback((bookId: string, scope: JournalDeletionScope): Promise<JournalDeletionResult> => (
    deleteJournalEntries(bookId, scope, todayLocalDate(), fiscalYear)
  ), [fiscalYear]);

  const handleFiscalYearChange = useCallback((year: number) => {
    if (!canLeave()) return;
    const nextYear = Math.min(9999, Math.max(1900, year));
    window.localStorage.setItem(FISCAL_YEAR_STORAGE_KEY, String(nextYear));
    setFiscalYear(nextYear);
  }, [canLeave]);

  const handleConsumptionTaxStatusChange = useCallback(async (bookId: string, status: ConsumptionTaxStatus) => {
    setBookError(null);
    try {
      setBookState(await setBookConsumptionTaxStatus(bookId, status));
    } catch (error) {
      setBookError(error instanceof Error ? error.message : String(error));
      throw error;
    }
  }, []);

  const databaseProfileBanner = <DatabaseProfileBanner databaseInfo={databaseInfo} />;
  const globalBackupStatus = setupStatus?.completed
    ? <BackupStatus status={backupStatus} onOpenSettings={() => navigate("settings")} />
    : null;

  if (!setupStatus) {
    if (setupError) {
      return (
        <>{databaseProfileBanner}<main className="setup-page">
          <section className="setup-card setup-status" role="alert">
            <h1>{t("setup.load_error_title")}</h1>
            <p>{t("setup.error", { error: setupError })}</p>
          </section>
        </main></>
      );
    }
    return <>{databaseProfileBanner}<main className="setup-page"><p className="setup-loading" role="status">{t("setup.loading")}</p></main></>;
  }

  if (!setupStatus.completed) {
    return (
      <>{databaseProfileBanner}<InitialSetupPage
        accountCount={setupStatus.defaultAccountCount}
        error={setupError}
        isSaving={isSavingSetup}
        onComplete={handleSetupComplete}
      /></>
    );
  }

  if (!bookState) {
    if (bookError) {
      return (
        <>{databaseProfileBanner}{globalBackupStatus}<main className="setup-page">
          <section className="setup-card setup-status" role="alert">
            <h1>{t("books.load_error_title")}</h1>
            <p>{t("books.load_error", { error: bookError })}</p>
          </section>
        </main></>
      );
    }
    return <>{databaseProfileBanner}{globalBackupStatus}<main className="setup-page"><p className="setup-loading" role="status">{t("books.loading")}</p></main></>;
  }

  const activeBook = bookState.books.find((book) => book.id === bookState.activeBookId) ?? bookState.books[0];

  return (
    <>
      {databaseProfileBanner}
      {globalBackupStatus}
      {isRestoringDatabase ? <p className="app-restore-status" role="status">{t("settings.backup.restore_busy")}</p> : null}
      <div data-testid="app-restore-interaction-surface" inert={isRestoringDatabase} aria-busy={isRestoringDatabase}>
        <AppShell
          activeBook={activeBook}
          activePage={page}
          books={bookState.books}
          bookError={bookError}
          fiscalYear={fiscalYear}
          isSwitchingBook={isSwitchingBook}
          onBookChange={handleBookChange}
          onFiscalYearChange={handleFiscalYearChange}
          onNavigate={navigate}
        >
          <Suspense fallback={<p role="status">{t("common.loading")}</p>}>
            {page === "dashboard" ? <DashboardPage bookId={activeBook.id} fiscalYear={fiscalYear} onNavigate={setPage} onStartJournal={() => setPage("journal")} /> : null}
            {page === "accounts" ? <AccountsPage bookId={activeBook.id} key={`accounts-${activeBook.id}`} /> : null}
            {page === "journal" ? <JournalEntryPage bookId={activeBook.id} fiscalYear={fiscalYear} consumptionTaxStatus={activeBook.consumptionTaxStatus} draftEntryId={draftEntryId} onEditorStateChange={updateEditorState} key={`journal-${activeBook.id}-${draftEntryId??"new"}`} /> : null}
            {page === "journal-book" ? <JournalBookPage bookId={activeBook.id} fiscalYear={fiscalYear} onResumeDraft={(id)=>{setDraftEntryId(id);setPage("journal");}} key={`journal-book-${activeBook.id}-${fiscalYear}`} /> : null}
            {page === "ledger" ? <GeneralLedgerPage bookId={activeBook.id} fiscalYear={fiscalYear} key={`ledger-${activeBook.id}-${fiscalYear}`} /> : null}
            {page === "trial-balance" ? <TrialBalancePage bookId={activeBook.id} fiscalYear={fiscalYear} key={`trial-balance-${activeBook.id}-${fiscalYear}`} /> : null}
            {page === "closing" ? <ClosingOperationsPage bookId={activeBook.id} fiscalYear={fiscalYear} key={`closing-${activeBook.id}-${fiscalYear}`} /> : null}
            {page === "attachments" ? <AttachmentsPage bookId={activeBook.id} fiscalYear={fiscalYear} key={`attachments-${activeBook.id}-${fiscalYear}`} /> : null}
            {page === "assistant" ? <AssistantPage bookId={activeBook.id} bookName={activeBook.name} key={`assistant-${activeBook.id}`} onEditorStateChange={updateEditorState} /> : null}
            {page === "settings" ? <SettingsPage bookId={activeBook.id} fiscalYear={fiscalYear} books={bookState.books} activeBookId={activeBook.id} consumptionTaxStatus={activeBook.consumptionTaxStatus} backupStatus={backupStatus} onBookCreate={handleBookCreate} onBookDelete={handleBookDelete} onJournalEntriesDelete={(scope) => handleJournalEntriesDelete(activeBook.id, scope)} onConsumptionTaxStatusChange={(status) => handleConsumptionTaxStatusChange(activeBook.id, status)} onRestoreBusyChange={handleRestoreBusyChange} onDatabaseRestored={handleDatabaseRestored} /> : null}
          </Suspense>
        </AppShell>
      </div>
    </>
  );
}

export function App() {
  return <I18nProvider><AppContent /></I18nProvider>;
}
