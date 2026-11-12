import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import { I18nProvider } from "../i18n/I18nProvider";
import { DashboardPage } from "./DashboardPage";

const mocks = vi.hoisted(() => ({
  getDashboardSummary: vi.fn()
}));

vi.mock("../lib/tauri", () => ({
  getDashboardSummary: mocks.getDashboardSummary
}));

beforeEach(() => {
  window.localStorage.clear();
  mocks.getDashboardSummary.mockReset().mockResolvedValue({
    draftCount: 3,
    lastPostedDate: "2026-11-02",
    differenceMinor: 250
  });
});

it("選択中の帳簿と年度の集計をホームに表示する", async () => {
  render(
    <I18nProvider>
      <DashboardPage bookId="book-business-income" fiscalYear={2026} onStartJournal={vi.fn()} />
    </I18nProvider>
  );

  expect(await screen.findByText("集計済み")).toBeInTheDocument();
  expect(screen.getByText("3件")).toBeInTheDocument();
  expect(screen.getByText("2026-11-02")).toBeInTheDocument();
  expect(screen.getByText("250円")).toBeInTheDocument();
  expect(mocks.getDashboardSummary).toHaveBeenCalledWith(
    "book-business-income",
    "2026-01-01",
    "2026-12-31"
  );
});

it("集計の取得に失敗したとき再読込できる", async () => {
  const user = userEvent.setup();
  mocks.getDashboardSummary
    .mockRejectedValueOnce(new Error("database unavailable"))
    .mockResolvedValueOnce({ draftCount: 0, lastPostedDate: null, differenceMinor: 0 });
  render(
    <I18nProvider>
      <DashboardPage bookId="book-business-income" fiscalYear={2026} onStartJournal={vi.fn()} />
    </I18nProvider>
  );

  expect(await screen.findByRole("alert")).toHaveTextContent("database unavailable");
  await user.click(screen.getByRole("button", { name: "再読込" }));

  await waitFor(() => expect(mocks.getDashboardSummary).toHaveBeenCalledTimes(2));
  expect(await screen.findByText("集計済み")).toBeInTheDocument();
  expect(screen.getByText("0件")).toBeInTheDocument();
});

it("ホームの各操作に装飾アイコンと文字ラベルを表示し、元の画面へ移動できる", async () => {
  const user = userEvent.setup();
  const onStartJournal = vi.fn();
  const onNavigate = vi.fn();
  render(<I18nProvider><DashboardPage bookId="book-business-income" fiscalYear={2026} onStartJournal={onStartJournal} onNavigate={onNavigate} /></I18nProvider>);
  await screen.findByText("集計済み");
  const destinations = [
    ["仕訳を入力", "journal"], ["仕訳帳", "journal-book"], ["総勘定元帳", "ledger"],
    ["試算表", "trial-balance"], ["決算・税務", "closing"], ["証憑", "attachments"],
    ["勘定科目", "accounts"], ["設定・バックアップ", "settings"]
  ] as const;
  for (const [label, id] of destinations) {
    const button = screen.getByRole("button", { name: label, exact: true });
    const svg = button.querySelector(".dashboard-command-glyph svg");
    expect(svg).toHaveAttribute("aria-hidden", "true");
    expect(svg).toHaveAttribute("focusable", "false");
    await user.click(button);
    if (id === "journal") expect(onStartJournal).toHaveBeenCalledTimes(1);
    else expect(onNavigate).toHaveBeenLastCalledWith(id);
  }
  expect(screen.queryAllByRole("img")).toHaveLength(0);
});
