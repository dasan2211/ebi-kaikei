use crate::{
    domain::reports::{
        DashboardSummary, GeneralLedgerPage, GeneralLedgerRequest, GeneralLedgerRow,
        JournalBookEntry, JournalBookEvidenceLink, JournalBookLine, JournalBookPage, LedgerAccount,
        ReportPageRequest, TrialBalance, TrialBalanceRow, TrialBalanceTotals,
        ValidatedReportFilter,
    },
    error::{AppError, AppResult},
};
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::collections::HashMap;

fn journal_book_where(filter: &ValidatedReportFilter) -> String {
    let mut conditions = String::from("je.book_id = ?1");
    if filter.start_date.is_some() {
        conditions.push_str(" AND je.transaction_date >= ?2");
    }
    if filter.end_date.is_some() {
        conditions.push_str(" AND je.transaction_date <= ?3");
    }
    if filter.status.is_some() {
        conditions.push_str(" AND je.status = ?4");
    }
    conditions.push_str(JOURNAL_SEARCH_WHERE);
    conditions
}

const FINANCIAL_REPORT_WHERE: &str = "
    je.book_id = ?1
    AND (?2 IS NULL OR je.transaction_date >= ?2)
    AND (?3 IS NULL OR je.transaction_date <= ?3)
    AND (
        ((?4 IS NULL OR ?4 = 'posted') AND je.status IN ('posted', 'reversed'))
        OR (?4 IN ('draft', 'reversed') AND je.status = ?4)
    )";

const JOURNAL_SEARCH_WHERE: &str = "
    AND (?5 IS NULL OR je.description LIKE ?5 ESCAPE '\\'
        OR EXISTS (
            SELECT 1
            FROM journal_lines search_line
            INNER JOIN accounts search_account ON search_account.id = search_line.account_id
            WHERE search_line.entry_id = je.id
              AND (search_account.code LIKE ?5 ESCAPE '\\'
                OR COALESCE((SELECT display_names.name_override FROM book_accounts display_names WHERE display_names.book_id = ?1 AND display_names.account_id = search_account.id), search_account.name) LIKE ?5 ESCAPE '\\'
                OR COALESCE(search_line.memo, '') LIKE ?5 ESCAPE '\\')
        ))";

const LEDGER_SEARCH_WHERE: &str = "
    AND (?6 IS NULL OR je.description LIKE ?6 ESCAPE '\\'
        OR COALESCE(jl.memo, '') LIKE ?6 ESCAPE '\\'
        OR EXISTS (
            SELECT 1
            FROM journal_lines search_line
            INNER JOIN accounts search_account ON search_account.id = search_line.account_id
            WHERE search_line.entry_id = je.id
              AND (search_account.code LIKE ?6 ESCAPE '\\'
                OR COALESCE((SELECT display_names.name_override FROM book_accounts display_names WHERE display_names.book_id = ?1 AND display_names.account_id = search_account.id), search_account.name) LIKE ?6 ESCAPE '\\'
                OR COALESCE(search_line.memo, '') LIKE ?6 ESCAPE '\\')
        ))";

