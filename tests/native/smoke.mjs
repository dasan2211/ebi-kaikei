import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { randomUUID, createHash } from "node:crypto";
import { createWriteStream } from "node:fs";
import { createServer } from "node:http";
import { createInterface } from "node:readline";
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

async function openApp(stage, selectedProfile = profile, expectedDirectory = join(output, "test-profiles", selectedProfile)) {
  let port;
  for (let candidate = 9224; candidate <= 9264; candidate++) {
    if (!await listening(candidate)) { port = candidate; break; }
  }
  assert.ok(port, "No free WebView2 debug port.");
  const child = launch(["run", "tauri", "dev", "--no-watch", "--config", "src-tauri/tauri.smoke.conf.json", "--", "--", "--test-profile", selectedProfile, "--test-data-root", output], stage,
    { WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port} --remote-debugging-address=127.0.0.1`, EBI_KAIKEI_AI_API_KEY: `native-test-${runId}` });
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
  assert.equal(normalize(info.path), normalize(join(expectedDirectory, "accounting.sqlite")));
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

async function verifyAssistant(app) {
  const invoiceDirectory = join(output, runId, "invoices");
  await mkdir(invoiceDirectory, { recursive: true });
  const invoicePath = join(invoiceDirectory, "invoice-001.pdf");
  await writeFile(invoicePath, pdf);
  const initialSettings = await app.call("get_assistant_settings");
  await app.call("save_assistant_settings", { settings: { ...initialSettings, allowedRoots: [invoiceDirectory] } });
  const input = (sourceId) => JSON.stringify({ version: 1, entries: [{
    sourceId, transactionDate: "2026-11-02", description: "Native assisted invoice",
    lines: [{ accountCode: "1000", side: "debit", amountMinor: 1280 }, { accountCode: "4000", side: "credit", amountMinor: 1280 }],
    attachmentPaths: [invoicePath], questions: []
  }] });
  const textPreview = await app.call("preview_assisted_input", { bookId, format: "json", content: input("native-text-001") });
  assert.equal(textPreview.entries[0].lines[0].accountCode, "1000");
  const saved = await app.call("commit_assisted_input", { bookId, token: textPreview.token });
  assert.equal(saved.entryIds.length, 1);
  assert.equal(saved.attachmentCount, 1);
  const replay = await app.call("commit_assisted_input", { bookId, token: textPreview.token });
  assert.deepEqual(replay.entryIds, saved.entryIds);
  assert.equal(replay.reused, true);
  console.log("PASS native text preview, evidence copy and idempotent save");

  const status = await app.call("set_assistant_bridge_enabled", { enabled: true });
  assert.equal(status.running, true);
  const connection = JSON.parse(await readFile(status.connectionFile, "utf8"));
  assert.notEqual(connection.port, 53317);
  assert.equal((await app.call("set_assistant_bridge_enabled", { enabled: true })).running, true);
  const denied = await new Promise((done, reject) => {
    const socket = net.connect({ host: "127.0.0.1", port: connection.port });
    const chunks = [];
    socket.setTimeout(5000, () => { socket.destroy(); reject(new Error("Bridge authentication timed out")); });
    socket.on("error", reject);
    socket.on("data", (data) => chunks.push(data));
    socket.on("end", () => { try { done(JSON.parse(Buffer.concat(chunks).toString("utf8"))); } catch (error) { reject(error); } });
    socket.on("connect", () => socket.write(`${JSON.stringify({ token: "wrong-token", method: "tools/list", params: {} })}\n`));
  });
  assert.equal(denied.error, "Unauthorized");
  const adapter = spawn(status.executablePath, status.args, { cwd: repo, windowsHide: true, stdio: ["pipe", "pipe", "pipe"] });
  owned.add(adapter);
  const pending = new Map();
  let rpcId = 0;
  const reader = createInterface({ input: adapter.stdout });
  reader.on("line", (line) => {
    try { const value = JSON.parse(line); pending.get(value.id)?.(value); pending.delete(value.id); }
    catch { /* Non-JSON output is caught by the RPC timeout and retained below. */ }
  });
  const rpc = async (method, params = {}, expectTransportError = false) => {
    const id = ++rpcId;
    const response = new Promise((done) => pending.set(id, done));
    adapter.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`);
    let timer;
    try {
      const reply = await Promise.race([response, new Promise((_, reject) => { timer = setTimeout(() => reject(new Error(`MCP ${method} timed out`)), 15_000); })]);
      if (expectTransportError) {
        assert.equal(reply.error?.code, -32000);
        return reply.error;
      }
      assert.equal(reply.error, undefined);
      return reply.result;
    } finally { clearTimeout(timer); pending.delete(id); }
  };
  try {
    const initialized = await rpc("initialize", { protocolVersion: "2099-01-01", capabilities: {}, clientInfo: { name: "native-smoke", version: "1" } });
    assert.equal(initialized.protocolVersion, "2025-11-25");
    adapter.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" })}\n`);
    const tools = (await rpc("tools/list")).tools;
    assert.ok(tools.some((tool) => tool.name === "commit_assisted_input" && tool.annotations.readOnlyHint === false));
    assert.ok(!tools.some((tool) => /post|delete|sql/.test(tool.name)));
    const metadata = await rpc("tools/call", { name: "inspect_evidence_file", arguments: { path: invoicePath } });
    assert.notEqual(metadata.isError, true);
    const reviewed = await rpc("tools/call", { name: "preview_assisted_input", arguments: { bookId, format: "json", content: input("native-mcp-001") } });
    assert.notEqual(reviewed.isError, true);
    const mcpPreview = reviewed.structuredContent ?? JSON.parse(reviewed.content[0].text);
    const committed = await rpc("tools/call", { name: "commit_assisted_input", arguments: { bookId, token: mcpPreview.token } });
    assert.notEqual(committed.isError, true);
    assert.equal((await app.call("list_journal_book", { bookId, request: filter })).total, 2);
    const stopped = await app.call("set_assistant_bridge_enabled", { enabled: false });
    assert.equal(stopped.running, false);
    assert.equal((await app.call("set_assistant_bridge_enabled", { enabled: false })).running, false);
    await rpc("tools/call", { name: "list_books", arguments: {} }, true);
    console.log("PASS native stdio MCP roundtrip, draft-only tools and bridge disable");
  } finally { reader.close(); await stop(adapter); }

  const existingId = await app.call("save_draft_entry", { bookId, request: draft("AI existing invoice", 900) });
  let round = 0;
  let canonicalPath = invoicePath;
  const providerErrors = [];
  const provider = createServer(async (request, response) => {
    try {
      assert.equal(request.url, "/v1/chat/completions");
      assert.equal(request.headers.authorization, `Bearer native-test-${runId}`);
      const chunks = [];
      for await (const chunk of request) chunks.push(chunk);
      const body = JSON.parse(Buffer.concat(chunks).toString("utf8"));
      assert.equal(body.model, "native-mock-model");
      const serialized = JSON.stringify(body.messages);
      assert.ok(serialized.includes("invoice-001.pdf"), "The dedicated path field must reach the AI without content consent.");
      assert.ok(!serialized.includes(pdf.toString("base64")), "PDF contents must not be sent without content consent.");
      let tool;
      if (round === 0) tool = { name: "list_accounts", arguments: "{}" };
      else if (round === 1) tool = { name: "search_draft_entries", arguments: JSON.stringify({ query: "AI existing invoice", limit: 10 }) };
      else if (round === 2) {
        assert.ok(serialized.includes(existingId), "Search must return the existing draft identifier.");
        tool = { name: "inspect_evidence_file", arguments: JSON.stringify({ path: invoicePath }) };
      } else {
        const last = body.messages.findLast((message) => message.role === "tool");
        if (round === 3) canonicalPath = JSON.parse(last.content).path;
        tool = { name: "propose_journal_import", arguments: JSON.stringify({ input: { version: 1, entries: [], links: [{ sourceId: "native-ai-link-001", entryId: existingId, attachmentPaths: [canonicalPath] }] } }) };
      }
      round += 1;
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify({ choices: [{ message: { role: "assistant", content: null, tool_calls: [{ id: `native-call-${round}`, type: "function", function: tool }] }, finish_reason: "tool_calls" }] }));
    } catch (error) { providerErrors.push(String(error)); response.writeHead(500); response.end("Mock assertion failed"); }
  });
  await new Promise((done, reject) => { provider.once("error", reject); provider.listen(19287, "127.0.0.1", done); });
  try {
    await app.call("save_assistant_settings", { settings: { ...initialSettings, baseUrl: "http://127.0.0.1:19287/v1", model: "native-mock-model", allowedRoots: [invoiceDirectory] } });
    const generated = await app.call("generate_assisted_input", { bookId, prompt: "Find the existing invoice draft and attach the specified PDF.", evidencePaths: [invoicePath], sendEvidenceContents: false });
    assert.deepEqual(providerErrors, []);
    assert.ok(generated.toolsUsed.includes("search_draft_entries"));
    assert.equal((await app.call("list_attachments", { bookId })).length, 2, "AI generation must not create evidence.");
    const proposal = await app.call("preview_assisted_input", { bookId, format: "json", content: generated.content });
    assert.equal(proposal.links[0].entryId, existingId);
    await app.call("commit_assisted_input", { bookId, token: proposal.token });
    assert.equal((await app.call("list_attachments", { bookId })).length, 3);
    assert.equal((await app.call("list_journal_book", { bookId, request: filter })).total, 3);
    console.log("PASS native AI account/search/file tools and reviewed link to an existing draft");
  } finally { await new Promise((done) => provider.close(done)); }
}

