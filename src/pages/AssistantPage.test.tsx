import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { AssistantPage } from "./AssistantPage";

const api = vi.hoisted(() => ({
  getAssistantSettings: vi.fn(), saveAssistantSettings: vi.fn(),
  previewAssistedInput: vi.fn(), commitAssistedInput: vi.fn(), generateAssistedInput: vi.fn(),
  getAssistantBridgeStatus: vi.fn(), setAssistantBridgeEnabled: vi.fn()
}));
vi.mock("../lib/assistant", () => api);
vi.mock("../i18n/context", () => ({ useI18n: () => ({ locale: "en", t: (key: string) => key }) }));

const settings = { baseUrl: "https://api.openai.com/v1", model: "test-model", apiKeyEnv: "EBI_KAIKEI_AI_API_KEY", allowedRoots: [] };
const preview = {
  token: "review-token", bookId: "book-a", warnings: [], links: [],
  entries: [{ sourceId: "invoice-1", transactionDate: "2026-11-02", description: "Invoice payment", questions: [], attachmentPaths: ["/invoices/a.pdf"],
    lines: [{ accountCode: "5000", accountName: "Supplies", side: "debit", amountMinor: 1280 }, { accountCode: "1000", accountName: "Cash", side: "credit", amountMinor: 1280 }] }]
};

beforeEach(() => {
  vi.clearAllMocks();
  vi.spyOn(window, "scrollTo").mockImplementation(() => undefined);
  api.getAssistantSettings.mockResolvedValue(settings);
  api.saveAssistantSettings.mockImplementation(async (value) => value);
  api.getAssistantBridgeStatus.mockResolvedValue({ running: false, connectionFile: null, executablePath: "/app/ebi-kaikei-mcp" });
  api.setAssistantBridgeEnabled.mockResolvedValue({ running: true, connectionFile: "/app/mcp-connection.json", executablePath: "/app/ebi-kaikei", args: ["--mcp-stdio", "--connection-file", "/app/mcp-connection.json"] });
  api.previewAssistedInput.mockResolvedValue(preview);
  api.commitAssistedInput.mockResolvedValue({ entryIds: ["saved-entry"], attachmentCount: 1, reused: false });
  api.generateAssistedInput.mockResolvedValue({ content: '{"version":1,"entries":[]}', message: "Check the invoice date", toolsUsed: ["list_accounts", "inspect_evidence"] });
});

function selectTab(name: "ai" | "text" | "review" | "settings" | "mcp") {
  fireEvent.click(screen.getByRole("tab", { name: `assistant.tabs.${name}` }));
}

async function review() {
  selectTab("text");
  fireEvent.change(await screen.findByLabelText("assistant.content"), { target: { value: '{"version":1}' } });
  fireEvent.click(screen.getByRole("button", { name: "assistant.preview" }));
  await screen.findByText("Invoice payment");
}

