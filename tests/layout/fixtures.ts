import type { Page } from "@playwright/test";
import { LOCALE_STORAGE_KEY } from "../../src/i18n/context";
import { FONT_FAMILY_STORAGE_KEY } from "../../src/lib/font-family";
import { THEME_STORAGE_KEY } from "../../src/lib/theme";
import type { AccountingPeriod, SetupStatus } from "../../src/lib/tauri";
import type { Account } from "../../src/types/account";
import type { Book, BookState, ConsumptionTaxStatus } from "../../src/types/book";
import type {
  DraftJournalEntry,
  JournalCorrectionResult,
  JournalTemplate,
  SaveJournalTemplateRequest,
  SimpleExpenseRequest,
  SimpleSaleRequest,
  SimpleSettlementRequest
} from "../../src/types/journal";
import type {
  Attachment,
  CreateFixedAssetRequest,
  DepreciationResult,
  FixedAsset,
  InventoryAdjustmentRequest,
  InventoryCount,
  TaxCode,
  TaxSummary
} from "../../src/types/phase4";
import type {
  DashboardSummary,
  ExportedFile,
  GeneralLedgerPage,
  GeneralLedgerRequest,
  GeneralLedgerRow,
  JournalBookEntry,
  JournalBookLine,
  JournalBookPage,
  ReportPageRequest,
  TrialBalance,
  TrialBalanceRow
} from "../../src/types/reports";
import type {
  BalanceAdjustmentRequest,
  BalanceAdjustmentResult,
  BalanceReconciliation,
  BalanceReconciliationRequest
} from "../../src/types/reconciliation";
import type {
  AutomaticBackupRunResult,
  AutomaticBackupSettings,
  AutomaticBackupSettingsInput,
  BackupFile,
  CsvImportPreview,
  CsvImportResult,
  DatabaseInfo,
  JournalDeletionResult,
  RestoreResult
} from "../../src/types/settings";

export type LayoutFixtureOptions = {
  locale: "ja" | "en";
  setupCompleted?: boolean;
  theme?: "light" | "dark";
  fontFamily?: "gothic" | "mincho";
  testProfile?: string;
  backupError?: string;
};

type LayoutFixturePayload = {
  fiscalYear: number;
  locale: "ja" | "en";
  setupStatus: SetupStatus;
  bookState: BookState;
  accounts: Account[];
  entries: Omit<JournalBookEntry, "evidenceLinks">[];
  templates: JournalTemplate[];
  taxCodes: TaxCode[];
  fixedAssets: FixedAsset[];
  inventoryCounts: InventoryCount[];
  attachments: Attachment[];
  backups: BackupFile[];
  automaticBackupSettings: AutomaticBackupSettings;
  testProfile?: string;
  taxSummary: TaxSummary;
  csvImportPreview: CsvImportPreview;
};

type LayoutWindow = Window & {
  __TAURI_INTERNALS__?: {
    invoke: (command: string, args?: Record<string, unknown>, options?: unknown) => Promise<unknown>;
  };
  __layoutUnexpectedCommands: string[];
  __layoutInvocations: Array<{ command: string; args: Record<string, unknown> }>;
};

declare global {
  interface Window {
    __layoutUnexpectedCommands?: string[];
    __layoutInvocations?: Array<{ command: string; args: Record<string, unknown> }>;
  }
}

const FISCAL_YEAR_STORAGE_KEY = "ebi-kaikei.fiscal-year";
const FISCAL_YEAR = 2026;

function localized(locale: "ja" | "en", japanese: string, english: string): string {
  return locale === "ja" ? japanese : english;
}