const TRIAL_BALANCE_CTE: &str = "
    WITH account_totals AS (
        SELECT a.id AS account_id, a.code AS account_code,
               COALESCE(ba.name_override, a.name) AS account_name,
               a.account_type,
               COALESCE(SUM(CASE
                   WHEN ?2 IS NOT NULL AND je.transaction_date < ?2
                   THEN CASE WHEN jl.side = 'debit' THEN jl.amount_minor ELSE -jl.amount_minor END
                   ELSE 0 END), 0) AS opening_signed,
               COALESCE(SUM(CASE
                   WHEN je.id IS NOT NULL
                    AND (?2 IS NULL OR je.transaction_date >= ?2)
                    AND (?3 IS NULL OR je.transaction_date <= ?3)
                    AND jl.side = 'debit' THEN jl.amount_minor ELSE 0 END), 0) AS period_debit,
               COALESCE(SUM(CASE
                   WHEN je.id IS NOT NULL
                    AND (?2 IS NULL OR je.transaction_date >= ?2)
                    AND (?3 IS NULL OR je.transaction_date <= ?3)
                    AND jl.side = 'credit' THEN jl.amount_minor ELSE 0 END), 0) AS period_credit
        FROM book_accounts ba
        INNER JOIN accounts a ON a.id = ba.account_id
        LEFT JOIN journal_lines jl ON jl.account_id = a.id
        LEFT JOIN journal_entries je ON je.id = jl.entry_id
            AND je.book_id = ?1
            AND (
                ((?4 IS NULL OR ?4 = 'posted') AND je.status IN ('posted', 'reversed'))
                OR (?4 IN ('draft', 'reversed') AND je.status = ?4)
            )
        WHERE ba.book_id = ?1
        GROUP BY a.id
    ), trial_rows AS (
        SELECT account_id, account_code, account_name, account_type,
               MAX(opening_signed, 0) AS opening_debit,
               MAX(-opening_signed, 0) AS opening_credit,
               period_debit,
               period_credit,
               MAX(opening_signed + period_debit - period_credit, 0) AS closing_debit,
               MAX(-(opening_signed + period_debit - period_credit), 0) AS closing_credit
        FROM account_totals
    ), visible_rows AS MATERIALIZED (
        SELECT * FROM trial_rows
        WHERE opening_debit != 0 OR opening_credit != 0
           OR period_debit != 0 OR period_credit != 0
           OR closing_debit != 0 OR closing_credit != 0
    )";

const TRIAL_BALANCE_SEARCH: &str = "
    (?5 IS NULL OR account_code LIKE ?5 ESCAPE '\\'
       OR account_name LIKE ?5 ESCAPE '\\'
       OR account_type LIKE ?5 ESCAPE '\\')";

