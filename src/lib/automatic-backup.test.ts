import { afterEach, describe, expect, it, vi } from "vitest";
import { startAutomaticBackupScheduler } from "./automatic-backup";

const tauri = vi.hoisted(() => ({ getSettings: vi.fn() }));
vi.mock("./tauri", () => ({
  runAutomaticBackup: vi.fn(),
  getAutomaticBackupSettings: tauri.getSettings
}));

const settings = (lastError: string | null = null) => ({
  enabled: true,
  intervalMinutes: 60,
  retentionCount: 10,
  destinationDirectory: "C:\\Backups",
  lastBackupAt: null,
  lastError
});

describe("startAutomaticBackupScheduler", () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("checks once at startup and while the application remains open", async () => {
    vi.useFakeTimers();
    const run = vi.fn().mockResolvedValue({ backup: null, error: null });

    const stop = startAutomaticBackupScheduler(run);
    await vi.advanceTimersByTimeAsync(0);
    expect(run).toHaveBeenCalledTimes(1);

    await vi.advanceTimersByTimeAsync(60_000);
    expect(run).toHaveBeenCalledTimes(2);

    stop();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(run).toHaveBeenCalledTimes(2);
  });

  it("publishes a stored startup failure, then clears it after a successful check", async () => {
    tauri.getSettings.mockReset()
      .mockResolvedValueOnce(settings("disk full"))
      .mockResolvedValueOnce(settings(null));
    let finishRun!: (value: { backup: null; error: null }) => void;
    const run = vi.fn(() => new Promise<{ backup: null; error: null }>((resolve) => { finishRun = resolve; }));
    const updates = vi.fn();

    startAutomaticBackupScheduler(run, updates);
    await vi.waitFor(() => expect(updates).toHaveBeenCalled());
    expect(updates).toHaveBeenLastCalledWith({ settings: settings("disk full"), error: "disk full" });

    finishRun({ backup: null, error: null });
    await vi.waitFor(() => expect(updates).toHaveBeenLastCalledWith({ settings: settings(null), error: null }));
  });

  it("publishes returned and rejected backup errors", async () => {
    tauri.getSettings.mockReset().mockResolvedValue(settings(null));
    const returnedUpdates = vi.fn();
    startAutomaticBackupScheduler(vi.fn().mockResolvedValue({ backup: null, error: "destination unavailable" }), returnedUpdates);
    await vi.waitFor(() => expect(returnedUpdates).toHaveBeenLastCalledWith({ settings: settings(null), error: "destination unavailable" }));

    const rejectedUpdates = vi.fn();
    startAutomaticBackupScheduler(vi.fn().mockRejectedValue(new Error("IPC failed")), rejectedUpdates);
    await vi.waitFor(() => expect(rejectedUpdates).toHaveBeenLastCalledWith({ settings: settings(null), error: "IPC failed" }));
  });

  it("does not overlap checks, runs a queued refresh, and suppresses late callbacks after stop", async () => {
    vi.useFakeTimers();
    tauri.getSettings.mockResolvedValue(settings(null));
    let finishRun!: (value: { backup: null; error: null }) => void;
    const run = vi.fn(() => new Promise<{ backup: null; error: null }>((resolve) => { finishRun = resolve; }));
    const updates = vi.fn();
    const stop = startAutomaticBackupScheduler(run, updates);
    await vi.advanceTimersByTimeAsync(0);
    expect(run).toHaveBeenCalledTimes(1);

    window.dispatchEvent(new Event("ebi-kaikei:automatic-backup-refresh"));
    await vi.advanceTimersByTimeAsync(0);
    expect(run).toHaveBeenCalledTimes(1);

    const updateCountBeforeStop = updates.mock.calls.length;
    stop();
    finishRun({ backup: null, error: null });
    await vi.advanceTimersByTimeAsync(0);
    expect(updates).toHaveBeenCalledTimes(updateCountBeforeStop);
    expect(run).toHaveBeenCalledTimes(1);
  });
});
