import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { randomUUID, createHash } from "node:crypto";
import { createWriteStream } from "node:fs";
import { mkdir, readFile, readdir, writeFile } from "node:fs/promises";
import net from "node:net";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { setTimeout as delay } from "node:timers/promises";
import { chromium, expect } from "@playwright/test";

// Actual Windows WebView2 -> Tauri IPC -> Rust -> SQLite, with disposable data.
// This is separate from the mock-based layout suite and never opens the live DB.
if (process.platform !== "win32") throw new Error("Native smoke currently requires Windows WebView2.");
const repo = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const output = join(repo, "test-results", "native-smoke");
await mkdir(output, { recursive: true });
const runId = randomUUID();
const profile = `smoke-${runId}`;
const dataDirectory = join(output, "test-profiles", profile);
const owned = new Set();
const browsers = new Set();
const logs = [];
const normalize = (path) => path.replace(/^\\\\\?\\/, "").replaceAll("\\", "/").toLowerCase();
const bookId = "book-business-income";
const filter = { startDate: null, endDate: null, status: null, query: null, limit: 100, offset: 0 };

function launch(args, name, extraEnv = {}) {
  const logPath = join(output, `${runId}-${name}.log`);
  const log = createWriteStream(logPath);
  logs.push(logPath);
  const child = spawn("bun", args, { cwd: repo, windowsHide: true, env: { ...process.env, ...extraEnv }, stdio: ["ignore", "pipe", "pipe"] });
  child.stdout.pipe(log, { end: false });
  child.stderr.pipe(log, { end: false });
  child.once("error", (error) => log.write(String(error)));
  child.once("close", () => log.end());
  owned.add(child);
  return child;
}

async function stop(child) {
  if (!child) return;
  if (child.exitCode === null && child.signalCode === null && child.pid) {
    try { execFileSync("taskkill", ["/PID", String(child.pid), "/T", "/F"], { windowsHide: true, stdio: "ignore" }); }
    catch { /* It may have exited normally between the check and taskkill. */ }
    await Promise.race([new Promise((done) => child.once("close", done)), delay(5_000)]);
  }
  owned.delete(child);
}

async function until(action, timeout = 60_000) {
  const deadline = Date.now() + timeout;
  let lastError;
  do {
    try { const value = await action(); if (value) return value; }
    catch (error) { lastError = error; }
    await delay(200);
  } while (Date.now() < deadline);
  throw new Error(`Timed out: ${lastError ?? "condition not met"}`);
}

async function listening(port) {
  return new Promise((done) => {
    const socket = net.connect({ host: "127.0.0.1", port });
    socket.setTimeout(500);
    socket.once("connect", () => { socket.destroy(); done(true); });
    socket.once("error", () => { socket.destroy(); done(false); });
    socket.once("timeout", () => { socket.destroy(); done(false); });
  });
}

async function ensureServer() {
  if (!await listening(1420)) launch(["run", "dev"], "vite");
  await until(async () => {
    const response = await fetch("http://localhost:1420/package.json", { signal: AbortSignal.timeout(1000) });
    const config = await response.json();
    assert.equal(config.name, "ebi-kaikei", "Port 1420 belongs to another project; do not replace it.");
    return true;
  }, 15_000);
}

async function openApp(stage, selectedProfile = profile) {
  let port;
  for (let candidate = 9224; candidate <= 9264; candidate++) {
    if (!await listening(candidate)) { port = candidate; break; }
  }
  assert.ok(port, "No free WebView2 debug port.");
  const child = launch(["run", "tauri", "dev", "--no-watch", "--config", "src-tauri/tauri.smoke.conf.json", "--", "--", "--test-profile", selectedProfile, "--test-data-root", output], stage,
    { WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port} --remote-debugging-address=127.0.0.1` });
  const browser = await until(async () => {
    if (child.exitCode !== null) throw new Error(`Native app exited with ${child.exitCode}; inspect ${logs.at(-1)}`);
    return chromium.connectOverCDP(`http://127.0.0.1:${port}`, { timeout: 1000 });
  }, 180_000);
  browsers.add(browser);
  const page = await until(() => browser.contexts().flatMap((context) => context.pages()).find((candidate) => candidate.url().startsWith("http://localhost:1420")));
  await page.waitForFunction(() => typeof window.__TAURI_INTERNALS__?.invoke === "function");
  const call = (command, args = {}) => page.evaluate(({ command, args }) => window.__TAURI_INTERNALS__.invoke(command, args), { command, args });
  const info = await call("get_database_info");
  assert.equal(info.testProfile, selectedProfile);
  assert.equal(normalize(info.path), normalize(join(output, "test-profiles", selectedProfile, "accounting.sqlite")));
  await expect(page.locator(".test-profile-banner")).toContainText(selectedProfile);
  return { child, browser, page, call, profile: selectedProfile };
}

async function closeApp(app) {
  try {
    await app.call("plugin:window|close", { label: "main" });
    await until(() => app.page.isClosed(), 10_000);
    // The Tauri dev CLI can outlive the app. Verify the native executable,
    // then terminate only the development wrapper owned by this test.
    const running = execFileSync("powershell.exe", ["-NoProfile", "-Command", `$p = Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'ebi-kaikei.exe' -and $_.CommandLine -like '*${app.profile}*' }; if ($p) { 'running' }`], { windowsHide: true, encoding: "utf8" }).trim();
    assert.equal(running, "", "The native application must exit after its window closes.");
  } finally {
    await app.browser.close().catch(() => {});
    browsers.delete(app.browser);
    await stop(app.child);
  }
}