pub fn get_dashboard_summary(
    connection: &Connection,
    book_id: &str,
    start_date: &str,
    end_date: &str,
) -> AppResult<DashboardSummary> {
    ReportPageRequest {
        start_date: Some(start_date.to_owned()),
        end_date: Some(end_date.to_owned()),
        status: None,
        query: None,
        limit: None,
        offset: None,
    }
    .validate()?;
    ensure_book_exists(connection, book_id)?;

    let (draft_count, last_posted_date, signed_difference): (i64, Option<String>, i64) = connection
        .query_row(
            "SELECT COUNT(DISTINCT CASE WHEN je.status = 'draft' THEN je.id END),
                    MAX(CASE WHEN je.status = 'posted' THEN je.transaction_date END),
                    COALESCE(SUM(CASE
                        WHEN je.status = 'posted' AND jl.side = 'debit' THEN jl.amount_minor
                        WHEN je.status = 'posted' AND jl.side = 'credit' THEN -jl.amount_minor
                        ELSE 0
                    END), 0)
             FROM journal_entries je
             LEFT JOIN journal_lines jl ON jl.entry_id = je.id
             WHERE je.book_id = ?1
               AND je.transaction_date >= ?2
               AND je.transaction_date <= ?3",
            params![book_id, start_date, end_date],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;

    Ok(DashboardSummary {
        draft_count,
        last_posted_date,
        difference_minor: signed_difference.checked_abs().unwrap_or(i64::MAX),
    })
}

pub fn list_journal_book(
    connection: &Connection,
    book_id: &str,
    request: &ReportPageRequest,
) -> AppResult<JournalBookPage> {
    let filter = request.validate()?;
    ensure_book_exists(connection, book_id)?;
    let conditions = journal_book_where(&filter);

    let total: i64 = connection.query_row(
        &format!("SELECT COUNT(*) FROM journal_entries je WHERE {conditions}"),
        params![
            book_id,
            filter.start_date.as_deref(),
            filter.end_date.as_deref(),
            filter.status.as_deref(),
            filter.query_pattern.as_deref()
        ],
        |row| row.get(0),
    )?;

    let mut items: Vec<JournalBookEntry> = Vec::new();
    visit_journal_book_lines(connection, book_id, &filter, &conditions, |row| {
        let id: String = row.get(0)?;
        if items.last().is_none_or(|entry| entry.id != id) {
            items.push(JournalBookEntry {
                id,
                transaction_date: row.get(1)?,
                description: row.get(2)?,
                status: row.get(3)?,
                source_type: row.get(4)?,
                lines: Vec::new(),
                evidence_links: Vec::new(),
            });
        }
        items
            .last_mut()
            .expect("entry was just inserted")
            .lines
            .push(JournalBookLine {
                id: row.get(5)?,
                line_number: row.get(6)?,
                account_id: row.get(7)?,
                account_code: row.get(8)?,
                account_name: row.get(9)?,
                side: row.get(10)?,
                amount_minor: row.get(11)?,
                memo: row.get(12)?,
                tax_code_id: row.get(13)?,
            });
        Ok(())
    })?;

    if !items.is_empty() {
        let entry_ids: Vec<&str> = items.iter().map(|entry| entry.id.as_str()).collect();
        let mut statement = connection.prepare(
            "SELECT link.entry_id, link.id, link.title
             FROM json_each(?2) page_entry
             JOIN evidence_links link ON link.entry_id = page_entry.value
             WHERE link.book_id = ?1
             ORDER BY link.created_at DESC, link.id DESC",
        )?;
        let links = statement.query_map(
            params![book_id, serde_json::json!(entry_ids).to_string()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    JournalBookEvidenceLink {
                        id: row.get(1)?,
                        title: row.get(2)?,
                    },
                ))
            },
        )?;
        let mut links_by_entry: HashMap<String, Vec<JournalBookEvidenceLink>> = HashMap::new();
        for link in links {
            let (entry_id, link) = link?;
            links_by_entry.entry(entry_id).or_default().push(link);
        }
        for entry in &mut items {
            entry.evidence_links = links_by_entry.remove(&entry.id).unwrap_or_default();
        }
    }

    Ok(JournalBookPage {
        items,
        total,
        limit: filter.limit,
        offset: filter.offset,
    })
}

fn visit_journal_book_lines(
    connection: &Connection,
    book_id: &str,
    filter: &ValidatedReportFilter,
    conditions: &str,
    mut visit: impl FnMut(&Row<'_>) -> AppResult<()>,
) -> AppResult<()> {
    let page_clause = if filter.limit >= 0 {
        "ORDER BY je.transaction_date DESC, je.created_at DESC, je.id DESC
         LIMIT ?6 OFFSET ?7"
    } else {
        ""
    };
    let sql = format!(
        "WITH selected_entries AS (
            SELECT je.id, je.transaction_date, je.description, je.status, je.source_type, je.created_at
            FROM journal_entries je
            WHERE {conditions}
            {page_clause}
        )
        SELECT se.id, se.transaction_date, se.description, se.status, se.source_type,
               jl.id, jl.line_number, jl.account_id, a.code, COALESCE(ba.name_override, a.name),
               jl.side, jl.amount_minor, jl.memo, jl.tax_code_id
        FROM selected_entries se
        INNER JOIN journal_lines jl ON jl.entry_id = se.id
        INNER JOIN accounts a ON a.id = jl.account_id
        LEFT JOIN book_accounts ba ON ba.book_id = ?1 AND ba.account_id = a.id
        ORDER BY se.transaction_date DESC, se.created_at DESC, se.id DESC, jl.line_number"
    );
    let mut statement = connection.prepare(&sql)?;
    let parameters = params![
        book_id,
        filter.start_date.as_deref(),
        filter.end_date.as_deref(),
        filter.status.as_deref(),
        filter.query_pattern.as_deref(),
        filter.limit,
        filter.offset
    ];
    let parameter_count = statement.parameter_count();
    let mut rows = statement.query(&parameters[..parameter_count])?;
    while let Some(row) = rows.next()? {
        visit(row)?;
    }
    Ok(())
}