async function verifyStorage(app) {
  const destination = join(output, runId, "accounting-data");
  const cancelledDestination = join(output, runId, "cancelled-data");
  const unavailableDestination = join(output, runId, "occupied-data");
  await mkdir(destination, { recursive: true });
  await mkdir(cancelledDestination, { recursive: true });
  await mkdir(unavailableDestination, { recursive: true });
  const initialInfo = await app.call("get_database_info");
  assert.ok(!initialInfo.path.startsWith("\\\\?\\"), "The UI path must not expose the Windows verbatim prefix.");
  const entryId = await app.call("save_draft_entry", { bookId, request: draft("Storage migration persistence", 2300) });
  await app.call("post_journal_entry", { bookId, entryId });
  const document = await app.call("add_attachment", { bookId, entryId, originalName: "relocation.pdf", data: [...pdf] });
  const backupSettings = await app.call("get_automatic_backup_settings");
  await app.call("save_automatic_backup_settings", { settings: {
    enabled: false, intervalMinutes: backupSettings.intervalMinutes,
    retentionCount: backupSettings.retentionCount, destinationDirectory: backupSettings.destinationDirectory
  } });
  const backup = await app.call("create_backup");
  const assistantSettings = await app.call("get_assistant_settings");
  await app.call("save_assistant_settings", { settings: { ...assistantSettings, model: "storage-smoke-model" } });
  const scheduled = await app.call("schedule_database_relocation", { destinationDirectory: destination });
  assert.equal(scheduled.path, initialInfo.path, "The live database must stay put until next startup.");
  assert.equal(normalize(scheduled.pendingPath), normalize(join(destination, "accounting.sqlite")));
  await closeApp(app);

  app = await openApp("storage-02-relocated", profile, destination);
  assert.equal((await app.call("list_journal_book", { bookId, request: filter })).total, 1);
  assert.equal((await app.call("list_attachments", { bookId }))[0].id, document.id);
  const [documentName] = await readdir(join(destination, "attachments"));
  assert.equal(hash(await readFile(join(destination, "attachments", documentName))), hash(pdf));
  assert.ok((await app.call("list_backups")).some((item) => item.fileName === backup.fileName));
  assert.equal(normalize((await app.call("get_automatic_backup_settings")).destinationDirectory), normalize(join(destination, "backups")));
  assert.equal((await app.call("get_assistant_settings")).model, "storage-smoke-model");
  assert.equal(await app.page.evaluate(() => window.localStorage.getItem("native-smoke-marker")), "isolated");
  assert.ok((await readFile(join(dataDirectory, "accounting.sqlite"))).length > 0, "Retain the original database for safety.");
  console.log("PASS native relocation preserves journal, evidence, backups, AI settings and WebView storage");

  await app.call("save_draft_entry", { bookId, request: draft("Write after location change", 4400) });
  await app.call("schedule_database_relocation", { destinationDirectory: cancelledDestination });
  assert.equal((await app.call("cancel_database_relocation")).pendingPath, null);
  await closeApp(app);
  app = await openApp("storage-03-restart-cancelled", profile, destination);
  assert.equal((await app.call("list_journal_book", { bookId, request: filter })).total, 2);
  assert.equal((await app.call("get_database_info")).pendingPath, null);
  console.log("PASS native writes persist at new location and cancelled moves stay cancelled");

  await app.call("schedule_database_relocation", { destinationDirectory: unavailableDestination });
  await writeFile(join(unavailableDestination, "keep.txt"), "unrelated user file");
  await closeApp(app);
  app = await openApp("storage-04-failed-move", profile, destination);
  assert.ok((await app.call("get_database_info")).locationError, "A failed scheduled move must be surfaced.");
  assert.equal((await app.call("list_journal_book", { bookId, request: filter })).total, 2);
  assert.equal(await readFile(join(unavailableDestination, "keep.txt"), "utf8"), "unrelated user file");
  await closeApp(app);
  console.log("PASS native failed move retains current database and unrelated target files");
}

let postedId, draftId, attachmentId, attachmentName, backupName;
try {
  await ensureServer();
  let app = await openApp("01-save");
  assert.equal((await app.call("get_setup_status")).completed, false);
  await app.call("complete_initial_setup", { locale: "ja" });
  await app.page.reload();
  await expect(app.page.locator(".app-shell")).toBeVisible();
  await app.page.evaluate(() => window.localStorage.setItem("native-smoke-marker", "isolated"));
  if (process.argv.includes("--storage")) {
    await verifyStorage(app);
  } else if (process.argv.includes("--assistant")) {
    await verifyAssistant(app);
    await closeApp(app);
  } else {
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
  }
  await writeFile(join(output, "latest-result.json"), JSON.stringify({ passed: true, runId, profile, dataDirectory, logs }, null, 2));
} finally {
  for (const browser of browsers) await browser.close().catch(() => {});
  for (const child of [...owned]) await stop(child);
}
