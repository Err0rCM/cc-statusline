# cc-statusline

> English | [简体中文](./README.md)

A custom statusline for Claude Code: shows **GLM (Zhipu) plan usage** + **live session metrics** (work time / turns / rate / cache hit / throughput, all computed locally).

A single Rust binary with file-level TTL caching and a fetch/render split.

## Preview

```
[glm-4.6] my-project 🌿 main ● 📝 +10-3
🧠 ▓▓▓▓▓░░░░░ 40% ⏱ 12m 💬 42 🎯 87% 🚀 423t/s | 🔄 2 RPM · 19.6K TPM
🔋 13% (⏰ 05:19 · ⌛ 2h7m) | 📅 3% (⏰ 6/16 20:17 · ⌛ 2d17h) | 🔧 112/4000 (⌛ 7d17h)
```

### Layout (4 groups)

Tight spacing within a group; groups separated by `CCSL_SEP` (default ` | `, set ` ❯ ` for a powerline look):

| Line | Segments | Meaning |
|---|---|---|
| 1 | `[model] project 🌿 git 📝+N-N` | identity + uncommitted git changes |
| 2 | `🧠 ⏱Xm 💬N 🎯hit% 🚀t/s \| 🔄 RPM/TPM` | session + cache/throughput + rate |
| 3 | `🔋 📅 🔧` (joined by `\|`) | quota pools |

## Colors

| Element | Color | Rule |
|---|---|---|
| Progress bar / percent / count | green / yellow / red | by usage: `<80%` green, `80–94%` yellow, `≥95%` red |
| `🎯` cache hit rate | green / yellow / red (**inverted**) | high=green-good (`≥80%`), mid=yellow (`≥50%`), low=red (`<50%`) — opposite of usage |
| `⌛` remaining time | cyan (plenty) / yellow (near refresh) | urgent when 5h window has `<1h` left, weekly/monthly `<1d`; shows `now` at refresh point (not a zero countdown) |
| `⏰` reset time | dim gray | de-emphasized |
| Others (💬/🚀/🔄/emoji/model/project) | none | no clear good/bad threshold; avoid noise |
| `⚠ stale` / `⚠ cfg` (appended at line end) | none | data frozen (fetch failed, served stale cache) / config load failed — flags non-live values |

## Data sources

The statusline reads from two sources:

- `🔋/📅/🔧`: the Zhipu monitor API (`open.bigmodel.cn`), requires a Zhipu Open Platform API key
- `🧠/⏱/💬/🎯/🚀/🔄`: entirely from CC stdin + the local transcript, zero network

> The quota segments use a single HTTP request + file cache; session segments re-scan the transcript each render, fully network-free. Even if the Zhipu monitor is temporarily unavailable, session metrics still display.

## Field mapping & algorithms

All session metrics come from a single transcript pass (dedup by `message.id`, skipping sidechain/retry duplicates):

| Segment | Source | Field / algorithm | Window |
|---|---|---|---|
| `[model]` | CC stdin | `model.display_name` (falls back to `id`) | — |
| `project` | CC stdin | `workspace.project_dir` basename | — |
| `🧠` progress bar | CC stdin | `context_window.used_percentage` | current context window |
| `⏱` work time | transcript | sum of each assistant turn's trigger→done span (excludes idle while the user is away/thinking) | current session (reset on `/new`) |
| `💬` turns | transcript | count of deduped assistant lines | current session |
| `🎯` cache hit | transcript | `Σcache_read / Σ(input+cache_read+cache_create)` | session cumulative |
| `🚀` t/s | transcript | last 60s `Σoutput / Σ per-message generation span (last_ts-first_ts)` | last 60s |
| `🔄` RPM | transcript | deduped assistant count in last 60s | last 60s |
| `🔄` TPM | transcript | last 60s `Σ(input+output)` | last 60s |
| `🔋` | Zhipu `quota/limit` | `percentage` of `TOKENS_LIMIT` unit==3 | 5h token |
| `📅` | Zhipu `quota/limit` | `percentage` of `TOKENS_LIMIT` unit==6 | weekly quota |
| `🔧` | Zhipu `quota/limit` | `TIME_LIMIT` unit==5 `currentValue` / `usage` (overridable via `CCSL_MCP_LIMIT`) | MCP tool calls, monthly |
| `🌿` git | runs git in `project_dir` | branch + dirty(●) + ahead(↑N)/behind(↓N) | live |
| `📝` uncommitted | runs git in `project_dir` | sum of `git diff HEAD --numstat` | live (clears on commit) |

