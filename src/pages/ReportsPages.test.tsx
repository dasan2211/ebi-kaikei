import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { GeneralLedgerPage } from "./GeneralLedgerPage";
import { JournalBookPage } from "./JournalBookPage";
import { TrialBalancePage } from "./TrialBalancePage";

const mocks = vi.hoisted(() => ({
  postJournalEntry: vi.fn(),
  deleteDraftEntry: vi.fn(),
  exportGeneralLedgerCsv: vi.fn(),
  exportJournalBookCsv: vi.fn(),
  exportTrialBalanceCsv: vi.fn(),
  getTrialBalance: vi.fn(),
  listAccounts: vi.fn(),
  listGeneralLedger: vi.fn(),
  listJournalBook: vi.fn(),
  openEvidenceLink: vi.fn(),
  reviseJournalEntry: vi.fn(),
  reverseJournalEntry: vi.fn()
}));

vi.mock("../i18n/context", () => ({
  useI18n: () => ({
    locale: "ja",
    t: (key: string, params?: Record<string, string | number>) => params
      ? Object.entries(params).reduce((value, [name, replacement]) => value.replace(`{${name}}`, String(replacement)), key)
      : key
  })
}));

vi.mock("../lib/tauri", () => ({
  postJournalEntry: mocks.postJournalEntry,
  deleteDraftEntry: mocks.deleteDraftEntry,
  exportGeneralLedgerCsv: mocks.exportGeneralLedgerCsv,
  exportJournalBookCsv: mocks.exportJournalBookCsv,
  exportTrialBalanceCsv: mocks.exportTrialBalanceCsv,
  getTrialBalance: mocks.getTrialBalance,
  listAccounts: mocks.listAccounts,
  listAccountsForManagement: mocks.listAccounts,
  listGeneralLedger: mocks.listGeneralLedger,
  listJournalBook: mocks.listJournalBook,
  openEvidenceLink: mocks.openEvidenceLink,
  reviseJournalEntry: mocks.reviseJournalEntry,
  reverseJournalEntry: mocks.reverseJournalEntry
}));

const journalPage = {
  items: [{
    id: "entry-12345678",
    transactionDate: "2026-08-13",
    description: "現金売上",
    status: "posted",
    sourceType: "manual",
    evidenceLinks: [],
    lines: [
      { id: "line-1", lineNumber: 1, accountId: "cash", accountCode: "1000", accountName: "現金", side: "debit", amountMinor: 1000, memo: "店頭" },
      { id: "line-2", lineNumber: 2, accountId: "sales", accountCode: "4000", accountName: "売上高", side: "credit", amountMinor: 1000, memo: null }
    ]
  }],
  total: 1,
  limit: 100,
  offset: 0
} as const;

const ledgerPage = {
  account: { id: "cash", code: "1000", name: "現金", normalSide: "debit" },
  items: [{
    lineId: "line-1",
    entryId: "entry-1",
    transactionDate: "2026-08-13",
    description: "現金売上",
    status: "draft",
    lineNumber: 1,
    debitAmountMinor: 1000,
    creditAmountMinor: 0,
    balanceMinor: 1000,
    memo: "店頭"
  }],
  total: 1,
  limit: 100,
  offset: 0,
  totalDebitMinor: 1000,
  totalCreditMinor: 0,
  openingBalanceMinor: 0,
  closingBalanceMinor: 1000
} as const;

const trialBalance = {
  items: [
    {
      accountId: "cash", accountCode: "1000", accountName: "現金", accountType: "asset",
      openingDebitMinor: 1000, openingCreditMinor: 0,
      periodDebitMinor: 0, periodCreditMinor: 300,
      closingDebitMinor: 700, closingCreditMinor: 0
    },
    {
      accountId: "sales", accountCode: "4000", accountName: "売上高", accountType: "revenue",
      openingDebitMinor: 0, openingCreditMinor: 1000,
      periodDebitMinor: 300, periodCreditMinor: 0,
      closingDebitMinor: 0, closingCreditMinor: 700
    }
  ],
  totals: {
    openingDebitMinor: 1000, openingCreditMinor: 1000,
    periodDebitMinor: 300, periodCreditMinor: 300,
    closingDebitMinor: 700, closingCreditMinor: 700
  },
  total: 2,
  limit: 100,
  offset: 0,
  differenceMinor: 0
} as const;

