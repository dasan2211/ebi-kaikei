use crate::{
    domain::account::{Account, AccountType, NormalSide, SaveAccountRequest},
    error::{AppError, AppResult},
};
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

pub fn list_active(connection: &Connection, book_id: &str) -> AppResult<Vec<Account>> {
    list(connection, book_id, true)
}

pub fn list_for_management(connection: &Connection, book_id: &str) -> AppResult<Vec<Account>> {
    list(connection, book_id, false)
}

fn list(connection: &Connection, book_id: &str, active_only: bool) -> AppResult<Vec<Account>> {
    let mut statement = connection.prepare(
        "SELECT a.id, a.code, COALESCE(ba.name_override,a.name), a.account_type, a.normal_side, a.parent_id, (a.is_active AND ba.is_active),
         (a.id NOT LIKE 'account-%' AND (SELECT COUNT(*) FROM book_accounts WHERE account_id=a.id)=1
          AND NOT EXISTS(SELECT 1 FROM journal_lines WHERE account_id=a.id)
          AND NOT EXISTS(SELECT 1 FROM journal_template_lines WHERE account_id=a.id)
          AND NOT EXISTS(SELECT 1 FROM fixed_assets WHERE asset_account_id=a.id))
         FROM accounts a
         INNER JOIN book_accounts ba ON ba.account_id = a.id
         WHERE ba.book_id = ?1 AND (?2=0 OR (a.is_active = 1 AND ba.is_active = 1))
         ORDER BY a.code",
    )?;
    let rows = statement.query_map(params![book_id, active_only], |row| {
        let account_type: String = row.get(3)?;
        let normal_side: String = row.get(4)?;
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            account_type,
            normal_side,
            row.get(5)?,
            row.get::<_, i64>(6)?,
            row.get::<_, bool>(7)?,
        ))
    })?;
    rows.map(|row| {
        let (id, code, name, account_type, normal_side, parent_id, is_active, can_edit_structure) =
            row?;
        Ok(Account {
            id,
            code,
            name,
            account_type: AccountType::parse(&account_type)
                .ok_or_else(|| AppError::Validation("不明な勘定科目区分です".into()))?,
            normal_side: NormalSide::parse(&normal_side)
                .ok_or_else(|| AppError::Validation("不明な通常残高です".into()))?,
            parent_id,
            is_active: is_active == 1,
            can_edit_structure,
        })
    })
    .collect()
}

pub fn save(
    connection: &mut Connection,
    book_id: &str,
    request: &SaveAccountRequest,
) -> AppResult<String> {
    let code = request.code.trim();
    let name = request.name.trim();
    if code.is_empty()
        || code.chars().count() > 32
        || code.chars().any(char::is_control)
        || name.is_empty()
        || name.chars().count() > 100
        || name.chars().any(char::is_control)
    {
        return Err(AppError::Validation(
            "科目コードは1〜32文字、科目名は1〜100文字で入力してください".into(),
        ));
    }
    let tx = connection.transaction()?;
    if tx.query_row(
        "SELECT COUNT(*) FROM books WHERE id=?1 AND is_active=1",
        [book_id],
        |r| r.get::<_, i64>(0),
    )? != 1
    {
        return Err(AppError::Validation("帳簿が存在しません".into()));
    }
    let id = request
        .id
        .clone()
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    if let Some(parent) = &request.parent_id {
        if parent == &id
            || tx.query_row(
                "SELECT COUNT(*) FROM book_accounts WHERE book_id=?1 AND account_id=?2",
                params![book_id, parent],
                |r| r.get::<_, i64>(0),
            )? != 1
        {
            return Err(AppError::Validation(
                "親科目は同じ帳簿の別科目を指定してください".into(),
            ));
        }
        let cycle:i64=tx.query_row("WITH RECURSIVE ancestors(id,parent_id) AS (SELECT id,parent_id FROM accounts WHERE id=?1 UNION SELECT a.id,a.parent_id FROM accounts a JOIN ancestors p ON a.id=p.parent_id) SELECT COUNT(*) FROM ancestors WHERE id=?2",params![parent,id],|r|r.get(0))?;
        if cycle > 0 {
            return Err(AppError::Validation(
                "親科目を循環させることはできません".into(),
            ));
        }
    }
    if request.id.is_some() {
        let existing:Option<(String,String,String,Option<String>)>=tx.query_row("SELECT a.code,a.account_type,a.normal_side,a.parent_id FROM accounts a JOIN book_accounts ba ON ba.account_id=a.id WHERE ba.book_id=?1 AND a.id=?2",params![book_id,id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
        let existing =
            existing.ok_or_else(|| AppError::Validation("この帳簿に科目が存在しません".into()))?;
        let protected:i64=tx.query_row("SELECT (SELECT COUNT(*) FROM book_accounts WHERE account_id=?1)>1 OR EXISTS(SELECT 1 FROM journal_lines WHERE account_id=?1) OR EXISTS(SELECT 1 FROM journal_template_lines WHERE account_id=?1) OR EXISTS(SELECT 1 FROM fixed_assets WHERE asset_account_id=?1)",[&id],|r|r.get(0))?;
        let changes_structure = existing.0 != code
            || existing.1 != request.account_type.as_str()
            || existing.2 != request.normal_side.as_str()
            || existing.3 != request.parent_id;
        if (protected != 0 || id.starts_with("account-")) && changes_structure {
            return Err(AppError::Validation(
                "共通科目・使用済み科目のコード、区分、通常残高、親科目は変更できません".into(),
            ));
        }
        if changes_structure {
            tx.execute("UPDATE accounts SET code=?1,account_type=?2,normal_side=?3,parent_id=?4,updated_at=CURRENT_TIMESTAMP WHERE id=?5",params![code,request.account_type.as_str(),request.normal_side.as_str(),request.parent_id,id])?;
        }
        if request.is_active
            && !tx.query_row("SELECT is_active FROM accounts WHERE id=?1", [&id], |row| {
                row.get::<_, bool>(0)
            })?
        {
            // Legacy databases disabled shared accounts globally. Preserve the effective
            // state of every other book when moving activation to the book-level flag.
            tx.execute(
                "UPDATE book_accounts SET is_active=0 WHERE account_id=?1",
                [&id],
            )?;
            tx.execute(
                "UPDATE accounts SET is_active=1,updated_at=CURRENT_TIMESTAMP WHERE id=?1",
                [&id],
            )?;
        }
        tx.execute("UPDATE book_accounts SET name_override=?1,is_active=?2 WHERE book_id=?3 AND account_id=?4",params![name,request.is_active,book_id,id])?;
    } else {
        tx.execute("INSERT INTO accounts(id,code,name,account_type,normal_side,parent_id,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP)",params![id,code,name,request.account_type.as_str(),request.normal_side.as_str(),request.parent_id])?;
        tx.execute("INSERT INTO book_accounts(book_id,account_id,is_active,created_at) VALUES(?1,?2,?3,CURRENT_TIMESTAMP)",params![book_id,id,request.is_active])?;
    }
    tx.commit()?;
    Ok(id)
}
