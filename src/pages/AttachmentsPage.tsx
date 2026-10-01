import { useEffect, useState } from "react";
import { ReportPagination } from "../components/ReportPagination";
import { useI18n } from "../i18n/context";
import { fiscalYearTranslationParams } from "../lib/fiscal-year";
import { selectAttachmentFile, addEvidenceLink, deleteAttachment, listAttachmentPage, listJournalBook, openEvidenceLink, revealAttachment } from "../lib/tauri";
import type { Attachment } from "../types/phase4";
import type { JournalBookEntry } from "../types/reports";


function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function fileSize(size: number): string {
  if (size < 1024) return `${size} B`;
  if (size < 1024 * 1024) return `${(size / 1024).toFixed(1)} KB`;
  return `${(size / (1024 * 1024)).toFixed(1)} MB`;
}

function urlHost(value: string | null): string {
  if (!value) return "";
  try { return new URL(value).hostname; } catch { return value; }
}

export function AttachmentsPage({ bookId, fiscalYear }: { bookId: string; fiscalYear: number }) {
  const { t } = useI18n();
  const [entries, setEntries] = useState<JournalBookEntry[]>([]);
  const [attachments, setAttachments] = useState<Attachment[]>([]);
  const [entryId, setEntryId] = useState("");
  const [entryLabel,setEntryLabel]=useState("");
  const [entryQuery,setEntryQuery]=useState("");
  const [entryOffset,setEntryOffset]=useState(0);
  const [entryTotal,setEntryTotal]=useState(0);
  const [entryLoadedRequest,setEntryLoadedRequest]=useState("");
  const [attachmentQuery,setAttachmentQuery]=useState("");
  const [attachmentOffset,setAttachmentOffset]=useState(0);
  const [attachmentTotal,setAttachmentTotal]=useState(0);
  const [reloadVersion,setReloadVersion]=useState(0);
  const [sourceType, setSourceType] = useState<"file" | "url">("file");
  const [linkTitle, setLinkTitle] = useState("");
  const [externalUrl, setExternalUrl] = useState("");
  const [retentionConfirmed, setRetentionConfirmed] = useState(false);
  const [attachmentLoadedRequest,setAttachmentLoadedRequest]=useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ kind: "success" | "error"; text: string } | null>(null);
  const entryRequest=JSON.stringify([bookId,fiscalYear,entryQuery,entryOffset,reloadVersion]);
  const attachmentRequest=JSON.stringify([bookId,fiscalYear,attachmentQuery,attachmentOffset,reloadVersion]);
  const entryLoading=entryLoadedRequest!==entryRequest;
  const loading=attachmentLoadedRequest!==attachmentRequest;

  function load() {setReloadVersion((value)=>value+1);}
  useEffect(()=>{
    let active=true;
    listJournalBook(bookId,{startDate:`${fiscalYear}-01-01`,endDate:`${fiscalYear}-12-31`,query:entryQuery.trim()||undefined,limit:100,offset:entryOffset})
      .then((journal)=>{if(!active)return;setEntries(journal.items);setEntryTotal(journal.total);setEntryId((current)=>current||journal.items[0]?.id||"");setEntryLabel((current)=>current||journal.items[0]?.description||"");})
      .catch((error)=>{if(active){setEntries([]);setMessage({kind:"error",text:errorText(error)});}})
      .finally(()=>{if(active)setEntryLoadedRequest(entryRequest);});
    return ()=>{active=false;};
  },[bookId,fiscalYear,entryQuery,entryOffset,reloadVersion,entryRequest]);
  useEffect(()=>{
    let active=true;
    listAttachmentPage(bookId,{startDate:`${fiscalYear}-01-01`,endDate:`${fiscalYear}-12-31`,query:attachmentQuery.trim()||undefined,limit:100,offset:attachmentOffset})
      .then((page)=>{if(!active)return;if(attachmentOffset>0&&page.items.length===0){setAttachmentOffset(page.total>0?Math.floor((page.total-1)/100)*100:0);return;}setAttachments(page.items);setAttachmentTotal(page.total);})
      .catch((error)=>{if(active)setMessage({kind:"error",text:errorText(error)});})
      .finally(()=>{if(active)setAttachmentLoadedRequest(attachmentRequest);});
    return ()=>{active=false;};
  },[bookId,fiscalYear,attachmentQuery,attachmentOffset,reloadVersion,attachmentRequest]);

  async function handleAdd(event: React.FormEvent) {
    event.preventDefault();
    if (!entryId) return;
    if (sourceType === "url" && (!externalUrl.trim().startsWith("https://") || !linkTitle.trim() || !retentionConfirmed)) {
      setMessage({ kind: "error", text: t("attachments.url_validation") });
      return;
    }
    setBusy(true);
    setMessage(null);
    try {
      if (sourceType === "file") {
        if (!await selectAttachmentFile(bookId, entryId)) return;
      } else {
        await addEvidenceLink(bookId, entryId, linkTitle, externalUrl);
      }
      load();
      setLinkTitle("");
      setExternalUrl("");
      setRetentionConfirmed(false);
      setMessage({ kind: "success", text: t(sourceType === "file" ? "attachments.uploaded" : "attachments.url_added") });
    } catch (error) {
      setMessage({ kind: "error", text: errorText(error) });
    } finally {
      setBusy(false);
    }
  }

  async function handleOpen(attachment: Attachment) {
    setMessage(null);
    try {
      if (attachment.sourceType === "url") {
        await openEvidenceLink(bookId, attachment.id);
      } else {
        await revealAttachment(bookId, attachment.id);
      }
    } catch (error) {
      setMessage({ kind: "error", text: errorText(error) });
    }
  }

  async function handleDelete(attachment: Attachment) {
    if (!window.confirm(t("attachments.confirm_delete", { name: attachment.originalName }))) return;
    setBusy(true);
    setMessage(null);
    try {
      await deleteAttachment(bookId, attachment.id);
      load();
      setMessage({ kind: "success", text: t("attachments.deleted") });
    } catch (error) {
      setMessage({ kind: "error", text: errorText(error) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="page attachments-page" aria-labelledby="attachments-title">
      <div className="page-heading compact-heading"><div><p className="kicker">{t("attachments.kicker")}</p><h1 id="attachments-title">{t("attachments.title")}</h1><p>{t("attachments.subtitle")}</p></div></div>
      {message ? <p className={`operation-message ${message.kind}`} role="status">{message.text}</p> : null}

      <section className="feature-card" aria-labelledby="attachment-upload-title">
        <div className="feature-card-heading"><div><h2 id="attachment-upload-title">{t("attachments.upload_title")}</h2><p>{t("attachments.formats")}</p></div></div>
        <div className="attachment-source-switch" role="tablist" aria-label={t("attachments.source_type")}><button type="button" role="tab" aria-selected={sourceType === "file"} className={sourceType === "file" ? "active" : ""} onClick={() => { setSourceType("file"); setMessage(null); }}>{t("attachments.file_source")}</button><button type="button" role="tab" aria-selected={sourceType === "url"} className={sourceType === "url" ? "active" : ""} onClick={() => { setSourceType("url"); setMessage(null); }}>{t("attachments.url_source")}</button></div>
        <label className="search-field"><span>{t("attachments.entry_search")}</span><input maxLength={100} value={entryQuery} onChange={(e)=>{setEntryQuery(e.target.value);setEntryOffset(0);}} /></label>
        <div aria-label={t("attachments.entry_pages")}><ReportPagination limit={100} offset={entryOffset} total={entryTotal} onPageChange={setEntryOffset} /></div>
        <form className={`attachment-form ${sourceType === "url" ? "url-form" : ""}`} onSubmit={handleAdd}>
          <label><span>{t("attachments.journal_entry")}</span><select required disabled={busy || entryLoading} value={entryId} onChange={(event)=>{setEntryId(event.target.value);setEntryLabel(entries.find((entry)=>entry.id===event.target.value)?.description??"");}}><option value="">{t("attachments.select_entry")}</option>{entryId && !entries.some((entry)=>entry.id===entryId)?<option value={entryId}>{entryLabel}</option>:null}{entries.map((entry) => <option key={entry.id} value={entry.id}>{entry.transactionDate} · {entry.description}</option>)}</select></label>
          {sourceType === "file" ? <p className="feature-note">{t("attachments.file_selection_note")}</p> : <><label><span>{t("attachments.url_title")}</span><input required maxLength={255} value={linkTitle} onChange={(event) => setLinkTitle(event.target.value)} placeholder={t("attachments.url_title_placeholder")} /></label><label className="evidence-url-field"><span>{t("attachments.url")}</span><input required type="url" maxLength={2048} value={externalUrl} onChange={(event) => setExternalUrl(event.target.value)} placeholder="https://" /></label><div className="external-evidence-notice"><strong>{t("attachments.legal_notice_title")}</strong><p>{t("attachments.legal_notice")}</p><label><input type="checkbox" checked={retentionConfirmed} onChange={(event) => setRetentionConfirmed(event.target.checked)} /> <span>{t("attachments.retention_confirmation")}</span></label></div></>}
          <button className="primary-button" type="submit" disabled={busy || entryLoading || !entryId || (sourceType === "url" && (!linkTitle.trim() || !externalUrl.trim() || !retentionConfirmed))}>{busy ? t("common.processing") : t(sourceType === "file" ? "attachments.upload" : "attachments.add_url")}</button>
        </form>
        {!loading && entries.length === 0 ? <p className="feature-note">{t("attachments.no_entries", fiscalYearTranslationParams(fiscalYear))}</p> : null}
      </section>

      <section className="feature-card" aria-labelledby="attachment-list-title">
        <div className="feature-card-heading"><div><h2 id="attachment-list-title">{t("attachments.list_title")}</h2><p>{t("attachments.storage_note")}</p></div><button className="secondary-button" type="button" disabled={loading} onClick={() => void load()}>{t("common.reload")}</button></div>
        <label className="search-field"><span>{t("attachments.evidence_search")}</span><input maxLength={100} value={attachmentQuery} onChange={(e)=>{setAttachmentQuery(e.target.value);setAttachmentOffset(0);}} /></label>
        {loading ? <p role="status">{t("common.loading")}</p> : <div className="table-scroll"><table className="data-table"><thead><tr><th>{t("attachments.file")}</th><th>{t("attachments.journal_entry")}</th><th>{t("attachments.size")}</th><th>{t("attachments.added_at")}</th><th>{t("common.actions")}</th></tr></thead><tbody>
          {attachments.length ? attachments.map((attachment) => <tr key={attachment.id}><td><strong>{attachment.originalName}</strong><small className="table-subtext">{attachment.sourceType === "url" ? `${t("attachments.external_url")} · ${urlHost(attachment.externalUrl)}` : attachment.mediaType}</small></td><td>{attachment.transactionDate}<small className="table-subtext">{attachment.entryDescription}</small></td><td>{attachment.sizeBytes == null ? "—" : fileSize(attachment.sizeBytes)}</td><td>{attachment.createdAt.slice(0, 10)}</td><td><div className="table-actions"><button className="table-action" type="button" onClick={() => void handleOpen(attachment)}>{t(attachment.sourceType === "url" ? "attachments.open_url" : "attachments.show_file")}</button><button className="table-action danger" type="button" disabled={busy} onClick={() => void handleDelete(attachment)}>{t("common.delete")}</button></div></td></tr>) : <tr><td colSpan={5} className="empty-cell">{t("attachments.empty")}</td></tr>}
        </tbody></table></div>}
        <div aria-label={t("attachments.evidence_pages")}><ReportPagination limit={100} offset={attachmentOffset} total={attachmentTotal} onPageChange={setAttachmentOffset} /></div>
      </section>
    </section>
  );
}
