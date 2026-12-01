import { Link } from "lucide-react";
import { formatYen } from "../lib/money";
import type { JournalBookEntry, JournalBookLine, JournalEntryStatus } from "../types/reports";
import { useI18n } from "../i18n/context";
import "./JournalBookTable.css";

type JournalBookTableProps = {
  entries: JournalBookEntry[];
  showFullDates: boolean;
  showAccountCodes: boolean;
  fiscalYear: number;
  actionPending: boolean;
  onOpenEvidenceLink: (id: string) => void;
  onEdit: (entry: JournalBookEntry) => void;
  onDelete: (entry: JournalBookEntry) => void;
  onResumeDraft?: (id: string) => void;
  onPostDraft: (entry: JournalBookEntry) => void;
  onDeleteDraft: (entry: JournalBookEntry) => void;
};

type IconName = "draft" | "posted" | "reversed" | "edit" | "delete" | "post" | "info";

function JournalIcon({ name, label, className, decorative = false }: { name: IconName; label: string; className?: string; decorative?: boolean }) {
  return (
    <span
      aria-hidden={decorative ? true : undefined}
      aria-label={decorative ? undefined : label}
      className={className ? `journal-icon ${className}` : "journal-icon"}
      role={decorative ? undefined : "img"}
      title={decorative ? undefined : label}
    >
      <svg
        aria-hidden="true"
        fill="none"
        focusable="false"
        height="18"
        stroke="currentColor"
        strokeLinecap="round"
        strokeLinejoin="round"
        strokeWidth="1.8"
        viewBox="0 0 24 24"
        width="18"
      >
        {name === "draft" ? <>
          <path d="M7 3.75h7l4.25 4.25v12.25A.75.75 0 0 1 17.5 21h-10a.75.75 0 0 1-.75-.75v-15A1.5 1.5 0 0 1 8.25 3.75Z" />
          <path d="M14 4v4.5h4.5M9 13h6M9 16.5h6" />
        </> : null}
        {name === "posted" ? <>
          <circle cx="12" cy="12" r="9" />
          <path d="m8 12.25 2.6 2.6 5.65-5.7" />
        </> : null}
        {name === "reversed" ? <>
          <path d="M9 14 4.5 9.5 9 5" />
          <path d="M5 9.5h8a6 6 0 0 1 0 12h-2" />
        </> : null}
        {name === "edit" ? <>
          <path d="m14.5 5.5 4 4M4 20l4.1-.9L19 8.2a2.12 2.12 0 0 0-3-3L5.1 16.1 4 20Z" />
        </> : null}
        {name === "delete" ? <>
          <path d="M4 7h16M10 11v6M14 11v6M6.5 7l.8 13h9.4l.8-13M9 7V4h6v3" />
        </> : null}
        {name === "post" ? <>
          <circle cx="12" cy="12" r="9" />
          <path d="m8 12.25 2.6 2.6 5.65-5.7" />
        </> : null}
        {name === "info" ? <>
          <circle cx="12" cy="12" r="9" />
          <path d="M12 10.5v5M12 7.5h.01" />
        </> : null}
      </svg>
    </span>
  );
}

function SideLines({ lines, showAccountCodes }: { lines: JournalBookLine[]; showAccountCodes: boolean }) {
  return (
    <div className="book-side-lines">
      {lines.map((line) => (
        <div className="book-side-line" key={line.id}>
          <span className="book-side-account">
            {showAccountCodes ? <small>{line.accountCode}</small> : null}
            <span>{line.accountName}</span>
          </span>
          <strong>{formatYen(line.amountMinor)}</strong>
          {line.memo ? <em>{line.memo}</em> : null}
        </div>
      ))}
    </div>
  );
}

function StatusIcon({ status, decorative = false }: { status: JournalEntryStatus; decorative?: boolean }) {
  const { t } = useI18n();
  return <JournalIcon className={`journal-status-icon ${status}`} decorative={decorative} label={t(`reports.status.${status}`)} name={status} />;
}

export function JournalBookStatusLegend() {
  const { t } = useI18n();
  const statuses: JournalEntryStatus[] = ["draft", "posted", "reversed"];
  return (
    <div className="journal-status-legend" aria-label={t("journal_book.columns.status")}>
      {statuses.map((status) => (
        <span className={`journal-status-legend-item ${status}`} key={status}>
          <StatusIcon status={status} decorative />
          <span>{t(`reports.status.${status}`)}</span>
        </span>
      ))}
    </div>
  );
}