function createFixture(locale: "ja" | "en"): LayoutFixturePayload {
  const accounts: Account[] = [
    { id: "account-cash", code: "1000", name: localized(locale, "現金", "Cash"), accountType: "asset", normalSide: "debit", parentId: null, isActive: true },
    { id: "account-bank", code: "1100", name: localized(locale, "普通預金", "Operating bank account"), accountType: "asset", normalSide: "debit", parentId: null, isActive: true },
    { id: "account-receivable", code: "1200", name: localized(locale, "売掛金", "Accounts receivable"), accountType: "asset", normalSide: "debit", parentId: null, isActive: true },
    { id: "account-loans-receivable", code: "1250", name: localized(locale, "貸付金", "Loans receivable"), accountType: "asset", normalSide: "debit", parentId: null, isActive: true },
    { id: "account-equipment", code: "1600", name: localized(locale, "備品", "Office equipment"), accountType: "asset", normalSide: "debit", parentId: null, isActive: true },
    { id: "account-accumulated-depreciation", code: "1690", name: localized(locale, "減価償却累計額", "Accumulated depreciation"), accountType: "asset", normalSide: "credit", parentId: null, isActive: true },
    { id: "account-payable", code: "2000", name: localized(locale, "買掛金", "Accounts payable"), accountType: "liability", normalSide: "credit", parentId: null, isActive: true },
    { id: "account-other-payable", code: "2100", name: localized(locale, "未払金", "Other payables"), accountType: "liability", normalSide: "credit", parentId: null, isActive: true },
    { id: "account-loans-payable", code: "2200", name: localized(locale, "借入金", "Loans payable"), accountType: "liability", normalSide: "credit", parentId: null, isActive: true },
    { id: "account-capital", code: "3100", name: localized(locale, "元入金", "Owner's equity"), accountType: "equity", normalSide: "credit", parentId: null, isActive: true },
    { id: "account-sales", code: "4000", name: localized(locale, "売上", "Sales revenue"), accountType: "revenue", normalSide: "credit", parentId: null, isActive: true },
    { id: "account-supplies", code: "6120", name: localized(locale, "消耗品費", "Office supplies expense"), accountType: "expense", normalSide: "debit", parentId: null, isActive: true },
    { id: "account-depreciation", code: "6400", name: localized(locale, "減価償却費", "Depreciation expense"), accountType: "expense", normalSide: "debit", parentId: null, isActive: true },
    { id: "account-cash-over-short", code: "6500", name: localized(locale, "現金過不足", "Cash over and short"), accountType: "expense", normalSide: "debit", parentId: null, isActive: true }
  ];
  const accountById = new Map(accounts.map((account) => [account.id, account]));
  const line = (id: string, lineNumber: number, side: "debit" | "credit", amountMinor: number, memo?: string): JournalBookLine => {
    const account = accountById.get(id);
    if (!account) throw new Error(`Missing layout account fixture: ${id}`);
    return {
      id: `line-${lineNumber}-${id}`,
      lineNumber,
      accountId: account.id,
      accountCode: account.code,
      accountName: account.name,
      side,
      amountMinor,
      memo: memo ?? null,
      taxCodeId: "tax-purchase-standard"
    };
  };

  const entries: LayoutFixturePayload["entries"] = [
    {
      id: "entry-posted-office-supplies",
      transactionDate: "2026-08-13",
      description: localized(locale, "事務所で使う消耗品とオンラインサービス利用料をまとめて購入", "Office supplies and an online service subscription purchased together"),
      status: "posted",
      sourceType: "manual",
      lines: [
        line("account-supplies", 1, "debit", 18_500, localized(locale, "文具と保存用品", "Stationery and storage supplies")),
        line("account-bank", 2, "credit", 18_500, localized(locale, "事業用口座から支払", "Paid from the business account"))
      ]
    },
    {
      id: "entry-draft-cash-sale",
      transactionDate: "2026-09-03",
      description: localized(locale, "顧客からの売上代金を現金で受け取る下書き", "Draft entry for a customer payment received in cash"),
      status: "draft",
      sourceType: "manual",
      lines: [line("account-cash", 1, "debit", 10_000), line("account-sales", 2, "credit", 10_000)]
    },
    {
      id: "entry-closing-depreciation",
      transactionDate: "2026-12-31",
      description: localized(locale, "事業用備品の年度末減価償却", "Year-end depreciation for business equipment"),
      status: "posted",
      sourceType: "fixed_asset_depreciation",
      lines: [line("account-depreciation", 1, "debit", 80_000), line("account-accumulated-depreciation", 2, "credit", 80_000)]
    },
    {
      id: "entry-reversed-supplies",
      transactionDate: "2026-07-11",
      description: localized(locale, "備品購入の取消仕訳", "Reversal of an equipment purchase"),
      status: "reversed",
      sourceType: "correction_reversal",
      lines: [line("account-bank", 1, "debit", 5_000), line("account-supplies", 2, "credit", 5_000)]
    }
  ];

  const books: Book[] = [
    { id: "book-business-income", name: localized(locale, "事業所得", "Business income"), consumptionTaxStatus: "taxable" },
    { id: "book-miscellaneous-income", name: localized(locale, "雑所得", "Miscellaneous income"), consumptionTaxStatus: "exempt" }
  ];
  const templates: JournalTemplate[] = [
    {
      id: "template-monthly-office-costs",
      name: localized(locale, "毎月発生する事務用品・交通費・オンラインサービス利用料の精算仕訳", "Monthly settlement of office supplies, travel, and online service expenses"),
      descriptionTemplate: localized(locale, "毎月の事務用品、出張交通費、オンラインサービス利用料を事業用口座からまとめて支払った", "Settle recurring office supplies, business travel, and online service costs paid from the business account"),
      lines: [
        { accountId: "account-supplies", side: "debit", amountMinor: 45_000, memoTemplate: localized(locale, "事務用品など", "Office supplies and related purchases"), taxCodeId: "tax-purchase-standard" },
        { accountId: "account-bank", side: "credit", amountMinor: 45_000, memoTemplate: localized(locale, "事業用口座で支払", "Paid from the business account") }
      ]
    },
    {
      id: "template-monthly-utilities",
      name: localized(locale, "事務所の電気・通信・水道料金を月末にまとめて支払うための標準仕訳", "Standard month-end payment for office electricity, internet, and water service"),
      descriptionTemplate: localized(locale, "当月分の電気料金、インターネット接続料、水道料金を事業用カードで支払った", "Pay the current month's electricity, internet connection, and water bills with the company card"),
      lines: [
        { accountId: "account-supplies", side: "debit", amountMinor: 32_000, memoTemplate: localized(locale, "事務所利用分", "Office utilities and connectivity"), taxCodeId: "tax-purchase-standard" },
        { accountId: "account-bank", side: "credit", amountMinor: 32_000, memoTemplate: localized(locale, "事業用カード", "Company card") }
      ]
    }
  ];
  const taxCodes: TaxCode[] = [
    { id: "tax-purchase-standard", code: "PURCHASE10", name: localized(locale, "課税仕入 10%", "Taxable purchase 10%"), rateBps: 1_000, category: "taxable", direction: "purchase", isReduced: false, validFrom: "2019-10-01", validTo: null },
    { id: "tax-sales-standard", code: "SALES10", name: localized(locale, "課税売上 10%", "Taxable sale 10%"), rateBps: 1_000, category: "taxable", direction: "sales", isReduced: false, validFrom: "2019-10-01", validTo: null }
  ];
  const fixedAssets: FixedAsset[] = [
    {
      id: "asset-office-equipment",
      name: localized(locale, "事務所用ノートパソコン", "Office laptop computer"),
      assetAccountId: "account-equipment",
      acquisitionDate: "2025-04-01",
      acquisitionCostMinor: 240_000,
      residualValueMinor: 0,
      usefulLifeYears: 4,
      assetAccountCode: "1600",
      assetAccountName: localized(locale, "備品", "Office equipment"),
      depreciationMethod: "straight_line",
      status: "active",
      accumulatedDepreciationMinor: 60_000,
      bookValueMinor: 180_000
    }
  ];
  const inventoryCounts: InventoryCount[] = [
    { id: "inventory-count-2026", fiscalYear: FISCAL_YEAR, countDate: "2026-12-31", beginningInventoryMinor: 50_000, endingInventoryMinor: 65_000, costOfGoodsSoldMinor: -15_000, journalEntryId: "entry-inventory-adjustment" }
  ];
  const attachments: Attachment[] = [
    {
      id: "attachment-layout-receipt-file",
      entryId: "entry-posted-office-supplies",
      transactionDate: "2026-08-13",
      entryDescription: entries[0].description,
      sourceType: "file",
      originalName: "office-supplies-receipt.pdf",
      mediaType: "application/pdf",
      sizeBytes: 262_144,
      externalUrl: null,
      createdAt: "2026-08-13T10:30:00.000Z"
    },
    {
      id: "attachment-layout-evidence-url",
      entryId: "entry-posted-office-supplies",
      transactionDate: "2026-08-13",
      entryDescription: entries[0].description,
      sourceType: "url",
      originalName: localized(locale, "購入先の電子領収書", "Supplier's online receipt"),
      mediaType: null,
      sizeBytes: null,
      externalUrl: "https://example.invalid/receipts/layout-fixture",
      createdAt: "2026-08-13T10:35:00.000Z"
    }
  ];
  const backups: BackupFile[] = [
    { fileName: "accounting-backup-2026-10-01.zip", createdAt: "2026-10-01T02:00:00.000Z", sizeBytes: 1_572_864 },
    { fileName: "accounting-backup-2026-09-01.zip", createdAt: "2026-09-01T02:00:00.000Z", sizeBytes: 1_441_792 }
  ];
  const taxSummary: TaxSummary = {
    rows: [{ taxCodeId: "tax-purchase-standard", code: "PURCHASE10", name: taxCodes[0].name, direction: "purchase", rateBps: 1_000, grossAmountMinor: 18_500, netAmountMinor: 16_818, taxAmountMinor: 1_682 }],
    outputTaxMinor: 0,
    inputTaxMinor: 1_682,
    differenceMinor: -1_682
  };

  return {
    fiscalYear: FISCAL_YEAR,
    locale,
    setupStatus: { completed: true, locale, defaultAccountCount: accounts.length },
    bookState: { books, activeBookId: books[0].id },
    accounts,
    entries,
    templates,
    taxCodes,
    fixedAssets,
    inventoryCounts,
    attachments,
    backups,
    automaticBackupSettings: {
      enabled: true,
      intervalMinutes: 60,
      retentionCount: 10,
      destinationDirectory: "[layout fixture backup directory]",
      lastBackupAt: backups[0].createdAt,
      lastError: null
    },
    taxSummary,
    csvImportPreview: { entryCount: 2, lineCount: 4, totalDebitMinor: 50_000, totalCreditMinor: 50_000 }
  };
}

