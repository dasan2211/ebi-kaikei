import { getAutomaticBackupSettings, runAutomaticBackup } from "./tauri";
import type { AutomaticBackupRunResult, AutomaticBackupStatus } from "../types/settings";

const POLL_INTERVAL_MS = 60_000;
export const AUTOMATIC_BACKUP_REFRESH_EVENT = "ebi-kaikei:automatic-backup-refresh";

let checkInProgress = false;
const checkWaiters: Array<() => void> = [];

async function acquireCheckSlot(): Promise<void> {
  if (!checkInProgress) {
    checkInProgress = true;
    return;
  }
  await new Promise<void>((resolve) => checkWaiters.push(resolve));
}

function releaseCheckSlot(): void {
  const next = checkWaiters.shift();
  if (next) next();
  else checkInProgress = false;
}

function errorText(reason: unknown): string {
  return reason instanceof Error ? reason.message : String(reason);
}

export function requestAutomaticBackupRefresh(): void {
  window.dispatchEvent(new Event(AUTOMATIC_BACKUP_REFRESH_EVENT));
}

export function startAutomaticBackupScheduler(
  run: () => Promise<AutomaticBackupRunResult> = runAutomaticBackup,
  publish?: (status: AutomaticBackupStatus) => void
): () => void {
  let active = true;
  let running = false;
  let pending = false;

  const check = async () => {
    if (!active) return;
    if (running) {
      pending = true;
      return;
    }

    running = true;
    await acquireCheckSlot();
    try {
      if (!active) return;
      let currentSettings: AutomaticBackupStatus["settings"] = null;
      let settingsError: string | null = null;

      try {
        currentSettings = await getAutomaticBackupSettings();
        if (active) publish?.({ settings: currentSettings, error: currentSettings.lastError });
      } catch (reason) {
        settingsError = errorText(reason);
        if (active) publish?.({ settings: null, error: settingsError });
      }

      if (!active) return;
      let result: AutomaticBackupRunResult | null = null;
      let runError: string | null = null;
      try {
        result = await run();
      } catch (reason) {
        runError = errorText(reason);
      }

      if (!active) return;
      try {
        currentSettings = await getAutomaticBackupSettings();
        settingsError = null;
      } catch (reason) {
        settingsError = errorText(reason);
      }

      if (!active) return;
      const error = result
        ? result.error ?? (currentSettings ? currentSettings.lastError : settingsError)
        : runError ?? currentSettings?.lastError ?? settingsError;
      publish?.({ settings: currentSettings, error });
    } finally {
      releaseCheckSlot();
      running = false;
      if (active && pending) {
        pending = false;
        void check();
      }
    }
  };

  const requestCheck = () => {
    if (running) pending = true;
    else void check();
  };
  const timer = window.setInterval(requestCheck, POLL_INTERVAL_MS);
  window.addEventListener(AUTOMATIC_BACKUP_REFRESH_EVENT, requestCheck);
  void check();

  return () => {
    active = false;
    pending = false;
    window.clearInterval(timer);
    window.removeEventListener(AUTOMATIC_BACKUP_REFRESH_EVENT, requestCheck);
  };
}
