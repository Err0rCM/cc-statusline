use crate::config::Config;
use crate::error::{AppError, Result};
use crate::stats::Snapshot;
use std::path::Path;

const CACHE_FILE: &str = "stats.json";

pub fn save(cfg: &Config, snap: &Snapshot) -> Result<()> {
    let dir = &cfg.cache_dir;
    std::fs::create_dir_all(dir)?;
    let json = serde_json::to_string(snap).map_err(|e| AppError::Parse(e.to_string()))?;
    // 原子写：先写 .tmp 再 rename，避免并发读到半截 JSON
    let tmp = dir.join(format!("{}.tmp", CACHE_FILE));
    let final_path = dir.join(CACHE_FILE);
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, &final_path)?;
    Ok(())
}

/// 读缓存（不管新旧），返回 Option<Snapshot>。fresh 判断由调用方做，避免双读
pub fn load(dir: &Path) -> Result<Option<Snapshot>> {
    let data = match std::fs::read_to_string(dir.join(CACHE_FILE)) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(AppError::Io(e)),
    };
    let snap: Snapshot = serde_json::from_str(&data).map_err(|e| AppError::Parse(e.to_string()))?;
    Ok(Some(snap))
}
