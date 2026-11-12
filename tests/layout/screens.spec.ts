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

async function selectAssistantTab(page: Page, locale: TestLocale, tab: "ai" | "text" | "review" | "settings" | "mcp") {
  await page.getByRole("tab", { name: text(locale, `assistant.tabs.${tab}`), exact: true }).click();
  await expect(page.getByRole("tabpanel", { name: text(locale, `assistant.tabs.${tab}`), exact: true })).toBeVisible();
}

test("assisted entry and document proposal review", async ({ page }, info) => {
  const locale = localeFor(info);
  const checks = audit(page, info);
  await navigate(page, locale, "assistant");
  await expect(page.getByLabel(text(locale, "assistant.model"))).toHaveValue("fixture-model");
  await checks.capture("assistant-input");
  await selectAssistantTab(page, locale, "settings");
  await checks.capture("assistant-settings");
  await selectAssistantTab(page, locale, "text");
  await page.getByLabel(text(locale, "assistant.content"), { exact: true }).fill("{}");
  await checks.capture("assistant-text");
  await page.getByRole("button", { name: text(locale, "assistant.preview"), exact: true }).click();
  await expect(page.locator(".assistant-review")).toBeVisible();
  await expect(page.getByRole("tab", { name: text(locale, "assistant.tabs.review"), exact: true })).toHaveAttribute("aria-selected", "true");
  await checks.capture("assistant-review");
  await selectAssistantTab(page, locale, "mcp");
  await page.getByRole("button", { name: text(locale, "assistant.enable_mcp"), exact: true }).click();
  await expect(page.getByLabel(text(locale, "assistant.mcp_config"))).toContainText("mcpServers");
  await checks.capture("assistant-mcp");
  checks.verify();
});

