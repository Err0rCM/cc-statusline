# 更新日志

记录 cc-statusline 的显著变更。格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/)。

## [0.1.0] - 2026-06-15

首个公开发布。

### 功能

- **GLM 智谱套餐用量**：🔋 5h Token、📅 周限量、🔧 MCP 工具调用（月级），直连智谱 monitor，文件级 TTL 缓存 + 三级降级。
- **会话实时指标**（全部本地 transcript 统计，零网络）：
  - 🧠 上下文使用进度条
  - ⏱ 模型工作时长（累加各 turn「触发→完成」，排除用户空转）
  - 💬 轮次（按 `message.id` 去重）
  - 🎯 缓存命中率（会话累计，反向配色）
  - 🚀 输出吞吐 t/s（最近 60s，per-request 口径）
  - 🔄 RPM / TPM（最近 60s）
- **git 段**：🌿 branch + dirty + ahead/behind，📝 未提交改动计数（实时）。
- **配色与分段**：用量绿/黄/红、缓存命中反向配色、urgent 剩余时长警示；`CCSL_SEP` 自定义分隔符。

### 配置

环境变量前缀 `CCSL_`：

| 变量 | 说明 |
|---|---|
| `CCSL_GLM_TOKEN` | 智谱开放平台 API Key（必填；缺则只渲染本地段） |
| `CCSL_GLM_BASE_URL` | 默认 `https://open.bigmodel.cn/api` |
| `CCSL_CACHE_TTL` | 缓存秒数，默认 120 |
| `CCSL_CACHE_DIR` | 缓存目录，默认 `~/.claude/cc-statusline` |
| `CCSL_MCP_LIMIT` | 覆盖 🔧 MCP 工具调用上限 |
| `CCSL_SEP` | 段分隔符，默认 ` \| ` |
| `CCSL_DEBUG` | `1` 开调试日志 |

### 设计说明

- **⏱ 工作时长 ≠ 会话墙钟**：累加各 assistant turn「触发→完成」，排除用户离开/思考的空转；`/new` 开新 transcript 即归零。
- **🚀 t/s 为 per-request 口径**：窗口内 `Σoutput / Σ每条消息首→末 ts 跨度`，分母只计模型实际生成时长（排除消息间思考间隔）；span 全 0 时不显示（除零保护，不静默 fallback）。
- **🎯 为会话累计**（非最近窗口），长期效果更稳定。
- **三级降级**：新鲜缓存 → 单次采集（无重试）→ 过期缓存兜底（行尾 `⚠ stale`）→ 空快照；`⚠ cfg` 标记配置加载失败。
- **DNS 容错**：默认设 `RES_OPTIONS=timeout:2 attempts:2`，缓解首个 nameserver 死等导致 fetch 超时（用户已设则尊重不覆盖）。
- **stdout 显式 flush**：statusline 是管道，避免缓冲滞留。
