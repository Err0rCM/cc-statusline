use crate::config::Config;
use crate::error::Result;
use crate::stats::Snapshot;
use crate::time_fmt::now_sec;

/// 采集 GLM 配额快照
pub fn fetch(cfg: &Config) -> Result<Snapshot> {
    let glm = crate::glm::client::fetch(cfg)?;
    Ok(Snapshot {
        fetched_at: now_sec(),
        glm,
    })
}