export async function installLayoutFixtures(
  page: Page,
  options: LayoutFixtureOptions
): Promise<void> {
  const fixture = createFixture(options.locale);
  fixture.testProfile = options.testProfile;
  fixture.automaticBackupSettings.lastError = options.backupError ?? null;
  fixture.setupStatus = {
    ...fixture.setupStatus,
    completed: options.setupCompleted ?? true,
    locale: options.setupCompleted === false ? null : options.locale
  };
  const preferences = {
    locale: options.locale,
    theme: options.theme ?? "light",
    fontFamily: options.fontFamily ?? "gothic"
  };
  const storageKeys = {
    locale: LOCALE_STORAGE_KEY,
    theme: THEME_STORAGE_KEY,
    fontFamily: FONT_FAMILY_STORAGE_KEY,
    fiscalYear: FISCAL_YEAR_STORAGE_KEY
  };

  await page.addInitScript((data: { fixture: LayoutFixturePayload; preferences: typeof preferences; storageKeys: typeof storageKeys }) => {
    const host = window as LayoutWindow;
    const { fixture: appFixture, preferences: initialPreferences, storageKeys: keys } = data;
    host.__layoutUnexpectedCommands = [];
    host.__layoutInvocations = [];
    window.localStorage.setItem(keys.locale, initialPreferences.locale);
    window.localStorage.setItem(keys.theme, initialPreferences.theme);
    window.localStorage.setItem(keys.fontFamily, initialPreferences.fontFamily);
    window.localStorage.setItem(keys.fiscalYear, String(appFixture.fiscalYear));

    let setupStatus = appFixture.setupStatus;
    let bookState = appFixture.bookState;
    let nextEntryId = 1;
    let assistantSettings = { baseUrl: "https://api.openai.com/v1", model: "fixture-model", apiKeyEnv: "EBI_KAIKEI_AI_API_KEY", allowedRoots: ["/fixture/invoices"] };
    let assistantBridgeEnabled = false;
    let pendingDatabasePath: string | null = null;
    const databaseInfo = (): DatabaseInfo => ({
      path: appFixture.testProfile ? `C:\\Users\\layout-fixture\\Accounting test data\\test-profiles\\${appFixture.testProfile}\\accounting.sqlite` : "[layout fixture database]",
      fileName: "ebi-kaikei-layout-fixture.sqlite", sizeBytes: 2_097_152,
      testProfile: appFixture.testProfile ?? null, pendingPath: pendingDatabasePath
    });
    const noDeletion: JournalDeletionResult = { deletedEntryCount: 0, deletedAttachmentCount: 0, failedAttachmentFileCount: 0 };
    const noCsvResult: CsvImportResult = { importedEntryCount: appFixture.csvImportPreview.entryCount, importedLineCount: appFixture.csvImportPreview.lineCount };
    const accountForLine = (accountId: string) => appFixture.accounts.find((account) => account.id === accountId) ?? appFixture.accounts[0];
    const toJournalLines = (lines: DraftJournalEntry["lines"]): JournalBookLine[] => lines.map((item, index) => {
      const account = accountForLine(item.accountId);
      return {
        id: `layout-line-${nextEntryId}-${index + 1}`,
        lineNumber: index + 1,
        accountId: account.id,
        accountCode: account.code,
        accountName: account.name,
        side: item.side,
        amountMinor: item.amountMinor,
        memo: item.memo ?? null,
        taxCodeId: item.taxCodeId ?? null
      };
    });
    const addDraft = (request: DraftJournalEntry): string => {
      const id = `layout-entry-${String(nextEntryId++).padStart(4, "0")}`;
      appFixture.entries.unshift({ id, transactionDate: request.transactionDate, description: request.description, status: "draft", sourceType: "manual", lines: toJournalLines(request.lines) });
      return id;
    };
    const pick = (args: Record<string, unknown>, key: string): Record<string, unknown> => {
      const value = args[key];
      return value && typeof value === "object" ? value as Record<string, unknown> : {};
    };
    const matchingEntries = (request: Record<string, unknown>) => {
      const startDate = typeof request.startDate === "string" ? request.startDate : "";
      const endDate = typeof request.endDate === "string" ? request.endDate : "";
      const status = typeof request.status === "string" ? request.status : "";
      const query = typeof request.query === "string" ? request.query.trim().toLocaleLowerCase() : "";
      return [...appFixture.entries]
        .filter((entry) => !startDate || entry.transactionDate >= startDate)
        .filter((entry) => !endDate || entry.transactionDate <= endDate)
        .filter((entry) => !status || entry.status === status)
        .filter((entry) => !query || [entry.id, entry.description, ...entry.lines.flatMap((item) => [item.accountCode, item.accountName, item.memo ?? ""])].join(" ").toLocaleLowerCase().includes(query))
        .sort((left, right) => right.transactionDate.localeCompare(left.transactionDate) || left.id.localeCompare(right.id));
    };
    const pageOf = <T,>(items: T[], request: Record<string, unknown>) => {
      const limit = typeof request.limit === "number" && request.limit > 0 ? Math.floor(request.limit) : 100;
      const offset = typeof request.offset === "number" && request.offset >= 0 ? Math.floor(request.offset) : 0;
      return { items: items.slice(offset, offset + limit), total: items.length, limit, offset };
    };
    const getJournalPage = (request: Record<string, unknown>): JournalBookPage => {
      const page = pageOf(matchingEntries(request), request);
      return {
        ...page,
        items: page.items.map((entry) => ({
          ...entry,
          evidenceLinks: appFixture.attachments
            .filter((attachment) => attachment.entryId === entry.id && attachment.sourceType === "url")
            .map((attachment) => ({ id: attachment.id, title: attachment.originalName }))
        }))
      };
    };
    const getLedgerPage = (request: GeneralLedgerRequest): GeneralLedgerPage => {
      const account = accountForLine(request.accountId);
      const matched = matchingEntries(request);
      const allLines: GeneralLedgerRow[] = matched
        .flatMap((entry) => entry.lines.filter((item) => item.accountId === account.id).map((item) => ({
          lineId: item.id,
          entryId: entry.id,
          transactionDate: entry.transactionDate,
          description: entry.description,
          status: entry.status,
          lineNumber: item.lineNumber,
          debitAmountMinor: item.side === "debit" ? item.amountMinor : 0,
          creditAmountMinor: item.side === "credit" ? item.amountMinor : 0,
          balanceMinor: 0,
          memo: item.memo ?? null
        })))
        .sort((left, right) => left.transactionDate.localeCompare(right.transactionDate) || left.lineNumber - right.lineNumber);
      let balance = 0;
      for (const row of allLines) balance += row.debitAmountMinor - row.creditAmountMinor;
      let runningBalance = 0;
      const balancedRows = allLines.map((row) => {
        runningBalance += row.debitAmountMinor - row.creditAmountMinor;
        return { ...row, balanceMinor: account.normalSide === "debit" ? runningBalance : -runningBalance };
      });
      const items = balancedRows.reverse();
      const page = pageOf(items, request);
      return {
        account: { id: account.id, code: account.code, name: account.name, normalSide: account.normalSide },
        ...page,
        totalDebitMinor: allLines.reduce((total, row) => total + row.debitAmountMinor, 0),
        totalCreditMinor: allLines.reduce((total, row) => total + row.creditAmountMinor, 0),
        openingBalanceMinor: 0,
        closingBalanceMinor: account.normalSide === "debit" ? balance : -balance
      };
    };
    const getTrialBalance = (request: ReportPageRequest): TrialBalance => {
      const entries = matchingEntries(request).filter((entry) => entry.status !== "draft");
      const rows: TrialBalanceRow[] = appFixture.accounts.map((account) => {
        const amounts = entries.flatMap((entry) => entry.lines.filter((item) => item.accountId === account.id));
        const debit = amounts.filter((item) => item.side === "debit").reduce((sum, item) => sum + item.amountMinor, 0);
        const credit = amounts.filter((item) => item.side === "credit").reduce((sum, item) => sum + item.amountMinor, 0);
        return {
          accountId: account.id,
          accountCode: account.code,
          accountName: account.name,
          accountType: account.accountType,
          openingDebitMinor: 0,
          openingCreditMinor: 0,
          periodDebitMinor: debit,
          periodCreditMinor: credit,
          closingDebitMinor: Math.max(0, debit - credit),
          closingCreditMinor: Math.max(0, credit - debit)
        };
      });
      const totals = rows.reduce((sum, row) => ({
        openingDebitMinor: sum.openingDebitMinor + row.openingDebitMinor,
        openingCreditMinor: sum.openingCreditMinor + row.openingCreditMinor,
        periodDebitMinor: sum.periodDebitMinor + row.periodDebitMinor,
        periodCreditMinor: sum.periodCreditMinor + row.periodCreditMinor,
        closingDebitMinor: sum.closingDebitMinor + row.closingDebitMinor,
        closingCreditMinor: sum.closingCreditMinor + row.closingCreditMinor
      }), { openingDebitMinor: 0, openingCreditMinor: 0, periodDebitMinor: 0, periodCreditMinor: 0, closingDebitMinor: 0, closingCreditMinor: 0 });
      const page = pageOf(rows, request);
      return { ...page, items: page.items, totals, differenceMinor: totals.closingDebitMinor - totals.closingCreditMinor };
    };
    const makeAttachment = (args: Record<string, unknown>): Attachment => ({
      id: `layout-attachment-${nextEntryId++}`,
      entryId: typeof args.entryId === "string" ? args.entryId : appFixture.entries[0].id,
      transactionDate: appFixture.entries[0].transactionDate,
      entryDescription: appFixture.entries[0].description,
      sourceType: typeof args.externalUrl === "string" ? "url" : "file",
      originalName: typeof args.originalName === "string" ? args.originalName : typeof args.title === "string" ? args.title : "layout-attachment.pdf",
      mediaType: typeof args.externalUrl === "string" ? null : "application/pdf",
      sizeBytes: typeof args.externalUrl === "string" ? null : 10_240,
      externalUrl: typeof args.externalUrl === "string" ? args.externalUrl : null,
      createdAt: "2026-10-01T09:00:00.000Z"
    });

    host.__TAURI_INTERNALS__ = {
      invoke: async (command: string, args: Record<string, unknown> = {}) => {
        host.__layoutInvocations.push({ command, args });
        switch (command) {
          case "get_setup_status":
            return setupStatus;
          case "complete_initial_setup":
            setupStatus = { ...setupStatus, completed: true, locale: args.locale === "en" ? "en" : "ja" };
            return setupStatus;
          case "list_books":
            return bookState;
          case "set_active_book":
            bookState = { ...bookState, activeBookId: String(args.bookId ?? bookState.activeBookId) };
            return bookState;
          case "create_book": {
            const book: Book = { id: `layout-book-${nextEntryId++}`, name: String(args.name ?? "Layout book"), consumptionTaxStatus: "taxable" };
            bookState = { books: [...bookState.books, book], activeBookId: book.id };
            return bookState;
          }
          case "delete_book":
            return { ...bookState, books: bookState.books.filter((book) => book.id !== args.bookId), activeBookId: bookState.activeBookId === args.bookId ? bookState.books.find((book) => book.id !== args.bookId)?.id ?? "" : bookState.activeBookId } satisfies BookState;
          case "set_book_consumption_tax_status": {
            const status = args.consumptionTaxStatus === "exempt" ? "exempt" : "taxable";
            return { ...bookState, books: bookState.books.map((book) => book.id === args.bookId ? { ...book, consumptionTaxStatus: status as ConsumptionTaxStatus } : book) } satisfies BookState;
          }
          case "get_dashboard_summary":
            return { draftCount: appFixture.entries.filter((entry) => entry.status === "draft").length, lastPostedDate: "2026-12-31", differenceMinor: 0 } satisfies DashboardSummary;
          case "list_accounts":
          case "list_accounts_for_management":
            return appFixture.accounts;
          case "save_account":
            return typeof pick(args, "request").id === "string" ? pick(args, "request").id : "layout-account-new";
          case "save_draft_entry":
            return addDraft(pick(args, "request") as unknown as DraftJournalEntry);
          case "save_simple_expense_draft": {
            const request = pick(args, "request") as unknown as SimpleExpenseRequest;
            return addDraft({ transactionDate: request.transactionDate, description: request.description, lines: [
              { accountId: request.expenseAccountId, side: "debit", amountMinor: request.amountMinor, memo: request.memo, taxCodeId: request.taxCodeId },
              { accountId: request.paymentAccountId, side: "credit", amountMinor: request.amountMinor }
            ] });
          }
          case "save_simple_sale_draft": {
            const request = pick(args, "request") as unknown as SimpleSaleRequest;
            return addDraft({ transactionDate: request.transactionDate, description: request.description, lines: [
              { accountId: request.receiptAccountId, side: "debit", amountMinor: request.amountMinor },
              { accountId: request.revenueAccountId, side: "credit", amountMinor: request.amountMinor, memo: request.memo, taxCodeId: request.taxCodeId }
            ] });
          }
          case "save_simple_settlement_draft": {
            const request = pick(args, "request") as unknown as SimpleSettlementRequest;
            const cashIsDebit = request.settlementType === "receivable_collection" || request.settlementType === "borrowing_receipt";
            return addDraft({ transactionDate: request.transactionDate, description: request.description, lines: [
              { accountId: cashIsDebit ? request.cashAccountId : request.settlementAccountId, side: "debit", amountMinor: request.amountMinor, memo: request.memo },
              { accountId: cashIsDebit ? request.settlementAccountId : request.cashAccountId, side: "credit", amountMinor: request.amountMinor }
            ] });
          }
          case "get_draft_entry": {
            const entry = appFixture.entries.find((item) => item.id === args.entryId);
            return entry ? { transactionDate: entry.transactionDate, description: entry.description, lines: entry.lines.map((item) => ({ accountId: item.accountId, side: item.side, amountMinor: item.amountMinor, memo: item.memo, taxCodeId: item.taxCodeId })) } satisfies DraftJournalEntry : { transactionDate: "2026-01-01", description: "", lines: [] } satisfies DraftJournalEntry;
          }
          case "update_draft_entry": {
            const request = pick(args, "request") as unknown as DraftJournalEntry;
            const entryId = String(args.entryId ?? "layout-entry-updated");
            const updated: LayoutFixturePayload["entries"][number] = { id: entryId, transactionDate: request.transactionDate, description: request.description, status: "draft", sourceType: "manual", lines: toJournalLines(request.lines) };
            const index = appFixture.entries.findIndex((entry) => entry.id === entryId);
            if (index >= 0) appFixture.entries[index] = updated;
            else appFixture.entries.unshift(updated);
            return entryId;
          }
          case "delete_draft_entry":
            appFixture.entries = appFixture.entries.filter((entry) => entry.id !== args.entryId);
            return noDeletion;
          case "post_journal_entry": {
            const entry = appFixture.entries.find((item) => item.id === args.entryId);
            if (entry) entry.status = "posted";
            return null;
          }
          case "list_journal_templates":
            return appFixture.templates;
          case "save_journal_template":
            return (pick(args, "request") as unknown as SaveJournalTemplateRequest).id ?? `layout-template-${nextEntryId++}`;
          case "delete_journal_template":
            return null;
          case "list_tax_codes":
            return appFixture.taxCodes;
          case "list_journal_book":
            return getJournalPage(pick(args, "request"));
          case "list_general_ledger":
            return getLedgerPage(pick(args, "request") as unknown as GeneralLedgerRequest);
          case "get_trial_balance":
            return getTrialBalance(pick(args, "request") as unknown as ReportPageRequest);
          case "get_account_reconciliation": {
            const request = pick(args, "request") as unknown as BalanceReconciliationRequest;
            const account = accountForLine(request.accountId);
            const ledgerBalanceMinor = account.id === "account-cash" ? 25_000 : 18_500;
            return { accountId: account.id, accountCode: account.code, accountName: account.name, normalSide: account.normalSide, reconciliationDate: request.reconciliationDate, ledgerBalanceMinor, actualBalanceMinor: request.actualBalanceMinor, differenceMinor: request.actualBalanceMinor - ledgerBalanceMinor } satisfies BalanceReconciliation;
          }
          case "get_tax_summary":
            return appFixture.taxSummary;
          case "list_fixed_assets":
            return appFixture.fixedAssets;
          case "create_fixed_asset":
            return { ...appFixture.fixedAssets[0], ...(pick(args, "request") as unknown as CreateFixedAssetRequest), id: `layout-asset-${nextEntryId++}` } satisfies FixedAsset;
          case "post_fixed_asset_depreciation":
            return { assetId: String(args.assetId ?? appFixture.fixedAssets[0].id), fiscalYear: appFixture.fiscalYear, amountMinor: 60_000, journalEntryId: `layout-depreciation-${nextEntryId++}` } satisfies DepreciationResult;
          case "list_inventory_counts":
            return appFixture.inventoryCounts;
          case "post_inventory_adjustment":
            return { id: `layout-inventory-${nextEntryId++}`, ...(pick(args, "request") as unknown as InventoryAdjustmentRequest), costOfGoodsSoldMinor: 15_000, journalEntryId: `layout-inventory-entry-${nextEntryId++}` } satisfies InventoryCount;
          case "post_balance_adjustment": {
            const request = pick(args, "request") as unknown as BalanceAdjustmentRequest;
            const account = accountForLine(request.accountId);
            const reconciliation: BalanceReconciliation = { accountId: account.id, accountCode: account.code, accountName: account.name, normalSide: account.normalSide, reconciliationDate: request.reconciliationDate, ledgerBalanceMinor: request.actualBalanceMinor, actualBalanceMinor: request.actualBalanceMinor, differenceMinor: 0 };
            return { journalEntryId: `layout-adjustment-${nextEntryId++}`, reconciliation } satisfies BalanceAdjustmentResult;
          }
          case "list_attachment_page": {
            const request = pick(args, "request");
            const search = typeof request.query === "string" ? request.query.toLocaleLowerCase() : "";
            const results = appFixture.attachments
              .filter((attachment) => (!request.startDate || attachment.transactionDate >= String(request.startDate)) && (!request.endDate || attachment.transactionDate <= String(request.endDate)))
              .filter((attachment) => !search || `${attachment.originalName} ${attachment.entryDescription} ${attachment.externalUrl ?? ""}`.toLocaleLowerCase().includes(search));
            return pageOf(results, request);
          }
          case "get_accounting_period":
            return { bookId: String(args.bookId ?? bookState.activeBookId), fiscalYear: typeof args.fiscalYear === "number" ? args.fiscalYear : appFixture.fiscalYear, isClosed: false } satisfies AccountingPeriod;
          case "set_accounting_period":
            return { bookId: String(args.bookId ?? bookState.activeBookId), fiscalYear: typeof args.fiscalYear === "number" ? args.fiscalYear : appFixture.fiscalYear, isClosed: Boolean(args.isClosed) } satisfies AccountingPeriod;
          case "get_database_info":
            return databaseInfo();
          case "select_database_directory":
            return "D:\\Accounting Records\\事業の会計データと領収書・請求書\\EBI Kaikei\\Long folder name for storage layout verification";
          case "schedule_database_relocation":
            pendingDatabasePath = `${String(args.destinationDirectory)}\\accounting.sqlite`;
            return databaseInfo();
          case "cancel_database_relocation":
            pendingDatabasePath = null;
            return databaseInfo();
          case "list_backups":
          case "list_automatic_backups":
            return appFixture.backups;
          case "get_automatic_backup_settings":
            return appFixture.automaticBackupSettings;
          case "save_automatic_backup_settings": {
            const settings = pick(args, "settings") as unknown as AutomaticBackupSettingsInput;
            appFixture.automaticBackupSettings = { ...appFixture.automaticBackupSettings, ...settings };
            return appFixture.automaticBackupSettings;
          }
          case "run_automatic_backup":
            return { backup: null, error: null } satisfies AutomaticBackupRunResult;
          case "create_backup":
            return { fileName: "ebi-kaikei-backup-manual-now.sqlite", createdAt: "2026-11-13T00:00:00.000Z", sizeBytes: 4096 } satisfies BackupFile;
          case "restore_backup":
            return { restoredFileName: String(args.fileName ?? appFixture.backups[0].fileName), safetyBackupFileName: "layout-safety-backup.zip", warning: null } satisfies RestoreResult;
          case "select_backup_directory":
            return "[layout fixture selected backup directory]";
          case "select_journal_csv":
            return { token: "layout-csv-token", fileName: "journal-layout-fixture.csv", preview: appFixture.csvImportPreview };
          case "import_selected_journal_csv":
          case "import_journal_csv":
            return noCsvResult;
          case "preview_journal_csv":
            return appFixture.csvImportPreview;
          case "get_assistant_settings":
            return assistantSettings;
          case "save_assistant_settings":
            assistantSettings = args.settings as typeof assistantSettings;
            return assistantSettings;
          case "get_assistant_bridge_status":
            return { running: assistantBridgeEnabled, connectionFile: assistantBridgeEnabled ? "/fixture/mcp-connection.json" : null, executablePath: "/fixture/ebi-kaikei-mcp" };
          case "set_assistant_bridge_enabled":
            assistantBridgeEnabled = Boolean(args.enabled);
            return { running: assistantBridgeEnabled, connectionFile: assistantBridgeEnabled ? "/fixture/mcp-connection.json" : null, executablePath: "/fixture/ebi-kaikei-mcp" };
          case "generate_assisted_input":
            return { content: '{"version":1,"entries":[]}', message: "Invoice proposal", toolsUsed: ["list_accounts", "inspect_evidence"] };
          case "preview_assisted_input":
            return { token: "fixture-assistant-token", bookId: String(args.bookId), warnings: [], links: [], entries: [{
              sourceId: "fixture-invoice-001", transactionDate: `${appFixture.fiscalYear}-11-02`, description: "Invoice proposal", attachmentPaths: ["/fixture/invoices/2026/very-long-directory-name/invoice-2026-001.pdf"], questions: [],
              lines: [{ accountCode: "5000", accountName: "Supplies", side: "debit", amountMinor: 1280 }, { accountCode: "1000", accountName: "Cash", side: "credit", amountMinor: 1280 }]
            }] };
          case "commit_assisted_input":
            return { entryIds: ["fixture-assistant-entry"], attachmentCount: 1, reused: false };
          case "select_attachment_file":
            return { ...appFixture.attachments[0], id: `layout-upload-${nextEntryId++}`, entryId: String(args.entryId ?? appFixture.entries[0].id) } satisfies Attachment;
          case "add_attachment":
          case "add_evidence_link":
            return makeAttachment({ ...pick(args, "request"), ...args }) satisfies Attachment;
          case "delete_attachment":
          case "reveal_attachment":
          case "open_evidence_link":
          case "reveal_database_file":
            return null;
          case "reverse_journal_entry":
            return { reversalEntryId: `layout-reversal-${nextEntryId++}`, replacementEntryId: null } satisfies JournalCorrectionResult;
          case "revise_journal_entry":
            return { reversalEntryId: `layout-reversal-${nextEntryId++}`, replacementEntryId: `layout-correction-${nextEntryId++}` } satisfies JournalCorrectionResult;
          case "delete_journal_entries":
            return noDeletion;
          case "export_journal_book_csv":
          case "export_general_ledger_csv":
          case "export_trial_balance_csv":
            return { path: "[layout fixture export]", fileName: "layout-export.csv", rowCount: appFixture.entries.length } satisfies ExportedFile;
          default:
            host.__layoutUnexpectedCommands.push(command);
            throw new Error(`Unexpected Tauri command in layout fixture: ${command}`);
        }
      }
    };
  }, {
    fixture,
    preferences,
    storageKeys
  });
}
