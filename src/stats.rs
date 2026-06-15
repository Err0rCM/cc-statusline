use serde::{Deserialize, Serialize};

/// 一次采集快照，整体序列化到缓存文件，跨 statusline 进程共享
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    /// 采集时刻，Unix 秒（用于 TTL 判断）
    pub fetched_at: i64,
    pub glm: GlmSnapshot,
}

/// 智谱套餐配额（来自 monitor/usage/quota/limit + model-usage）
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GlmSnapshot {
    /// 🔋 5h Token 配额（TOKENS_LIMIT, unit==3）
    pub token_5h: Option<Quota>,
    /// 📅 周限量（TOKENS_LIMIT, unit==6）
    pub weekly: Option<Quota>,
    /// 🔧 MCP 工具调用次数（TIME_LIMIT，月级）：used=currentValue, limit=usage
    pub mcp: Option<Quota>,
}

/// 单项配额。TOKENS_LIMIT 仅 percentage，TIME_LIMIT 才有 used/limit
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Quota {
    pub percentage: Option<u8>,
    pub used: Option<i64>,
    pub limit: Option<i64>,
    /// 重置时刻，Unix 秒
    pub reset_at: Option<i64>,
}
