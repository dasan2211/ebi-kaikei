import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import { I18nProvider } from "../i18n/I18nProvider";
import { LOCALE_STORAGE_KEY } from "../i18n/context";
import { translate } from "../i18n/i18n";
import type { Book } from "../types/book";
import { AppShell, type PageId } from "./AppShell";

const book: Book = {
  id: "book-business-income",
  name: "事業所得",
  consumptionTaxStatus: "taxable"
};

beforeEach(() => window.localStorage.clear());

function renderAppShell(onNavigate = vi.fn(), fiscalYear = 2026, activePage: PageId = "dashboard", onFiscalYearChange = vi.fn()) {
  render(
    <I18nProvider>
      <AppShell
        activeBook={book}
        activePage={activePage}
        books={[book]}
        bookError={null}
        fiscalYear={fiscalYear}
        isSwitchingBook={false}
        onBookChange={vi.fn()}
        onFiscalYearChange={onFiscalYearChange}
        onNavigate={onNavigate}
      >
        <p>page content</p>
      </AppShell>
    </I18nProvider>
  );
  return onNavigate;
}

it("今年度を選択していると年度表示を強調する", () => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date(2026, 7, 14));

  try {
    renderAppShell();

    expect(screen.getByText("今年度")).toBeInTheDocument();
    expect(screen.getByText("2026年度（令和8年度）")).toHaveAttribute("aria-current", "date");
  } finally {
    vi.useRealTimers();
  }
});

it("右上のヘルプボタンからガイドを開いて主要画面へ移動できる", async () => {
  const user = userEvent.setup();
  const onNavigate = renderAppShell();

  const helpButton = screen.getByRole("button", { name: "ヘルプ" });
  await user.click(helpButton);

  const dialog = screen.getByRole("dialog", { name: "EBI会計の使い方" });
  expect(within(dialog).getByText("キーボード操作")).toBeInTheDocument();
  expect(helpButton).toHaveAttribute("aria-expanded", "true");

  await user.click(within(dialog).getByRole("button", { name: "仕訳入力へ" }));

  expect(onNavigate).toHaveBeenCalledWith("journal");
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  expect(helpButton).toHaveFocus();
});

it("ヘルプはEscキーで閉じられる", async () => {
  const user = userEvent.setup();
  renderAppShell();

  const helpButton = screen.getByRole("button", { name: "ヘルプ" });
  await user.click(helpButton);
  await user.keyboard("{Escape}");

  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  expect(helpButton).toHaveFocus();
});

for (const locale of ["ja", "en"] as const) {
  it(`${locale}: navigation icons keep their text labels and all destinations remain usable`, async () => {
    window.localStorage.setItem(LOCALE_STORAGE_KEY, locale);
    const user = userEvent.setup();
    const onNavigate = renderAppShell();
    const destinations = ["dashboard", "journal", "assistant", "journal-book", "ledger", "trial-balance", "closing", "attachments", "accounts"] as const;
    for (const id of destinations) {
      const label = translate(locale, `navigation.${id.replaceAll("-", "_")}`);
      const button = screen.getByRole("button", { name: label });
      const svg = button.querySelector(".nav-glyph svg");
      expect(svg).toHaveAttribute("viewBox", "0 0 24 24");
      expect(svg).toHaveAttribute("aria-hidden", "true");
      expect(svg).toHaveAttribute("focusable", "false");
      expect(button).toHaveTextContent(label);
      if (id === "dashboard") expect(button).toHaveAttribute("aria-current", "page");
      else expect(button).not.toHaveAttribute("aria-current");
      await user.click(button);
      expect(onNavigate).toHaveBeenLastCalledWith(id);
    }
    const settings = screen.getByRole("button", { name: translate(locale, "sidebar.open_local_settings") });
    expect(settings.querySelector(".nav-glyph svg")).toHaveAttribute("aria-hidden", "true");
    await user.click(settings);
    expect(onNavigate).toHaveBeenLastCalledWith("settings");
    expect(screen.queryAllByRole("img")).toHaveLength(0);
  });
}

it("shows the selected destination's same icon in the header", () => {
  renderAppShell(vi.fn(), 2026, "journal");
  const journal = screen.getByRole("button", { name: "仕訳を入力" });
  const home = screen.getByRole("button", { name: "ホーム" });
  const icon = journal.querySelector(".nav-glyph svg");
  expect(icon).toBeInTheDocument();
  expect(document.querySelector(".page-context .nav-glyph svg")?.innerHTML).toBe(icon?.innerHTML);
  expect(home.querySelector(".nav-glyph svg")?.innerHTML).not.toBe(icon?.innerHTML);
  expect(journal).toHaveAttribute("aria-current", "page");
  expect(home).not.toHaveAttribute("aria-current");
});

it("keeps icon-only year and help controls labelled and keyboard accessible", async () => {
  const user = userEvent.setup();
  const onFiscalYearChange = vi.fn();
  renderAppShell(vi.fn(), 2026, "dashboard", onFiscalYearChange);
  const previous = screen.getByRole("button", { name: "前年度へ" });
  const next = screen.getByRole("button", { name: "次年度へ" });
  const help = screen.getByRole("button", { name: "ヘルプ" });
  for (const button of [previous, next, help]) {
    expect(button.querySelector("svg")).toHaveAttribute("aria-hidden", "true");
  }
  previous.focus();
  await user.keyboard("{Enter}");
  expect(onFiscalYearChange).toHaveBeenLastCalledWith(2025);
  await user.tab();
  expect(next).toHaveFocus();
  await user.keyboard(" ");
  expect(onFiscalYearChange).toHaveBeenLastCalledWith(2027);
  help.focus();
  await user.keyboard("{Enter}");
  expect(screen.getByRole("dialog")).toBeVisible();
});

it.each([1900, 9999])("keeps the year boundary icon button disabled in %i", async (year) => {
  const user = userEvent.setup();
  const onFiscalYearChange = vi.fn();
  renderAppShell(vi.fn(), year, "dashboard", onFiscalYearChange);
  const button = screen.getByRole("button", { name: year === 1900 ? "前年度へ" : "次年度へ" });
  expect(button.querySelector("svg")).toHaveAttribute("aria-hidden", "true");
  expect(button).toBeDisabled();
  await user.click(button);
  expect(onFiscalYearChange).not.toHaveBeenCalled();
});

it("uses the settings icon and current-page state when settings is active", () => {
  renderAppShell(vi.fn(), 2026, "settings");
  const settings = screen.getByRole("button", { name: "設定・バックアップを開く" });
  expect(settings).toHaveAttribute("aria-current", "page");
  const icon = settings.querySelector(".nav-glyph svg");
  expect(icon).toHaveAttribute("focusable", "false");
  expect(document.querySelector(".page-context .nav-glyph svg")?.innerHTML).toBe(icon?.innerHTML);
});
