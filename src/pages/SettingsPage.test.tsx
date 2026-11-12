import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SettingsPage } from "./SettingsPage";

const mocks = vi.hoisted(() => ({
  getAccountingPeriod:vi.fn(),
  setAccountingPeriod:vi.fn(),
  createBackup: vi.fn(),
  getAutomaticBackupSettings: vi.fn(),
  getDatabaseInfo: vi.fn(),
  selectDatabaseDirectory: vi.fn(),
  scheduleDatabaseRelocation: vi.fn(),
  cancelDatabaseRelocation: vi.fn(),
  importSelectedJournalCsv: vi.fn(),
  listAutomaticBackups: vi.fn(),
  listBackups: vi.fn(),
  selectJournalCsv: vi.fn(),
  restoreBackup: vi.fn(),
  saveAutomaticBackupSettings: vi.fn(),
  selectBackupDirectory: vi.fn(),
  revealDatabaseFile: vi.fn(),
  setLocale: vi.fn()
}));

vi.mock("../i18n/context", () => ({
  useI18n: () => ({ locale: "ja", setLocale: mocks.setLocale, t: (key: string, params?: Record<string, string | number>) => {
    if (key === "settings.backup.last_error") return `${key}: ${params?.error ?? ""}`;
    if (key === "settings.database.change_error") return `${key}: ${params?.error ?? ""}`;
    if (key === "settings.backup.last_success") return `${key}: ${params?.date ?? ""}`;
    if (key === "settings.backup.created") return `${key}: ${params?.fileName ?? ""}`;
    if (key === "settings.backup.error") return `${key}: ${params?.error ?? ""}`;
    return key;
  } })
}));

vi.mock("../lib/tauri", () => ({
  getAccountingPeriod:mocks.getAccountingPeriod,
  setAccountingPeriod:mocks.setAccountingPeriod,
  createBackup: mocks.createBackup,
  getAutomaticBackupSettings: mocks.getAutomaticBackupSettings,
  getDatabaseInfo: mocks.getDatabaseInfo,
  selectDatabaseDirectory: mocks.selectDatabaseDirectory,
  scheduleDatabaseRelocation: mocks.scheduleDatabaseRelocation,
  cancelDatabaseRelocation: mocks.cancelDatabaseRelocation,
  importSelectedJournalCsv: mocks.importSelectedJournalCsv,
  listAutomaticBackups: mocks.listAutomaticBackups,
  listBackups: mocks.listBackups,
  selectJournalCsv: mocks.selectJournalCsv,
  restoreBackup: mocks.restoreBackup,
  saveAutomaticBackupSettings: mocks.saveAutomaticBackupSettings,
  selectBackupDirectory: mocks.selectBackupDirectory,
  revealDatabaseFile: mocks.revealDatabaseFile
}));

beforeEach(() => {
  mocks.getAccountingPeriod.mockReset().mockResolvedValue({bookId:"book-business-income",fiscalYear:2026,isClosed:false});
  mocks.setAccountingPeriod.mockReset().mockResolvedValue({bookId:"book-business-income",fiscalYear:2026,isClosed:true});
  vi.stubGlobal("confirm", vi.fn(() => true));
  window.localStorage.clear();
  delete document.documentElement.dataset.fontFamily;
  delete document.documentElement.dataset.theme;
  delete document.documentElement.dataset.themePreference;
  mocks.createBackup.mockReset();
  mocks.getAutomaticBackupSettings.mockReset().mockResolvedValue({
    enabled: false,
    intervalMinutes: 60,
    retentionCount: 10,
    destinationDirectory: "C:\\Users\\test\\Backups",
    lastBackupAt: null,
    lastError: null
  });
  mocks.getDatabaseInfo.mockReset().mockResolvedValue({
    path: "C:\\Users\\test\\AppData\\accounting.sqlite",
    fileName: "accounting.sqlite",
    sizeBytes: 2048
  });
  mocks.revealDatabaseFile.mockReset().mockResolvedValue(undefined);
  mocks.selectDatabaseDirectory.mockReset().mockResolvedValue(null);
  mocks.scheduleDatabaseRelocation.mockReset();
  mocks.cancelDatabaseRelocation.mockReset();
  mocks.importSelectedJournalCsv.mockReset();
  mocks.listAutomaticBackups.mockReset().mockResolvedValue([]);
  mocks.listBackups.mockReset().mockResolvedValue([]);
  mocks.selectJournalCsv.mockReset();
  mocks.restoreBackup.mockReset();
  mocks.saveAutomaticBackupSettings.mockReset();
  mocks.selectBackupDirectory.mockReset();
  mocks.setLocale.mockReset();
});