beforeEach(() => {
  mocks.postJournalEntry.mockReset().mockResolvedValue(undefined);
  mocks.deleteDraftEntry.mockReset().mockResolvedValue({failedAttachmentFileCount:0});
  const exportedFile = { path: "C:\\Downloads\\report.csv", fileName: "report.csv", rowCount: 1 };
  mocks.exportGeneralLedgerCsv.mockReset().mockResolvedValue(exportedFile);
  mocks.exportJournalBookCsv.mockReset().mockResolvedValue(exportedFile);
  mocks.exportTrialBalanceCsv.mockReset().mockResolvedValue(exportedFile);
  mocks.getTrialBalance.mockReset().mockResolvedValue(trialBalance);
  mocks.listAccounts.mockReset().mockResolvedValue([
    { id: "cash", code: "1000", name: "現金", accountType: "asset", normalSide: "debit", isActive: true }
  ]);
  mocks.listJournalBook.mockReset().mockResolvedValue(journalPage);
  mocks.openEvidenceLink.mockReset().mockResolvedValue(undefined);
  mocks.listGeneralLedger.mockReset().mockResolvedValue(ledgerPage);
  mocks.reviseJournalEntry.mockReset().mockResolvedValue({ reversalEntryId: "reversal-1", replacementEntryId: "replacement-1" });
  mocks.reverseJournalEntry.mockReset().mockResolvedValue({ reversalEntryId: "reversal-1", replacementEntryId: null });
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("report pages", () => {
  it("waits for settled search input and waits for Japanese IME composition to finish", async () => {
    render(<JournalBookPage bookId="book-1" fiscalYear={2026} />);
    await screen.findByText("現金売上");
    const search = screen.getByLabelText("reports.filters.search");
    const initialCallCount = mocks.listJournalBook.mock.calls.length;

    vi.useFakeTimers();
    fireEvent.change(search, { target: { value: "売" } });
    fireEvent.change(search, { target: { value: "売上" } });
    await act(async () => { await vi.advanceTimersByTimeAsync(299); });
    expect(mocks.listJournalBook).toHaveBeenCalledTimes(initialCallCount);

    fireEvent.compositionStart(search);
    fireEvent.change(search, { target: { value: "売上高" } });
    await act(async () => { await vi.advanceTimersByTimeAsync(400); });
    expect(mocks.listJournalBook).toHaveBeenCalledTimes(initialCallCount);

    fireEvent.compositionEnd(search, { data: "高" });
    await act(async () => { await vi.advanceTimersByTimeAsync(299); });
    expect(mocks.listJournalBook).toHaveBeenCalledTimes(initialCallCount);
    await act(async () => { await vi.advanceTimersByTimeAsync(1); });

    expect(mocks.listJournalBook).toHaveBeenCalledTimes(initialCallCount + 1);
    expect(mocks.listJournalBook).toHaveBeenLastCalledWith("book-1", expect.objectContaining({ query: "売上高", offset: 0 }));
  });

  it.each(["ledger", "trial balance"] as const)("debounces the %s search", async (report) => {
    const request = report === "ledger" ? mocks.listGeneralLedger : mocks.getTrialBalance;
    const renderReport = () => report === "ledger"
      ? render(<GeneralLedgerPage bookId="book-1" fiscalYear={2026} />)
      : render(<TrialBalancePage bookId="book-1" fiscalYear={2026} />);
    renderReport();
    await screen.findByText(report === "ledger" ? "現金売上" : "現金");
    const initialCallCount = request.mock.calls.length;
    vi.useFakeTimers();
    fireEvent.change(screen.getByLabelText("reports.filters.search"), { target: { value: "現金" } });

    await act(async () => { await vi.advanceTimersByTimeAsync(299); });
    expect(request).toHaveBeenCalledTimes(initialCallCount);
    await act(async () => { await vi.advanceTimersByTimeAsync(1); });

    expect(request).toHaveBeenCalledTimes(initialCallCount + 1);
    expect(request).toHaveBeenLastCalledWith("book-1", expect.objectContaining({ query: "現金", offset: 0 }));
  });

  it.each(["journal", "ledger", "trial balance"] as const)("keeps the %s page when a search is reverted before settling", async (report) => {
    let request: ReturnType<typeof vi.fn>;
    if (report === "journal") {
      request = mocks.listJournalBook;
      request.mockImplementation((_bookId, pageRequest) => Promise.resolve({
        ...journalPage,
        items: [{ ...journalPage.items[0], id: `entry-${pageRequest.offset}`, description: pageRequest.offset ? "2ページ目" : "現金売上" }],
        total: 201,
        offset: pageRequest.offset
      }));
      render(<JournalBookPage bookId="book-1" fiscalYear={2026} />);
      await screen.findByText("現金売上");
    } else if (report === "ledger") {
      request = mocks.listGeneralLedger;
      request.mockImplementation((_bookId, pageRequest) => Promise.resolve({
        ...ledgerPage,
        items: ledgerPage.items.map((row) => ({ ...row, lineId: `line-${pageRequest.offset}`, description: pageRequest.offset ? "2ページ目" : "現金売上" })),
        total: 201,
        offset: pageRequest.offset
      }));
      render(<GeneralLedgerPage bookId="book-1" fiscalYear={2026} />);
      await screen.findByText("現金売上");
    } else {
      request = mocks.getTrialBalance;
      request.mockImplementation((_bookId, pageRequest) => Promise.resolve({
        ...trialBalance,
        items: [{ ...trialBalance.items[0], accountName: pageRequest.offset ? "2ページ目" : "現金" }],
        total: 201,
        offset: pageRequest.offset
      }));
      render(<TrialBalancePage bookId="book-1" fiscalYear={2026} />);
      await screen.findByText("現金");
    }

    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "reports.pagination.next" }));
    await waitFor(() => expect(request).toHaveBeenLastCalledWith("book-1", expect.objectContaining({ offset: 100 })));
    expect(await screen.findByText("2ページ目")).toBeInTheDocument();

    const pageTwoCallCount = request.mock.calls.length;
    const search = screen.getByLabelText("reports.filters.search");
    vi.useFakeTimers();
    fireEvent.change(search, { target: { value: "現金" } });
    expect(screen.queryByRole("navigation", { name: "reports.pagination.aria_label" })).not.toBeInTheDocument();
    fireEvent.change(search, { target: { value: "" } });
    expect(screen.getByRole("button", { name: "reports.pagination.previous" })).toBeEnabled();

    await act(async () => { await vi.advanceTimersByTimeAsync(300); });
    expect(request).toHaveBeenCalledTimes(pageTwoCallCount);
    expect(screen.getByText("2ページ目")).toBeInTheDocument();

    fireEvent.change(search, { target: { value: "売上" } });
    await act(async () => { await vi.advanceTimersByTimeAsync(299); });
    expect(request).toHaveBeenCalledTimes(pageTwoCallCount);
    await act(async () => { await vi.advanceTimersByTimeAsync(1); });
    expect(request).toHaveBeenCalledTimes(pageTwoCallCount + 1);
    expect(request).toHaveBeenLastCalledWith("book-1", expect.objectContaining({ query: "売上", offset: 0 }));
  });

  it("applies a pending search together with a date change only once", async () => {
    render(<JournalBookPage bookId="book-1" fiscalYear={2026} />);
    await screen.findByText("現金売上");
    const initialCallCount = mocks.listJournalBook.mock.calls.length;
    vi.useFakeTimers();
    fireEvent.change(screen.getByLabelText("reports.filters.search"), { target: { value: "売上" } });
    await act(async () => { await vi.advanceTimersByTimeAsync(100); });
    fireEvent.change(screen.getByLabelText("reports.filters.start_date"), { target: { value: "2026-02-01" } });

    expect(mocks.listJournalBook).toHaveBeenCalledTimes(initialCallCount + 1);
    expect(mocks.listJournalBook).toHaveBeenLastCalledWith("book-1", expect.objectContaining({
      query: "売上", startDate: "2026-02-01", offset: 0
    }));

    await act(async () => { await vi.advanceTimersByTimeAsync(400); });
    expect(mocks.listJournalBook).toHaveBeenCalledTimes(initialCallCount + 1);
  });

  it("hides stale ledger totals and pagination while a changed filter is loading", async () => {
    let resolveNextRequest!: (page: typeof ledgerPage) => void;
    mocks.listGeneralLedger
      .mockResolvedValueOnce(ledgerPage)
      .mockImplementationOnce(() => new Promise((resolve) => { resolveNextRequest = resolve; }));
    render(<GeneralLedgerPage bookId="book-1" fiscalYear={2026} />);
    await screen.findByText("現金売上");

    fireEvent.change(screen.getByLabelText("reports.filters.start_date"), { target: { value: "2026-02-01" } });

    expect(screen.getByRole("status")).toHaveTextContent("reports.loading");
    expect(screen.queryByText("現金売上")).not.toBeInTheDocument();
    expect(screen.queryByRole("navigation", { name: "reports.pagination.aria_label" })).not.toBeInTheDocument();
    const summary = document.querySelector(".ledger-summary");
    expect(summary).toHaveTextContent("common.not_available");
    expect(summary?.querySelectorAll("small")).toHaveLength(0);

    await act(async () => { resolveNextRequest(ledgerPage); });
    expect(await screen.findByText("現金売上")).toBeInTheDocument();
  });

  it("opens each evidence link from its entry, including drafts and reversed entries", async () => {
    const user = userEvent.setup();
    const entry = journalPage.items[0];
    mocks.listJournalBook.mockResolvedValue({
      ...journalPage,
      total: 4,
      items: [
        entry,
        { ...entry, id: "posted", description: "確定済み", evidenceLinks: [{ id: "posted-link", title: "領収書" }] },
        { ...entry, id: "draft", description: "下書き", status: "draft", evidenceLinks: [{ id: "draft-invoice", title: "請求書" }, { id: "draft-receipt", title: "明細" }] },
        { ...entry, id: "reversed", description: "取消済み", status: "reversed", evidenceLinks: [{ id: "reversed-link", title: "元の領収書" }] }
      ]
    });
    render(<JournalBookPage bookId="book-1" fiscalYear={2026} />);
    const noEvidence = within((await screen.findByText("現金売上")).closest("tr")!);
    const openLink = "journal_book.actions.open_evidence_link";
    expect(noEvidence.queryByRole("button", { name: openLink })).not.toBeInTheDocument();

    for (const description of ["確定済み", "下書き", "取消済み"]) {
      const row = within(screen.getByText(description).closest("tr")!);
      for (const button of row.getAllByRole("button", { name: openLink })) {
        await user.click(button);
      }
    }
    expect(mocks.openEvidenceLink.mock.calls).toEqual([
      ["book-1", "posted-link"],
      ["book-1", "draft-invoice"],
      ["book-1", "draft-receipt"],
      ["book-1", "reversed-link"]
    ]);
  });

  it("shows an error when the evidence URL cannot be opened", async () => {
    const user = userEvent.setup();
    mocks.listJournalBook.mockResolvedValue({
      ...journalPage,
      items: [{ ...journalPage.items[0], evidenceLinks: [{ id: "missing-link", title: "領収書" }] }]
    });
    mocks.openEvidenceLink.mockRejectedValueOnce("The evidence URL does not exist");
    render(<JournalBookPage bookId="book-1" fiscalYear={2026} />);

    await user.click(await screen.findByRole("button", { name: "journal_book.actions.open_evidence_link" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("journal_book.open_evidence_link_error");
  });

  it("年度内の日付を月日で表示し、科目番号を必要なときだけ表示できる", async () => {
    const user = userEvent.setup();
    render(<JournalBookPage bookId="book-1" fiscalYear={2026} />);
    const row = (await screen.findByText("現金売上")).closest("tr")!;
    const date = within(row).getByText("08/13");
    expect(date).toHaveAttribute("datetime", "2026-08-13");
    expect(date).toHaveAttribute("aria-label", "2026-08-13");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(within(row).queryByText("1000")).not.toBeInTheDocument();
    expect(within(row).queryByText("4000")).not.toBeInTheDocument();

    const toggle = screen.getByRole("checkbox", { name: "journal_book.show_account_codes" });
    expect(toggle).not.toBeChecked();
    await user.click(toggle);
    expect(within(row).getByText("1000")).toBeVisible();
    expect(within(row).getByText("4000")).toBeVisible();
    await user.click(toggle);
    expect(within(row).queryByText("1000")).not.toBeInTheDocument();
    expect(mocks.listJournalBook).toHaveBeenCalledTimes(1);
  });

  it.each([
    ["reports.filters.start_date", "2025-12-31"],
    ["reports.filters.end_date", "2027-01-01"],
    ["reports.filters.start_date", "2027-01-01"],
    ["reports.filters.end_date", "2025-12-31"],
    ["reports.filters.start_date", ""],
    ["reports.filters.end_date", ""]
  ])("年度外や無期限の検索を警告し年付き日付へ切り替える: %s %s", async (label, value) => {
    render(<JournalBookPage bookId="book-1" fiscalYear={2026} />);
    await screen.findByText("現金売上");
    fireEvent.change(screen.getByLabelText(label), { target: { value } });
    expect(screen.getByRole("alert")).toHaveTextContent("journal_book.outside_fiscal_year");
    const row = (await screen.findByText("現金売上")).closest("tr")!;
    expect(within(row).getByText("2026-08-13")).toHaveAttribute("datetime", "2026-08-13");
  });

  it("年度の検索範囲へ戻しても摘要検索と状態を維持する", async () => {
    const user = userEvent.setup();
    render(<JournalBookPage bookId="book-1" fiscalYear={2026} />);
    await screen.findByText("現金売上");
    await user.type(screen.getByLabelText("reports.filters.search"), "売上");
    await user.selectOptions(screen.getByLabelText("reports.filters.status"), "posted");
    fireEvent.change(screen.getByLabelText("reports.filters.start_date"), { target: { value: "2025-01-01" } });
    await user.click(screen.getByRole("button", { name: "journal_book.reset_fiscal_year" }));
    await screen.findByText("08/13");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(mocks.listJournalBook).toHaveBeenLastCalledWith("book-1", expect.objectContaining({
      startDate: "2026-01-01", endDate: "2026-12-31", query: "売上", status: "posted", offset: 0
    }));
  });

  it("全フィルターをリセットし選択年度の先頭ページへ戻る", async () => {
    const user = userEvent.setup();
    mocks.listJournalBook.mockImplementation((_bookId, request) => Promise.resolve({
      ...journalPage,
      items: [{ ...journalPage.items[0], transactionDate: "2025-08-13" }],
      total: 201,
      offset: request.offset
    }));
    render(<JournalBookPage bookId="book-1" fiscalYear={2025} />);
    await screen.findByText("現金売上");
    await user.type(screen.getByLabelText("reports.filters.search"), "売上");
    await user.selectOptions(screen.getByLabelText("reports.filters.status"), "draft");
    fireEvent.change(screen.getByLabelText("reports.filters.start_date"), { target: { value: "2024-01-01" } });
    fireEvent.change(screen.getByLabelText("reports.filters.end_date"), { target: { value: "2027-12-31" } });
    await user.click(screen.getByRole("checkbox", { name: "journal_book.show_account_codes" }));
    await user.click(screen.getByRole("button", { name: "reports.pagination.next" }));
    await waitFor(() => expect(mocks.listJournalBook).toHaveBeenLastCalledWith("book-1", expect.objectContaining({ offset: 100 })));

    await user.click(screen.getByRole("button", { name: "journal_book.reset_filters" }));
    await screen.findByText("08/13");
    expect(screen.getByLabelText("reports.filters.search")).toHaveValue("");
    expect(screen.getByLabelText("reports.filters.status")).toHaveValue("");
    expect(screen.getByLabelText("reports.filters.start_date")).toHaveValue("2025-01-01");
    expect(screen.getByLabelText("reports.filters.end_date")).toHaveValue("2025-12-31");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: "journal_book.show_account_codes" })).toBeChecked();
    expect(mocks.listJournalBook).toHaveBeenLastCalledWith("book-1", expect.objectContaining({
      startDate: "2025-01-01", endDate: "2025-12-31", query: undefined, status: undefined, offset: 0
    }));
  });

  it("取得した仕訳に別年度の日付があれば年を省略しない", async () => {
    mocks.listJournalBook.mockResolvedValue({ ...journalPage, items: [{ ...journalPage.items[0], transactionDate: "2025-12-31" }] });
    render(<JournalBookPage bookId="book-1" fiscalYear={2026} />);
    const row = (await screen.findByText("現金売上")).closest("tr")!;
    expect(within(row).getByText("2025-12-31")).toHaveAttribute("datetime", "2025-12-31");
    expect(screen.getByRole("alert")).toHaveTextContent("journal_book.outside_fiscal_year");
  });

  it("状態と操作のアイコンには読み上げ名と説明がある", async () => {
    render(<JournalBookPage bookId="book-1" fiscalYear={2026} />);
    const row = (await screen.findByText("現金売上")).closest("tr")!;
    expect(within(row).getByRole("img", { name: "reports.status.posted" })).toHaveAttribute("title", "reports.status.posted");
    expect(within(row).getByRole("button", { name: "journal_book.actions.edit" })).toHaveAttribute("title", "journal_book.actions.edit");
    expect(within(row).getByRole("button", { name: "journal_book.actions.delete" })).toHaveAttribute("title", "journal_book.actions.delete");
  });

  it("下書きを再開して確定できる", async () => {
    const resume=vi.fn();const user=userEvent.setup();
    mocks.listJournalBook.mockResolvedValue({...journalPage,items:[{...journalPage.items[0],status:"draft"}]});
    render(<JournalBookPage bookId="book-business-income" fiscalYear={2026} onResumeDraft={resume} />);
    await user.click(await screen.findByRole("button",{name:"journal_book.draft_resume"}));
    expect(resume).toHaveBeenCalledWith(journalPage.items[0].id);
    await user.click(screen.getByRole("button",{name:"journal_book.draft_post"}));
    expect(mocks.postJournalEntry).toHaveBeenCalledWith("book-business-income",journalPage.items[0].id);
  });
  it("仕訳帳に複合仕訳の借方・貸方明細をまとめて表示する", async () => {
    render(<JournalBookPage bookId="book-business-income" fiscalYear={2026} />);

    expect(await screen.findByText("現金売上")).toBeInTheDocument();
    const table = screen.getByRole("table");
    expect(within(table).getByText("現金")).toBeInTheDocument();
    expect(within(table).getByText("売上高")).toBeInTheDocument();
    expect(within(table).getAllByText("1,000")).toHaveLength(2);
    expect(mocks.listJournalBook).toHaveBeenCalledWith("book-business-income", expect.objectContaining({ limit: 100, offset: 0 }));
  });

  it("仕訳帳の状態フィルターをRustコマンドへ渡す", async () => {
    const user = userEvent.setup();
    render(<JournalBookPage bookId="book-business-income" fiscalYear={2026} />);
    await screen.findByText("現金売上");

    await user.selectOptions(screen.getByLabelText("reports.filters.status"), "posted");

    await waitFor(() => expect(mocks.listJournalBook).toHaveBeenLastCalledWith(
      "book-business-income",
      expect.objectContaining({ status: "posted", offset: 0 })
    ));
  });

  it("選択科目の総勘定元帳と累計残高を表示する", async () => {
    render(<GeneralLedgerPage bookId="book-business-income" fiscalYear={2026} />);

    expect(await screen.findByText("現金売上")).toBeInTheDocument();
    expect(screen.getByLabelText("general_ledger.account")).toHaveValue("cash");
    const table = screen.getByRole("table");
    expect(within(table).getAllByText("1,000")).toHaveLength(2);
    expect(mocks.listGeneralLedger).toHaveBeenCalledWith("book-business-income", expect.objectContaining({ accountId: "cash", limit: 100, offset: 0 }));
  });

  it("合計残高試算表に繰越・期間・期末の貸借を表示する", async () => {
    render(<TrialBalancePage bookId="book-business-income" fiscalYear={2026} />);

    expect(await screen.findByText("現金")).toBeInTheDocument();
    const cashRow = screen.getByText("現金").closest("tr");
    expect(cashRow).not.toBeNull();
    expect(within(cashRow!).getByText("1,000")).toBeInTheDocument();
    expect(within(cashRow!).getByText("300")).toBeInTheDocument();
    expect(within(cashRow!).getByText("700")).toBeInTheDocument();
    expect(screen.getByText("trial_balance.balanced")).toBeInTheDocument();
    expect(mocks.getTrialBalance).toHaveBeenCalledWith("book-business-income", expect.objectContaining({
      startDate: "2026-01-01", endDate: "2026-12-31", limit: 100, offset: 0
    }));
  });

  it("searches and exports the journal book with the active filters", async () => {
    const user = userEvent.setup();
    render(<JournalBookPage bookId="book-business-income" fiscalYear={2026} />);
    await screen.findByRole("table");

    await user.type(screen.getByLabelText("reports.filters.search"), "sales");
    await waitFor(() => expect(mocks.listJournalBook).toHaveBeenLastCalledWith(
      "book-business-income",
      expect.objectContaining({ query: "sales", offset: 0 })
    ));

    await user.click(screen.getByRole("button", { name: /reports.export.button/ }));
    expect(mocks.exportJournalBookCsv).toHaveBeenCalledWith(
      "book-business-income",
      expect.objectContaining({ query: "sales", startDate: "2026-01-01", endDate: "2026-12-31" })
    );
    expect(await screen.findByText(/reports.export.success/)).toBeInTheDocument();
  });

  it("edits a posted entry by inserting a reversal and corrected entry", async () => {
    const user = userEvent.setup();
    render(<JournalBookPage bookId="book-business-income" fiscalYear={2026} />);
    await screen.findByRole("table");

    await user.click(screen.getByRole("button", { name: "journal_book.actions.edit" }));
    const dialog = screen.getByRole("dialog", { name: "journal_book.edit.title" });
    expect(dialog.parentElement?.parentElement).toBe(document.body);
    const description = within(dialog).getByLabelText("journal_book.edit.description");
    await user.clear(description);
    await user.type(description, "Corrected sale");
    const amounts = within(dialog).getAllByLabelText(/journal_book.edit.amount/);
    await user.clear(amounts[0]);
    await user.type(amounts[0], "1500");
    await user.clear(amounts[1]);
    await user.type(amounts[1], "1500");
    await user.click(within(dialog).getByRole("button", { name: "journal_book.edit.save" }));

    await waitFor(() => expect(mocks.reviseJournalEntry).toHaveBeenCalledWith(
      "book-business-income",
      "entry-12345678",
      "ja",
      {
        transactionDate: "2026-08-13",
        description: "Corrected sale",
        lines: [
          { accountId: "cash", side: "debit", amountMinor: 1500, memo: "店頭", taxCodeId: null },
          { accountId: "sales", side: "credit", amountMinor: 1500, memo: null, taxCodeId: null }
        ]
      }
    ));
    await waitFor(() => expect(mocks.listJournalBook).toHaveBeenCalledTimes(2));
  });

  it("routes closing entries through reversal and repost instead of generic edit", async () => {
    mocks.listJournalBook.mockResolvedValue({
      ...journalPage,
      items: [
        { ...journalPage.items[0], id: "depreciation-1", sourceType: "fixed_asset_depreciation" },
        { ...journalPage.items[0], id: "inventory-1", sourceType: "inventory_adjustment" }
      ]
    });
    render(<JournalBookPage bookId="book-business-income" fiscalYear={2026} />);

    const table = await screen.findByRole("table");
    const rows = within(table).getAllByRole("row").slice(1);
    for (const row of rows) {
      expect(within(row).queryByRole("button", { name: "journal_book.actions.edit" })).not.toBeInTheDocument();
      const note = within(row).getByRole("img", { name: "journal_book.actions.closing_repost" });
      expect(note).toHaveAttribute("title", "journal_book.actions.closing_repost");
      expect(note).toHaveAttribute("tabindex", "0");
      expect(within(row).getByRole("button", { name: "journal_book.actions.delete" })).toBeInTheDocument();
    }
  });

  it("deletes a posted entry by confirming and inserting a reversal", async () => {
    const user = userEvent.setup();
    render(<JournalBookPage bookId="book-business-income" fiscalYear={2026} />);
    await screen.findByRole("table");

    await user.click(screen.getByRole("button", { name: "journal_book.actions.delete" }));
    const dialog = screen.getByRole("alertdialog", { name: "journal_book.delete.title" });
    await user.click(within(dialog).getByRole("button", { name: "journal_book.delete.confirm" }));

    await waitFor(() => expect(mocks.reverseJournalEntry).toHaveBeenCalledWith(
      "book-business-income",
      "entry-12345678",
      "ja"
    ));
    await waitFor(() => expect(mocks.listJournalBook).toHaveBeenCalledTimes(2));
  });

  it("warns instead of reversing a reversal entry again", async () => {
    const user = userEvent.setup();
    mocks.listJournalBook.mockResolvedValue({
      ...journalPage,
      items: [{
        ...journalPage.items[0],
        id: "reversal-12345678",
        description: "取消：現金売上",
        sourceType: "correction_reversal"
      }]
    });
    render(<JournalBookPage bookId="book-business-income" fiscalYear={2026} />);
    await screen.findByText("取消：現金売上");

    await user.click(screen.getByRole("button", { name: "journal_book.actions.delete" }));

    const dialog = screen.getByRole("alertdialog", { name: "journal_book.reversal_warning.title" });
    expect(within(dialog).getByText("journal_book.reversal_warning.notice")).toBeInTheDocument();
    expect(within(dialog).queryByRole("button", { name: "journal_book.delete.confirm" })).not.toBeInTheDocument();
    expect(mocks.reverseJournalEntry).not.toHaveBeenCalled();

    await user.click(within(dialog).getByRole("button", { name: "common.close" }));
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
  });

  it("does not delete a draft when the confirmation is cancelled", async () => {
    const confirm = vi.fn(() => false);
    vi.stubGlobal("confirm", confirm);
    mocks.listJournalBook.mockResolvedValue({
      ...journalPage,
      items: [{ ...journalPage.items[0], status: "draft" }]
    });
    const user = userEvent.setup();
    render(<JournalBookPage bookId="book-business-income" fiscalYear={2026} />);
    await screen.findByText("現金売上");

    await user.click(screen.getByRole("button", { name: "common.delete" }));

    expect(confirm).toHaveBeenCalledWith("journal_book.draft_delete_confirm");
    expect(mocks.deleteDraftEntry).not.toHaveBeenCalled();
    expect(mocks.listJournalBook).toHaveBeenCalledTimes(1);
  });

  it("reports attachment cleanup failures after deleting a draft and reloads the journal", async () => {
    vi.stubGlobal("confirm", vi.fn(() => true));
    mocks.deleteDraftEntry.mockResolvedValueOnce({ failedAttachmentFileCount: 2 });
    mocks.listJournalBook.mockResolvedValue({
      ...journalPage,
      items: [{ ...journalPage.items[0], status: "draft" }]
    });
    const user = userEvent.setup();
    render(<JournalBookPage bookId="book-business-income" fiscalYear={2026} />);
    await screen.findByText("現金売上");

    await user.click(screen.getByRole("button", { name: "common.delete" }));

    expect(await screen.findByRole("status")).toHaveTextContent(
      "journal_book.draft_deletedjournal_book.draft_cleanup_warning"
    );
    expect(mocks.deleteDraftEntry).toHaveBeenCalledWith("book-business-income", "entry-12345678");
    await waitFor(() => expect(mocks.listJournalBook).toHaveBeenCalledTimes(2));
  });

  it("surfaces draft delete and post rejections without reloading the journal", async () => {
    vi.stubGlobal("confirm", vi.fn(() => true));
    mocks.deleteDraftEntry.mockRejectedValueOnce(new Error("draft delete rejected"));
    mocks.postJournalEntry.mockRejectedValueOnce(new Error("accounting period is closed"));
    mocks.listJournalBook.mockResolvedValue({
      ...journalPage,
      items: [{ ...journalPage.items[0], status: "draft" }]
    });
    const user = userEvent.setup();
    render(<JournalBookPage bookId="book-business-income" fiscalYear={2026} />);
    await screen.findByText("現金売上");

    await user.click(screen.getByRole("button", { name: "common.delete" }));
    await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("Error: draft delete rejected"));
    expect(mocks.listJournalBook).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole("button", { name: "journal_book.draft_post" }));
    await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("Error: accounting period is closed"));
    expect(mocks.deleteDraftEntry).toHaveBeenCalledTimes(1);
    expect(mocks.postJournalEntry).toHaveBeenCalledWith("book-business-income", "entry-12345678");
    expect(mocks.listJournalBook).toHaveBeenCalledTimes(1);
  });
});