> **Semantics**: `⏱` is model work time (sum of each turn's trigger→done, excluding user idle; not wall-clock); `🚀 t/s` is a per-request rate: `Σoutput / Σ(message first→last ts span)` within the window (excludes inter-message thinking gaps, matching the "generation speed" notion; hidden when span is all zero); `🎯` is session-cumulative (not windowed — more stable long-term). `/new` opens a fresh transcript file, resetting all session segments.

> `nextResetTime` is a millisecond timestamp; the reset clock is shown in Beijing time (UTC+8) while the remaining time `⌛` is timezone-independent. When `reset_at` has just passed (window flipped, awaiting the next fetch), `⌛` shows `now` instead of a countdown.

## Architecture & data flow

```
CC invokes the statusline (event-driven + 300ms debounce; optional refreshInterval for idle refresh)
  ↓ stdin (read_to_string; returns when CC closes the write end)
main.rs → parse CcInput (model/project/🧠/transcript)
  ↓ read cache once (freshness check + stale fallback reuse the same read, no second disk hit)
  ├─ fresh (< TTL) → use cache
  └─ stale → single fetch (no retry; on failure reuse stale cache):
       └─ Zhipu /monitor/usage/quota/limit → 🔋/📅/🔧
     atomic cache write (.tmp + rename)
  ↓
render.rs → session_stats: one transcript pass for ⏱/💬/🎯/🚀/🔄
         + assemble 3 lines + git collect (status v2 + numstat, 2 procs) → flush stdout
```

- **Fetch/render split**: the render path is network-free (Zhipu via cache), git is live (2 procs), session metrics are local transcript (no network)
- **Three-tier fallback**: fresh cache → single fetch → stale cache fallback (marked `⚠ stale`) → empty snapshot (local segments + line 1 only)
- **Session metrics are network-free**: the transcript is a local file; if Zhipu is down, ⏱/💬/🎯/🚀/🔄 still work
- **Explicit stdout flush**: the statusline is a pipe (not a tty); `print!` must be flushed or output stalls

## Environment variables

Prefix `CCSL_`. Two placement options (shell export takes precedence over the env file):

- **Option A**: `~/.env` (recommended, sourced by the shell)
- **Option B**: a standalone file `~/.claude/cc-statusline.env` (auto-loaded; recommend `chmod 600`)

| Variable | Required | Description |
|---|---|---|
| `CCSL_GLM_TOKEN` | yes | Zhipu Open Platform API key |
| `CCSL_GLM_BASE_URL` | no | default `https://open.bigmodel.cn/api` |
| `CCSL_CACHE_TTL` | no | cache seconds, default 120 |
| `CCSL_CACHE_DIR` | no | cache directory, default `~/.claude/cc-statusline` |
| `CCSL_MCP_LIMIT` | no | overrides the `🔧` MCP tool-call cap (when Zhipu's API returns none, or to set a custom cap) |
| `CCSL_SEP` | no | segment separator, default ` \| ` (set ` ❯ ` for powerline) |
| `CCSL_DEBUG` | no | `1` enables debug logging |

> Without `CCSL_GLM_TOKEN`, only local segments render (session metrics + identity line); quota segments are off.

## Build

```sh
cargo build --release
# binary: target/release/cc-statusline (~2.2M)
```

## Deploy to another machine

### 1. Install the Rust toolchain

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
source ~/.cargo/env
```

### 2. Clone

```sh
git clone https://github.com/Err0rCM/cc-statusline.git
cd cc-statusline
```

### 3. Build

```sh
cargo build --release
```

### 4. Set environment variables

Add to `~/.env` or `~/.claude/cc-statusline.env`:

```sh
CCSL_GLM_TOKEN=<zhipu-api-key>
```

(Only the Zhipu key is needed; session metrics use the local transcript.)

### 5. Install the binary + configure Claude Code

```sh
mkdir -p ~/.claude/bin
cp target/release/cc-statusline ~/.claude/bin/
```

Add a `statusLine` field to `~/.claude/settings.json` (optional `refreshInterval` for idle refresh):

```json
{
  "statusLine": {
    "type": "command",
    "command": "~/.claude/bin/cc-statusline",
    "refreshInterval": 30
  }
}
```

### 6. Verify

```sh
echo '{"model":{"id":"glm","display_name":"glm"},"workspace":{"project_dir":"/tmp/t"},"context_window":{"used_percentage":40}}' | ~/.claude/bin/cc-statusline
```

A full statusline should print. Restart CC; accept the workspace-trust prompt on first launch.

## Getting credentials

| Variable | Where |
|---|---|
| `CCSL_GLM_TOKEN` | open.bigmodel.cn console → API Keys |

## Cache & refresh

- Cache file: `~/.claude/cc-statusline/stats.json` (atomic write: `.tmp` + `rename`, preventing reads of half-written JSON)
- The cache is read **once** per render: fresh (< TTL, default 120s) is used directly; otherwise a single synchronous fetch runs with **no retry** (on failure it reuses the stale cache so the statusline never blocks long)
- Fetch failure → stale-cache fallback → if no cache either, only local segments render (the bar is never blank)
- Session metrics (⏱/💬/🎯/🚀/🔄) bypass this cache: the transcript is re-scanned each render for the current session
- Git segments (🌿/📝) also bypass the cache: `git status` + `git diff` run live (2 procs)

> **Two-layer refresh**: CC's `refreshInterval` (how often it calls the statusline) should be ≥ the project's `CCSL_CACHE_TTL` (Zhipu data freshness), otherwise frequent refreshes just re-read the same cache. Session metrics are unaffected by TTL (recomputed each render).

## Debugging

```sh
CCSL_DEBUG=1 claude
# log: ~/.claude/cc-statusline/debug.log
```

## Troubleshooting

| Symptom | Likely cause | Fix |
|---|---|---|
| Quota segments (🔋/📅/🔧) missing | `CCSL_GLM_TOKEN` missing / Zhipu 401 | ensure it's a Zhipu Open Platform key (not the chat `sk-` key) |
| Quota not updating, `⌛` stuck at `now` with `⚠ stale` | fetch timeout (slow DNS / network down / token invalid) | code sets `RES_OPTIONS=timeout:2 attempts:2` to mitigate DNS stalls; check `debug.log` for `fetch: failed` |
| Session segments (⏱/💬/🎯/🚀/🔄) missing | `transcript_path` not passed / unreadable | CC usually passes it; check the stdin record in `debug.log` |
| `🚀 t/s` intermittent | no assistant in window, or all messages share first/last ts (span=0, divide-by-zero guard) | normal: single-line or same-second requests can't yield a rate |
| Never hits cache | cache write failure / TTL too short | check `debug.log`; ensure `~/.claude/cc-statusline/` is writable |
| Colors missing | terminal lacks ANSI / `NO_COLOR` set | most terminals support it; check the environment |
| Statusline fully blank | stdout not flushed / process killed by CC timeout | flush is built in; check `debug.log` for output records |

## License

MIT — see [LICENSE](./LICENSE).