describe("SettingsPage", () => {
  it("updates live backup runtime status while preserving unsaved settings", async () => {
    const initialSettings = {
      enabled: false,
      intervalMinutes: 60,
      retentionCount: 10,
      destinationDirectory: "C:\\Users\\test\\Backups",
      lastBackupAt: null,
      lastError: null
    };
    const props = {
      bookId: "book-business-income",
      backupStatus: { settings: initialSettings, error: null }
    };
    const user = userEvent.setup();
    const { rerender } = render(<SettingsPage {...props} />);
    const enabled = await screen.findByRole("checkbox", { name: "settings.backup.automatic_enabled" });
    await user.click(enabled);
    await user.selectOptions(screen.getByRole("combobox", { name: "settings.backup.retention_count" }), "20");

    rerender(<SettingsPage {...props} backupStatus={{
      settings: { ...initialSettings, lastBackupAt: "2026-10-15T02:00:00Z", lastError: "scheduler IPC failed" },
      error: "scheduler IPC failed"
    }} />);

    expect(enabled).toBeChecked();
    expect(screen.getByRole("combobox", { name: "settings.backup.retention_count" })).toHaveValue("20");
    expect(await screen.findByText(/settings\.backup\.last_error/)).toBeInTheDocument();
    expect(screen.getByText(/scheduler IPC failed/)).toBeInTheDocument();
    expect(screen.queryByText("settings.backup.never_run")).not.toBeInTheDocument();
    expect(screen.getByText(/^settings\.backup\.last_success:/)).toBeInTheDocument();
    await waitFor(() => expect(mocks.listAutomaticBackups.mock.calls.length).toBeGreaterThanOrEqual(3));
  });

  it("preserves edits when the initial backup settings request resolves late", async () => {
    const initialSettings = {
      enabled: true,
      intervalMinutes: 60,
      retentionCount: 10,
      destinationDirectory: "C:\\Users\\test\\Backups",
      lastBackupAt: null,
      lastError: null
    };
    let resolveSettings!: (value: typeof initialSettings) => void;
    mocks.getAutomaticBackupSettings.mockReturnValueOnce(new Promise((resolve) => { resolveSettings = resolve; }));
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" backupStatus={{ settings: initialSettings, error: null }} />);

    const enabled = await screen.findByRole("checkbox", { name: "settings.backup.automatic_enabled" });
    await user.click(enabled);
    await user.selectOptions(screen.getByRole("combobox", { name: "settings.backup.retention_count" }), "20");

    resolveSettings(initialSettings);
    await waitFor(() => expect(screen.getByRole("combobox", { name: "settings.backup.retention_count" })).toHaveValue("20"));
    expect(enabled).not.toBeChecked();
  });

  it("requests a scheduler check after saving automatic backup settings", async () => {
    const refresh = vi.fn();
    window.addEventListener("ebi-kaikei:automatic-backup-refresh", refresh);
    mocks.saveAutomaticBackupSettings.mockResolvedValue({
      enabled: false,
      intervalMinutes: 60,
      retentionCount: 10,
      destinationDirectory: "C:\\Users\\test\\Backups",
      lastBackupAt: null,
      lastError: null
    });
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" />);
    await screen.findByRole("checkbox", { name: "settings.backup.automatic_enabled" });
    await user.click(screen.getByRole("button", { name: "settings.backup.save_automatic" }));
    await waitFor(() => expect(mocks.saveAutomaticBackupSettings).toHaveBeenCalled());
    expect(refresh).toHaveBeenCalled();
    window.removeEventListener("ebi-kaikei:automatic-backup-refresh", refresh);
  });

  it("closes the selected book year and offers reopening", async ()=>{
    const user=userEvent.setup();render(<SettingsPage bookId="book-business-income" fiscalYear={2026} />);
    await screen.findByText("settings.period.open");await user.click(screen.getByRole("button",{name:"settings.period.close"}));
    expect(mocks.setAccountingPeriod).toHaveBeenCalledWith("book-business-income",2026,true);
    expect(await screen.findByText("settings.period.closed")).toBeInTheDocument();expect(screen.getByRole("button",{name:"settings.period.reopen"})).toBeEnabled();
  });
  it("keeps a period open after cancellation or a draft rejection, then permits retry and reopening", async () => {
    const confirm = vi.fn(() => false);
    vi.stubGlobal("confirm", confirm);
    mocks.setAccountingPeriod
      .mockRejectedValueOnce(new Error("year still has drafts"))
      .mockResolvedValueOnce({ bookId: "book-business-income", fiscalYear: 2026, isClosed: true })
      .mockResolvedValueOnce({ bookId: "book-business-income", fiscalYear: 2026, isClosed: false });
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" fiscalYear={2026} />);

    await screen.findByText("settings.period.open");
    await user.click(screen.getByRole("button", { name: "settings.period.close" }));
    expect(confirm).toHaveBeenCalledWith("settings.period.confirm_close");
    expect(mocks.setAccountingPeriod).not.toHaveBeenCalled();

    confirm.mockReturnValue(true);
    await user.click(screen.getByRole("button", { name: "settings.period.close" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("year still has drafts");
    expect(screen.getByText("settings.period.open")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "settings.period.close" }));
    expect(await screen.findByText("settings.period.closed")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "settings.period.reopen" }));
    expect(await screen.findByText("settings.period.open")).toBeInTheDocument();
    expect(mocks.setAccountingPeriod.mock.calls).toEqual([
      ["book-business-income", 2026, true],
      ["book-business-income", 2026, true],
      ["book-business-income", 2026, false]
    ]);
  });
  it("creates a named book from settings", async () => {
    const onBookCreate = vi.fn().mockResolvedValue(undefined);
    const user = userEvent.setup();
    render(
      <SettingsPage
        bookId="book-business-income"
        activeBookId="book-business-income"
        books={[{ id: "book-business-income", name: "事業所得", consumptionTaxStatus: "taxable" }]}
        onBookCreate={onBookCreate}
      />
    );

    await user.type(screen.getByRole("textbox", { name: "settings.books.name" }), "オンラインショップ");
    await user.click(screen.getByRole("button", { name: "settings.books.create" }));

    expect(onBookCreate).toHaveBeenCalledWith("オンラインショップ");
    expect(await screen.findByText("settings.books.created")).toBeInTheDocument();
  });

  it("requires the exact book name before deleting an empty book", async () => {
    const onBookDelete = vi.fn().mockResolvedValue(undefined);
    const user = userEvent.setup();
    render(
      <SettingsPage
        bookId="book-online"
        activeBookId="book-online"
        books={[
          { id: "book-business-income", name: "事業所得", consumptionTaxStatus: "taxable" },
          { id: "book-online", name: "オンラインショップ", consumptionTaxStatus: "taxable" }
        ]}
        onBookDelete={onBookDelete}
      />
    );

    const row = screen.getByText("オンラインショップ").closest(".book-settings-row");
    expect(row).not.toBeNull();
    await user.click(within(row as HTMLElement).getByRole("button", { name: "settings.books.delete_label" }));
    const dialog = screen.getByRole("dialog", { name: "settings.books.delete_title" });
    const confirm = within(dialog).getByRole("button", { name: "settings.books.confirm_delete" });
    expect(confirm).toBeDisabled();

    await user.type(within(dialog).getByRole("textbox", { name: "settings.books.confirm_name" }), "オンラインショップ");
    await user.click(confirm);

    expect(onBookDelete).toHaveBeenCalledWith("book-online");
    expect(await screen.findByText("settings.books.deleted")).toBeInTheDocument();
  });

  it("separates journal cleanup from book deletion and requires the exact book name", async () => {
    const onJournalEntriesDelete = vi.fn().mockResolvedValue({
      deletedEntryCount: 3,
      deletedAttachmentCount: 1,
      failedAttachmentFileCount: 0
    });
    const user = userEvent.setup();
    render(
      <SettingsPage
        bookId="book-business-income"
        fiscalYear={2026}
        activeBookId="book-business-income"
        books={[{ id: "book-business-income", name: "事業所得", consumptionTaxStatus: "taxable" }]}
        onJournalEntriesDelete={onJournalEntriesDelete}
      />
    );

    expect(screen.getByRole("button", { name: "settings.journal_deletion.current_month" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "settings.journal_deletion.fiscal_year" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "settings.journal_deletion.all" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "settings.journal_deletion.current_month" }));
    const dialog = screen.getByRole("dialog", { name: "settings.journal_deletion.dialog_title" });
    const confirm = within(dialog).getByRole("button", { name: "settings.journal_deletion.confirm_delete" });
    expect(confirm).toBeDisabled();

    await user.type(within(dialog).getByRole("textbox", { name: "settings.journal_deletion.confirm_name" }), "事業所得");
    await user.click(confirm);

    expect(onJournalEntriesDelete).toHaveBeenCalledWith("current_month");
    expect(await screen.findByText("settings.journal_deletion.deleted")).toBeInTheDocument();
  });

  it("switches the application language from settings", async () => {
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" />);

    await user.selectOptions(
      screen.getByRole("combobox", { name: "language.label" }),
      "en"
    );

    expect(mocks.setLocale).toHaveBeenCalledWith("en");
  });

  it("switches the application font family and saves the preference", async () => {
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" />);

    await user.selectOptions(
      screen.getByRole("combobox", { name: "settings.appearance.font_family" }),
      "mincho"
    );

    expect(window.localStorage.getItem("ebi-kaikei.font-family")).toBe("mincho");
    expect(document.documentElement).toHaveAttribute("data-font-family", "mincho");
  });

  it("switches the application theme and saves the preference", async () => {
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" />);

    await user.selectOptions(
      screen.getByRole("combobox", { name: "settings.appearance.theme" }),
      "dark"
    );

    expect(window.localStorage.getItem("ebi-kaikei.theme")).toBe("dark");
    expect(document.documentElement).toHaveAttribute("data-theme-preference", "dark");
    expect(document.documentElement).toHaveAttribute("data-theme", "dark");
  });

  it("saves the tax-exempt business setting", async () => {
    const onConsumptionTaxStatusChange = vi.fn().mockResolvedValue(undefined);
    const user = userEvent.setup();
    render(
      <SettingsPage
        bookId="book-business-income"
        consumptionTaxStatus="taxable"
        onConsumptionTaxStatusChange={onConsumptionTaxStatusChange}
      />
    );

    await user.selectOptions(
      screen.getByRole("combobox", { name: "settings.consumption_tax.business_status" }),
      "exempt"
    );

    expect(onConsumptionTaxStatusChange).toHaveBeenCalledWith("exempt");
    expect(await screen.findByText("settings.consumption_tax.saved")).toBeInTheDocument();
  });

  it("データベース情報を表示してファイルマネージャーを開ける", async () => {
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" />);

    expect(await screen.findByText("accounting.sqlite")).toBeInTheDocument();
    expect(screen.getByText("C:\\Users\\test\\AppData\\accounting.sqlite")).toBeInTheDocument();
    expect(screen.getByText("2 KB")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /settings.database.reveal/ }));

    expect(mocks.revealDatabaseFile).toHaveBeenCalledTimes(1);
    expect(await screen.findByText("settings.database.revealed")).toBeInTheDocument();
  });

  it("schedules a confirmed location change for next startup while retaining the current path", async () => {
    mocks.selectDatabaseDirectory.mockResolvedValue("D:\\Accounting");
    mocks.scheduleDatabaseRelocation.mockResolvedValue({
      path: "C:\\Users\\test\\AppData\\accounting.sqlite", fileName: "accounting.sqlite", sizeBytes: 2048,
      pendingPath: "D:\\Accounting\\accounting.sqlite"
    });
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" />);
    await screen.findByText("accounting.sqlite");
    await user.click(screen.getByRole("button", { name: "settings.database.change_location" }));
    expect(window.confirm).toHaveBeenCalled();
    expect(mocks.scheduleDatabaseRelocation).toHaveBeenCalledWith("D:\\Accounting");
    expect(await screen.findByText("D:\\Accounting\\accounting.sqlite")).toBeInTheDocument();
    expect(screen.getByText("C:\\Users\\test\\AppData\\accounting.sqlite")).toBeInTheDocument();
    expect(screen.getByText("settings.database.pending_note")).toBeInTheDocument();
  });

  it("does not schedule a move when the folder picker or confirmation is cancelled", async () => {
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" />);
    await screen.findByText("accounting.sqlite");
    await user.click(screen.getByRole("button", { name: "settings.database.change_location" }));
    expect(window.confirm).not.toHaveBeenCalled();
    expect(mocks.scheduleDatabaseRelocation).not.toHaveBeenCalled();
    mocks.selectDatabaseDirectory.mockResolvedValue("D:\\Accounting");
    vi.mocked(window.confirm).mockReturnValueOnce(false);
    await user.click(screen.getByRole("button", { name: "settings.database.change_location" }));
    expect(mocks.scheduleDatabaseRelocation).not.toHaveBeenCalled();
  });

  it("keeps location actions disabled while a change is being scheduled and reports failures", async () => {
    mocks.selectDatabaseDirectory.mockResolvedValue("D:\\Accounting");
    let rejectMove!: (error: Error) => void;
    mocks.scheduleDatabaseRelocation.mockReturnValue(new Promise((_resolve, reject) => { rejectMove = reject; }));
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" />);
    await screen.findByText("accounting.sqlite");
    await user.click(screen.getByRole("button", { name: "settings.database.change_location" }));
    expect(await screen.findByRole("button", { name: "settings.database.changing_location" })).toBeDisabled();
    expect(screen.getByRole("button", { name: /settings.database.reveal/ })).toBeDisabled();
    rejectMove(new Error("Folder is not empty"));
    expect(await screen.findByRole("alert")).toHaveTextContent("settings.database.change_error");
    expect(screen.getByRole("button", { name: "settings.database.change_location" })).toBeEnabled();
    expect(screen.queryByText("settings.database.pending_note")).not.toBeInTheDocument();
  });

  it("shows a pending move after reopening Settings and allows cancellation", async () => {
    mocks.getDatabaseInfo.mockResolvedValue({
      path: "C:\\Users\\test\\AppData\\accounting.sqlite", fileName: "accounting.sqlite", sizeBytes: 2048,
      pendingPath: "D:\\Accounting\\accounting.sqlite"
    });
    mocks.cancelDatabaseRelocation.mockResolvedValue({
      path: "C:\\Users\\test\\AppData\\accounting.sqlite", fileName: "accounting.sqlite", sizeBytes: 2048,
      pendingPath: null
    });
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" />);
    expect(await screen.findByText("D:\\Accounting\\accounting.sqlite")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "settings.database.cancel_location_change" }));
    expect(mocks.cancelDatabaseRelocation).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(screen.queryByText("D:\\Accounting\\accounting.sqlite")).not.toBeInTheDocument());
    expect(screen.getByText("C:\\Users\\test\\AppData\\accounting.sqlite")).toBeInTheDocument();
  });

  it("displays a startup relocation failure while keeping the original database available", async () => {
    mocks.getDatabaseInfo.mockResolvedValue({
      path: "C:\\Users\\test\\AppData\\accounting.sqlite", fileName: "accounting.sqlite", sizeBytes: 2048,
      locationError: "Destination unavailable"
    });
    render(<SettingsPage bookId="book-business-income" />);
    expect(await screen.findByRole("alert")).toHaveTextContent("Destination unavailable");
    expect(screen.getByText("C:\\Users\\test\\AppData\\accounting.sqlite")).toBeInTheDocument();
  });

  it("creates and restores an online backup", async () => {
    const backup = { fileName: "ebi-kaikei-backup-20260813.sqlite", createdAt: "2026-08-13T00:00:00Z", sizeBytes: 4096 };
    mocks.createBackup.mockResolvedValue(backup);
    mocks.restoreBackup.mockResolvedValue({ restoredFileName: backup.fileName, safetyBackupFileName: "ebi-kaikei-pre-restore.sqlite" });
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" />);

    await user.click(await screen.findByRole("button", { name: "settings.backup.now" }));
    expect(mocks.createBackup).toHaveBeenCalledTimes(1);
    expect(await screen.findByText(backup.fileName)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "settings.backup.restore" }));
    expect(mocks.restoreBackup).toHaveBeenCalledWith(backup.fileName);
  });

  it("offers Backup now before automatic settings and creates a retained manual snapshot even when scheduling is off", async () => {
    const backup = { fileName: "ebi-kaikei-backup-now.sqlite", createdAt: "2026-11-13T00:00:00Z", sizeBytes: 4096 };
    mocks.createBackup.mockResolvedValue(backup);
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" />);
    const now = screen.getByRole("button", { name: "settings.backup.now" });
    await waitFor(() => expect(now).toBeEnabled());
    expect(now.compareDocumentPosition(screen.getByText("settings.backup.automatic_title")) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.getByRole("checkbox", { name: "settings.backup.automatic_enabled" })).not.toBeChecked();
    await user.click(now);
    expect(mocks.createBackup).toHaveBeenCalledTimes(1);
    expect(await screen.findByText(`settings.backup.created: ${backup.fileName}`)).toHaveAttribute("role", "status");
    expect(within(screen.getByLabelText("settings.backup.snapshot_list_label")).getByText(backup.fileName)).toBeVisible();
    expect(within(screen.getByLabelText("settings.backup.automatic_list_label")).queryByText(backup.fileName)).not.toBeInTheDocument();
    expect(mocks.saveAutomaticBackupSettings).not.toHaveBeenCalled();
    expect(now).toBeEnabled();
  });

  it("locks backup actions during manual creation and restores them after completion", async () => {
    const backup = { fileName: "ebi-kaikei-backup-new.sqlite", createdAt: "2026-11-13T00:00:00Z", sizeBytes: 4096 };
    let finish!: (value: typeof backup) => void;
    mocks.createBackup.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
    mocks.listBackups.mockResolvedValue([{ ...backup, fileName: "ebi-kaikei-backup-old.sqlite" }]);
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" />);
    const now = screen.getByRole("button", { name: "settings.backup.now" });
    await waitFor(() => expect(now).toBeEnabled());
    await user.dblClick(now);
    const creating = screen.getByRole("button", { name: "settings.backup.creating" });
    expect(creating).toBeDisabled();
    expect(creating).toHaveAttribute("aria-busy", "true");
    expect(screen.getByRole("button", { name: "settings.backup.restore" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "settings.backup.save_automatic" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "settings.backup.choose_destination" })).toBeDisabled();
    expect(mocks.createBackup).toHaveBeenCalledTimes(1);
    finish(backup);
    expect(await screen.findByText(`settings.backup.created: ${backup.fileName}`)).toBeVisible();
    expect(screen.getByRole("button", { name: "settings.backup.now" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "settings.backup.save_automatic" })).toBeEnabled();
  });

  it("shows a failed manual backup without adding a snapshot and allows retry", async () => {
    const backup = { fileName: "ebi-kaikei-backup-retry.sqlite", createdAt: "2026-11-13T00:00:00Z", sizeBytes: 4096 };
    mocks.createBackup.mockRejectedValueOnce(new Error("Disk full")).mockResolvedValueOnce(backup);
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" />);
    await user.click(await screen.findByRole("button", { name: "settings.backup.now" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Disk full");
    expect(screen.getByLabelText("settings.backup.snapshot_list_label")).toHaveTextContent("settings.backup.empty");
    expect(screen.queryByText(/^settings\.backup\.created:/)).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "settings.backup.now" }));
    expect(await screen.findByText(`settings.backup.created: ${backup.fileName}`)).toBeVisible();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(mocks.createBackup).toHaveBeenCalledTimes(2);
  });

  it("requires saving a changed destination before Backup now without saving settings implicitly", async () => {
    mocks.selectBackupDirectory.mockResolvedValue("D:\\New Backups");
    mocks.saveAutomaticBackupSettings.mockResolvedValue({ enabled: false, intervalMinutes: 60, retentionCount: 10, destinationDirectory: "D:\\New Backups", lastBackupAt: null, lastError: null });
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" />);
    const now = screen.getByRole("button", { name: "settings.backup.now" });
    await waitFor(() => expect(now).toBeEnabled());
    await user.click(screen.getByRole("button", { name: "settings.backup.choose_destination" }));
    expect(now).toBeDisabled();
    expect(screen.getByText("settings.backup.save_destination_first")).toHaveAttribute("role", "status");
    expect(mocks.createBackup).not.toHaveBeenCalled();
    expect(mocks.saveAutomaticBackupSettings).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "settings.backup.save_automatic" }));
    await waitFor(() => expect(now).toBeEnabled());
    expect(screen.queryByText("settings.backup.save_destination_first")).not.toBeInTheDocument();
  });

  it("does not enter restore-busy state when confirmation is cancelled", async () => {
    vi.stubGlobal("confirm", vi.fn(() => false));
    const onRestoreBusyChange = vi.fn();
    const backup = { fileName: "cancelled.sqlite", createdAt: "2026-08-13T00:00:00Z", sizeBytes: 1024 };
    mocks.listBackups.mockResolvedValueOnce([backup]);
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" onRestoreBusyChange={onRestoreBusyChange} />);

    await user.click(await screen.findByRole("button", { name: "settings.backup.restore" }));

    expect(mocks.restoreBackup).not.toHaveBeenCalled();
    expect(onRestoreBusyChange).not.toHaveBeenCalled();
  });

  it("marks settings inert while restoring and releases the gate after a failed restore", async () => {
    const onRestoreBusyChange = vi.fn();
    const backup = { fileName: "failed.sqlite", createdAt: "2026-08-13T00:00:00Z", sizeBytes: 1024 };
    let rejectRestore!: (reason: Error) => void;
    mocks.listBackups.mockResolvedValueOnce([backup]);
    mocks.restoreBackup.mockReturnValueOnce(new Promise((_resolve, reject) => { rejectRestore = reject; }));
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" onRestoreBusyChange={onRestoreBusyChange} />);
    const settingsSection = screen.getByRole("heading", { name: "settings.title" }).closest("section");
    expect(settingsSection).not.toBeNull();

    await user.click(await screen.findByRole("button", { name: "settings.backup.restore" }));
    expect(onRestoreBusyChange).toHaveBeenLastCalledWith(true);
    expect(settingsSection).toHaveAttribute("inert");

    rejectRestore(new Error("restore rejected"));
    expect(await screen.findByRole("alert")).toHaveTextContent("settings.backup.error");
    expect(onRestoreBusyChange).toHaveBeenLastCalledWith(false);
    expect(settingsSection).not.toHaveAttribute("inert");
  });

  it("releases restore-busy state before handing a successful restore to reload", async () => {
    const onRestoreBusyChange = vi.fn();
    const onDatabaseRestored = vi.fn(() => {
      expect(onRestoreBusyChange).toHaveBeenLastCalledWith(false);
    });
    const backup = { fileName: "successful.sqlite", createdAt: "2026-08-13T00:00:00Z", sizeBytes: 1024 };
    mocks.listBackups.mockResolvedValueOnce([backup]);
    mocks.restoreBackup.mockResolvedValueOnce({
      restoredFileName: backup.fileName,
      safetyBackupFileName: "before-restore.sqlite"
    });
    const user = userEvent.setup();
    render(
      <SettingsPage
        bookId="book-business-income"
        onRestoreBusyChange={onRestoreBusyChange}
        onDatabaseRestored={onDatabaseRestored}
      />
    );

    await user.click(await screen.findByRole("button", { name: "settings.backup.restore" }));

    await waitFor(() => expect(onDatabaseRestored).toHaveBeenCalledTimes(1));
    expect(onRestoreBusyChange.mock.calls).toEqual([[true], [false]]);
  });

  it("enables automatic backups and saves a selected destination", async () => {
    mocks.selectBackupDirectory.mockResolvedValue("D:\\Accounting Backups");
    mocks.saveAutomaticBackupSettings.mockResolvedValue({
      enabled: true,
      intervalMinutes: 30,
      retentionCount: 5,
      destinationDirectory: "D:\\Accounting Backups",
      lastBackupAt: null,
      lastError: null
    });
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" />);

    await user.click(await screen.findByRole("checkbox", { name: "settings.backup.automatic_enabled" }));
    await user.selectOptions(
      screen.getByRole("combobox", { name: "settings.backup.interval" }),
      "30"
    );
    await user.selectOptions(
      screen.getByRole("combobox", { name: "settings.backup.retention_count" }),
      "5"
    );
    await user.click(screen.getByRole("button", { name: "settings.backup.choose_destination" }));
    await user.click(screen.getByRole("button", { name: "settings.backup.save_automatic" }));

    expect(mocks.selectBackupDirectory).toHaveBeenCalledWith("C:\\Users\\test\\Backups");
    expect(mocks.saveAutomaticBackupSettings).toHaveBeenCalledWith({
      enabled: true,
      intervalMinutes: 30,
      retentionCount: 5,
      destinationDirectory: "D:\\Accounting Backups"
    });
    expect(await screen.findByText("settings.backup.automatic_saved")).toBeInTheDocument();
  });

  it("shows manual snapshots separately from automatic backups", async () => {
    mocks.listBackups.mockResolvedValue([
      { fileName: "ebi-kaikei-backup-manual.sqlite", createdAt: "2026-08-26T00:00:00Z", sizeBytes: 2048 }
    ]);
    mocks.listAutomaticBackups.mockResolvedValue([
      { fileName: "ebi-kaikei-auto-backup-scheduled.sqlite", createdAt: "2026-08-26T01:00:00Z", sizeBytes: 2048 }
    ]);

    render(<SettingsPage bookId="book-business-income" />);

    const snapshots = await screen.findByLabelText("settings.backup.snapshot_list_label");
    const automatic = await screen.findByLabelText("settings.backup.automatic_list_label");
    expect(within(snapshots).getByText("ebi-kaikei-backup-manual.sqlite")).toBeInTheDocument();
    expect(within(snapshots).queryByText("ebi-kaikei-auto-backup-scheduled.sqlite")).not.toBeInTheDocument();
    expect(within(automatic).getByText("ebi-kaikei-auto-backup-scheduled.sqlite")).toBeInTheDocument();
  });

  it("previews and imports a selected journal CSV", async () => {
    mocks.selectJournalCsv.mockResolvedValue({token:"csv-token",fileName:"journal.csv",preview:{ entryCount: 1, lineCount: 2, totalDebitMinor: 100, totalCreditMinor: 100 }});
    mocks.importSelectedJournalCsv.mockResolvedValue({ importedEntryCount: 1, importedLineCount: 2 });
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" />);

    await user.click(await screen.findByRole("button",{name:"settings.import.file"}));
    expect(mocks.selectJournalCsv).toHaveBeenCalledWith("book-business-income");
    await user.click(await screen.findByRole("button", { name: "settings.import.import" }));
    expect(mocks.importSelectedJournalCsv).toHaveBeenCalledWith("book-business-income", "csv-token");
  });

  it("clears the previous CSV preview when the native file picker is cancelled", async () => {
    mocks.selectJournalCsv
      .mockResolvedValueOnce({
        token: "first-token",
        fileName: "journal.csv",
        preview: { entryCount: 1, lineCount: 2, totalDebitMinor: 100, totalCreditMinor: 100 }
      })
      .mockResolvedValueOnce(null);
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" />);

    const chooseFile = screen.getByRole("button", { name: "settings.import.file" });
    await user.click(chooseFile);
    expect(await screen.findByLabelText("settings.import.preview_label")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "settings.import.import" })).toBeEnabled();

    await user.click(chooseFile);
    await waitFor(() => {
      expect(screen.queryByLabelText("settings.import.preview_label")).not.toBeInTheDocument();
      expect(screen.queryByText("journal.csv")).not.toBeInTheDocument();
      expect(screen.getByRole("button", { name: "settings.import.import" })).toBeDisabled();
    });
    expect(mocks.importSelectedJournalCsv).not.toHaveBeenCalled();
  });

  it("keeps a changed-file CSV preview available for retry after import rejection", async () => {
    mocks.selectJournalCsv.mockResolvedValue({
      token: "retry-token",
      fileName: "journal.csv",
      preview: { entryCount: 1, lineCount: 2, totalDebitMinor: 100, totalCreditMinor: 100 }
    });
    mocks.importSelectedJournalCsv
      .mockRejectedValueOnce(new Error("CSV changed after preview"))
      .mockResolvedValueOnce({ importedEntryCount: 1, importedLineCount: 2 });
    const user = userEvent.setup();
    render(<SettingsPage bookId="book-business-income" />);

    await user.click(screen.getByRole("button", { name: "settings.import.file" }));
    await screen.findByLabelText("settings.import.preview_label");
    await user.click(screen.getByRole("button", { name: "settings.import.import" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("settings.import.error");
    expect(screen.getByLabelText("settings.import.preview_label")).toBeInTheDocument();
    expect(screen.getByText("journal.csv")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "settings.import.import" })).toBeEnabled();

    await user.click(screen.getByRole("button", { name: "settings.import.import" }));
    await waitFor(() => expect(mocks.importSelectedJournalCsv).toHaveBeenCalledTimes(2));
    expect(mocks.importSelectedJournalCsv).toHaveBeenNthCalledWith(2, "book-business-income", "retry-token");
    expect(await screen.findByText("settings.import.imported")).toBeInTheDocument();
    expect(screen.queryByLabelText("settings.import.preview_label")).not.toBeInTheDocument();
  });
});
