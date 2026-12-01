import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { JournalBookStatusLegend, JournalBookTable } from "../components/JournalBookTable";
import { ReportFilters, type ReportFilterValue } from "../components/ReportFilters";
import { ReportExportButton } from "../components/ReportExportButton";
import { ReportPagination } from "../components/ReportPagination";
import { useI18n } from "../i18n/context";
import { formatYen, parseYenInput } from "../lib/money";
import { deleteDraftEntry, postJournalEntry, exportJournalBookCsv, listAccounts, listJournalBook, openEvidenceLink, reviseJournalEntry, reverseJournalEntry } from "../lib/tauri";
import type { Account } from "../types/account";
import type { JournalSide } from "../types/journal";
import type { JournalBookEntry, JournalBookPage as JournalBookPageData } from "../types/reports";

const PAGE_SIZE = 100;

type EditableLine = {
  accountId: string;
  side: JournalSide;
  amount: string;
  memo: string;
  taxCodeId: string | null;
};

type EditableEntry = {
  id: string;
  transactionDate: string;
  description: string;
  lines: EditableLine[];
};

function initialFilters(fiscalYear: number): ReportFilterValue {
  return { startDate: `${fiscalYear}-01-01`, endDate: `${fiscalYear}-12-31`, status: "", query: "" };
}

function toEditableEntry(entry: JournalBookEntry): EditableEntry {
  return {
    id: entry.id,
    transactionDate: entry.transactionDate,
    description: entry.description,
    lines: [...entry.lines]
      .sort((left, right) => left.lineNumber - right.lineNumber)
      .map((line) => ({
        accountId: line.accountId,
        side: line.side,
        amount: String(line.amountMinor),
        memo: line.memo ?? "",
        taxCodeId: line.taxCodeId ?? null
      }))
  };
}

function parseAmount(value: string): number {
  try { return parseYenInput(value); } catch { return 0; }
}

