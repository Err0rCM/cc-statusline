use crate::time_fmt::parse_iso_to_ms;
use serde::Deserialize;

/// Claude Code 通过 stdin 传入的 JSON（只取需要的字段，其余忽略）
#[derive(Debug, Default, Deserialize)]
pub struct CcInput {
    pub model: Option<ModelInfo>,
    pub workspace: Option<WorkspaceInfo>,
    pub context_window: Option<ContextWindow>,
    pub transcript_path: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub display_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct WorkspaceInfo {
    pub current_dir: Option<String>,
    pub project_dir: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ContextWindow {
    /// 0-100，首个 API 调用前为 null
    pub used_percentage: Option<f64>,
    #[allow(dead_code)]
    pub context_window_size: Option<u64>,
}

impl CcInput {
    /// 优先 display_name，回退 id
    pub fn model_label(&self) -> Option<&str> {
        self.model
            .as_ref()
            .and_then(|m| m.display_name.as_deref().or(Some(m.id.as_str())))
            .filter(|s| !s.is_empty())
    }

    /// git 工作目录：优先 project_dir，回退 current_dir；空串视为 None
    pub fn git_dir(&self) -> Option<&str> {
        let w = self.workspace.as_ref()?;
        w.project_dir
            .as_deref()
            .or(w.current_dir.as_deref())
            .filter(|s| !s.is_empty())
    }

    /// 项目名：project_dir/current_dir 的 basename
    pub fn project_label(&self) -> Option<String> {
        let dir = self
            .workspace
            .as_ref()
            .and_then(|w| w.project_dir.as_deref().or(w.current_dir.as_deref()))?;
        basename(dir)
    }

    /// 上下文使用百分比，四舍五入到 0-100；NaN/Infinity/越界返回 None
    pub fn ctx_percent(&self) -> Option<u8> {
        let p = self.context_window.as_ref()?.used_percentage?;
        let r = p.round();
        if !r.is_finite() {
            return None;
        }
        Some(r.clamp(0.0, 100.0) as u8)
    }

    /// 会话统计：一次遍历 transcript 同时产出全部指标（同源，/new 开新文件即归零）。
    /// - ⏱ work_ms：累加每个 assistant turn 的「触发 ts → turn 完成 ts」工作时长
    ///   （排除用户离开/思考的空转；一个 turn = 同 message.id 的连续行）
    /// - 💬 turns：去重后 assistant 行数
    /// - 🔄 rpm/tpm：最近 60s 窗口内（去重）assistant 数 / input+output token 和
    /// - 🎯 cache_hit：累计 cache_read / 总输入(input+cache_read+cache_create)
    /// - 🚀 tps：窗口内 Σoutput / Σ每条 assistant 生成时长(末ts-首ts)；span 全 0 则不显示
    /// 去重按 message.id（transcript 有 sidechain/重试产生的重复行）。
    pub fn session_stats(&self) -> SessionStats {
        let Some(path) = self.transcript_path.as_ref() else {
            return SessionStats::default();
        };
        let Ok(f) = std::fs::File::open(path) else {
            return SessionStats::default();
        };
        use std::collections::HashSet;
        use std::io::BufRead;

        const WINDOW_MS: i64 = 60_000;
        let now_ms = crate::time_fmt::now_ms();

        // 工作时长：prev_ts 记上一条带 ts 行（任意 type）；cur 记未结算的 turn；
        // id 变化或空 id 即新 turn。窗口累加（rpm/win_*/span）在 turn 结算处进行。
        let mut prev_ts: Option<i64> = None;
        let mut cur: Option<PendingTurn> = None;
        let mut any_turn = false;
        let mut work_ms: u64 = 0;

        let mut turns: u64 = 0;
        let mut seen: HashSet<String> = HashSet::new();
        // 累计（去重 assistant，全 session）—— cache_hit 用
        let (mut in_sum, mut cache_read_sum, mut cache_create_sum): (u64, u64, u64) = (0, 0, 0);
        // 最近 60s 窗口（去重 assistant）—— rpm/tpm/tps 用；win_span 为 tps 分母
        let (mut rpm, mut win_token, mut win_out, mut win_span): (u64, u64, u64, u64) =
            (0, 0, 0, 0);

        for line in std::io::BufReader::new(f).lines().flatten() {
            // 解析整行 JSON。不用 contains 宽泛匹配——content 里的字面 "assistant"/"role"
            // 会把非 assistant 行误计入轮次（实测真行被数成 51）。
            let Ok(l) = serde_json::from_str::<TranscriptLine>(&line) else {
                continue;
            };
            // timestamp 整行只解析一次，工作时长与窗口共用
            let ts_ms = l.timestamp.as_deref().and_then(parse_iso_to_ms);
            let Some(msg) = l.message.as_ref() else {
                // 无 message 行（mode 等）：只推进 prev_ts
                prev_ts = ts_ms.or(prev_ts);
                continue;
            };
            if msg.role.as_deref() != Some("assistant") {
                // 非 assistant（user 等）：结算当前 turn，推进 prev_ts
                if let Some(t) = cur.take() {
                    let s = settle_turn(&t, now_ms, WINDOW_MS);
                    work_ms += s.work;
                    if s.in_window {
                        rpm += 1;
                        win_token += s.win_token;
                        win_out += s.win_out;
                        win_span += s.span_ms;
                    }
                }
                prev_ts = ts_ms.or(prev_ts);
                continue;
            }

            // assistant 行：id 变化即新 turn；空 id（异常/测试）每行独立成一个 turn
            let id = msg.id.clone().unwrap_or_default();
            let new_turn = match &cur {
                Some(c) => c.id.as_str() != id || id.is_empty(),
                None => true,
            };
            if new_turn {
                if let Some(t) = cur.take() {
                    let s = settle_turn(&t, now_ms, WINDOW_MS);
                    work_ms += s.work;
                    if s.in_window {
                        rpm += 1;
                        win_token += s.win_token;
                        win_out += s.win_out;
                        win_span += s.span_ms;
                    }
                }
                // trigger = 首行之前的最近 ts；first/last = 首行 ts（span 起点）
                let trigger = prev_ts.or(ts_ms).unwrap_or(0);
                let first = ts_ms.unwrap_or(trigger);
                cur = Some(PendingTurn {
                    id: id.clone(),
                    trigger,
                    first,
                    last: first,
                    input: 0,
                    output: 0,
                });
                any_turn = true;
            } else if let Some(ms) = ts_ms {
                // 同 turn 后续行：更新末 ts（thinking/text/tool_use 同 id）
                if let Some(c) = cur.as_mut() {
                    c.last = c.last.max(ms);
                }
            }
            // assistant 行的 ts 也推进 prev_ts（连续 turn 的 trigger 取上个 turn 末）
            prev_ts = ts_ms.or(prev_ts);

            // 去重 + turns/usage：按 message.id（空 id 不去重）；首行才通过
            if !id.is_empty() && !seen.insert(id) {
                continue;
            }
            turns += 1;

            let u = msg.usage.as_ref();
            let input = u.and_then(|x| x.input_tokens).unwrap_or(0);
            let cache_read = u.and_then(|x| x.cache_read).unwrap_or(0);
            let cache_create = u.and_then(|x| x.cache_creation).unwrap_or(0);
            let output = u.and_then(|x| x.output_tokens).unwrap_or(0);
            in_sum += input;
            cache_read_sum += cache_read;
            cache_create_sum += cache_create;
            // 写入当前 turn 首行 usage（GLM 中转每行一致，首行读即完整）
            if let Some(c) = cur.as_mut() {
                c.input = input;
                c.output = output;
            }
        }

        // 结算最后一个 turn
        if let Some(t) = cur {
            let s = settle_turn(&t, now_ms, WINDOW_MS);
            work_ms += s.work;
            if s.in_window {
                rpm += 1;
                win_token += s.win_token;
                win_out += s.win_out;
                win_span += s.span_ms;
            }
        }

        let work_ms = any_turn.then_some(work_ms);
        let total_in = in_sum + cache_read_sum + cache_create_sum;
        let cache_hit = (total_in > 0).then(|| (cache_read_sum * 100 / total_in) as u8);
        // tps = 窗口内 Σoutput / Σ生成时长(末ts-首ts)；span 全 0 则不显示(除零保护)
        let tps = (win_span > 0).then(|| win_out as f64 * 1000.0 / win_span as f64);

        SessionStats {
            work_ms,
            turns: Some(turns),
            rpm: Some(rpm),
            tpm: Some(win_token),
            cache_hit,
            tps,
        }
    }
}

/// 会话指标，同源于 transcript 一次遍历
#[derive(Debug, Default, Clone)]
pub struct SessionStats {
    pub work_ms: Option<u64>,
    pub turns: Option<u64>,
    pub rpm: Option<u64>,
    pub tpm: Option<u64>,
    pub cache_hit: Option<u8>,
    pub tps: Option<f64>,
}

/// transcript 单行：只取 message 与 timestamp，其余字段（含大 content）忽略
#[derive(Deserialize)]
struct TranscriptLine {
    timestamp: Option<String>,
    message: Option<MessageLine>,
}

#[derive(Deserialize)]
struct MessageLine {
    role: Option<String>,
    id: Option<String>,
    usage: Option<Usage>,
}

/// assistant 消息 token 用量（transcript message.usage）
#[derive(Deserialize)]
struct Usage {
    input_tokens: Option<u64>,
    #[serde(rename = "cache_read_input_tokens")]
    cache_read: Option<u64>,
    #[serde(rename = "cache_creation_input_tokens")]
    cache_creation: Option<u64>,
    output_tokens: Option<u64>,
}

/// 一个 turn 的工作耗时（ms）：trigger 到 turn 完成；负值（时钟偏差/未来 ts）归零。
fn work_span(trigger: i64, last: i64) -> u64 {
    last.saturating_sub(trigger).max(0) as u64
}

/// 未结算的 assistant turn：跟踪首/末 ts（tps 分母 span）与首行 usage（窗口 token）
struct PendingTurn {
    id: String,
    /// work_ms 用：首行之前的最近 ts
    trigger: i64,
    /// span 起点：该 turn 首行 ts
    first: i64,
    /// span 终点：同 turn 后续行持续 max 更新
    last: i64,
    /// 首行 input_tokens（GLM 中转每行 usage 一致，首行读即完整）
    input: u64,
    /// 首行 output_tokens
    output: u64,
}

/// turn 结算结果：work_ms 与 60s 窗口累加量
struct TurnSettle {
    work: u64,
    in_window: bool,
    win_token: u64,
    win_out: u64,
    span_ms: u64,
}

/// 统一三处 turn 结算点（非 assistant / 新 id / EOF）。窗口判断用 last（完成时刻）。
fn settle_turn(t: &PendingTurn, now_ms: i64, window_ms: i64) -> TurnSettle {
    let work = work_span(t.trigger, t.last);
    let span_ms = (t.last.saturating_sub(t.first)).max(0) as u64;
    let diff = now_ms - t.last; // future ts（时钟偏差）→ diff<0 不进窗口
    let in_window = diff >= 0 && diff <= window_ms;
    TurnSettle {
        work,
        in_window,
        win_token: t.input + t.output,
        win_out: t.output,
        span_ms,
    }
}

fn basename(path: &str) -> Option<String> {
    std::path::Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// assistant 各 turn「触发→完成」累加 = 工作时长（此例 turn 间无空转，数值恰=首尾跨度）；assistant 行数 = 轮次
    #[test]
    fn session_stats_from_transcript() {
        let path = std::env::temp_dir().join("ccsl_test_stats.jsonl");
        {
            use std::io::Write;
            let mut f = std::fs::File::create(&path).unwrap();
            // 首行 mode 无 timestamp（CC 实际格式），须跳过
            writeln!(f, r#"{{"type":"mode","timestamp":null}}"#).unwrap();
            writeln!(
                f,
                r#"{{"type":"user","message":{{"role":"user"}},"timestamp":"2026-06-14T16:00:00.000Z"}}"#
            )
            .unwrap();
            writeln!(
                f,
                r#"{{"type":"assistant","message":{{"role":"assistant"}},"timestamp":"2026-06-14T16:05:00.000Z"}}"#
            )
            .unwrap();
            writeln!(
                f,
                r#"{{"type":"assistant","message":{{"role":"assistant"}},"timestamp":"2026-06-14T16:10:30.000Z"}}"#
            )
            .unwrap();
        }

        let mut input = CcInput::default();
        input.transcript_path = Some(path.to_str().unwrap().to_string());
        let stats = input.session_stats();
        // 工作 = (16:00→16:05) + (16:05→16:10:30) = 630_000ms；2 条 assistant
        assert_eq!(stats.work_ms, Some(630_000));
        assert_eq!(stats.turns, Some(2));
        let _ = std::fs::remove_file(&path);
    }

    /// user 行 content 里出现字面 "role":"assistant" 不得误计入轮次
    /// （旧 contains 逻辑会把这种行也算上 → 2；现解析 message.role → 1）
    #[test]
    fn session_stats_no_false_positive_in_content() {
        let path = std::env::temp_dir().join("ccsl_test_falsepos.jsonl");
        {
            use std::io::Write;
            let mut f = std::fs::File::create(&path).unwrap();
            writeln!(
                f,
                r#"{{"type":"user","message":{{"role":"user","content":"看 assistant 说的 \"role\":\"assistant\" 这段"}},"timestamp":"2026-06-14T16:00:00.000Z"}}"#
            )
            .unwrap();
            writeln!(
                f,
                r#"{{"type":"assistant","message":{{"role":"assistant"}},"timestamp":"2026-06-14T16:05:00.000Z"}}"#
            )
            .unwrap();
        }
        let mut input = CcInput::default();
        input.transcript_path = Some(path.to_str().unwrap().to_string());
        let stats = input.session_stats();
        assert_eq!(stats.turns, Some(1));
        let _ = std::fs::remove_file(&path);
    }

    /// 仅无 timestamp 的 mode 行 → 时长 None、轮次 0（新会话刚 /new、尚未发消息）
    #[test]
    fn session_stats_empty_transcript() {
        let path = std::env::temp_dir().join("ccsl_test_empty.jsonl");
        {
            use std::io::Write;
            let mut f = std::fs::File::create(&path).unwrap();
            writeln!(f, r#"{{"type":"mode","timestamp":null}}"#).unwrap();
        }
        let mut input = CcInput::default();
        input.transcript_path = Some(path.to_str().unwrap().to_string());
        let stats = input.session_stats();
        assert_eq!(stats.work_ms, None);
        assert_eq!(stats.turns, Some(0));
        let _ = std::fs::remove_file(&path);
    }

    /// 无 transcript_path → 全 None（CC 未传）
    #[test]
    fn session_stats_no_path() {
        let input = CcInput::default();
        let stats = input.session_stats();
        assert_eq!(stats.work_ms, None);
        assert_eq!(stats.turns, None);
    }

    /// 全指标：去重(按 id) + 累计(cache_hit) + 60s 窗口(rpm/tpm)；
    /// tps = Σoutput / Σ生成时长(末ts-首ts) 的 per-request 口径
    #[test]
    fn session_stats_metrics() {
        use chrono::{Duration, TimeZone, Utc};
        // chrono 关了 clock feature（无 Utc::now），用 SystemTime 转 Utc
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let now = Utc.timestamp_opt(secs, 0).single().unwrap();
        let ts = |ago: i64| (now - Duration::seconds(ago)).to_rfc3339();

        let path = std::env::temp_dir().join("ccsl_test_metrics.jsonl");
        {
            use std::io::Write;
            let mut f = std::fs::File::create(&path).unwrap();
            writeln!(f, r#"{{"type":"mode","timestamp":null}}"#).unwrap();
            // a3：120s 前，单行，超出 60s 窗口，但计入累计
            writeln!(f, r#"{{"type":"assistant","message":{{"role":"assistant","id":"a3","usage":{{"input_tokens":1000,"cache_read_input_tokens":0,"output_tokens":500}}}},"timestamp":"{}"}}"#, ts(120)).unwrap();
            // a1：首行 30s 前进窗口；第二行 24s 前（同 id 不同 ts，去重但更新 last → span=6s）
            writeln!(f, r#"{{"type":"assistant","message":{{"role":"assistant","id":"a1","usage":{{"input_tokens":100,"cache_read_input_tokens":900,"output_tokens":50}}}},"timestamp":"{}"}}"#, ts(30)).unwrap();
            writeln!(f, r#"{{"type":"assistant","message":{{"role":"assistant","id":"a1","usage":{{"input_tokens":100,"cache_read_input_tokens":900,"output_tokens":50}}}},"timestamp":"{}"}}"#, ts(24)).unwrap();
            // a2：首行 10s 前；第二行 4s 前 → span=6s
            writeln!(f, r#"{{"type":"assistant","message":{{"role":"assistant","id":"a2","usage":{{"input_tokens":200,"cache_read_input_tokens":800,"output_tokens":100}}}},"timestamp":"{}"}}"#, ts(10)).unwrap();
            writeln!(f, r#"{{"type":"assistant","message":{{"role":"assistant","id":"a2","usage":{{"input_tokens":200,"cache_read_input_tokens":800,"output_tokens":100}}}},"timestamp":"{}"}}"#, ts(4)).unwrap();
        }

        let mut input = CcInput::default();
        input.transcript_path = Some(path.to_str().unwrap().to_string());
        let stats = input.session_stats();

        // turns：a3+a1+a2 = 3（a1/a2 第二行同 id 去重）
        assert_eq!(stats.turns, Some(3));
        // 累计（仅首行 usage）：input=1300, cache_read=1700
        // cache_hit = 1700*100/(1300+1700) = 56
        assert_eq!(stats.cache_hit, Some(56));
        // 窗口（按 last 判断）：a1(last=24s前)+a2(last=4s前) 进；a3(last=120s) 不进
        // rpm=2, tpm=(100+50)+(200+100)=450
        assert_eq!(stats.rpm, Some(2));
        assert_eq!(stats.tpm, Some(450));
        // tps = Σoutput(50+100)*1000 / Σspan(6000+6000) = 150000/12000 = 12.5
        assert_eq!(stats.tps, Some(12.5));
        let _ = std::fs::remove_file(&path);
    }

    /// 窗口内仅单行 assistant（first==last, span=0）→ tps==None（除零保护，不静默 fallback）
    #[test]
    fn session_stats_tps_zero_span_is_none() {
        use chrono::{Duration, TimeZone, Utc};
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let now = Utc.timestamp_opt(secs, 0).single().unwrap();
        let ts = |ago: i64| (now - Duration::seconds(ago)).to_rfc3339();

        let path = std::env::temp_dir().join("ccsl_test_tps_zero.jsonl");
        {
            use std::io::Write;
            let mut f = std::fs::File::create(&path).unwrap();
            writeln!(f, r#"{{"type":"mode","timestamp":null}}"#).unwrap();
            // 单行 assistant：first==last → span=0，win_span=0 → tps=None
            writeln!(f, r#"{{"type":"assistant","message":{{"role":"assistant","id":"a1","usage":{{"input_tokens":100,"cache_read_input_tokens":0,"output_tokens":50}}}},"timestamp":"{}"}}"#, ts(10)).unwrap();
        }

        let mut input = CcInput::default();
        input.transcript_path = Some(path.to_str().unwrap().to_string());
        let stats = input.session_stats();
        // rpm=1（在窗口内）但 win_span=0 → 除零保护，tps 不显示
        assert_eq!(stats.rpm, Some(1));
        assert_eq!(stats.tps, None);
        let _ = std::fs::remove_file(&path);
    }

    /// 工作时长排除用户离开的空转：墙钟 35min，实际工作仅 10min（两 turn 各 5min）
    #[test]
    fn session_stats_work_time_excludes_idle() {
        let path = std::env::temp_dir().join("ccsl_test_work.jsonl");
        {
            use std::io::Write;
            let mut f = std::fs::File::create(&path).unwrap();
            writeln!(f, r#"{{"type":"mode","timestamp":null}}"#).unwrap();
            // 用户提问 → 模型工作 5min
            writeln!(
                f,
                r#"{{"type":"user","message":{{"role":"user"}},"timestamp":"2026-06-14T16:00:00.000Z"}}"#
            )
            .unwrap();
            writeln!(
                f,
                r#"{{"type":"assistant","message":{{"role":"assistant"}},"timestamp":"2026-06-14T16:05:00.000Z"}}"#
            )
            .unwrap();
            // 用户离开 25min（16:05 → 16:30），不计入工作时长
            writeln!(
                f,
                r#"{{"type":"user","message":{{"role":"user"}},"timestamp":"2026-06-14T16:30:00.000Z"}}"#
            )
            .unwrap();
            // 再工作 5min
            writeln!(
                f,
                r#"{{"type":"assistant","message":{{"role":"assistant"}},"timestamp":"2026-06-14T16:35:00.000Z"}}"#
            )
            .unwrap();
        }

        let mut input = CcInput::default();
        input.transcript_path = Some(path.to_str().unwrap().to_string());
        let stats = input.session_stats();
        // 墙钟 16:00→16:35 = 35min = 2_100_000ms；工作 = 5min + 5min = 600_000ms
        assert_eq!(stats.work_ms, Some(600_000));
        assert_eq!(stats.turns, Some(2));
        let _ = std::fs::remove_file(&path);
    }
}
