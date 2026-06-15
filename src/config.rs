use crate::error::{AppError, Result};
use std::path::PathBuf;

const DEFAULT_TTL_SECS: u64 = 120;
const CN_OFFSET_HOURS: i32 = 8;

/// 全局配置，来自环境变量（env 文件可预加载，shell export 优先）
pub struct Config {
    pub glm_token: String,
    pub glm_base_url: String,
    pub cache_dir: PathBuf,
    pub cache_ttl: u64,
    /// 段分隔符，默认 " | "；powerline 可设 " ❯ " 或 " "
    pub sep: String,
    /// 🔧 MCP 工具调用上限覆盖：设则优先于智谱 API 返回的 usage（API 不返回或需自定义时用）
    pub mcp_limit: Option<i64>,
}

impl Config {
    pub fn load() -> Result<Self> {
        load_env_file()?;

        let glm_token = env_opt("CCSL_GLM_TOKEN")
            .ok_or_else(|| AppError::MissingEnv("CCSL_GLM_TOKEN".into()))?;

        let glm_base_raw = env_opt("CCSL_GLM_BASE_URL")
            .unwrap_or_else(|| "https://open.bigmodel.cn/api".to_string());

        Ok(Self {
            glm_token,
            glm_base_url: normalize_glm_base(&glm_base_raw),
            cache_dir: cache_dir(),
            cache_ttl: env_u64("CCSL_CACHE_TTL").unwrap_or(DEFAULT_TTL_SECS).max(1),
            sep: std::env::var("CCSL_SEP").unwrap_or_else(|_| " | ".to_string()),
            mcp_limit: env_i64("CCSL_MCP_LIMIT"),
        })
    }
}

/// UTC+8 固定偏移（智谱重置按北京时间，避免用户本地时区错位）
pub fn cn_offset() -> chrono::FixedOffset {
    // UTC+8 = 28800s，远小于 i32 上界，east_opt 必返回 Some；0 同理兜底
    chrono::FixedOffset::east_opt(CN_OFFSET_HOURS * 3600)
        .or_else(|| chrono::FixedOffset::east_opt(0))
        .unwrap()
}

fn env_opt(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|s| !s.is_empty())
}

/// 规范化智谱 base：去掉 /anthropic 适配后缀，确保以 /api 结尾（monitor 接口入口）
fn normalize_glm_base(url: &str) -> String {
    let url = url
        .trim_end_matches('/')
        .replace("/api/anthropic", "/api")
        .replace("/anthropic", "");
    if url.ends_with("/api") {
        url
    } else {
        format!("{}/api", url)
    }
}

fn env_u64(key: &str) -> Option<u64> {
    env_opt(key).and_then(|s| s.parse().ok())
}

fn env_i64(key: &str) -> Option<i64> {
    env_opt(key).and_then(|s| s.parse().ok())
}

fn cache_dir() -> PathBuf {
    env_opt("CCSL_CACHE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| claude_dir("cc-statusline"))
}

/// env 文件路径：~/.claude/cc-statusline.env
pub fn env_file_path() -> PathBuf {
    claude_dir("cc-statusline.env")
}

/// ~/.claude/<name> 路径（cache_dir / debug_log_dir 共用）
pub fn claude_dir(name: &str) -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".claude").join(name)
}

/// 若 env 文件存在，将其 KEY=VALUE 注入 std::env；不覆盖已存在的进程变量
fn load_env_file() -> Result<()> {
    let content = match std::fs::read_to_string(env_file_path()) {
        Ok(c) => c,
        Err(_) => return Ok(()),
    };
    for line in content.lines() {
        if let Some((k, v)) = parse_env_line(line) {
            if std::env::var(&k).is_err() {
                std::env::set_var(k, v);
            }
        }
    }
    Ok(())
}

/// 解析单行 KEY=VALUE，忽略空行与 # 注释，去成对双引号，不处理转义
fn parse_env_line(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with('#') {
        return None;
    }
    let eq = t.find('=')?;
    let key = t[..eq].trim().to_string();
    let mut val = t[eq + 1..].trim().to_string();
    if key.is_empty() || val.is_empty() {
        return None;
    }
    if val.len() >= 2 && val.starts_with('"') && val.ends_with('"') {
        val = val[1..val.len() - 1].to_string();
    }
    Some((key, val))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kv() {
        assert_eq!(parse_env_line("A=b"), Some(("A".into(), "b".into())));
    }

    #[test]
    fn ignores_comments_and_blanks() {
        assert_eq!(parse_env_line("# c"), None);
        assert_eq!(parse_env_line("   "), None);
    }

    #[test]
    fn strips_quotes() {
        assert_eq!(parse_env_line(r#"K="v""#), Some(("K".into(), "v".into())));
    }
}
