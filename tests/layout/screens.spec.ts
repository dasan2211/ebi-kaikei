import { expect, test, type Page, type TestInfo } from "@playwright/test";
import { installLayoutFixtures } from "./fixtures";
import { inspectLayout, type LayoutIssue } from "./geometry";
import { text, type TestLocale } from "./translations";

const pageErrors = new WeakMap<Page, string[]>();
const localeFor = (info: TestInfo) => info.project.metadata.locale as TestLocale;

test.beforeEach(async ({ page }, info) => {
  const errors: string[] = [];
  pageErrors.set(page, errors);
  page.on("pageerror", error => errors.push(error.message));
  await installLayoutFixtures(page, {
    locale: localeFor(info),
    setupCompleted: !info.title.includes("initial setup"),
    theme: info.title.includes("appearance") ? "dark" : "light",
    fontFamily: info.title.includes("appearance") ? "mincho" : "gothic",
    testProfile: info.title.includes("profile") ? "manual-accounting-recovery-verification" : undefined,
    backupError: info.title.includes("backup failure") ? "The backup storage is unavailable. Reconnect the external drive and review the selected backup destination." : undefined
  });
  await page.goto("/");
  await expect(page.locator(".app-shell, .setup-page").first()).toBeVisible();
  await page.addStyleTag({ content: "*, *::before, *::after { animation: none !important; transition: none !important; }" });
});

test.afterEach(async ({ page }) => {
  expect(pageErrors.get(page)).toEqual([]);
  expect(await page.evaluate(() => (window as unknown as { __layoutUnexpectedCommands: string[] }).__layoutUnexpectedCommands)).toEqual([]);
});

async function navigate(page: Page, locale: TestLocale, destination: string) {
  const button = destination === "settings"
    ? page.locator(".sidebar-foot")
    : page.locator(".main-navigation").getByRole("button", { name: text(locale, `navigation.${destination}`), exact: true });
  await button.click();
  await expect(page.locator(".app-shell")).toHaveAttribute("data-page", destination === "journal_book" ? "journal-book" : destination === "trial_balance" ? "trial-balance" : destination);
}

