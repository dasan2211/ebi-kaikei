import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { useI18n } from "../i18n/context";
import { commitAssistedInput, generateAssistedInput, getAssistantBridgeStatus, getAssistantSettings, previewAssistedInput, saveAssistantSettings, setAssistantBridgeEnabled } from "../lib/assistant";
import type { AssistedPreview, AssistantBridgeStatus, AssistantSettings } from "../types/assistant";
import "./AssistantPage.css";

const ASSISTANT_TABS = ["ai", "text", "review", "settings", "mcp"] as const;
type AssistantTab = typeof ASSISTANT_TABS[number];

function tabId(tab: AssistantTab): string {
  return `assistant-tab-${tab}`;
}

function panelId(tab: AssistantTab): string {
  return `assistant-panel-${tab}`;
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function pathLines(value: string): string[] {
  return value.split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
}

export function AssistantPage({ bookId, bookName, onEditorStateChange }: {
  bookId: string;
  bookName: string;
  onEditorStateChange?: (state: { dirty: boolean; saving: boolean }) => void;
}) {
  const { t, locale } = useI18n();
  const [settings, setSettings] = useState<AssistantSettings | null>(null);
  const [savedSettings, setSavedSettings] = useState<AssistantSettings | null>(null);
  const [rootsText, setRootsText] = useState("");
  const [bridge, setBridge] = useState<AssistantBridgeStatus | null>(null);
  const [content, setContent] = useState("");
  const [format, setFormat] = useState<"json" | "csv">("json");
  const [prompt, setPrompt] = useState("");
  const [paths, setPaths] = useState("");
  const [consent, setConsent] = useState(false);
  const [sendEvidenceContents, setSendEvidenceContents] = useState(false);
  const [preview, setPreview] = useState<AssistedPreview | null>(null);
  const [generationNote, setGenerationNote] = useState("");
  const [toolsUsed, setToolsUsed] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [activeTab, setActiveTab] = useState<AssistantTab>("ai");
  const [notice, setNotice] = useState<{ kind: "success" | "error"; text: string } | null>(null);
  const mounted = useRef(false);
  const revision = useRef(0);
  const tabBarRef = useRef<HTMLElement | null>(null);
  const tabRefs = useRef<(HTMLButtonElement | null)[]>([]);
  const previousTab = useRef<AssistantTab>("ai");
  const settingsChanged = settings !== null && (JSON.stringify(settings) !== JSON.stringify(savedSettings) || rootsText !== (savedSettings?.allowedRoots.join("\n") ?? ""));
  const dirty = Boolean(content.trim() || prompt.trim() || paths.trim() || settingsChanged);
  const hasQuestions = preview?.entries.some((entry) => entry.questions.length > 0) ?? false;

  useEffect(() => {
    let active = true;
    mounted.current = true;
    void Promise.all([getAssistantSettings(), getAssistantBridgeStatus()]).then(([config, status]) => {
      if (!active) return;
      setSettings(config);
      setSavedSettings(config);
      setRootsText(config.allowedRoots.join("\n"));
      setBridge(status);
    }).catch((error) => { if (active) setNotice({ kind: "error", text: messageOf(error) }); });
    return () => { active = false; mounted.current = false; revision.current += 1; };
  }, []);

  useEffect(() => {
    onEditorStateChange?.({ dirty, saving: busy });
  }, [dirty, busy, onEditorStateChange]);
  useEffect(() => () => { onEditorStateChange?.({ dirty: false, saving: false }); }, [onEditorStateChange]);

  useEffect(() => {
    const tabBar = tabBarRef.current;
    const header = document.querySelector<HTMLElement>(".topbar");
    if (!tabBar || !header) return;

    const updateTopOffset = () => {
      tabBar.style.setProperty("--assistant-tabs-top", `${header.getBoundingClientRect().height}px`);
    };
    updateTopOffset();
    if (typeof ResizeObserver === "undefined") return;

    const observer = new ResizeObserver(updateTopOffset);
    observer.observe(header);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (busy || previousTab.current === activeTab) return;
    previousTab.current = activeTab;
    window.scrollTo(0, 0);
    tabRefs.current[ASSISTANT_TABS.indexOf(activeTab)]?.focus();
  }, [activeTab, busy]);

  function invalidate() {
    revision.current += 1;
    setPreview(null);
    setNotice(null);
  }

  async function run(operation: () => Promise<void>) {
    if (busy) return;
    setBusy(true);
    setNotice(null);
    try { await operation(); }
    catch (error) { if (mounted.current) setNotice({ kind: "error", text: messageOf(error) }); }
    finally { if (mounted.current) setBusy(false); }
  }

  function handlePreview() {
    const currentRevision = ++revision.current;
    setPreview(null);
    void run(async () => {
      const next = await previewAssistedInput(bookId, format, content);
      if (!mounted.current || revision.current !== currentRevision) return;
      if (next.bookId !== bookId) throw new Error(t("assistant.book_mismatch"));
      setPreview(next);
      setActiveTab("review");
    });
  }

  function handleSave() {
    if (!preview || hasQuestions || preview.bookId !== bookId) return;
    void run(async () => {
      const result = await commitAssistedInput(bookId, preview.token);
      if (!mounted.current) return;
      setPreview(null);
      setContent("");
      setPrompt("");
      setPaths("");
      setGenerationNote("");
      setToolsUsed([]);
      setConsent(false);
      setSendEvidenceContents(false);
      setNotice({ kind: "success", text: t(result.reused ? "assistant.reused" : "assistant.saved", { count: result.entryIds.length, attachments: result.attachmentCount }) });
    });
  }

  function handleGenerate() {
    if (!consent || settingsChanged || !settings?.model.trim()) return;
    const currentRevision = ++revision.current;
    setPreview(null);
    void run(async () => {
      const result = await generateAssistedInput(bookId, prompt, pathLines(paths), sendEvidenceContents);
      if (!mounted.current || revision.current !== currentRevision) return;
      setFormat("json");
      setContent(result.content);
      setGenerationNote(result.message);
      setToolsUsed(result.toolsUsed);
      setActiveTab("text");
    });
  }

  function handleSettings() {
    if (!settings) return;
    void run(async () => {
      const next = await saveAssistantSettings({ ...settings, allowedRoots: pathLines(rootsText) });
      if (!mounted.current) return;
      setSettings(next);
      setSavedSettings(next);
      setRootsText(next.allowedRoots.join("\n"));
      setConsent(false);
      invalidate();
      setNotice({ kind: "success", text: t("assistant.settings_saved") });
    });
  }

  function activateTab(tab: AssistantTab) {
    if (busy) return;
    setActiveTab(tab);
    tabRefs.current[ASSISTANT_TABS.indexOf(tab)]?.focus();
  }

  function handleTabKeyDown(event: KeyboardEvent<HTMLButtonElement>, currentIndex: number) {
    if (busy) return;
    let nextIndex: number | null = null;
    if (event.key === "ArrowRight") nextIndex = (currentIndex + 1) % ASSISTANT_TABS.length;
    else if (event.key === "ArrowLeft") nextIndex = (currentIndex + ASSISTANT_TABS.length - 1) % ASSISTANT_TABS.length;
    else if (event.key === "Home") nextIndex = 0;
    else if (event.key === "End") nextIndex = ASSISTANT_TABS.length - 1;
    if (nextIndex === null) return;
    event.preventDefault();
    activateTab(ASSISTANT_TABS[nextIndex]);
  }

  const mcpConfig = bridge?.running && bridge.connectionFile ? JSON.stringify({
    mcpServers: { "ebi-kaikei": { command: bridge.executablePath, args: bridge.args ?? ["--connection-file", bridge.connectionFile] } }
  }, null, 2) : "";
  const amount = (value: number) => value.toLocaleString(locale === "ja" ? "ja-JP" : "en-US");

  return <section className="page assistant-page" aria-labelledby="assistant-title" aria-busy={busy}>
    <div className="page-heading compact-heading"><div><p className="kicker">ASSISTED ENTRY</p><h1 id="assistant-title">{t("assistant.title")}</h1><p>{t("assistant.subtitle")}</p></div></div>
    <p className="feature-note">{t("assistant.target_book", { name: bookName })}</p>
    {notice ? <p className={`operation-message ${notice.kind}`} role={notice.kind === "error" ? "alert" : "status"}>{notice.text}</p> : null}
    {busy ? <p className="assistant-processing" role="status">{t("common.processing")}</p> : null}

    <nav className="assistant-tabs" ref={tabBarRef} role="tablist" aria-label={t("assistant.tabs.label")}>
      {ASSISTANT_TABS.map((tab, index) => <button
        key={tab}
        className="assistant-tab"
        id={tabId(tab)}
        type="button"
        role="tab"
        aria-controls={panelId(tab)}
        aria-selected={activeTab === tab}
        tabIndex={activeTab === tab ? 0 : -1}
        disabled={busy}
        ref={(element) => { tabRefs.current[index] = element; }}
        onClick={() => activateTab(tab)}
        onKeyDown={(event) => handleTabKeyDown(event, index)}
      >{t(`assistant.tabs.${tab}`)}</button>)}
    </nav>

    <section className="feature-card assistant-tabpanel" id={panelId("ai")} role="tabpanel" aria-labelledby={tabId("ai")} hidden={activeTab !== "ai"}>
      <h2>{t("assistant.ai_title")}</h2>
      <p>{t("assistant.ai_description")}</p>
      <fieldset className="assistant-fields" disabled={busy}>
        <label><span>{t("assistant.prompt")}</span><textarea rows={4} maxLength={32000} value={prompt} onChange={(event) => { setPrompt(event.target.value); }} placeholder={t("assistant.prompt_placeholder")} /></label>
        <label><span>{t("assistant.evidence_paths")}</span><textarea rows={3} maxLength={16000} value={paths} onChange={(event) => setPaths(event.target.value)} placeholder={t("assistant.paths_placeholder")} /></label>
        <p className="feature-note">{t("assistant.evidence_note")}</p>
        <label className="assistant-check"><input type="checkbox" checked={consent} onChange={(event) => setConsent(event.target.checked)} /><span>{t("assistant.consent")}</span></label>
        <p className="feature-note assistant-endpoint">{settings?.baseUrl}</p>
        <label className="assistant-check"><input type="checkbox" checked={sendEvidenceContents} onChange={(event) => setSendEvidenceContents(event.target.checked)} /><span>{t("assistant.send_contents")}</span></label>
        <p className="feature-note">{t("assistant.contents_note")}</p>
        {settingsChanged ? <p role="status">{t("assistant.save_settings_first")}</p> : null}
        <button className="primary-button" type="button" disabled={!consent || !prompt.trim() || !settings?.model.trim() || settingsChanged} onClick={handleGenerate}>{t("assistant.generate")}</button>
      </fieldset>
    </section>

    <section className="feature-card assistant-tabpanel" id={panelId("text")} role="tabpanel" aria-labelledby={tabId("text")} hidden={activeTab !== "text"}>
      <h2>{t("assistant.text_title")}</h2>
      <p>{t("assistant.text_description")}</p>
      {generationNote ? <p className="operation-message" role="status">{generationNote}</p> : null}
      {toolsUsed.length > 0 ? <p className="feature-note">{t("assistant.tools_used", { tools: toolsUsed.join(", ") })}</p> : null}
      <fieldset className="assistant-fields" disabled={busy}>
        <label><span>{t("assistant.format")}</span><select value={format} onChange={(event) => { setFormat(event.target.value as "json" | "csv"); invalidate(); }}><option value="json">JSON</option><option value="csv">CSV</option></select></label>
        <label><span>{t("assistant.content")}</span><textarea className="assistant-code" rows={10} maxLength={2 * 1024 * 1024} spellCheck={false} value={content} onChange={(event) => { setContent(event.target.value); invalidate(); }} /></label>
        <button className="secondary-button" type="button" disabled={!content.trim()} onClick={handlePreview}>{t("assistant.preview")}</button>
      </fieldset>
      <details className="assistant-schema"><summary>{t("assistant.example_title")}</summary><p>{t("assistant.example_note")}</p><pre>{JSON.stringify({ version: 1, entries: [{ sourceId: "invoice-2026-001", transactionDate: "2026-11-02", description: "Invoice", lines: [{ accountCode: "DEBIT_CODE", side: "debit", amountMinor: 1280 }, { accountCode: "CREDIT_CODE", side: "credit", amountMinor: 1280 }], attachmentPaths: [], questions: [] }], links: [] }, null, 2)}</pre><p>{t("assistant.link_example")}</p></details>
    </section>

    <section className="feature-card assistant-tabpanel assistant-review" id={panelId("review")} role="tabpanel" aria-labelledby={tabId("review")} hidden={activeTab !== "review"}>
      <h2>{t("assistant.review_title")}</h2>
      {preview ? <>
        <p>{t("assistant.target_book", { name: bookName })}</p>
        {preview.warnings.length > 0 ? <ul className="assistant-warnings">{preview.warnings.map((warning, index) => <li key={index}>{warning}</li>)}</ul> : null}
        {preview.entries.map((entry) => <article className="assistant-entry" key={entry.sourceId}>
          <h3>{entry.description}</h3><p>{entry.transactionDate} · <code>{entry.sourceId}</code></p>
          <div className="table-scroll"><table className="data-table"><thead><tr><th>{t("assistant.account")}</th><th>{t("assistant.debit")}</th><th>{t("assistant.credit")}</th><th>{t("assistant.memo")}</th></tr></thead><tbody>{entry.lines.map((line, index) => <tr key={index}><td>{line.accountCode} · {line.accountName}{line.taxCodeId ? <small className="table-subtext">{line.taxCodeId}</small> : null}</td><td className="amount-cell">{line.side === "debit" ? amount(line.amountMinor) : "—"}</td><td className="amount-cell">{line.side === "credit" ? amount(line.amountMinor) : "—"}</td><td>{line.memo}</td></tr>)}</tbody></table></div>
          {entry.attachmentPaths.length > 0 ? <><strong>{t("assistant.documents")}</strong><ul className="assistant-paths">{entry.attachmentPaths.map((path) => <li key={path}>{path}</li>)}</ul></> : null}
          {entry.questions.length > 0 ? <><strong>{t("assistant.questions")}</strong><ul className="assistant-warnings">{entry.questions.map((question, index) => <li key={index}>{question}</li>)}</ul></> : null}
        </article>)}
        {preview.links.map((link) => <article className="assistant-entry" key={link.sourceId}><h3>{link.description}</h3><p>{t("assistant.existing_draft")}: <code>{link.entryId}</code></p><ul className="assistant-paths">{link.attachmentPaths.map((path) => <li key={path}>{path}</li>)}</ul></article>)}
        {hasQuestions ? <p role="status">{t("assistant.resolve_questions")}</p> : null}
        <p className="feature-note">{t("assistant.draft_note")}</p>
        <button className="primary-button" type="button" disabled={busy || hasQuestions || (preview.entries.length === 0 && preview.links.length === 0)} onClick={handleSave}>{t("assistant.save_drafts")}</button>
      </> : <>
        <p>{t("assistant.review_empty")}</p>
        <button className="secondary-button" type="button" disabled={busy} onClick={() => activateTab("text")}>{t("assistant.open_text")}</button>
      </>}
    </section>

    <section className="feature-card assistant-tabpanel" id={panelId("settings")} role="tabpanel" aria-labelledby={tabId("settings")} hidden={activeTab !== "settings"}>
      <h2>{t("assistant.settings_title")}</h2>
      <p>{t("assistant.settings_description")}</p>
      {settings ? <fieldset className="assistant-fields" disabled={busy}>
        <label><span>{t("assistant.base_url")}</span><input type="url" required value={settings.baseUrl} maxLength={2048} onChange={(event) => { setSettings({ ...settings, baseUrl: event.target.value }); setConsent(false); }} /></label>
        <label><span>{t("assistant.model")}</span><input value={settings.model} maxLength={200} onChange={(event) => setSettings({ ...settings, model: event.target.value })} /></label>
        <label><span>{t("assistant.api_key_env")}</span><input value={settings.apiKeyEnv} maxLength={128} spellCheck={false} onChange={(event) => setSettings({ ...settings, apiKeyEnv: event.target.value })} /></label>
        <p className="feature-note">{t("assistant.api_key_note")}</p>
        <label><span>{t("assistant.allowed_roots")}</span><textarea rows={3} maxLength={16000} value={rootsText} onChange={(event) => setRootsText(event.target.value)} /></label>
        <p className="feature-note">{t("assistant.roots_note")}</p>
        <button className="secondary-button" type="button" onClick={handleSettings}>{t("assistant.save_settings")}</button>
      </fieldset> : <p>{t("common.loading")}</p>}
    </section>

    <section className="feature-card assistant-tabpanel" id={panelId("mcp")} role="tabpanel" aria-labelledby={tabId("mcp")} hidden={activeTab !== "mcp"}>
      <h2>{t("assistant.mcp_title")}</h2><p>{t("assistant.mcp_description")}</p>
      <p role="status">{t(bridge?.running ? "assistant.mcp_enabled" : "assistant.mcp_disabled")}</p>
      <button className="secondary-button" type="button" disabled={busy || !bridge || (settingsChanged && !bridge.running)} onClick={() => void run(async () => { const next = await setAssistantBridgeEnabled(!bridge?.running); if (mounted.current) setBridge(next); })}>{t(bridge?.running ? "assistant.disable_mcp" : "assistant.enable_mcp")}</button>
      {mcpConfig ? <label className="assistant-config"><span>{t("assistant.mcp_config")}</span><textarea className="assistant-code" readOnly rows={10} value={mcpConfig} spellCheck={false} /></label> : null}
      <p className="feature-note">{t("assistant.mcp_note")}</p>
    </section>
  </section>;
}