export function JournalBookTable({
  entries,
  showFullDates,
  showAccountCodes,
  fiscalYear,
  actionPending,
  onOpenEvidenceLink,
  onEdit,
  onDelete,
  onResumeDraft,
  onPostDraft,
  onDeleteDraft
}: JournalBookTableProps) {
  const { t } = useI18n();
  const yearStart = `${fiscalYear}-01-01`;
  const yearEnd = `${fiscalYear}-12-31`;

  return (
    <div className="table-scroll journal-book-table-scroll">
      <table className={`journal-book-table${showFullDates ? " is-full-date" : ""}`}>
        <colgroup>
          <col className={showFullDates ? "journal-column-date-full" : "journal-column-date"} />
          <col className="journal-column-description" />
          <col className="journal-column-debit" />
          <col className="journal-column-credit" />
          <col className="journal-column-status" />
          <col className="journal-column-actions" />
        </colgroup>
        <thead>
          <tr>
            <th scope="col">
              <span className="journal-date-heading">{t("journal_book.columns.date")}</span>
              <small>{showFullDates ? t("journal_book.date_full") : t("journal_book.date_year", { year: fiscalYear })}</small>
            </th>
            <th scope="col">{t("journal_book.columns.description")}</th>
            <th scope="col">{t("common.debit")}</th>
            <th scope="col">{t("common.credit")}</th>
            <th scope="col">{t("journal_book.columns.status")}</th>
            <th scope="col">{t("journal_book.columns.actions")}</th>
          </tr>
        </thead>
        <tbody>
          {entries.map((entry) => {
            const outsideFiscalYear = entry.transactionDate < yearStart || entry.transactionDate > yearEnd;
            const closingEntry = entry.sourceType === "fixed_asset_depreciation" || entry.sourceType === "inventory_adjustment";
            return (
              <tr key={entry.id}>
                <td className={`report-date${outsideFiscalYear ? " outside-fiscal-year" : ""}`}>
                  <time
                    aria-label={entry.transactionDate}
                    dateTime={entry.transactionDate}
                    title={entry.transactionDate}
                  >
                    {showFullDates ? entry.transactionDate : entry.transactionDate.slice(5).replace("-", "/")}
                  </time>
                </td>
                <td className="journal-description-cell">
                  <strong>{entry.description}</strong>
                  <small className="entry-reference">{entry.id.slice(0, 8)}</small>
                  {entry.evidenceLinks.length > 0 ? (
                    <div className="journal-evidence-links">
                      {entry.evidenceLinks.map((link) => {
                        const label = t("journal_book.actions.open_evidence_link", { title: link.title });
                        return (
                          <button key={link.id} type="button" aria-label={label} title={label} onClick={() => onOpenEvidenceLink(link.id)}>
                            <Link aria-hidden="true" size={18} />
                          </button>
                        );
                      })}
                    </div>
                  ) : null}
                </td>
                <td><SideLines lines={entry.lines.filter((line) => line.side === "debit")} showAccountCodes={showAccountCodes} /></td>
                <td><SideLines lines={entry.lines.filter((line) => line.side === "credit")} showAccountCodes={showAccountCodes} /></td>
                <td className="journal-status-cell"><StatusIcon status={entry.status} /></td>
                <td>
                  {entry.status === "posted" ? (
                    <div className="journal-row-actions">
                      {closingEntry ? (
                        <span
                          className="closing-entry-repost-note"
                          role="img"
                          aria-label={t("journal_book.actions.closing_repost")}
                          title={t("journal_book.actions.closing_repost")}
                          tabIndex={0}
                        >
                          <JournalIcon name="info" label={t("journal_book.actions.closing_repost")} decorative />
                          <span className="journal-closing-tooltip" role="tooltip">{t("journal_book.actions.closing_repost")}</span>
                        </span>
                      ) : (
                        <button type="button" aria-label={t("journal_book.actions.edit")} title={t("journal_book.actions.edit")} disabled={actionPending} onClick={() => onEdit(entry)}>
                          <JournalIcon name="edit" label={t("journal_book.actions.edit")} decorative />
                        </button>
                      )}
                      <button type="button" className="danger" aria-label={t("journal_book.actions.delete")} title={t("journal_book.actions.delete")} disabled={actionPending} onClick={() => onDelete(entry)}>
                        <JournalIcon name="delete" label={t("journal_book.actions.delete")} decorative />
                      </button>
                    </div>
                  ) : entry.status === "draft" ? (
                    <div className="journal-row-actions">
                      <button type="button" aria-label={t("journal_book.draft_resume")} title={t("journal_book.draft_resume")} disabled={actionPending || !onResumeDraft} onClick={() => onResumeDraft?.(entry.id)}>
                        <JournalIcon name="edit" label={t("journal_book.draft_resume")} decorative />
                      </button>
                      <button type="button" aria-label={t("journal_book.draft_post")} title={t("journal_book.draft_post")} disabled={actionPending} onClick={() => onPostDraft(entry)}>
                        <JournalIcon name="post" label={t("journal_book.draft_post")} decorative />
                      </button>
                      <button type="button" className="danger" aria-label={t("common.delete")} title={t("common.delete")} disabled={actionPending} onClick={() => onDeleteDraft(entry)}>
                        <JournalIcon name="delete" label={t("common.delete")} decorative />
                      </button>
                    </div>
                  ) : (
                    <span className="no-row-actions" aria-label={t("journal_book.actions.unavailable")}>—</span>
                  )}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
