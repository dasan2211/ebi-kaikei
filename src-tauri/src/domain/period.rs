use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountingPeriod {
    pub book_id: String,
    pub fiscal_year: i32,
    pub is_closed: bool,
}
