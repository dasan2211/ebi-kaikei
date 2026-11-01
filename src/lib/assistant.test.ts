import { beforeEach, describe, expect, it, vi } from "vitest";
import { commitAssistedInput, generateAssistedInput, previewAssistedInput, saveAssistantSettings, setAssistantBridgeEnabled } from "./assistant";

const invoke = vi.hoisted(() => vi.fn().mockResolvedValue({}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
beforeEach(() => invoke.mockClear());

describe("assisted input IPC", () => {
  it("sends the selected book and review token without accepting a replacement payload", async () => {
    await previewAssistedInput("book-a", "csv", "csv data");
    expect(invoke).toHaveBeenLastCalledWith("preview_assisted_input", { bookId: "book-a", format: "csv", content: "csv data" });
    await commitAssistedInput("book-a", "token-a");
    expect(invoke).toHaveBeenLastCalledWith("commit_assisted_input", { bookId: "book-a", token: "token-a" });
  });
  it("sends explicit file-content permission and nonsecret configuration to Rust", async () => {
    await generateAssistedInput("book-a", "Attach the PDF", ["/invoices/a.pdf"], false);
    expect(invoke).toHaveBeenLastCalledWith("generate_assisted_input", { bookId: "book-a", prompt: "Attach the PDF", evidencePaths: ["/invoices/a.pdf"], sendEvidenceContents: false });
    const settings = { baseUrl: "https://provider.example/v1", model: "model", apiKeyEnv: "MY_AI_KEY", allowedRoots: ["/invoices"] };
    await saveAssistantSettings(settings);
    expect(invoke).toHaveBeenLastCalledWith("save_assistant_settings", { settings });
    await setAssistantBridgeEnabled(false);
    expect(invoke).toHaveBeenLastCalledWith("set_assistant_bridge_enabled", { enabled: false });
  });
});
