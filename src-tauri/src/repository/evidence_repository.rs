use crate::{
    domain::{phase4::Attachment, reports::ReportPageRequest},
    error::AppResult,
};
use rusqlite::{params, Connection};
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidencePage {
    pub items: Vec<Attachment>,
    pub total: i64,
    pub limit: i64,
    pub offset: i64,
}

const QUERY:&str="WITH evidence AS (
 SELECT att.id,att.entry_id,je.transaction_date,je.description AS entry_description,je.status,'file' AS source_type,att.original_name,att.media_type,att.size_bytes,NULL AS external_url,att.created_at FROM attachments att JOIN journal_entries je ON je.id=att.entry_id WHERE att.book_id=?1 AND je.book_id=?1
 UNION ALL
 SELECT link.id,link.entry_id,je.transaction_date,je.description,je.status,'url',link.title,NULL,NULL,link.external_url,link.created_at FROM evidence_links link JOIN journal_entries je ON je.id=link.entry_id WHERE link.book_id=?1 AND je.book_id=?1
), filtered AS (SELECT * FROM evidence WHERE (?2 IS NULL OR transaction_date>=?2) AND (?3 IS NULL OR transaction_date<=?3) AND (?4 IS NULL OR status=?4) AND (?5 IS NULL OR original_name LIKE ?5 ESCAPE '\\' OR entry_description LIKE ?5 ESCAPE '\\' OR external_url LIKE ?5 ESCAPE '\\')) ";

pub fn list_page(
    connection: &Connection,
    book_id: &str,
    request: &ReportPageRequest,
) -> AppResult<EvidencePage> {
    let f = request.validate()?;
    let total = connection.query_row(
        &format!("{QUERY}SELECT COUNT(*) FROM filtered"),
        params![book_id, f.start_date, f.end_date, f.status, f.query_pattern],
        |r| r.get(0),
    )?;
    let mut statement=connection.prepare(&format!("{QUERY}SELECT id,entry_id,transaction_date,entry_description,source_type,original_name,media_type,size_bytes,external_url,created_at FROM filtered ORDER BY created_at DESC,id DESC LIMIT ?6 OFFSET ?7"))?;
    let items = statement
        .query_map(
            params![
                book_id,
                f.start_date,
                f.end_date,
                f.status,
                f.query_pattern,
                f.limit,
                f.offset
            ],
            |r| {
                Ok(Attachment {
                    id: r.get(0)?,
                    entry_id: r.get(1)?,
                    transaction_date: r.get(2)?,
                    entry_description: r.get(3)?,
                    source_type: r.get(4)?,
                    original_name: r.get(5)?,
                    media_type: r.get(6)?,
                    size_bytes: r.get(7)?,
                    external_url: r.get(8)?,
                    created_at: r.get(9)?,
                })
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(EvidencePage {
        items,
        total,
        limit: f.limit,
        offset: f.offset,
    })
}
