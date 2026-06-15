mod cache;
mod config;
mod error;
mod fetch;
mod git;
mod glm;
mod input;
mod render;
mod stats;
mod time_fmt;

use crate::config::Config;
use crate::stats::{GlmSnapshot, Snapshot};
use crate::time_fmt::now_sec;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

const STDIN_LOG_LIMIT: usize = 200;

fn main() {
    // DNS 快速 fallback：首个 nameserver（常为路由器 192.168.0.1）解析慢时，glibc
    // 默认死等 5s 才切下一个，会超过 HTTP 超时(5s) → fetch 必败 → 缓存冻结、⌛ 卡 "now"。
    // timeout:2 让它 2s 就 fallback，attempts:2 保留容错。用户已设 RES_OPTIONS 则尊重不覆盖。
    if std::env::var("RES_OPTIONS").is_err() {
        std::env::set_var("RES_OPTIONS", "timeout:2 attempts:2");
    }

    let debug = env_is("CCSL_DEBUG", "1") || env_is("CCSL_DEBUG", "true");

    let input_text = read_stdin();
    log_line(debug, &format!("stdin: {}", truncate(&input_text, STDIN_LOG_LIMIT)));

    let input: input::CcInput = serde_json::from_str(&input_text).unwrap_or_default();
    let cfg = Config::load();
    if let Err(e) = &cfg {
        log_line(debug, &format!("config: {}", e));
    }

    let (snap, stale) = resolve_snapshot(cfg.as_ref().ok(), debug);
    let sep = cfg.as_ref().map(|c| c.sep.as_str()).unwrap_or(" | ");
    let mcp_limit = cfg.as_ref().ok().and_then(|c| c.mcp_limit);

    let mut output = render::render(&input, &snap, sep, mcp_limit);
    if cfg.is_err() && !output.is_empty() {
        output.push_str(" ⚠ cfg");
    }
    // fetch 失败/无 config 时用了过期缓存兜底 → 数据冻结，必须显式告诉用户，
    // 否则旧值（百分比、RPM、⌛）会被误读为实时（本次故障：⌛ 0m 让人误以为"即将刷新"）。
    if stale && !output.is_empty() {
        output.push_str(" ⚠ stale");
    }
    log_line(debug, &format!("output: {} chars", output.chars().count()));
    if !output.is_empty() {
        print!("{}", output);
        let _ = std::io::stdout().flush();
    }
}

/// 读缓存一次：fresh 用之；过期则采集，失败用刚读的过期缓存兜底，再不行空快照。
/// 返回 (Snapshot, stale)：stale=true 表示本次走的是兜底路径（fetch 失败或无 config），
/// 数据可能已冻结，调用方须显示 ⚠ stale，避免旧值被误读为实时。
fn resolve_snapshot(cfg: Option<&Config>, debug: bool) -> (Snapshot, bool) {
    let Some(cfg) = cfg else {
        log_line(debug, "config: missing, trying cache");
        let dir = crate::config::claude_dir("cc-statusline");
        let snap = cache::load(&dir).ok().flatten().unwrap_or_else(empty_snapshot);
        return (snap, true);
    };
    let cached = cache::load(&cfg.cache_dir).ok().flatten();
    let fresh = cached
        .as_ref()
        .map_or(false, |s| now_sec().saturating_sub(s.fetched_at) < cfg.cache_ttl as i64);
    if fresh {
        log_line(debug, "cache: fresh");
        return (cached.unwrap_or_else(empty_snapshot), false);
    }
    log_line(debug, "cache: miss, fetching");
    match fetch::fetch(cfg) {
        Ok(s) => {
            log_line(debug, "fetch: ok");
            if let Err(e) = cache::save(cfg, &s) {
                log_line(debug, &format!("cache: save failed ({})", e));
            }
            (s, false)
        }
        Err(e) => {
            log_line(debug, &format!("fetch: failed ({}), stale fallback", e));
            (cached.unwrap_or_else(empty_snapshot), true)
        }
    }
}

fn empty_snapshot() -> Snapshot {
    Snapshot {
        fetched_at: 0,
        glm: GlmSnapshot::default(),
    }
}

/// 读 stdin（CC 关闭写端后 read_to_string 收到 EOF 直接返回）
fn read_stdin() -> String {
    use std::io::Read;
    let mut buf = String::new();
    let _ = std::io::stdin().read_to_string(&mut buf);
    buf
}

fn env_is(key: &str, val: &str) -> bool {
    std::env::var(key).map(|v| v == val).unwrap_or(false)
}

fn truncate(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn log_line(debug: bool, msg: &str) {
    if !debug {
        return;
    }
    let dir = debug_log_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(dir.join("debug.log")) {
        let _ = writeln!(f, "[{}] {}", now_sec(), msg);
    }
}

fn debug_log_dir() -> PathBuf {
    crate::config::claude_dir("cc-statusline")
}
