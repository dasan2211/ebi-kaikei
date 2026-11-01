import { invoke } from "@tauri-apps/api/core";
import type { AssistedGeneration, AssistedImportResult, AssistedPreview, AssistantBridgeStatus, AssistantSettings } from "../types/assistant";

export function getAssistantSettings(): Promise<AssistantSettings> {
  return invoke("get_assistant_settings");
}

export function saveAssistantSettings(settings: AssistantSettings): Promise<AssistantSettings> {
  return invoke("save_assistant_settings", { settings });
}

export function previewAssistedInput(bookId: string, format: "json" | "csv", content: string): Promise<AssistedPreview> {
  return invoke("preview_assisted_input", { bookId, format, content });
}

export function commitAssistedInput(bookId: string, token: string): Promise<AssistedImportResult> {
  return invoke("commit_assisted_input", { bookId, token });
}

export function generateAssistedInput(bookId: string, prompt: string, evidencePaths: string[], sendEvidenceContents: boolean): Promise<AssistedGeneration> {
  return invoke("generate_assisted_input", { bookId, prompt, evidencePaths, sendEvidenceContents });
}

export function getAssistantBridgeStatus(): Promise<AssistantBridgeStatus> {
  return invoke("get_assistant_bridge_status");
}

export function setAssistantBridgeEnabled(enabled: boolean): Promise<AssistantBridgeStatus> {
  return invoke("set_assistant_bridge_enabled", { enabled });
}
