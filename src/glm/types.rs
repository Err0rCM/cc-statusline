use serde::Deserialize;

/// GET /monitor/usage/quota/limit 响应
#[derive(Debug, Deserialize)]
pub struct QuotaLimitResponse {
    pub success: bool,
    pub msg: String,
    pub data: QuotaLimitData,
}

#[derive(Debug, Deserialize)]
pub struct QuotaLimitData {
    pub limits: Vec<QuotaLimitItem>,
}

/// 单项配额。TOKENS_LIMIT 仅回 percentage；TIME_LIMIT 才有 usage/currentValue
#[derive(Debug, Deserialize, Clone)]
pub struct QuotaLimitItem {
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub unit: Option<i32>,
    #[serde(default)]
    pub usage: Option<i64>,
    #[serde(rename = "currentValue", default)]
    pub current_value: Option<i64>,
    #[serde(default)]
    pub percentage: Option<i32>,
    #[serde(rename = "nextResetTime", default)]
    pub next_reset_time: Option<i64>,
}
