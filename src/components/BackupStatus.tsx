import { useI18n } from "../i18n/context";
import type { DatabaseInfo, AutomaticBackupStatus } from "../types/settings";

export function DatabaseProfileBanner({ databaseInfo }: { databaseInfo: DatabaseInfo | null }) {
  const { t } = useI18n();
  const profile = databaseInfo?.testProfile?.trim();
  if (!profile || !databaseInfo) return null;

  return (
    <aside className="test-profile-banner" role="status" aria-label={t("app.test_profile.title")} data-testid="test-profile-banner">
      <strong>{t("app.test_profile.label", { name: profile })}</strong>
      <code>{databaseInfo.path}</code>
    </aside>
  );
}

export function BackupStatus({
  status,
  onOpenSettings
}: {
  status: AutomaticBackupStatus | null;
  onOpenSettings: () => void;
}) {
  const { locale, t } = useI18n();
  const settings = status?.settings;
  const lastSuccess = settings?.lastBackupAt
    ? new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: "short" }).format(new Date(settings.lastBackupAt))
    : null;

  return (
    <aside className="app-backup-status" aria-label={t("app.backup.title")}>
      <div className="app-backup-status-copy">
        <p role="status" aria-live="polite">
          {settings
            ? t(settings.enabled ? "app.backup.enabled" : "app.backup.disabled")
            : t("app.backup.checking")}
          {lastSuccess ? <span>{t("app.backup.last_success", { date: lastSuccess })}</span> : null}
        </p>
        {status?.error ? <p className="app-backup-status-error" role="alert">{t("app.backup.error", { error: status.error })}</p> : null}
      </div>
      <button className="secondary-button" type="button" onClick={onOpenSettings}>{t("app.backup.open_settings")}</button>
    </aside>
  );
}
