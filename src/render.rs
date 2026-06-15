use crate::input::{CcInput, SessionStats};
use crate::stats::{Quota, Snapshot};
use crate::time_fmt::{fmt_clock, fmt_date_clock, fmt_remaining, now_sec};

const BAR_WIDTH: u8 = 10;
const FILLED: &str = "▓";
const EMPTY: &str = "░";

const YELLOW_PCT: u8 = 80;
const RED_PCT: u8 = 95;

/// urgent 阈值：5h 窗口剩 <1h、周/月窗口剩 <1天 才警示
const URGENT_5H_SECS: i64 = 3600;
const URGENT_LONG_SECS: i64 = 86400;

const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const RED: &str = "\x1b[31m";
const CYAN: &str = "\x1b[36m";
const DIM: &str = "\x1b[2m";
const RESET: &str = "\x1b[0m";

/// 三行：行1 身份+git diff / 行2 会话(含耗时轮次)+速率 / 行3 配额
pub fn render(input: &CcInput, snap: &Snapshot, sep: &str, mcp_limit: Option<i64>) -> String {
    let now = now_sec();
    let identity = identity_group(input);
    let stats = input.session_stats();
    let session = session_group(input, &stats);
    let quota = quota_group(snap, now, mcp_limit);
    let rate = rate_seg(&stats);

    let line1 = identity.join(" ");
    let mut line2 = session.join(" ");
    if let Some(r) = &rate {
        if !line2.is_empty() {
            line2.push_str(sep);
        }
        line2.push_str(r);
    }
    let line3 = quota.join(sep);

    [line1, line2, line3]
        .into_iter()
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// [model] project 🌿 git 📝+N-N
fn identity_group(input: &CcInput) -> Vec<String> {
    let mut g: Vec<String> = Vec::new();
    match (input.model_label(), input.project_label()) {
        (Some(m), Some(p)) => g.push(format!("[{}] {}", sanitize(m), sanitize(&p))),
        (Some(m), None) => g.push(format!("[{}]", sanitize(m))),
        (None, Some(p)) => g.push(sanitize(&p)),
        (None, None) => {}
    }
    if let Some(dir) = input.git_dir() {
        let git = crate::git::collect(dir);
        if let Some(s) = git.info {
            g.push(s);
        }
        if let Some((added, deleted)) = git.diff {
            if added > 0 || deleted > 0 {
                g.push(format!("📝 +{}-{}", added, deleted));
            }
        }
    }
    g
}

/// 🧠 ⏱工作 💬轮次 🎯缓存命中 🚀t/s
fn session_group(input: &CcInput, stats: &SessionStats) -> Vec<String> {
    let mut g: Vec<String> = Vec::new();
    let ctx = input.ctx_percent().unwrap_or(0);
    g.push(format!("🧠 {}", color(ctx, bar(ctx))));
    if let Some(ms) = stats.work_ms {
        g.push(format!("⏱ {}", fmt_duration(ms)));
    }
    if let Some(n) = stats.turns {
        g.push(format!("💬 {}", n));
    }
    if let Some(h) = stats.cache_hit {
        g.push(format!("🎯 {}", hit_color(h, format!("{}%", h))));
    }
    if let Some(t) = stats.tps {
        g.push(format!("🚀 {:.0}t/s", t));
    }
    g
}

/// 🔋 📅 🔧
fn quota_group(snap: &Snapshot, now: i64, mcp_limit: Option<i64>) -> Vec<String> {
    let mut g: Vec<String> = Vec::new();
    if let Some(q) = &snap.glm.token_5h {
        g.push(token_seg("🔋", q, now, fmt_clock, URGENT_5H_SECS, "--:--"));
    }
    if let Some(q) = &snap.glm.weekly {
        g.push(token_seg("📅", q, now, fmt_date_clock, URGENT_LONG_SECS, "-"));
    }
    if let Some(q) = &snap.glm.mcp {
        g.push(mcp_seg(q, now, mcp_limit));
    }
    g
}

/// 🔋/📅 通用段：icon + 百分比 + (⏰ clock · ⌛ rem)
fn token_seg(
    icon: &str,
    q: &Quota,
    now: i64,
    fmt: fn(i64) -> Option<String>,
    urgent: i64,
    placeholder: &str,
) -> String {
    let pct = q.percentage.unwrap_or(0);
    let clock = q.reset_at.and_then(fmt).unwrap_or_else(|| placeholder.into());
    format!(
        "{} {} ({})",
        icon,
        color(pct, format!("{}%", pct)),
        time_part(&clock, q.reset_at, now, urgent)
    )
}

/// 🔧 MCP：计数用量色，⌛ 青/黄。mcp_limit（>0）优先于 API 的 usage；<=0 视为未设回退 API
fn mcp_seg(q: &Quota, now: i64, mcp_limit: Option<i64>) -> String {
    let used = q.used.unwrap_or(0);
    let valid_limit = mcp_limit
        .filter(|l| *l > 0)
        .or_else(|| q.limit.filter(|l| *l > 0));
    let count = match valid_limit {
        Some(l) => format!("{}/{}", used, l),
        None => used.to_string(),
    };
    let pct = valid_limit
        .map(|l| ((used as f64 / l as f64) * 100.0).clamp(0.0, 100.0) as u8)
        .or(q.percentage);
    let count_colored = match pct {
        Some(p) => color(p, count),
        None => count,
    };
    format!("🔧 {} ({})", count_colored, remain_colored(q.reset_at, now, URGENT_LONG_SECS))
}

/// 🔄 速率（无色）：rpm/tpm 来自 transcript 本地统计；皆 0 返回 None 不显示
fn rate_seg(stats: &SessionStats) -> Option<String> {
    let rpm = stats.rpm.unwrap_or(0);
    let tpm = stats.tpm.unwrap_or(0);
    if rpm == 0 && tpm == 0 {
        return None;
    }
    Some(format!("🔄 {} RPM · {} TPM", rpm, fmt_tpm(tpm)))
}

fn fmt_tpm(v: u64) -> String {
    if v >= 1000 {
        format!("{:.1}K", v as f64 / 1000.0)
    } else {
        v.to_string()
    }
}

/// 毫秒 → `12m` / `1h30m` / `45s`
fn fmt_duration(ms: u64) -> String {
    let secs = ms / 1000;
    if secs >= 3600 {
        format!("{}h{}m", secs / 3600, (secs % 3600) / 60)
    } else if secs >= 60 {
        format!("{}m", secs / 60)
    } else {
        format!("{}s", secs)
    }
}

/// `▓▓▓▓▓░░░░░ 40%`
fn bar(pct: u8) -> String {
    const W: usize = BAR_WIDTH as usize;
    // 阶梯映射：0%→0 格；此后每 10% 进 1 格（1-9→1、10-19→2、…），
    // 且恒留 1 格空（封顶 W-1）——上下文用不满 100%，满 10 格会是虚假满态。
    let filled = if pct == 0 {
        0
    } else {
        ((pct as usize) / 10 + 1).min(W - 1)
    };
    format!("{}{} {}%", FILLED.repeat(filled), EMPTY.repeat(W - filled), pct)
}

/// ⌛ 染色：剩余 <= urgent_secs → 黄，else 青
fn remain_colored(reset_at: Option<i64>, now: i64, urgent_secs: i64) -> String {
    let (rem, urgent) = reset_at
        .map(|r| fmt_remaining(r, now, urgent_secs))
        .unwrap_or_else(|| ("?".to_string(), false));
    let s = format!("⌛ {}", rem);
    if urgent {
        paint(YELLOW, s)
    } else {
        paint(CYAN, s)
    }
}

/// 时间部分：⏰ dim + ⌛ 青/黄
fn time_part(clock: &str, reset_at: Option<i64>, now: i64, urgent_secs: i64) -> String {
    format!(
        "{} · {}",
        paint(DIM, format!("⏰ {}", clock)),
        remain_colored(reset_at, now, urgent_secs)
    )
}

/// 基础染色：ANSI code + s + RESET
fn paint(code: &str, s: String) -> String {
    format!("{}{}{}", code, s, RESET)
}

/// 去 stdin 字符串的控制字符（防 \n/OSC 注入破坏三行布局）
fn sanitize(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

/// 用量配色：>=95 红、>=80 黄、其余绿
fn color(pct: u8, s: String) -> String {
    let c = if pct >= RED_PCT {
        RED
    } else if pct >= YELLOW_PCT {
        YELLOW
    } else {
        GREEN
    };
    paint(c, s)
}

/// 缓存命中率配色：反向（高=绿好、低=红差），与用量 color() 方向相反
fn hit_color(pct: u8, s: String) -> String {
    const HIT_GOOD: u8 = 80;
    const HIT_OK: u8 = 50;
    let c = if pct >= HIT_GOOD {
        GREEN
    } else if pct >= HIT_OK {
        YELLOW
    } else {
        RED
    };
    paint(c, s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_40() {
        assert_eq!(bar(40), "▓▓▓▓▓░░░░░ 40%");
    }

    #[test]
    fn bar_stairs_capped() {
        // 阶梯：0→0；1-9→1；10-19→2；…；80-89→9；且恒留 1 格（封顶 9）
        // ——上下文用不满 100%，满 10 格会是虚假满态
        assert_eq!(bar(0), "░░░░░░░░░░ 0%");
        assert_eq!(bar(1), "▓░░░░░░░░░ 1%");
        assert_eq!(bar(9), "▓░░░░░░░░░ 9%");
        assert_eq!(bar(10), "▓▓░░░░░░░░ 10%");
        assert_eq!(bar(19), "▓▓░░░░░░░░ 19%");
        assert_eq!(bar(80), "▓▓▓▓▓▓▓▓▓░ 80%");
        assert_eq!(bar(95), "▓▓▓▓▓▓▓▓▓░ 95%");
        assert_eq!(bar(100), "▓▓▓▓▓▓▓▓▓░ 100%"); // 恒留 1 格
    }

    #[test]
    fn bar_full() {
        assert_eq!(bar(100), "▓▓▓▓▓▓▓▓▓░ 100%");
    }

    #[test]
    fn tpm_k() {
        assert_eq!(fmt_tpm(51500), "51.5K");
        assert_eq!(fmt_tpm(999), "999");
    }

    #[test]
    fn duration_formats() {
        assert_eq!(fmt_duration(45_000), "45s");
        assert_eq!(fmt_duration(780_000), "13m");
        assert_eq!(fmt_duration(5_400_000), "1h30m");
    }

    /// CCSL_MCP_LIMIT 覆盖：API 未返回上限(usage=None)时，变量补全上限并据此上色
    #[test]
    fn mcp_seg_override() {
        let q = crate::stats::Quota {
            percentage: None,
            used: Some(100),
            limit: None,
            reset_at: None,
        };
        let s = mcp_seg(&q, 0, Some(4000));
        // 计数 = used/override；pct = 100/4000 = 2% → 绿
        assert!(s.contains("100/4000"), "got: {}", s);
        assert!(s.contains("\x1b[32m"), "应为绿色, got: {}", s);
    }

    /// CCSL_MCP_LIMIT<=0 视为未设：回退到 API 的 usage，避免显示 used/0
    #[test]
    fn mcp_seg_override_nonpositive_falls_back() {
        let q = crate::stats::Quota {
            percentage: None,
            used: Some(100),
            limit: Some(4000),
            reset_at: None,
        };
        assert!(mcp_seg(&q, 0, Some(0)).contains("100/4000"));
        assert!(mcp_seg(&q, 0, Some(-5)).contains("100/4000"));
    }
}