pub(crate) fn visit_journal_book_csv_rows(
    connection: &Connection,
    book_id: &str,
    request: &ReportPageRequest,
    mut visit: impl FnMut(&[&str]) -> AppResult<()>,
) -> AppResult<()> {
    let mut filter = request.validate()?;
    ensure_book_exists(connection, book_id)?;
    filter.limit = -1;
    filter.offset = 0;
    let conditions = journal_book_where(&filter);
    visit_journal_book_lines(connection, book_id, &filter, &conditions, |row| {
        visit(&[
            &row.get::<_, String>(1)?,
            &row.get::<_, String>(0)?,
            &row.get::<_, String>(3)?,
            &row.get::<_, String>(2)?,
            &row.get::<_, i64>(6)?.to_string(),
            &row.get::<_, String>(10)?,
            &row.get::<_, String>(8)?,
            &row.get::<_, String>(9)?,
            &row.get::<_, i64>(11)?.to_string(),
            &row.get::<_, Option<String>>(12)?.unwrap_or_default(),
            &row.get::<_, Option<String>>(13)?.unwrap_or_default(),
        ])
    })
}

pub fn list_general_ledger(
    connection: &Connection,
    book_id: &str,
    request: &GeneralLedgerRequest,
) -> AppResult<GeneralLedgerPage> {
    let filter = request.validate()?;
    ensure_book_exists(connection, book_id)?;
    let account = find_ledger_account(connection, book_id, &request.account_id)?;

    let opening_balance_minor = ledger_opening_balance(connection, book_id, &account, &filter)?;

    let (total_debit_minor, total_credit_minor) =
        ledger_period_totals(connection, book_id, &request.account_id, &filter)?;
    let count_sql = format!(
        "SELECT COUNT(*)
         FROM journal_lines jl
         INNER JOIN journal_entries je ON je.id = jl.entry_id
         WHERE {FINANCIAL_REPORT_WHERE} AND jl.account_id = ?5 {LEDGER_SEARCH_WHERE}"
    );
    let total: i64 = connection.query_row(
        &count_sql,
        params![
            book_id,
            filter.start_date.as_deref(),
            filter.end_date.as_deref(),
            filter.status.as_deref(),
            request.account_id,
            filter.query_pattern.as_deref()
        ],
        |row| row.get(0),
    )?;
    let period_change = if account.normal_side == "debit" {
        total_debit_minor - total_credit_minor
    } else {
        total_credit_minor - total_debit_minor
    };
    let closing_balance_minor = opening_balance_minor + period_change;

    let mut items = Vec::new();
    visit_general_ledger_rows(
        connection,
        book_id,
        &account,
        &filter,
        opening_balance_minor,
        |row| {
            items.push(row);
            Ok(())
        },
    )?;

    Ok(GeneralLedgerPage {
        account,
        items,
        total,
        limit: filter.limit,
        offset: filter.offset,
        total_debit_minor,
        total_credit_minor,
        opening_balance_minor,
        closing_balance_minor,
    })
}

