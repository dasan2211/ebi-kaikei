import { expect, test } from "@playwright/test";
import { inspectLayout } from "./geometry";

test("inspects global notices outside the app panel", async ({ page }) => {
  await page.setContent('<aside class="app-backup-status"><button style="height:36px;width:24px;overflow:hidden">Review backup settings</button></aside><main class="app-shell"></main>');
  expect((await inspectLayout(page)).some(issue => issue.kind.includes("button"))).toBe(true);
});

test("detects crushed buttons, overflowing labels, and overlapping controls", async ({ page }) => {
  await page.setContent('<div data-layout-test style="width:300px"><button style="width:16px;height:16px;padding:0">×</button><button style="width:40px;white-space:nowrap">Reset all filters</button><div style="position:relative;height:50px"><button style="position:absolute;left:0">First</button><button style="position:absolute;left:10px">Second</button></div></div>');
  const kinds = (await inspectLayout(page)).map(issue => issue.kind);
  expect(kinds).toContain("collapsed-button");
  expect(kinds).toContain("button-text-overflow");
  expect(kinds).toContain("overlapping-controls");
});

test("detects word fragments and vertical Japanese labels", async ({ page }) => {
  await page.setContent('<div data-layout-test><button style="width:38px;overflow-wrap:anywhere">Transaction</button><button style="width:30px;overflow-wrap:anywhere">検索範囲をリセット</button></div>');
  const kinds = (await inspectLayout(page)).map(issue => issue.kind);
  expect(kinds).toContain("split-word");
  expect(kinds).toContain("stacked-label");
});

test("allows readable multiline cards, data wrapping, and table scrolling", async ({ page }) => {
  await page.setContent('<style>button { min-height:32px }</style><div data-layout-test style="width:300px"><button style="width:220px;white-space:normal;padding:12px"><strong>Common transaction</strong><span style="display:block">Choose a transaction and review the generated entry.</span></button><p style="width:100px;overflow-wrap:anywhere">a-very-long-user-file-name-that-can-wrap.csv</p><div style="width:200px;overflow:auto"><table style="width:600px"><tr><td><button>Export CSV</button></td><td>Wide data table</td></tr></table></div></div>');
  expect(await inspectLayout(page)).toEqual([]);
});

test("detects labels clipped by an inner span", async ({ page }) => {
  await page.setContent('<div data-layout-test><button style="width:300px;min-height:44px"><span style="display:block;width:40px;overflow:hidden;white-space:nowrap">Reset all filters</span></button></div>');
  expect((await inspectLayout(page)).map(issue => issue.kind)).toContain("clipped-button-text");
});

test("detects overlapping controls in separate panels", async ({ page }) => {
  await page.setContent('<div data-layout-test style="position:relative;height:100px"><div class="feature-card" style="position:absolute;top:0;left:0"><button style="width:110px;min-height:44px">First</button></div><div class="feature-card" style="position:absolute;top:0;left:0"><button style="width:110px;min-height:44px">Second</button></div></div>');
  expect((await inspectLayout(page)).map(issue => issue.kind)).toContain("overlapping-controls");
});

test("detects stretched native checkboxes and radio buttons", async ({ page }) => {
  await page.setContent('<div data-layout-test><label style="display:flex;gap:8px;align-items:flex-start"><input type="checkbox" style="width:16px;height:44px;margin:0"><span>Consent to send the proposal</span></label><label style="display:flex;gap:8px"><input type="radio" style="width:44px;height:16px;margin:0"><span>Selected option</span></label></div>');
  expect((await inspectLayout(page)).filter(issue => issue.kind === "stretched-choice-control")).toHaveLength(2);
});

test("allows square choice controls and multiline consent labels", async ({ page }) => {
  await page.setContent('<div data-layout-test><label style="display:flex;align-items:flex-start;gap:8px;width:200px;font:16px/24px sans-serif"><input type="checkbox" style="width:16px;height:16px;flex:none;margin:4px 0 0"><span>This consent description wraps naturally over multiple lines.</span></label><label><input type="radio" style="width:16px;height:16px"> Selected option</label></div>');
  expect(await inspectLayout(page)).toEqual([]);
});