function audit(page: Page, info: TestInfo) {
  const all: (LayoutIssue & { state: string })[] = [];
  let hasFailureScreenshot = false;
  return {
    async capture(state: string) {
      await page.evaluate(async () => {
        // Inspect the whole document from the top so sticky app chrome does not
        // intentionally cover scrolled form controls during geometry checks.
        window.scrollTo(0, 0);
        await document.fonts.ready;
        await new Promise<void>(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
      });
      const issues = await inspectLayout(page);
      if (issues.length) {
        await info.attach(`${state}-geometry`, { body: JSON.stringify(issues, null, 2), contentType: "application/json" });
        if (!hasFailureScreenshot) {
          await info.attach(`${state}-screen`, { body: await page.screenshot({ fullPage: true, animations: "disabled" }), contentType: "image/png" });
          hasFailureScreenshot = true;
        }
      }
      all.push(...issues.map(issue => ({ ...issue, state })));
    },
    verify() {
      const summary = all.slice(0, 12).map(issue => `${issue.state}: ${issue.kind} | ${issue.element} | ${issue.text} | ${issue.detail}`).join("\n");
      expect(all.length, summary).toBe(0);
    }
  };
}

test("assisted entry and document proposal review", async ({ page }, info) => {
  const locale = localeFor(info);
  const checks = audit(page, info);
  await navigate(page, locale, "assistant");
  await expect(page.getByLabel(text(locale, "assistant.model"))).toHaveValue("fixture-model");
  await checks.capture("assistant-input");
  await page.getByLabel(text(locale, "assistant.content"), { exact: true }).fill("{}");
  await page.getByRole("button", { name: text(locale, "assistant.preview"), exact: true }).click();
  await expect(page.locator(".assistant-review")).toBeVisible();
  await checks.capture("assistant-review");
  await page.getByRole("button", { name: text(locale, "assistant.enable_mcp"), exact: true }).click();
  await expect(page.getByLabel(text(locale, "assistant.mcp_config"))).toContainText("mcpServers");
  await checks.capture("assistant-mcp");
  checks.verify();
});

async function checkAssistantCheckboxAlignment(page: Page) {
  const measurements = await page.locator(".assistant-check").evaluateAll(labels => labels.map(label => {
    const input = label.querySelector<HTMLInputElement>('input[type="checkbox"]')!;
    const text = label.querySelector("span")!;
    const inputBox = input.getBoundingClientRect();
    const range = document.createRange();
    range.selectNodeContents(text);
    const firstLine = [...range.getClientRects()].find(rect => rect.width > 0 && rect.height > 0)!;
    return {
      width: inputBox.width, height: inputBox.height,
      textStart: firstLine.left, inputEnd: inputBox.right,
      centerOffset: Math.abs(inputBox.top + inputBox.height / 2 - (firstLine.top + firstLine.height / 2))
    };
  }));
  expect(measurements).toHaveLength(2);
  for (const measurement of measurements) {
    expect(measurement.width).toBeGreaterThanOrEqual(12);
    expect(measurement.height).toBeLessThanOrEqual(24);
    expect(Math.abs(measurement.width - measurement.height)).toBeLessThanOrEqual(2);
    expect(measurement.centerOffset).toBeLessThanOrEqual(4);
    expect(measurement.textStart).toBeGreaterThan(measurement.inputEnd);
  }
}

for (const theme of ["light", "dark"] as const) {
  test(`assistant checkbox alignment and label/keyboard interaction in ${theme} theme`, async ({ page }, info) => {
    const locale = localeFor(info);
    await navigate(page, locale, "assistant");
    await expect(page.getByLabel(text(locale, "assistant.model"))).toHaveValue("fixture-model");
    await page.evaluate(value => { document.documentElement.dataset.theme = value; }, theme);
    await page.evaluate(() => document.fonts.ready);
    await checkAssistantCheckboxAlignment(page);
    const consent = page.getByRole("checkbox", { name: text(locale, "assistant.consent"), exact: true });
    const contents = page.getByRole("checkbox", { name: text(locale, "assistant.send_contents"), exact: true });
    const generate = page.getByRole("button", { name: text(locale, "assistant.generate"), exact: true });
    await page.getByLabel(text(locale, "assistant.prompt"), { exact: true }).fill("Sample invoice");
    await expect(generate).toBeDisabled();
    await page.getByText(text(locale, "assistant.consent"), { exact: true }).click();
    await expect(consent).toBeChecked();
    await expect(generate).toBeEnabled();
    await page.getByText(text(locale, "assistant.send_contents"), { exact: true }).click();
    await expect(contents).toBeChecked();
    await consent.focus();
    await page.keyboard.press("Space");
    await expect(consent).not.toBeChecked();
    await expect(generate).toBeDisabled();
    await page.keyboard.press("Space");
    await expect(consent).toBeChecked();
    await contents.focus();
    await page.keyboard.press("Space");
    await expect(contents).not.toBeChecked();
    await checkAssistantCheckboxAlignment(page);
    await page.locator(".assistant-check").first().evaluate(label => label.scrollIntoView({ block: "center" }));
    const clip = await page.locator(".assistant-check").evaluateAll(labels => {
      const first = labels[0].getBoundingClientRect();
      const last = labels[labels.length - 1].getBoundingClientRect();
      return { x: first.left - 4, y: first.top - 4, width: first.width + 8, height: last.bottom - first.top + 8 };
    });
    await page.screenshot({ clip, path: info.outputPath(`assistant-checkboxes-${theme}.png`), animations: "disabled" });
  });
}

test.describe("coarse pointer", () => {
  test.use({ hasTouch: true });
  test("assistant checkbox alignment remains compact with touch input", async ({ page }, info) => {
    await navigate(page, localeFor(info), "assistant");
    await expect(page.getByLabel(text(localeFor(info), "assistant.model"))).toHaveValue("fixture-model");
    expect(await page.evaluate(() => matchMedia("(pointer: coarse)").matches)).toBe(true);
    await checkAssistantCheckboxAlignment(page);
  });
});

test("dashboard and help dialog", async ({ page }, info) => {
  const checks = audit(page, info);
  await expect(page.locator("#dashboard-title")).toBeVisible();
  await checks.capture("dashboard");
  await page.getByRole("button", { name: text(localeFor(info), "topbar.help"), exact: true }).click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await checks.capture("help");
  checks.verify();
});

test("account list and editor", async ({ page }, info) => {
  const locale = localeFor(info);
  const checks = audit(page, info);
  await navigate(page, locale, "accounts");
  await expect(page.locator("tbody tr").first()).toBeVisible();
  await checks.capture("accounts");
  await page.locator(".page-heading button").filter({ hasText: text(locale, "accounts.add") }).click();
  await checks.capture("new-account");
  await page.getByRole("button", { name: text(locale, "common.cancel"), exact: true }).click();
  await page.getByRole("button", { name: text(locale, "accounts.edit"), exact: true }).first().click();
  await checks.capture("edit-account");
  checks.verify();
});

test("simple journal choices and settlement forms", async ({ page }, info) => {
  const locale = localeFor(info);
  const checks = audit(page, info);
  await navigate(page, locale, "journal");
  await expect(page.locator(".simple-expense-fields select option").filter({ hasText: "1000" }).first()).toBeAttached();
  await checks.capture("expense");
  await page.locator(".settlement-type-field button").filter({ hasText: text(locale, "journal.simple.expense.card_payment") }).click();
  await checks.capture("card-payment");
  await page.getByRole("radio", { name: new RegExp(text(locale, "journal.simple.kinds.sale.title")) }).click();
  await checks.capture("sale");
  await page.getByRole("radio", { name: new RegExp(text(locale, "journal.simple.kinds.settlement.title")) }).click();
  for (const kind of ["receivable_collection", "payable_payment", "loan_disbursement", "borrowing_receipt", "card_payment"]) {
    await page.locator(".settlement-type-field button").filter({ hasText: text(locale, `journal.simple.settlement.${kind}`) }).click();
    await checks.capture(kind);
  }
  checks.verify();
});

test("template journal and saved entry footer", async ({ page }, info) => {
  const locale = localeFor(info);
  const checks = audit(page, info);
  await navigate(page, locale, "journal");
  await page.getByRole("tab", { name: new RegExp(text(locale, "journal.modes.template")) }).click();
  await expect(page.locator(".template-card").first()).toBeVisible();
  await checks.capture("template");
  await page.locator(".template-apply-button").first().click();
  await checks.capture("template-applied");
  await page.locator(".entry-footer button").filter({ hasText: text(locale, "journal.save_draft") }).click();
  await expect(page.locator(".entry-footer")).toContainText(text(locale, "journal.draft_saved"));
  await checks.capture("saved-draft");
  await page.locator(".entry-footer .primary-button").click();
  await expect(page.locator(".entry-footer .primary-button")).toHaveText(text(locale, "journal.posted_button"));
  await checks.capture("posted");
  checks.verify();
});

test("compound journal with extra lines", async ({ page }, info) => {
  const locale = localeFor(info);
  const checks = audit(page, info);
  await navigate(page, locale, "journal");
  await page.getByRole("tab", { name: new RegExp(text(locale, "journal.modes.compound")) }).click();
  await checks.capture("compound");
  await page.locator(".entry-side.debit .add-line-button").click();
  await page.locator(".entry-side.credit .add-line-button").click();
  await checks.capture("extra-lines");
  checks.verify();
});

test("journal book filters and correction dialogs", async ({ page }, info) => {
  const locale = localeFor(info);
  const checks = audit(page, info);
  await navigate(page, locale, "journal_book");
  await expect(page.locator(".journal-book-table tbody tr").first()).toBeVisible();
  await checks.capture("journal-book");
  await page.getByRole("checkbox", { name: text(locale, "journal_book.show_account_codes") }).check();
  await checks.capture("account-codes");
  await page.getByLabel(text(locale, "reports.filters.start_date"), { exact: true }).fill("2025-01-01");
  await expect(page.locator(".journal-book-year-warning")).toBeVisible();
  await checks.capture("year-warning");
  await page.getByRole("button", { name: text(locale, "journal_book.reset_filters"), exact: true }).click();
  await expect(page.locator(".journal-book-table")).toBeVisible();
  await page.getByRole("button", { name: text(locale, "journal_book.actions.edit"), exact: true }).first().click();
  await checks.capture("correction");
  await page.getByRole("dialog").getByRole("button", { name: text(locale, "common.close"), exact: true }).click();
  await page.getByRole("button", { name: text(locale, "journal_book.actions.delete"), exact: true }).first().click();
  await checks.capture("reversal-confirmation");
  checks.verify();
});

for (const destination of ["ledger", "trial_balance"]) {
  test(`${destination} filters and table`, async ({ page }, info) => {
    const checks = audit(page, info);
    await navigate(page, localeFor(info), destination);
    await expect(page.locator("tbody tr").first()).toBeVisible();
    await checks.capture(destination);
    checks.verify();
  });
}

test("closing forms and balance adjustment", async ({ page }, info) => {
  const locale = localeFor(info);
  const checks = audit(page, info);
  await navigate(page, locale, "closing");
  await expect(page.locator(".data-table tbody tr").first()).toBeVisible();
  await checks.capture("closing");
  await page.locator(".reconciliation-form input[inputmode=numeric]").fill("9500");
  await page.getByRole("button", { name: text(locale, "closing.reconciliation.verify"), exact: true }).click();
  await expect(page.locator(".adjustment-form")).toBeVisible();
  await checks.capture("adjustment");
  checks.verify();
});

test("evidence file and URL forms", async ({ page }, info) => {
  const locale = localeFor(info);
  const checks = audit(page, info);
  await navigate(page, locale, "attachments");
  await expect(page.locator(".data-table .table-action").first()).toBeVisible();
  await checks.capture("file-evidence");
  await page.getByRole("tab", { name: text(locale, "attachments.url_source"), exact: true }).click();
  await checks.capture("url-evidence");
  checks.verify();
});

test("settings, import preview and deletion dialogs", async ({ page }, info) => {
  const locale = localeFor(info);
  const checks = audit(page, info);
  await navigate(page, locale, "settings");
  await expect(page.locator(".automatic-backup-fields")).toBeVisible();
  await checks.capture("settings");
  page.once("dialog", dialog => dialog.accept());
  await page.getByRole("button", { name: text(locale, "settings.database.change_location"), exact: true }).click();
  await expect(page.getByText(text(locale, "settings.database.pending_note"), { exact: true })).toBeVisible();
  await checks.capture("pending-database-location");
  await page.getByRole("button", { name: text(locale, "settings.database.cancel_location_change"), exact: true }).click();
  await expect(page.getByText(text(locale, "settings.database.pending_note"), { exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: text(locale, "settings.import.file"), exact: true }).click();
  await expect(page.locator(".import-preview")).toBeVisible();
  await checks.capture("csv-preview");
  await page.locator(".book-delete-button[aria-label]").first().click();
  await checks.capture("book-deletion");
  await page.getByRole("dialog").getByRole("button", { name: text(locale, "common.cancel"), exact: true }).click();
  for (const scope of ["current_month", "fiscal_year", "all"]) {
    await page.getByRole("button", { name: text(locale, `settings.journal_deletion.${scope}`, { year: 2026 }), exact: true }).click();
    await checks.capture(`delete-${scope}`);
    await page.getByRole("dialog").getByRole("button", { name: text(locale, "common.cancel"), exact: true }).click();
  }
  checks.verify();
});

test("appearance: dark theme and Mincho journal labels", async ({ page }, info) => {
  const checks = audit(page, info);
  await navigate(page, localeFor(info), "journal");
  await checks.capture("dark-mincho");
  checks.verify();
});

test("initial setup language controls", async ({ page }, info) => {
  const checks = audit(page, info);
  await checks.capture("initial-setup");
  await page.locator(".language-option").last().click();
  await checks.capture("selected-language");
  checks.verify();
});

test("backup failure and test profile notices", async ({ page }, info) => {
  const checks = audit(page, info);
  await expect(page.locator(".test-profile-banner")).toBeVisible();
  await expect(page.locator(".app-backup-status-error")).toBeVisible();
  await checks.capture("global-profile-and-failure");
  await navigate(page, localeFor(info), "journal");
  await page.getByLabel(text(localeFor(info), "journal.transaction_date"), { exact: true }).fill("2025-12-31");
  await expect(page.locator(".journal-date-warning")).toBeVisible();
  await checks.capture("date-outside-selected-year");
  checks.verify();
});

test("initial setup with test profile notice", async ({ page }, info) => {
  await expect(page.locator(".test-profile-banner")).toBeVisible();
  const checks = audit(page, info);
  await checks.capture("setup-profile");
  checks.verify();
});