test("assistant task tabs preserve inputs with dark appearance and remain accessible while scrolling", async ({ page }, info) => {
  const locale = localeFor(info);
  const checks = audit(page, info);
  await navigate(page, locale, "assistant");
  const aiTab = page.getByRole("tab", { name: text(locale, "assistant.tabs.ai"), exact: true });
  await expect(aiTab).toHaveAttribute("aria-selected", "true");
  await expect(page.getByRole("tabpanel")).toHaveCount(1);
  await selectAssistantTab(page, locale, "settings");
  const model = page.getByLabel(text(locale, "assistant.model"), { exact: true });
  await expect(model).toHaveValue("fixture-model");
  await model.fill("pending-model");
  await selectAssistantTab(page, locale, "ai");
  await page.getByLabel(text(locale, "assistant.prompt"), { exact: true }).fill("Keep my unsaved invoice instructions");
  await page.getByLabel(text(locale, "assistant.evidence_paths"), { exact: true }).fill("/fixture/invoices/keep.pdf");
  await page.getByRole("checkbox", { name: text(locale, "assistant.consent"), exact: true }).check();
  await page.getByRole("checkbox", { name: text(locale, "assistant.send_contents"), exact: true }).check();
  // Header text/font changes can alter its height. The tabbar must use the
  // measured header height rather than assuming a fixed 72px offset.
  await page.addStyleTag({ content: ".topbar { min-height: 6rem; }" });
  await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
  await expect.poll(async () => {
    const header = await page.locator(".topbar").boundingBox();
    const tabs = await page.getByRole("tablist", { name: text(locale, "assistant.tabs.label") }).boundingBox();
    return Math.abs(tabs!.y - (header!.y + header!.height));
  }).toBeLessThanOrEqual(2);
  await expect(aiTab).toBeInViewport();
  await selectAssistantTab(page, locale, "text");
  await expect.poll(() => page.evaluate(() => window.scrollY)).toBeLessThanOrEqual(2);
  await page.getByLabel(text(locale, "assistant.content"), { exact: true }).fill('{"version":1,"entries":[]}');
  await selectAssistantTab(page, locale, "settings");
  await expect(model).toHaveValue("pending-model");
  await checks.capture("assistant-tabs-settings");
  await selectAssistantTab(page, locale, "mcp");
  await expect(page.getByRole("button", { name: text(locale, "assistant.enable_mcp"), exact: true })).toBeDisabled();
  await checks.capture("assistant-tabs-mcp");
  await selectAssistantTab(page, locale, "review");
  await expect(page.getByText(text(locale, "assistant.review_empty"), { exact: true })).toBeVisible();
  await checks.capture("assistant-tabs-empty-review");
  await page.getByRole("button", { name: text(locale, "assistant.open_text"), exact: true }).click();
  await expect(page.getByRole("textbox", { name: text(locale, "assistant.content"), exact: true })).toHaveValue('{"version":1,"entries":[]}');
  await selectAssistantTab(page, locale, "ai");
  await expect(page.getByRole("textbox", { name: text(locale, "assistant.prompt"), exact: true })).toHaveValue("Keep my unsaved invoice instructions");
  await expect(page.getByRole("textbox", { name: text(locale, "assistant.evidence_paths"), exact: true })).toHaveValue("/fixture/invoices/keep.pdf");
  await expect(page.getByRole("checkbox", { name: text(locale, "assistant.consent"), exact: true })).toBeChecked();
  await expect(page.getByRole("checkbox", { name: text(locale, "assistant.send_contents"), exact: true })).toBeChecked();
  await aiTab.focus();
  await page.keyboard.press("End");
  await expect(page.getByRole("tab", { name: text(locale, "assistant.tabs.mcp"), exact: true })).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await expect(aiTab).toBeFocused();
  await checks.capture("assistant-tabs-ai");
  await page.screenshot({ path: info.outputPath("assistant-task-tabs.png"), animations: "disabled" });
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

for (const theme of ["light", "dark"] as const) {
  test(`navigation icons with ${theme} ${theme === "dark" ? "appearance" : "theme"}`, async ({ page }, info) => {
    const locale = localeFor(info);
    const checks = audit(page, info);
    const sidebarIcons = page.locator(".sidebar .nav-glyph svg");
    await expect(sidebarIcons).toHaveCount(10);
    for (const icon of await sidebarIcons.all()) {
      await expect(icon).toBeVisible();
      await expect(icon).toHaveAttribute("aria-hidden", "true");
      await expect(icon).toHaveAttribute("focusable", "false");
      const box = await icon.boundingBox();
      expect(box!.width).toBe(18);
      expect(box!.height).toBe(18);
    }
    const commands = page.locator(".dashboard-command-list");
    await expect(commands.locator(".dashboard-command-glyph svg")).toHaveCount(8);
    for (const key of ["journal", "journal_book", "ledger", "trial_balance", "closing", "attachments", "accounts", "settings"]) {
      const label = text(locale, `navigation.${key}`);
      const command = commands.getByRole("button", { name: label, exact: true });
      const sidebarButton = key === "settings" ? page.locator(".sidebar-foot") : page.locator(".main-navigation").getByRole("button", { name: label, exact: true });
      const commandIcon = await command.locator(".navigation-icon").innerHTML();
      expect(commandIcon).toBe(await sidebarButton.locator(".navigation-icon").innerHTML());
      await expect(command).toHaveAccessibleName(label);
      const labelLines = await command.locator("strong").evaluate(element => {
        const range = document.createRange();
        range.selectNodeContents(element);
        return [...range.getClientRects()].filter(rect => rect.width > 0 && rect.height > 0).length;
      });
      expect(labelLines, `${label} should remain readable beside its icon`).toBeLessThanOrEqual(2);
    }
    await checks.capture(`navigation-home-${theme}`);
    await page.screenshot({ path: info.outputPath(`navigation-icons-${theme}.png`), fullPage: true, animations: "disabled" });
    const journal = page.locator(".main-navigation").getByRole("button", { name: text(locale, "navigation.journal"), exact: true });
    await journal.focus();
    await page.keyboard.press("Enter");
    await expect(journal).toHaveAttribute("aria-current", "page");
    expect(await page.locator(".page-context .navigation-icon").innerHTML()).toBe(await journal.locator(".navigation-icon").innerHTML());
    await checks.capture(`navigation-journal-${theme}`);
    await page.locator(".sidebar-foot").click();
    await expect(page.locator(".sidebar-foot")).toHaveAttribute("aria-current", "page");
    expect(await page.locator(".page-context .navigation-icon").innerHTML()).toBe(await page.locator(".sidebar-foot .navigation-icon").innerHTML());
    await checks.capture(`navigation-settings-${theme}`);
    checks.verify();
  });
}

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

for (const theme of ["light", "dark"] as const) {
  test(`manual backup now in settings with ${theme} appearance`, async ({ page }, info) => {
    const locale = localeFor(info);
    const checks = audit(page, info);
    await navigate(page, locale, "settings");
    await page.evaluate(value => { document.documentElement.dataset.theme = value; }, theme);
    const now = page.getByRole("button", { name: text(locale, "settings.backup.now"), exact: true });
    await expect(now).toBeEnabled();
    await page.getByRole("checkbox", { name: text(locale, "settings.backup.automatic_enabled"), exact: true }).uncheck();
    await page.getByRole("button", { name: text(locale, "settings.backup.save_automatic"), exact: true }).click();
    await expect(page.getByText(text(locale, "settings.backup.automatic_saved"), { exact: true })).toBeVisible();
    await page.getByRole("button", { name: text(locale, "settings.backup.choose_destination"), exact: true }).click();
    await expect(now).toBeDisabled();
    await expect(page.getByText(text(locale, "settings.backup.save_destination_first"), { exact: true })).toBeVisible();
    await page.getByRole("button", { name: text(locale, "settings.backup.save_automatic"), exact: true }).click();
    await expect(now).toBeEnabled();
    await now.click();
    const fileName = "ebi-kaikei-backup-manual-now.sqlite";
    await expect(page.getByText(text(locale, "settings.backup.created", { fileName }), { exact: true })).toBeVisible();
    await expect(page.getByLabel(text(locale, "settings.backup.snapshot_list_label")).getByText(fileName, { exact: true })).toBeVisible();
    await expect(page.getByLabel(text(locale, "settings.backup.automatic_list_label")).getByText(fileName, { exact: true })).toHaveCount(0);
    await expect(page.getByRole("checkbox", { name: text(locale, "settings.backup.automatic_enabled"), exact: true })).not.toBeChecked();
    await expect(now).toBeEnabled();
    await checks.capture(`manual-backup-${theme}`);
    await now.locator("..").screenshot({ path: info.outputPath(`backup-now-${theme}.png`), animations: "disabled" });
    checks.verify();
  });
}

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