export function JournalBookPage({ bookId, fiscalYear, onResumeDraft }: { bookId: string; fiscalYear: number; onResumeDraft?: (id:string)=>void }) {
  const { locale, t } = useI18n();
  const [filters, setFilters] = useState(() => initialFilters(fiscalYear));
  const [settledQuery, setSettledQuery] = useState("");
  const settledQueryRef = useRef("");
  const [offset, setOffset] = useState(0);
  const [data, setData] = useState<JournalBookPageData | null>(null);
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [reloadVersion, setReloadVersion] = useState(0);
  const [editing, setEditing] = useState<EditableEntry | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<JournalBookEntry | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [evidenceError, setEvidenceError] = useState<string | null>(null);
  const [actionMessage, setActionMessage] = useState<string | null>(null);
  const [actionPending, setActionPending] = useState(false);
  const [showAccountCodes, setShowAccountCodes] = useState(false);

  const fiscalYearStart = `${fiscalYear}-01-01`;
  const fiscalYearEnd = `${fiscalYear}-12-31`;
  const isOutsideFiscalYear = (date: string) => date < fiscalYearStart || date > fiscalYearEnd;
  const searchPending = filters.query !== settledQuery;
  const visibleData = loading || error || searchPending ? null : data;
  const hasOutsideEntries = Boolean(visibleData?.items.some((entry) => isOutsideFiscalYear(entry.transactionDate)));
  const showFullDates = !filters.startDate || !filters.endDate
    || isOutsideFiscalYear(filters.startDate) || isOutsideFiscalYear(filters.endDate)
    || hasOutsideEntries === true;

  useEffect(() => {
    let active = true;
    listAccounts(bookId)
      .then((result) => { if (active) setAccounts(result); })
      .catch(() => { if (active) setAccounts([]); });
    return () => { active = false; };
  }, [bookId]);

  useEffect(() => {
    let active = true;
    listJournalBook(bookId, {
      startDate: filters.startDate || undefined,
      endDate: filters.endDate || undefined,
      status: filters.status || undefined,
      query: settledQuery.trim() || undefined,
      limit: PAGE_SIZE,
      offset
    })
      .then((result) => {
        if (active) {
          setData(result);
          setError(null);
        }
      })
      .catch((reason: unknown) => { if (active) setError(reason instanceof Error ? reason.message : String(reason)); })
      .finally(() => { if (active) setLoading(false); });
    return () => { active = false; };
  }, [bookId, filters.startDate, filters.endDate, filters.status, settledQuery, offset, reloadVersion]);

  const correctionTotals = useMemo(() => {
    if (!editing) return { debit: 0, credit: 0 };
    return editing.lines.reduce((totals, line) => {
      totals[line.side] += parseAmount(line.amount);
      return totals;
    }, { debit: 0, credit: 0 });
  }, [editing]);

  function handleFilterChange(value: ReportFilterValue) {
    setFilters(value);
    const requestCriteriaChanged = value.startDate !== filters.startDate
      || value.endDate !== filters.endDate
      || value.status !== filters.status;
    if (!requestCriteriaChanged) {
      if (value.query !== filters.query) setError(null);
      return;
    }

    setLoading(true);
    setError(null);
    setOffset(0);
    settledQueryRef.current = value.query;
    setSettledQuery(value.query);
  }

  function handleSearchSettled(query: string) {
    if (settledQueryRef.current === query) return;
    settledQueryRef.current = query;
    setSettledQuery(query);
    setLoading(true);
    setError(null);
    setOffset(0);
  }

  function handlePageChange(nextOffset: number) {
    setLoading(true);
    setError(null);
    setOffset(nextOffset);
  }

  function updateEditingLine(index: number, patch: Partial<EditableLine>) {
    setEditing((current) => current ? {
      ...current,
      lines: current.lines.map((line, lineIndex) => lineIndex === index ? { ...line, ...patch } : line)
    } : null);
  }

  function addEditingLine() {
    setEditing((current) => current ? {
      ...current,
      lines: [...current.lines, { accountId: accounts[0]?.id ?? "", side: "debit", amount: "", memo: "", taxCodeId: null }]
    } : null);
  }

  function removeEditingLine(index: number) {
    setEditing((current) => current && current.lines.length > 2 ? {
      ...current,
      lines: current.lines.filter((_, lineIndex) => lineIndex !== index)
    } : current);
  }

  async function saveCorrection() {
    if (!editing) return;
    const amounts = editing.lines.map((line) => parseAmount(line.amount));
    if (!editing.transactionDate || !editing.description.trim() || editing.lines.length < 2 || editing.lines.some((line, index) => !line.accountId || amounts[index] <= 0)) {
      setActionError(t("journal_book.edit.validation"));
      return;
    }
    if (correctionTotals.debit !== correctionTotals.credit) {
      setActionError(t("journal_book.edit.unbalanced", { amount: Math.abs(correctionTotals.debit - correctionTotals.credit) }));
      return;
    }

    setActionPending(true);
    setActionError(null);
    try {
      await reviseJournalEntry(bookId, editing.id, locale, {
        transactionDate: editing.transactionDate,
        description: editing.description.trim(),
        lines: editing.lines.map((line, index) => ({
          accountId: line.accountId,
          side: line.side,
          amountMinor: amounts[index],
          memo: line.memo.trim() || null,
          taxCodeId: line.taxCodeId
        }))
      });
      setEditing(null);
      setActionMessage(t("journal_book.edit.success"));
      setLoading(true);
      setReloadVersion((version) => version + 1);
    } catch (reason) {
      setActionError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setActionPending(false);
    }
  }

  async function confirmDelete() {
    if (!deleteTarget) return;
    setActionPending(true);
    setActionError(null);
    try {
      await reverseJournalEntry(bookId, deleteTarget.id, locale);
      setDeleteTarget(null);
      setActionMessage(t("journal_book.delete.success"));
      setLoading(true);
      setReloadVersion((version) => version + 1);
    } catch (reason) {
      setActionError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setActionPending(false);
    }
  }

  async function handleOpenEvidenceLink(id: string) {
    setEvidenceError(null);
    try {
      await openEvidenceLink(bookId, id);
    } catch (reason) {
      setEvidenceError(t("journal_book.open_evidence_link_error", { error: reason instanceof Error ? reason.message : String(reason) }));
    }
  }

  async function actOnDraft(entry:JournalBookEntry,remove:boolean) {
    if (actionPending || (remove && !window.confirm(t("journal_book.draft_delete_confirm")))) return;
    setActionPending(true);setActionError(null);setActionMessage(null);
    try {
      if (remove) {
        const result=await deleteDraftEntry(bookId,entry.id);
        setActionMessage(t("journal_book.draft_deleted")+(result.failedAttachmentFileCount?t("journal_book.draft_cleanup_warning"):""));
      } else {await postJournalEntry(bookId,entry.id);setActionMessage(t("journal.posted",{id:entry.id.slice(0,8)}));}
      setLoading(true);setReloadVersion((value)=>value+1);
    } catch(reason){setActionError(String(reason));}finally{setActionPending(false);}
  }

  return (
    <section className="page" aria-labelledby="journal-book-title">
      <div className="page-heading">
        <div><p className="kicker">{t("journal_book.kicker")}</p><h1 id="journal-book-title">{t("journal_book.title")}</h1><p>{t("journal_book.subtitle")}</p></div>
        <div className="report-heading-actions">
          <span className="report-count">{t("journal_book.count", { count: visibleData?.total ?? 0 })}</span>
          <ReportExportButton disabled={loading || searchPending || Boolean(error)} onExport={() => exportJournalBookCsv(bookId, {
            startDate: filters.startDate || undefined,
            endDate: filters.endDate || undefined,
            status: filters.status || undefined,
            query: filters.query.trim() || undefined
          })} />
        </div>
      </div>

      {actionMessage ? <p className="action-banner success" role="status">{actionMessage}</p> : null}
      {actionError && !editing && !deleteTarget ? <p className="error-banner" role="alert">{actionError}</p> : null}
      {evidenceError ? <p className="error-banner" role="alert">{evidenceError}</p> : null}

      <div className="table-card report-card">
        <div className="table-toolbar journal-book-toolbar">
          <div className="journal-book-filter-row">
            <ReportFilters value={filters} onChange={handleFilterChange} onSearchSettled={handleSearchSettled} />
            <button type="button" className="secondary-button" onClick={() => {
              const nextFilters = initialFilters(fiscalYear);
              handleFilterChange(nextFilters);
              handleSearchSettled(nextFilters.query);
            }}>{t("journal_book.reset_filters")}</button>
          </div>
          <div className="journal-book-display-options">
            <label className="journal-code-toggle">
              <input type="checkbox" checked={showAccountCodes} onChange={(event) => setShowAccountCodes(event.target.checked)} />
              <span>{t("journal_book.show_account_codes")}</span>
            </label>
            <JournalBookStatusLegend />
          </div>
        </div>
        {showFullDates ? (
          <div className="journal-book-year-warning" role="alert">
            <p><strong>{t("journal_book.outside_fiscal_year_title")}</strong><span>{t("journal_book.outside_fiscal_year", { year: fiscalYear })}</span></p>
            <button type="button" className="secondary-button" onClick={() => handleFilterChange({ ...filters, startDate: fiscalYearStart, endDate: fiscalYearEnd })}>{t("journal_book.reset_fiscal_year")}</button>
          </div>
        ) : null}
        {error && !searchPending ? <p className="error-banner" role="alert">{t("journal_book.load_error", { error })}</p> : null}
        {loading || searchPending ? <p className="report-message" role="status">{t("reports.loading")}</p> : null}
        {!loading && !error && visibleData?.items.length === 0 ? <p className="report-message">{t("journal_book.empty")}</p> : null}
        {!loading && !error && visibleData && visibleData.items.length > 0 ? (
          <JournalBookTable
            entries={visibleData.items}
            fiscalYear={fiscalYear}
            showFullDates={showFullDates}
            showAccountCodes={showAccountCodes}
            actionPending={actionPending}
            onOpenEvidenceLink={(id) => void handleOpenEvidenceLink(id)}
            onEdit={(entry) => { setActionError(null); setActionMessage(null); setEditing(toEditableEntry(entry)); }}
            onDelete={(entry) => { setActionError(null); setActionMessage(null); setDeleteTarget(entry); }}
            onResumeDraft={onResumeDraft}
            onPostDraft={(entry) => void actOnDraft(entry, false)}
            onDeleteDraft={(entry) => void actOnDraft(entry, true)}
          />
        ) : null}
        {visibleData ? <ReportPagination limit={visibleData.limit} offset={visibleData.offset} total={visibleData.total} onPageChange={handlePageChange} /> : null}
      </div>

      {editing ? createPortal((
        <div className="modal-backdrop" role="presentation">
          <div className="correction-dialog" role="dialog" aria-modal="true" aria-labelledby="correction-dialog-title" onKeyDown={(event) => { if (event.key === "Escape" && !actionPending) setEditing(null); }}>
            <div className="correction-dialog-heading">
              <div><p className="kicker">{t("journal_book.edit.kicker")}</p><h2 id="correction-dialog-title">{t("journal_book.edit.title")}</h2></div>
              <button type="button" className="dialog-close" aria-label={t("common.close")} disabled={actionPending} onClick={() => setEditing(null)}>×</button>
            </div>
            <p className="correction-notice">{t("journal_book.edit.notice")}</p>
            <div className="correction-header-fields">
              <label><span>{t("journal_book.edit.date")}</span><input type="date" value={editing.transactionDate} onChange={(event) => setEditing({ ...editing, transactionDate: event.target.value })} /></label>
              <label><span>{t("journal_book.edit.description")}</span><input value={editing.description} onChange={(event) => setEditing({ ...editing, description: event.target.value })} /></label>
            </div>
            <div className="correction-lines" aria-label={t("journal_book.edit.lines")}>
              {editing.lines.map((line, index) => (
                <div className="correction-line" key={index}>
                  <span className="correction-line-number">{index + 1}</span>
                  <select aria-label={t("journal_book.edit.account", { line: index + 1 })} value={line.accountId} onChange={(event) => updateEditingLine(index, { accountId: event.target.value })}>
                    <option value="">{t("journal_book.edit.select_account")}</option>
                    {accounts.map((account) => <option key={account.id} value={account.id}>{account.code} {account.name}</option>)}
                  </select>
                  <select aria-label={t("journal_book.edit.side", { line: index + 1 })} value={line.side} onChange={(event) => updateEditingLine(index, { side: event.target.value as JournalSide })}>
                    <option value="debit">{t("common.debit")}</option><option value="credit">{t("common.credit")}</option>
                  </select>
                  <input aria-label={t("journal_book.edit.amount", { line: index + 1 })} inputMode="numeric" value={line.amount} onChange={(event) => updateEditingLine(index, { amount: event.target.value })} />
                  <input aria-label={t("journal_book.edit.memo", { line: index + 1 })} value={line.memo} onChange={(event) => updateEditingLine(index, { memo: event.target.value })} />
                  <button type="button" className="remove-correction-line" aria-label={t("journal_book.edit.remove_line", { line: index + 1 })} disabled={editing.lines.length <= 2} onClick={() => removeEditingLine(index)}>×</button>
                </div>
              ))}
            </div>
            <div className="correction-balance">
              <span>{t("common.debit")} <strong>{formatYen(correctionTotals.debit)}</strong></span>
              <span>{t("common.credit")} <strong>{formatYen(correctionTotals.credit)}</strong></span>
              <span className={correctionTotals.debit === correctionTotals.credit ? "balanced" : "unbalanced"}>{t("journal_book.edit.difference", { amount: Math.abs(correctionTotals.debit - correctionTotals.credit) })}</span>
            </div>
            <button type="button" className="add-correction-line" onClick={addEditingLine}>＋ {t("journal_book.edit.add_line")}</button>
            {actionError ? <p className="dialog-error" role="alert">{actionError}</p> : null}
            <div className="correction-dialog-actions">
              <button type="button" className="secondary-button" disabled={actionPending} onClick={() => setEditing(null)}>{t("common.cancel")}</button>
              <button type="button" className="primary-button" disabled={actionPending || correctionTotals.debit !== correctionTotals.credit} onClick={saveCorrection}>{actionPending ? t("journal_book.edit.saving") : t("journal_book.edit.save")}</button>
            </div>
          </div>
        </div>
      ), document.body) : null}

      {deleteTarget ? createPortal((
        <div className="modal-backdrop" role="presentation">
          <div className="delete-dialog" role="alertdialog" aria-modal="true" aria-labelledby="delete-dialog-title" aria-describedby="delete-dialog-description">
            {deleteTarget.sourceType === "correction_reversal" ? <>
              <span className="delete-dialog-mark" aria-hidden="true">!</span>
              <h2 id="delete-dialog-title">{t("journal_book.reversal_warning.title")}</h2>
              <p id="delete-dialog-description">{t("journal_book.reversal_warning.description", { description: deleteTarget.description })}</p>
              <p className="correction-notice">{t("journal_book.reversal_warning.notice")}</p>
              <div className="correction-dialog-actions">
                <button type="button" className="primary-button" onClick={() => setDeleteTarget(null)}>{t("common.close")}</button>
              </div>
            </> : <>
              <span className="delete-dialog-mark" aria-hidden="true">↺</span>
              <h2 id="delete-dialog-title">{t("journal_book.delete.title")}</h2>
              <p id="delete-dialog-description">{t("journal_book.delete.description", { description: deleteTarget.description })}</p>
              <p className="correction-notice">{t("journal_book.delete.notice")}</p>
              {actionError ? <p className="dialog-error" role="alert">{actionError}</p> : null}
              <div className="correction-dialog-actions">
                <button type="button" className="secondary-button" disabled={actionPending} onClick={() => setDeleteTarget(null)}>{t("common.cancel")}</button>
                <button type="button" className="danger-button" disabled={actionPending} onClick={confirmDelete}>{actionPending ? t("journal_book.delete.deleting") : t("journal_book.delete.confirm")}</button>
              </div>
            </>}
          </div>
        </div>
      ), document.body) : null}
    </section>
  );
}
