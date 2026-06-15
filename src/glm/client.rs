use super::types::{QuotaLimitData, QuotaLimitItem, QuotaLimitResponse};
use crate::config::Config;
use crate::error::{AppError, Result};
use crate::stats::{GlmSnapshot, Quota};
use std::time::Duration;
use ureq::Agent;

const HTTP_TIMEOUT_SECS: u64 = 5;
const UNIT_TOKEN_5H: i32 = 3;
const UNIT_WEEKLY: i32 = 6;
const UNIT_MCP: i32 = 5;

pub fn fetch(cfg: &Config) -> Result<GlmSnapshot> {
    let agent = build_agent();
    let url = format!("{}/monitor/usage/quota/limit", cfg.glm_base_url);
    let limits = call_quota(&agent, &url, &cfg.glm_token)?;
    Ok(build_snapshot(limits))
}

fn build_agent() -> Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
        .build()
}

fn call_quota(agent: &Agent, url: &str, token: &str) -> Result<QuotaLimitData> {
    let resp = agent
        .get(url)
        .set("Authorization", &bearer(token))
        .call()
        .map_err(|e| AppError::Http(e.to_string()))?;
    if resp.status() != 200 {
        return Err(AppError::Api(format!("status {}", resp.status())));
    }
    let body: QuotaLimitResponse =
        resp.into_json().map_err(|e| AppError::Parse(e.to_string()))?;
    if !body.success {
        return Err(AppError::Api(body.msg));
    }
    Ok(body.data)
}

fn find<'a>(limits: &'a QuotaLimitData, kind: &str, unit: i32) -> Option<&'a QuotaLimitItem> {
    limits
        .limits
        .iter()
        .find(|it| it.kind.as_deref() == Some(kind) && it.unit == Some(unit))
}

fn build_snapshot(limits: QuotaLimitData) -> GlmSnapshot {
    GlmSnapshot {
        token_5h: find(&limits, "TOKENS_LIMIT", UNIT_TOKEN_5H).map(to_quota),
        weekly: find(&limits, "TOKENS_LIMIT", UNIT_WEEKLY).map(to_quota),
        mcp: find(&limits, "TIME_LIMIT", UNIT_MCP).map(to_quota),
    }
}

fn to_quota(it: &QuotaLimitItem) -> Quota {
    Quota {
        percentage: it.percentage.map(|p| p.clamp(0, 100) as u8),
        used: it.current_value,
        limit: it.usage,
        reset_at: it.next_reset_time.map(|ms| ms / 1000),
    }
}

fn bearer(token: &str) -> String {
    format!("Bearer {}", token)
}
