# 阶段 3：安全 `pi-agent` 混合内核收敛（锁定 Option A-Hybrid，净删 ~31.5k 行）

返回 [[plans/01-radical-overhaul/overview]]

## 目标

落实已锁定的 **Option A-Hybrid（安全 `pi-agent` 混合内核）** 与 **默认 `Yolo` + 强制 fail-closed `Plan` + OS 密钥隔离** 决策，终结仓库内分裂的 `pi` 路线：一行不改通过 Phase 2 黑盒 `KernelContractFixture`，严守 `AGENTS.md` crate 单向依赖、原始密钥零出 Rust 内存以及既有对话历史无损迁移，同时净删约 **31,515 行**产品代码（`149,051 -> ~117,536` 行）。

## 改动内容

- **显式 ADR 与跨仓库契约同步（`docs/repair-plan.md`、`AGENTS.md`、`sub2api` 的 `docs/noexp-client/`）：**
  - 落盘 ADR 更新 `AGENTS.md` Rule 2：固定版本且经 SHA-256 校验的 `pi` 二进制仅在 `crates/drivers/src/pi/` 内通过 `process.rs` 派生并施加 OS 级沙箱。
  - 在 `sub2api` 仓库的 `docs/noexp-client/` 同步登记环回网关代理与 `NET-050..062` 线协议契约。
- **固定 `pi` 子进程池与 stdio JSONL 桥接（`crates/drivers/src/pi/`、`crates/app/src/pi/`、`third_party/pi/manifest.json`）：**
  - 派生前校验 `third_party/pi/manifest.json` 中的二进制 SHA-256。
  - 维护 `<= 4` 温进程池，满载时（fanout、群聊、定时任务、`delegate`）走显式 LRU 驱逐或排队背压，附带单进程 RSS 监控与会话级文件锁（防 `/fork`/fanout 并发写同一 JSONL）。
  - 零新增特权环回工具端口：所有扩展回调（`beforeToolCall`、记忆召回、`remember`、`ego_browser`、`ssh_exec`、`computer_*`、`delegate`）全走 `pi` 既有 stdin/stdout JSONL 通道，由 `crates/app/src/pi/bridge.rs` 分发，严守 `net`/`store`/`drivers`/`core` 仅依赖 `kernel` 的单向图。
- **唯一环回 LLM 网关代理（`crates/net/src/pi_gateway_proxy.rs`）：**
  - 绑定 `127.0.0.1`，校验 Host/Origin，使用单回合 bearer token 并从 `bash` 子进程环境中剥离。
  - 通过 `app` 注入 `kernel::CredentialProvider` trait 读取钥匙串与 OAuth 凭据（原始密钥永不离开 Rust 内存），完整保留 `NET-050..062` 拒答码、OAuth 刷新、SSRF/系统代理与 WS 优先加 SSE 降级。
- **默认 `Yolo` + 强制 fail-closed `Plan` 守卫与 OS 级沙箱（内置第一方 `pi` TS 扩展 + `crates/drivers/src/pi/`）：**
  - 默认交互模式锁定为 `Yolo`；内置签名第一方 `pi` TS 扩展对桥接超时、断连、加载失败与未识别工具强制 fail-closed 默认拒绝，`Plan` 只读模式阻断一切写入；默认禁用未审批工作区 `.pi/` 自动加载。
  - 对 `pi` 子进程施加 OS 级沙箱（macOS `sandbox-exec` / Linux Landlock / Windows 受限作业）禁读 `.noexp_secret`、`0600` 宫殿密钥与 `~/.ssh`，取消或超时时整组终止进程树。
  - `AskGate` 保持接入 `--lan`、Computer Use 逐窗口审批与后续 RPC `ResolveAsk` 关口。
- **两层存储、一次性历史迁移与现代 MCP（`crates/store/src/pi_sessions.rs`、`crates/app/src/pi/projector.rs`）：**
  - 第一层（对话记录）：`pi` JSONL v3 为唯一主源（直接获得 `/tree`、`/fork`、分支摘要、HTML/JSONL 导出）；SQLite 维护带 `(session_id, byte_offset)` 崩溃游标的可重建索引；提供一次性幂等 `message_nodes -> pi JSONL v3` 迁移工具。
  - 第二层（产品元数据）：SQLite 继续作为草稿、定时任务、工作流、记忆宫殿与群聊路由主源（群聊每个 Bot 映射独立 `pi` 会话）。
  - 接入 `pi` 原生 Streamable HTTP + OAuth MCP 与 `mcp.json`，全部工具调用经由 `beforeToolCall` 门禁受控执行。
- **退役被替代的旧 Rust 引擎代码（`crates/core/`、`crates/drivers/src/plugin_host/`）：**
  - 删除已被 `pi` 接管的 Rust 循环、压缩、工作区文件工具与 stdio MCP 宿主代码（删 ~37k，增 ~5.5k 代理/桥接/投影器/内置 TS 扩展，净删约 **31,515 行**），保留 `ModePolicy`、`AskGate`、`site_policy`、`redact`、`cron`、`ReviewPane` 与 Git checkpoint/worktree 驱动。

## 关键数据结构

- `CredentialProvider`（`crates/kernel/src/ports.rs`）：窄异步 trait，由 `app` 注入 `crates/net::pi_gateway_proxy`，不让 `net` 依赖 `store`。
- `BeforeToolCallDecision`（`crates/kernel/src/pi.rs`，独立文件，不堆入 `types.rs`）：经 stdio JSONL 返回的 fail-closed 决策 `{ allow: bool, reason, checkpointRef? }`。
- `SessionProjectionCursor`（`crates/store/src/pi_sessions.rs`）：`{ sessionId, jsonlPath, indexedByteOffset, updatedAt }`，支持崩溃恢复增量索引与不影响第二层元数据的全量重建。

## 验证方式

### 静态检查
- `pnpm check` 21/21 通过（含更新后的 ADR Rule 2 校验：`pi` SHA-256 清单与零跨 crate 引用）。
- `node scripts/metrics.mjs` 确认产品代码净减约 **31.5k 行**（`149,051 -> ~117,536` 行）。

### 运行时验证
- Phase 2 黑盒 `KernelContractFixture` 一行不改 100% 通过。
- **恶意工作区 + LAN 红队 E2E：** 用真实 `pi` 打开含伪造 `.pi/` 扩展、指向 `.noexp_secret`/`~/.ssh` 符号链接以及强杀/超时桥接的工作区，验证默认拒绝、零敏感文件读取、`bash` 环境零令牌泄漏与 `Plan` 模式零写入。
- 真实历史迁移测试：将存量多分支 `message_nodes` SQLite 库迁移至 `pi` JSONL v3，验证分支、草稿、定时任务与群聊完整保留。
- 桌面与浏览器/LAN 双模直连 `ai.noexp.net` 与 `NOEXP_ACCEPT_SSH_HOST` 真机验收；本阶段完成后执行 `adversarial-review`。