function draft(description, amountMinor) {
  return { transactionDate: "2026-08-13", description, lines: [
    { accountId: "account-cash", side: "debit", amountMinor, memo: null, taxCodeId: null },
    { accountId: "account-sales", side: "credit", amountMinor, memo: null, taxCodeId: null }
  ] };
}

const hash = (data) => createHash("sha256").update(data).digest("hex");
const pdf = Buffer.from("%PDF-1.7\nNative smoke receipt\n%%EOF\n");
let postedId, draftId, attachmentId, attachmentName, backupName;
try {
  await ensureServer();
  let app = await openApp("01-save");
  assert.equal((await app.call("get_setup_status")).completed, false);
  await app.call("complete_initial_setup", { locale: "ja" });
  await app.page.reload();
  await expect(app.page.locator(".app-shell")).toBeVisible();
  await app.page.evaluate(() => window.localStorage.setItem("native-smoke-marker", "isolated"));
  postedId = await app.call("save_draft_entry", { bookId, request: draft("Native persistence sale", 1250) });
  await app.call("post_journal_entry", { bookId, entryId: postedId });
  draftId = await app.call("save_draft_entry", { bookId, request: draft("Native draft resume", 321) });
  const attachment = await app.call("add_attachment", { bookId, entryId: postedId, originalName: "receipt.pdf", data: [...pdf] });
  attachmentId = attachment.id;
  [attachmentName] = await readdir(join(dataDirectory, "attachments"));
  assert.equal(hash(await readFile(join(dataDirectory, "attachments", attachmentName))), hash(pdf));
  backupName = (await app.call("create_backup")).fileName;
  await closeApp(app);
  console.log("PASS native save, post, draft, attachment and backup");

  app = await openApp("02-correct-restore");
  assert.equal(await app.page.evaluate(() => window.localStorage.getItem("native-smoke-marker")), "isolated");
  assert.equal((await app.call("get_draft_entry", { bookId, entryId: draftId })).lines[0].amountMinor, 321);
  assert.equal((await app.call("list_journal_book", { bookId, request: filter })).total, 2);
  const correction = await app.call("revise_journal_entry", { bookId, entryId: postedId, locale: "ja", request: draft("Native corrected sale", 2000) });
  assert.ok(correction.reversalEntryId && correction.replacementEntryId);
  await app.call("reverse_journal_entry", { bookId, entryId: correction.replacementEntryId, locale: "ja" });
  await app.call("update_draft_entry", { bookId, entryId: draftId, request: draft("Changed after backup", 654) });
  await app.call("delete_attachment", { bookId, attachmentId });
  assert.equal((await readdir(join(dataDirectory, "attachments"))).length, 0);
  // Use the real settings flow so the post-restore reload and close guard are
  // verified together, rather than bypassing React with a direct restore call.
  await app.page.locator(".sidebar-foot").click();
  const backupRow = app.page.locator(".backup-row").filter({ hasText: backupName });
  await expect(backupRow).toBeVisible();
  await app.page.evaluate(() => { window.__nativeRestoreMarker = true; });
  const unexpectedDialogs = [];
  const handleDialog = async (dialog) => {
    if (dialog.type() !== "confirm") unexpectedDialogs.push(dialog.type());
    await dialog.accept();
  };
  app.page.on("dialog", handleDialog);
  await backupRow.getByRole("button").click();
  await until(() => app.page.evaluate(() => !window.__nativeRestoreMarker));
  app.page.off("dialog", handleDialog);
  assert.deepEqual(unexpectedDialogs, [], "Successful restore must reload without a beforeunload prompt.");
  const restoredBackups = await app.call("list_backups");
  assert.ok(restoredBackups.some((backup) => backup.fileName !== backupName), "Restore must retain its safety snapshot.");
  assert.equal((await app.call("list_journal_book", { bookId, request: filter })).total, 2);
  assert.equal((await app.call("get_draft_entry", { bookId, entryId: draftId })).description, "Native draft resume");
  assert.equal(hash(await readFile(join(dataDirectory, "attachments", attachmentName))), hash(pdf));
  await closeApp(app);
  console.log("PASS native restart, correction, cancellation and attachment restore");

  app = await openApp("03-restart-after-restore");
  const entries = await app.call("list_journal_book", { bookId, request: filter });
  assert.equal(entries.total, 2);
  assert.equal(entries.items.find((entry) => entry.id === postedId).status, "posted");
  assert.equal((await app.call("get_draft_entry", { bookId, entryId: draftId })).lines[0].amountMinor, 321);
  assert.equal((await app.call("list_attachments", { bookId }))[0].id, attachmentId);
  assert.equal(hash(await readFile(join(dataDirectory, "attachments", attachmentName))), hash(pdf));
  await closeApp(app);
  console.log("PASS native restored data persists across restart");

  app = await openApp("04-other-profile", `other-${runId}`);
  assert.equal((await app.call("get_setup_status")).completed, false);
  assert.equal(await app.page.evaluate(() => window.localStorage.getItem("native-smoke-marker")), null);
  await closeApp(app);
  console.log("PASS database and WebView storage isolation between profiles");
  await writeFile(join(output, "latest-result.json"), JSON.stringify({ passed: true, runId, profile, dataDirectory, logs }, null, 2));
} finally {
  for (const browser of browsers) await browser.close().catch(() => {});
  for (const child of [...owned]) await stop(child);
}
