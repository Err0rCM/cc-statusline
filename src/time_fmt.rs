use crate::config::cn_offset;
use chrono::{DateTime, Datelike, TimeZone, Timelike};
use std::time::{SystemTime, UNIX_EPOCH};

/// 绝对时刻 → "HH:MM"（北京时间）
pub fn fmt_clock(ts_sec: i64) -> Option<String> {
    let dt = cn_offset().timestamp_opt(ts_sec, 0).single()?;
    Some(format!("{:02}:{:02}", dt.hour(), dt.minute()))
}

/// 绝对时刻 → "M/D HH:MM"（北京时间，月/日不补零）
pub fn fmt_date_clock(ts_sec: i64) -> Option<String> {
    let dt = cn_offset().timestamp_opt(ts_sec, 0).single()?;
    Some(format!(
        "{}/{} {:02}:{:02}",
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute()
    ))
}

/// 剩余时长 → (String, urgent)。
/// urgent=true 表示剩余 <= urgent_secs（接近刷新，该警示）。
/// 格式：>=1天 xdxh，<1天 xhxm（即使 0 小时也显示，保持格式可预测）。
/// urgent_secs 由调用方按窗口周期给（5h→3600，周/月→86400）
pub fn fmt_remaining(reset_sec: i64, now_sec: i64, urgent_secs: i64) -> (String, bool) {
    const MIN: i64 = 60;
    const HOUR: i64 = 3600;
    const DAY: i64 = 86400;

    let diff = reset_sec.saturating_sub(now_sec);
    if diff <= 0 {
        // 已到/过刷新时刻：不是"倒计时归零"，而是"窗口刚翻转，等下次 fetch 更新"。
        // 用 "now" 取代误导性的 "0m"——后者会让人误以为"即将刷新"。
        return ("now".to_string(), true);
    }
    let days = diff / DAY;
    let hours = (diff % DAY) / HOUR;
    let mins = (diff % HOUR) / MIN;
    let s = if days > 0 {
        format!("{}d{}h", days, hours)
    } else {
        format!("{}h{}m", hours, mins)
    };
    (s, diff <= urgent_secs)
}

/// 当前 Unix 秒
pub fn now_sec() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 当前 Unix 毫秒（用于 transcript 60s 滚动窗口判断）
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// RFC3339 时间串（如 transcript 的 "2026-06-14T16:50:52.107Z"）→ Unix 毫秒。
/// 无需 clock feature：parse_from_rfc3339 + timestamp_millis 都在 std 下可用。
pub fn parse_iso_to_ms(s: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(s).ok().map(|dt| dt.timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rem_5h_window_not_urgent() {
        // 5h 窗口剩 4h40m（>1h 阈值）→ 不警示
        let (s, urgent) = fmt_remaining(3600 * 4 + 40 * 60, 0, 3600);
        assert_eq!(s, "4h40m");
        assert!(!urgent);
    }

    #[test]
    fn rem_5h_window_urgent() {
        // 5h 窗口剩 30m（<1h 阈值）→ 警示
        let (s, urgent) = fmt_remaining(30 * 60, 0, 3600);
        assert_eq!(s, "0h30m");
        assert!(urgent);
    }

    #[test]
    fn rem_week_not_urgent() {
        // 周窗口剩 2d8h（>1天 阈值）→ 不警示
        let (s, urgent) = fmt_remaining(2 * 86400 + 8 * 3600, 0, 86400);
        assert_eq!(s, "2d8h");
        assert!(!urgent);
    }

    #[test]
    fn rem_past() {
        // 已到刷新时刻 → "now"（不再是误导性的 "0m"）；仍最紧急
        let (s, urgent) = fmt_remaining(0, 100, 86400);
        assert_eq!(s, "now");
        assert!(urgent);
    }

    #[test]
    fn parse_iso_span() {
        // transcript 时间戳跨度：16:00:00 → 16:10:30 = 630_000ms
        let a = parse_iso_to_ms("2026-06-14T16:00:00.000Z").unwrap();
        let b = parse_iso_to_ms("2026-06-14T16:10:30.000Z").unwrap();
        assert_eq!(b - a, 630_000);
    }

    #[test]
    fn parse_iso_invalid() {
        assert_eq!(parse_iso_to_ms("not-a-date"), None);
        assert_eq!(parse_iso_to_ms(""), None);
    }
}