describe("AssistantPage", () => {
  it("reviews the selected book, journal lines and invoice paths before saving only a token", async () => {
    render(<AssistantPage bookId="book-a" bookName="Business" />);
    await review();
    expect(api.previewAssistedInput).toHaveBeenCalledWith("book-a", "json", '{"version":1}');
    expect(screen.getByText("/invoices/a.pdf")).toBeVisible();
    expect(screen.getByText("5000 · Supplies")).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: "assistant.save_drafts" }));
    await waitFor(() => expect(api.commitAssistedInput).toHaveBeenCalledWith("book-a", "review-token"));
    expect(screen.queryByRole("button", { name: "assistant.save_drafts" })).not.toBeInTheDocument();
  });

  it("invalidates the preview when text or format changes", async () => {
    render(<AssistantPage bookId="book-a" bookName="Business" />);
    await review();
    selectTab("text");
    fireEvent.change(screen.getByLabelText("assistant.content"), { target: { value: "changed" } });
    expect(screen.queryByRole("button", { name: "assistant.save_drafts" })).not.toBeInTheDocument();
    await review();
    selectTab("text");
    fireEvent.change(screen.getByLabelText("assistant.format"), { target: { value: "csv" } });
    expect(screen.queryByRole("button", { name: "assistant.save_drafts" })).not.toBeInTheDocument();
  });

  it("does not save unresolved questions or a preview for another book", async () => {
    api.previewAssistedInput.mockResolvedValue({ ...preview, entries: [{ ...preview.entries[0], questions: ["Which payment account?"] }] });
    const view = render(<AssistantPage bookId="book-a" bookName="Business" />);
    await review();
    expect(screen.getByText("Which payment account?")).toBeVisible();
    expect(screen.getByRole("button", { name: "assistant.save_drafts" })).toBeDisabled();
    view.unmount();
    api.previewAssistedInput.mockResolvedValue({ ...preview, bookId: "book-b" });
    render(<AssistantPage bookId="book-a" bookName="Business" />);
    selectTab("text");
    fireEvent.change(await screen.findByLabelText("assistant.content"), { target: { value: "{}" } });
    fireEvent.click(screen.getByRole("button", { name: "assistant.preview" }));
    await screen.findByRole("alert");
    expect(screen.queryByRole("button", { name: "assistant.save_drafts" })).not.toBeInTheDocument();
  });

  it("requires consent for API use and keeps generated entries editable without saving", async () => {
    const user = userEvent.setup();
    render(<AssistantPage bookId="book-a" bookName="Business" />);
    await screen.findByDisplayValue("test-model");
    fireEvent.change(screen.getByLabelText("assistant.prompt"), { target: { value: "Record the invoice and attach its file" } });
    fireEvent.change(screen.getByLabelText("assistant.evidence_paths"), { target: { value: "/invoices/a.pdf\n/invoices/b.pdf" } });
    expect(screen.getByRole("button", { name: "assistant.generate" })).toBeDisabled();
    await user.click(screen.getByLabelText("assistant.consent"));
    await user.click(screen.getByRole("button", { name: "assistant.generate" }));
    await waitFor(() => expect(api.generateAssistedInput).toHaveBeenCalledWith("book-a", "Record the invoice and attach its file", ["/invoices/a.pdf", "/invoices/b.pdf"], false));
    await screen.findByDisplayValue('{"version":1,"entries":[]}');
    expect(api.commitAssistedInput).not.toHaveBeenCalled();
    expect(screen.getByText("Check the invoice date")).toBeVisible();
  });

  it("reports pending work to the app and retains the preview after a failed save", async () => {
    api.commitAssistedInput.mockRejectedValue(new Error("Period closed"));
    const onEditorStateChange = vi.fn();
    render(<AssistantPage bookId="book-a" bookName="Business" onEditorStateChange={onEditorStateChange} />);
    await review();
    expect(onEditorStateChange).toHaveBeenLastCalledWith({ dirty: true, saving: false });
    fireEvent.click(screen.getByRole("button", { name: "assistant.save_drafts" }));
    await screen.findByText("Period closed");
    expect(screen.getByRole("button", { name: "assistant.save_drafts" })).toBeEnabled();
  });

  it("shows link-only proposals for existing drafts", async () => {
    api.previewAssistedInput.mockResolvedValue({ ...preview, entries: [], links: [{ sourceId: "link-1", entryId: "existing-draft", description: "Existing invoice", attachmentPaths: ["/invoices/old.pdf"] }] });
    render(<AssistantPage bookId="book-a" bookName="Business" />);
    selectTab("text");
    fireEvent.change(await screen.findByLabelText("assistant.content"), { target: { value: "{}" } });
    fireEvent.click(screen.getByRole("button", { name: "assistant.preview" }));
    await screen.findByText("Existing invoice");
    expect(screen.getByText("existing-draft")).toBeVisible();
    expect(screen.getByText("/invoices/old.pdf")).toBeVisible();
    expect(screen.getByRole("button", { name: "assistant.save_drafts" })).toBeEnabled();
  });

  it("saves nonsecret AI configuration and enables MCP only on explicit action", async () => {
    render(<AssistantPage bookId="book-a" bookName="Business" />);
    selectTab("settings");
    await screen.findByDisplayValue("test-model");
    expect(api.setAssistantBridgeEnabled).not.toHaveBeenCalled();
    fireEvent.change(screen.getByLabelText("assistant.allowed_roots"), { target: { value: "/invoices" } });
    fireEvent.click(screen.getByRole("button", { name: "assistant.save_settings" }));
    await waitFor(() => expect(api.saveAssistantSettings).toHaveBeenCalledWith({ ...settings, allowedRoots: ["/invoices"] }));
    await screen.findByText("assistant.settings_saved");
    selectTab("mcp");
    fireEvent.click(screen.getByRole("button", { name: "assistant.enable_mcp" }));
    await waitFor(() => expect(api.setAssistantBridgeEnabled).toHaveBeenCalledWith(true));
    await screen.findByDisplayValue(/mcpServers/);
    const config = JSON.parse((screen.getByLabelText("assistant.mcp_config") as HTMLTextAreaElement).value);
    expect(config.mcpServers["ebi-kaikei"].args).toEqual(["--mcp-stdio", "--connection-file", "/app/mcp-connection.json"]);
    selectTab("settings");
    fireEvent.change(screen.getByLabelText("assistant.model"), { target: { value: "unsaved-model" } });
    selectTab("mcp");
    expect(screen.getByRole("button", { name: "assistant.disable_mcp" })).toBeEnabled();
  });

  it("shows one accessible tabpanel at a time with linked tab and panel IDs", async () => {
    render(<AssistantPage bookId="book-a" bookName="Business" />);
    await screen.findByDisplayValue("test-model");
    const tabs = screen.getAllByRole("tab");
    expect(tabs).toHaveLength(5);
    expect(screen.getByRole("tablist", { name: "assistant.tabs.label" })).toBeVisible();
    expect(screen.getByRole("tabpanel", { name: "assistant.tabs.ai" })).toBeVisible();
    expect(screen.getAllByRole("tabpanel")).toHaveLength(1);
    expect(screen.getByLabelText("assistant.content")).not.toBeVisible();
    expect(screen.getByLabelText("assistant.model")).not.toBeVisible();
    for (const tab of tabs) {
      const panel = document.getElementById(tab.getAttribute("aria-controls")!);
      expect(panel).toHaveAttribute("role", "tabpanel");
      expect(panel).toHaveAttribute("aria-labelledby", tab.id);
      expect(tab).toHaveAttribute("tabindex", tab.getAttribute("aria-selected") === "true" ? "0" : "-1");
    }
    selectTab("mcp");
    expect(screen.getByRole("tabpanel", { name: "assistant.tabs.mcp" })).toBeVisible();
    expect(screen.getAllByRole("tabpanel")).toHaveLength(1);
    expect(api.setAssistantBridgeEnabled).not.toHaveBeenCalled();
  });

  it("supports arrow wrapping, Home, End and normal Tab movement into the active panel", async () => {
    const user = userEvent.setup();
    render(<AssistantPage bookId="book-a" bookName="Business" />);
    const ai = screen.getByRole("tab", { name: "assistant.tabs.ai" });
    ai.focus();
    await user.keyboard("{ArrowRight}");
    expect(screen.getByRole("tab", { name: "assistant.tabs.text" })).toHaveFocus();
    expect(screen.getByRole("tab", { name: "assistant.tabs.text" })).toHaveAttribute("aria-selected", "true");
    await user.tab();
    expect(screen.getByLabelText("assistant.format")).toHaveFocus();
    await user.tab({ shift: true });
    await user.keyboard("{End}");
    expect(screen.getByRole("tab", { name: "assistant.tabs.mcp" })).toHaveFocus();
    await user.keyboard("{ArrowRight}");
    expect(ai).toHaveFocus();
    await user.keyboard("{ArrowLeft}");
    expect(screen.getByRole("tab", { name: "assistant.tabs.mcp" })).toHaveFocus();
    await user.keyboard("{Home}");
    expect(ai).toHaveFocus();
    expect(window.scrollTo).toHaveBeenCalled();
  });

  it("retains instructions, consent, raw text, unsaved settings and dirty state across tabs", async () => {
    const onEditorStateChange = vi.fn();
    render(<AssistantPage bookId="book-a" bookName="Business" onEditorStateChange={onEditorStateChange} />);
    await screen.findByDisplayValue("test-model");
    fireEvent.change(screen.getByLabelText("assistant.prompt"), { target: { value: "Keep this instruction" } });
    fireEvent.change(screen.getByLabelText("assistant.evidence_paths"), { target: { value: "/invoices/keep.pdf" } });
    fireEvent.click(screen.getByLabelText("assistant.consent"));
    fireEvent.click(screen.getByLabelText("assistant.send_contents"));
    selectTab("text");
    fireEvent.change(screen.getByLabelText("assistant.format"), { target: { value: "csv" } });
    fireEvent.change(screen.getByLabelText("assistant.content"), { target: { value: "unfinished CSV" } });
    selectTab("settings");
    fireEvent.change(screen.getByLabelText("assistant.model"), { target: { value: "unsaved-model" } });
    fireEvent.change(screen.getByLabelText("assistant.allowed_roots"), { target: { value: "/unsaved" } });
    selectTab("mcp");
    selectTab("settings");
    expect(screen.getByLabelText("assistant.model")).toHaveValue("unsaved-model");
    expect(screen.getByLabelText("assistant.allowed_roots")).toHaveValue("/unsaved");
    selectTab("text");
    expect(screen.getByLabelText("assistant.content")).toHaveValue("unfinished CSV");
    expect(screen.getByLabelText("assistant.format")).toHaveValue("csv");
    selectTab("ai");
    expect(screen.getByLabelText("assistant.prompt")).toHaveValue("Keep this instruction");
    expect(screen.getByLabelText("assistant.evidence_paths")).toHaveValue("/invoices/keep.pdf");
    expect(screen.getByLabelText("assistant.consent")).toBeChecked();
    expect(screen.getByLabelText("assistant.send_contents")).toBeChecked();
    expect(onEditorStateChange).toHaveBeenLastCalledWith({ dirty: true, saving: false });
    expect(api.saveAssistantSettings).not.toHaveBeenCalled();
    expect(api.generateAssistedInput).not.toHaveBeenCalled();
    expect(api.setAssistantBridgeEnabled).not.toHaveBeenCalled();
  });

  it("routes generated content to Text and validated proposals to Review without saving automatically", async () => {
    render(<AssistantPage bookId="book-a" bookName="Business" />);
    await screen.findByDisplayValue("test-model");
    fireEvent.change(screen.getByLabelText("assistant.prompt"), { target: { value: "Generate this invoice" } });
    fireEvent.click(screen.getByLabelText("assistant.consent"));
    fireEvent.click(screen.getByRole("button", { name: "assistant.generate" }));
    expect(await screen.findByRole("tabpanel", { name: "assistant.tabs.text" })).toBeVisible();
    expect(screen.getByLabelText("assistant.content")).toHaveValue('{"version":1,"entries":[]}');
    expect(screen.getByText("Check the invoice date")).toBeVisible();
    await waitFor(() => expect(screen.getByRole("tab", { name: "assistant.tabs.text" })).toHaveFocus());
    fireEvent.click(screen.getByRole("button", { name: "assistant.preview" }));
    expect(await screen.findByRole("tabpanel", { name: "assistant.tabs.review" })).toBeVisible();
    expect(screen.getByText("Invoice payment")).toBeVisible();
    selectTab("ai");
    selectTab("review");
    expect(screen.getByText("Invoice payment")).toBeVisible();
    expect(api.commitAssistedInput).not.toHaveBeenCalled();
    selectTab("text");
    fireEvent.change(screen.getByLabelText("assistant.content"), { target: { value: "changed after review" } });
    selectTab("review");
    expect(screen.getByText("assistant.review_empty")).toBeVisible();
    expect(screen.queryByRole("button", { name: "assistant.save_drafts" })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "assistant.open_text" }));
    expect(screen.getByRole("tabpanel", { name: "assistant.tabs.text" })).toBeVisible();
  });

  it("prevents tab changes during a request and returns focus and errors without losing input", async () => {
    let rejectGeneration!: (error: Error) => void;
    api.generateAssistedInput.mockReturnValueOnce(new Promise((_resolve, reject) => { rejectGeneration = reject; }));
    render(<AssistantPage bookId="book-a" bookName="Business" />);
    await screen.findByDisplayValue("test-model");
    fireEvent.change(screen.getByLabelText("assistant.prompt"), { target: { value: "Keep after failure" } });
    fireEvent.click(screen.getByLabelText("assistant.consent"));
    fireEvent.click(screen.getByRole("button", { name: "assistant.generate" }));
    for (const tab of screen.getAllByRole("tab")) expect(tab).toBeDisabled();
    rejectGeneration(new Error("Provider offline"));
    expect(await screen.findByRole("alert")).toHaveTextContent("Provider offline");
    expect(screen.getByRole("tab", { name: "assistant.tabs.ai" })).toBeEnabled();
    expect(screen.getByRole("tab", { name: "assistant.tabs.ai" })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByLabelText("assistant.prompt")).toHaveValue("Keep after failure");
  });
});
