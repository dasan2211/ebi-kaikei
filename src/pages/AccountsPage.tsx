import { useEffect, useState } from "react";
import { useI18n } from "../i18n/context";
import { listAccountsForManagement, saveAccount } from "../lib/tauri";
import type { Account, AccountType, NormalSide, SaveAccountRequest } from "../types/account";

export function AccountsPage({ bookId }: { bookId: string }) {
  const { t } = useI18n();
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<SaveAccountRequest | null>(null);
  const [saving, setSaving] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    listAccountsForManagement(bookId)
      .then((items) => active && setAccounts(items))
      .catch((reason: unknown) => active && setError(reason instanceof Error ? reason.message : String(reason)));
    return () => { active = false; };
  }, [bookId]);

  async function save(event: React.FormEvent) {
    event.preventDefault();
    if (!editing || saving) return;
    setSaving(true); setError(null); setMessage(null);
    try {
      await saveAccount(bookId, editing);
      setEditing(null); setMessage(t("accounts.saved"));
      setAccounts(await listAccountsForManagement(bookId));
    } catch (reason) { setError(reason instanceof Error ? reason.message : String(reason)); }
    finally { setSaving(false); }
  }
  const matching = accounts.filter((a) => `${a.code} ${a.name}`.toLocaleLowerCase().includes(query.trim().toLocaleLowerCase()));
  const systemAccount = Boolean(editing?.id && (editing.id.startsWith("account-") || editing.canEditStructure === false));

  return (
    <section className="page" aria-labelledby="accounts-title">
      <div className="page-heading">
        <div><p className="kicker">{t("accounts.kicker")}</p><h1 id="accounts-title">{t("accounts.title")}</h1><p>{t("accounts.subtitle")}</p></div>
        <button className="primary-button" type="button" disabled={saving} onClick={() => { setEditing({ code: "", name: "", accountType: "expense", normalSide: "debit", parentId: null, isActive: true }); setError(null); }}>＋ {t("accounts.add")}</button>
      </div>

      {editing ? <section className="feature-card" aria-label={t("accounts.edit")}><form className="compact-form" onSubmit={save}>
        <label><span>{t("accounts.columns.code")}</span><input required maxLength={32} disabled={saving || systemAccount} value={editing.code} onChange={(e) => setEditing({ ...editing, code: e.target.value })} /></label>
        <label><span>{t("accounts.columns.name")}</span><input autoFocus required maxLength={100} disabled={saving} value={editing.name} onChange={(e) => setEditing({ ...editing, name: e.target.value })} /></label>
        <label><span>{t("accounts.columns.type")}</span><select disabled={saving || systemAccount} value={editing.accountType} onChange={(e) => setEditing({ ...editing, accountType: e.target.value as AccountType })}>{(["asset", "liability", "equity", "revenue", "expense"] as const).map((kind) => <option key={kind} value={kind}>{t(`account_types.${kind}`)}</option>)}</select></label>
        <label><span>{t("accounts.columns.normal_side")}</span><select disabled={saving || systemAccount} value={editing.normalSide} onChange={(e) => setEditing({ ...editing, normalSide: e.target.value as NormalSide })}><option value="debit">{t("common.debit")}</option><option value="credit">{t("common.credit")}</option></select></label>
        <label><span>{t("accounts.parent")}</span><select disabled={saving || systemAccount} value={editing.parentId ?? ""} onChange={(e) => setEditing({ ...editing, parentId: e.target.value || null })}><option value="">{t("accounts.no_parent")}</option>{accounts.filter((a) => a.id !== editing.id).map((a) => <option key={a.id} value={a.id}>{a.code} {a.name}</option>)}</select></label>
        <label className="choice-field"><input type="checkbox" disabled={saving} checked={editing.isActive} onChange={(e) => setEditing({ ...editing, isActive: e.target.checked })} /> {t("accounts.status.active")}</label>
        <p className="feature-note">{t("accounts.edit_note")}</p>
        <div className="table-actions"><button className="secondary-button" type="button" disabled={saving} onClick={() => setEditing(null)}>{t("common.cancel")}</button><button className="primary-button" type="submit" disabled={saving}>{t(saving ? "common.processing" : "accounts.save")}</button></div>
      </form></section> : null}
      {message ? <p className="action-banner success" role="status">{message}</p> : null}
      <div className="table-card">
        <div className="table-toolbar">
          <label className="search-field"><span aria-hidden="true">⌕</span><span className="sr-only">{t("accounts.search_label")}</span><input value={query} maxLength={100} onChange={(e) => setQuery(e.target.value)} placeholder={t("accounts.search_placeholder")} /></label>
          <span className="row-count">{t("accounts.count", { count: matching.length })}</span>
        </div>
        {error ? <p className="error-banner" role="alert">{t("accounts.load_error", { error })}</p> : null}
        <div className="table-scroll">
          <table>
            <thead><tr><th>{t("accounts.columns.code")}</th><th>{t("accounts.columns.name")}</th><th>{t("accounts.columns.type")}</th><th>{t("accounts.columns.normal_side")}</th><th>{t("accounts.columns.status")}</th><th>{t("common.actions")}</th></tr></thead>
            <tbody>
              {matching.map((account) => (
                <tr key={account.id}>
                  <td className="account-code">{account.code}</td>
                  <td className="account-name">{account.name}</td>
                  <td>{t(`account_types.${account.accountType}`)}</td>
                  <td>{t(account.normalSide === "debit" ? "common.debit" : "common.credit")}</td>
                  <td><span className={account.isActive ? "state active-state" : "state"}>{t(account.isActive ? "accounts.status.active" : "accounts.status.inactive")}</span></td>
                  <td><button className="table-action" type="button" disabled={saving} onClick={() => { setEditing({ ...account }); setError(null); }}>{t("accounts.edit")}</button></td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>
    </section>
  );
}
