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
const schedulerStops: Array<() => void> = [];

describe("startAutomaticBackupScheduler", () => {
  afterEach(() => {
    schedulerStops.splice(0).forEach((stop) => stop());
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("checks once at startup and while the application remains open", async () => {
    vi.useFakeTimers();
    const run = vi.fn().mockResolvedValue({ backup: null, error: null });

    const stop = startAutomaticBackupScheduler(run);
    schedulerStops.push(stop);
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

    schedulerStops.push(startAutomaticBackupScheduler(run, updates));
    await vi.waitFor(() => expect(updates).toHaveBeenCalled());
    expect(updates).toHaveBeenLastCalledWith({ settings: settings("disk full"), error: "disk full" });

    finishRun({ backup: null, error: null });
    await vi.waitFor(() => expect(updates).toHaveBeenLastCalledWith({ settings: settings(null), error: null }));
  });

  it("publishes returned and rejected backup errors", async () => {
    tauri.getSettings.mockReset().mockResolvedValue(settings(null));
    const returnedUpdates = vi.fn();
    schedulerStops.push(startAutomaticBackupScheduler(vi.fn().mockResolvedValue({ backup: null, error: "destination unavailable" }), returnedUpdates));
    await vi.waitFor(() => expect(returnedUpdates).toHaveBeenLastCalledWith({ settings: settings(null), error: "destination unavailable" }));

    const rejectedUpdates = vi.fn();
    schedulerStops.push(startAutomaticBackupScheduler(vi.fn().mockRejectedValue(new Error("IPC failed")), rejectedUpdates));
    await vi.waitFor(() => expect(rejectedUpdates).toHaveBeenLastCalledWith({ settings: settings(null), error: "IPC failed" }));
  });

  it("keeps a persisted failure for a no-op run and clears it after a real successful backup", async () => {
    let runCount = 0;
    tauri.getSettings.mockImplementation(() => Promise.resolve(settings(runCount >= 2 ? null : "disk full")));
    const run = vi.fn()
      .mockImplementationOnce(() => {
        runCount += 1;
        return Promise.resolve({ backup: null, error: null });
      })
      .mockImplementationOnce(() => {
        runCount += 1;
        return Promise.resolve({
          backup: { fileName: "backup.sqlite", createdAt: "2026-10-15T00:00:00Z", sizeBytes: 12 },
          error: null
        });
      });
    const updates = vi.fn();
    schedulerStops.push(startAutomaticBackupScheduler(run, updates));

    await vi.waitFor(() => expect(updates).toHaveBeenLastCalledWith({ settings: settings("disk full"), error: "disk full" }));
    window.dispatchEvent(new Event("ebi-kaikei:automatic-backup-refresh"));
    await vi.waitFor(() => expect(updates).toHaveBeenLastCalledWith({ settings: settings(null), error: null }));
    expect(run).toHaveBeenCalledTimes(2);
  });

  it("does not overlap checks, runs a queued refresh, and suppresses late callbacks after stop", async () => {
    vi.useFakeTimers();
    tauri.getSettings.mockResolvedValue(settings(null));
    let finishRun!: (value: { backup: null; error: null }) => void;
    const run = vi.fn(() => new Promise<{ backup: null; error: null }>((resolve) => { finishRun = resolve; }));
    const updates = vi.fn();
    const stop = startAutomaticBackupScheduler(run, updates);
    schedulerStops.push(stop);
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

  it("serializes backup checks across scheduler instances", async () => {
    tauri.getSettings.mockResolvedValue(settings(null));
    let finishFirst!: (value: { backup: null; error: null }) => void;
    let finishSecond!: (value: { backup: null; error: null }) => void;
    const firstRun = vi.fn(() => new Promise<{ backup: null; error: null }>((resolve) => { finishFirst = resolve; }));
    const secondRun = vi.fn(() => new Promise<{ backup: null; error: null }>((resolve) => { finishSecond = resolve; }));
    schedulerStops.push(startAutomaticBackupScheduler(firstRun));
    schedulerStops.push(startAutomaticBackupScheduler(secondRun));

    await vi.waitFor(() => expect(firstRun).toHaveBeenCalledTimes(1));
    expect(secondRun).not.toHaveBeenCalled();

    finishFirst({ backup: null, error: null });
    await vi.waitFor(() => expect(secondRun).toHaveBeenCalledTimes(1));
    finishSecond({ backup: null, error: null });
  });
});