fn ledger_opening_balance(
    connection: &Connection,
    book_id: &str,
    account: &LedgerAccount,
    filter: &ValidatedReportFilter,
) -> AppResult<i64> {
    Ok(if let Some(start_date) = filter.start_date.as_deref() {
        connection.query_row(
            "SELECT COALESCE(SUM(CASE
                       WHEN ?5 = 'debit' AND jl.side = 'debit' THEN jl.amount_minor
                       WHEN ?5 = 'credit' AND jl.side = 'credit' THEN jl.amount_minor
                       ELSE -jl.amount_minor
                     END), 0)
             FROM journal_lines jl
             INNER JOIN journal_entries je ON je.id = jl.entry_id
             WHERE je.book_id = ?1 AND je.transaction_date < ?2
               AND (
                   ((?3 IS NULL OR ?3 = 'posted') AND je.status IN ('posted', 'reversed'))
                   OR (?3 IN ('draft', 'reversed') AND je.status = ?3)
               )
               AND jl.account_id = ?4",
            params![
                book_id,
                start_date,
                filter.status.as_deref(),
                account.id,
                account.normal_side
            ],
            |row| row.get(0),
        )?
    } else {
        0
    })
}

fn ledger_period_totals(
    connection: &Connection,
    book_id: &str,
    account_id: &str,
    filter: &ValidatedReportFilter,
) -> AppResult<(i64, i64)> {
    let summary_sql = format!(
        "SELECT COALESCE(SUM(CASE WHEN jl.side = 'debit' THEN jl.amount_minor ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN jl.side = 'credit' THEN jl.amount_minor ELSE 0 END), 0)
         FROM journal_lines jl
         INNER JOIN journal_entries je ON je.id = jl.entry_id
         WHERE {FINANCIAL_REPORT_WHERE} AND jl.account_id = ?5"
    );
    Ok(connection.query_row(
        &summary_sql,
        params![
            book_id,
            filter.start_date.as_deref(),
            filter.end_date.as_deref(),
            filter.status.as_deref(),
            account_id
        ],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

fn visit_general_ledger_rows(
    connection: &Connection,
    book_id: &str,
    account: &LedgerAccount,
    filter: &ValidatedReportFilter,
    opening_balance_minor: i64,
    mut visit: impl FnMut(GeneralLedgerRow) -> AppResult<()>,
) -> AppResult<()> {
    let rows_sql = format!(
        "WITH filtered_lines AS (
            SELECT jl.id AS line_id, je.id AS entry_id, je.transaction_date,
                   je.description, je.status, je.created_at, jl.line_number,
                   CASE WHEN jl.side = 'debit' THEN jl.amount_minor ELSE 0 END AS debit_amount_minor,
                   CASE WHEN jl.side = 'credit' THEN jl.amount_minor ELSE 0 END AS credit_amount_minor,
                   jl.memo,
                   CASE
                     WHEN ?7 = 'debit' AND jl.side = 'debit' THEN jl.amount_minor
                     WHEN ?7 = 'credit' AND jl.side = 'credit' THEN jl.amount_minor
                     ELSE -jl.amount_minor
                   END AS balance_change
            FROM journal_lines jl
            INNER JOIN journal_entries je ON je.id = jl.entry_id
            WHERE {FINANCIAL_REPORT_WHERE} AND jl.account_id = ?5
        ), balanced_lines AS (
            SELECT *, ?10 + SUM(balance_change) OVER (
                ORDER BY transaction_date, created_at, entry_id, line_number, line_id
                ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW
            ) AS balance_minor
            FROM filtered_lines
        )
        SELECT line_id, entry_id, transaction_date, description, status, line_number,
               debit_amount_minor, credit_amount_minor, balance_minor, memo
        FROM balanced_lines
        WHERE (?6 IS NULL OR description LIKE ?6 ESCAPE '\\'
          OR COALESCE(memo, '') LIKE ?6 ESCAPE '\\'
          OR EXISTS (
              SELECT 1 FROM journal_lines search_line
              INNER JOIN accounts search_account ON search_account.id = search_line.account_id
              WHERE search_line.entry_id = balanced_lines.entry_id
                AND (search_account.code LIKE ?6 ESCAPE '\\'
                  OR COALESCE((SELECT display_names.name_override FROM book_accounts display_names WHERE display_names.book_id = ?1 AND display_names.account_id = search_account.id), search_account.name) LIKE ?6 ESCAPE '\\'
                  OR COALESCE(search_line.memo, '') LIKE ?6 ESCAPE '\\')
          ))
        ORDER BY transaction_date, created_at, entry_id, line_number, line_id
        LIMIT ?8 OFFSET ?9"
    );
    let mut statement = connection.prepare(&rows_sql)?;
    let mut rows = statement.query(params![
        book_id,
        filter.start_date.as_deref(),
        filter.end_date.as_deref(),
        filter.status.as_deref(),
        account.id,
        filter.query_pattern.as_deref(),
        account.normal_side,
        filter.limit,
        filter.offset,
        opening_balance_minor
    ])?;
    while let Some(row) = rows.next()? {
        visit(GeneralLedgerRow {
            line_id: row.get(0)?,
            entry_id: row.get(1)?,
            transaction_date: row.get(2)?,
            description: row.get(3)?,
            status: row.get(4)?,
            line_number: row.get(5)?,
            debit_amount_minor: row.get(6)?,
            credit_amount_minor: row.get(7)?,
            balance_minor: row.get(8)?,
            memo: row.get(9)?,
        })?;
    }
    Ok(())
}

pub(crate) fn visit_general_ledger_csv_rows(
    connection: &Connection,
    book_id: &str,
    request: &GeneralLedgerRequest,
    visit: impl FnMut(GeneralLedgerRow) -> AppResult<()>,
) -> AppResult<()> {
    let mut filter = request.validate()?;
    ensure_book_exists(connection, book_id)?;
    let account = find_ledger_account(connection, book_id, &request.account_id)?;
    let opening_balance_minor = ledger_opening_balance(connection, book_id, &account, &filter)?;
    // Run the same integer-total validation as the ledger, once for the whole export.
    ledger_period_totals(connection, book_id, &account.id, &filter)?;
    filter.limit = -1;
    filter.offset = 0;
    visit_general_ledger_rows(
        connection,
        book_id,
        &account,
        &filter,
        opening_balance_minor,
        visit,
    )
}

pub fn get_trial_balance(
    connection: &Connection,
    book_id: &str,
    request: &ReportPageRequest,
) -> AppResult<TrialBalance> {
    let filter = request.validate()?;
    ensure_book_exists(connection, book_id)?;

    let mut items = Vec::new();
    let (totals, total) = visit_trial_balance_rows(connection, book_id, &filter, |row| {
        items.push(row);
        Ok(())
    })?;

    let difference_minor = [
        totals.opening_debit_minor - totals.opening_credit_minor,
        totals.period_debit_minor - totals.period_credit_minor,
        totals.closing_debit_minor - totals.closing_credit_minor,
    ]
    .into_iter()
    .map(|difference| difference.checked_abs().unwrap_or(i64::MAX))
    .max()
    .unwrap_or(0);

    Ok(TrialBalance {
        items,
        totals,
        total,
        limit: filter.limit,
        offset: filter.offset,
        difference_minor,
    })
}

pub(crate) fn visit_trial_balance_csv_rows(
    connection: &Connection,
    book_id: &str,
    request: &ReportPageRequest,
    visit: impl FnMut(TrialBalanceRow) -> AppResult<()>,
) -> AppResult<()> {
    let mut filter = request.validate()?;
    ensure_book_exists(connection, book_id)?;
    filter.limit = -1;
    filter.offset = 0;
    visit_trial_balance_rows(connection, book_id, &filter, visit)?;
    Ok(())
}

fn visit_trial_balance_rows(
    connection: &Connection,
    book_id: &str,
    filter: &ValidatedReportFilter,
    mut visit: impl FnMut(TrialBalanceRow) -> AppResult<()>,
) -> AppResult<(TrialBalanceTotals, i64)> {
    let sql = format!(
        "{TRIAL_BALANCE_CTE}, report_summary AS (
             SELECT COALESCE(SUM(opening_debit), 0),
                    COALESCE(SUM(opening_credit), 0),
                    COALESCE(SUM(period_debit), 0),
                    COALESCE(SUM(period_credit), 0),
                    COALESCE(SUM(closing_debit), 0),
                    COALESCE(SUM(closing_credit), 0),
                    COUNT(CASE WHEN {TRIAL_BALANCE_SEARCH} THEN 1 END)
             FROM visible_rows
         ), page_rows AS (
             SELECT * FROM visible_rows
             WHERE {TRIAL_BALANCE_SEARCH}
             ORDER BY account_code, account_id
             LIMIT ?6 OFFSET ?7
         )
         SELECT report_summary.*, page_rows.*
         FROM report_summary LEFT JOIN page_rows ON TRUE
         ORDER BY page_rows.account_code, page_rows.account_id"
    );
    let mut statement = connection.prepare(&sql)?;
    let mut rows = statement.query(params![
        book_id,
        filter.start_date.as_deref(),
        filter.end_date.as_deref(),
        filter.status.as_deref(),
        filter.query_pattern.as_deref(),
        filter.limit,
        filter.offset
    ])?;
    // The summary remains available even when the requested page has no rows.
    let first_row = rows.next()?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    let totals = TrialBalanceTotals {
        opening_debit_minor: first_row.get(0)?,
        opening_credit_minor: first_row.get(1)?,
        period_debit_minor: first_row.get(2)?,
        period_credit_minor: first_row.get(3)?,
        closing_debit_minor: first_row.get(4)?,
        closing_credit_minor: first_row.get(5)?,
    };
    let total = first_row.get(6)?;
    if !matches!(first_row.get_ref(7)?, rusqlite::types::ValueRef::Null) {
        visit(read_trial_balance_row(first_row, 7)?)?;
        while let Some(row) = rows.next()? {
            visit(read_trial_balance_row(row, 7)?)?;
        }
    }

    Ok((totals, total))
}

fn read_trial_balance_row(row: &Row<'_>, start: usize) -> rusqlite::Result<TrialBalanceRow> {
    Ok(TrialBalanceRow {
        account_id: row.get(start)?,
        account_code: row.get(start + 1)?,
        account_name: row.get(start + 2)?,
        account_type: row.get(start + 3)?,
        opening_debit_minor: row.get(start + 4)?,
        opening_credit_minor: row.get(start + 5)?,
        period_debit_minor: row.get(start + 6)?,
        period_credit_minor: row.get(start + 7)?,
        closing_debit_minor: row.get(start + 8)?,
        closing_credit_minor: row.get(start + 9)?,
    })
}

fn ensure_book_exists(connection: &Connection, book_id: &str) -> AppResult<()> {
    let exists: i64 = connection.query_row(
        "SELECT COUNT(*) FROM books WHERE id = ?1 AND is_active = 1",
        [book_id],
        |row| row.get(0),
    )?;
    if exists != 1 {
        return Err(AppError::Validation("選択した帳簿が見つかりません".into()));
    }
    Ok(())
}

fn find_ledger_account(
    connection: &Connection,
    book_id: &str,
    account_id: &str,
) -> AppResult<LedgerAccount> {
    connection
        .query_row(
            "SELECT a.id, a.code, COALESCE((SELECT display_names.name_override FROM book_accounts display_names WHERE display_names.book_id = ?1 AND display_names.account_id = a.id), a.name), a.normal_side
             FROM accounts a
             INNER JOIN book_accounts ba ON ba.account_id = a.id
             WHERE ba.book_id = ?1 AND a.id = ?2",
            [book_id, account_id],
            |row| {
                Ok(LedgerAccount {
                    id: row.get(0)?,
                    code: row.get(1)?,
                    name: row.get(2)?,
                    normal_side: row.get(3)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| AppError::Validation("選択した帳簿で使用できない勘定科目です".into()))
}
