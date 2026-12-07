# 安全 `pi-agent` 混合架构契约、诚实 50% 代码预算与九阶段对标矩阵

返回 [[plans/01-radical-overhaul/overview]]

## 1. 诚实口径 >=50% 产品代码删减预算（防刷指标）

**基线（`main` @ `39cab433`）：** Rust 产品代码 `89,779` 行（待替换旧引擎层 `43,015` 行 + 留存后端 `46,764` 行）+ 前端 `src/` `59,272` 行 = **149,051 行产品代码**。
**Phase 4 锁定的统计口径（`scripts/metrics.mjs`）：** 产品代码必须同时计入 **全部 Rust 产品 `.rs` + 前端 `src/` `.ts/.tsx/.css` + 压缩三语 `.json` + 内置第一方 `pi` TS 扩展**，杜绝靠切换后缀或挪目录藏代码。
**硬红线目标：** 全部 9 阶段完成后，诚实产品代码严格 **`<= 74,525` 行**（净减 `>= 50.0%`）；本规划目标压至 **`<= 74,100` 行**（净减 **`>= 50.3%`**），预留 `425` 行缓冲，零用户功能缺失。

| 执行阶段与变更层 | 基线 LOC | 阶段目标 LOC | 净增减 | 阶段末累计 LOC | 说明 |
|---|---:|---:|---:|---:|---|
| **基线（`main` @ `39cab433`）** | 149,051 | 149,051 | 0 | **149,051** | Rust `89,779` + 前端 `59,272` |
| **Phase 1 到 2（研发提速、契约与留存 CE）** | 0 | 0 | 0 | **149,051** | Phase 1 仅改脚本/配置/测试；Phase 2 压平 52 个迁移（~1.8k 净减）统一计入 Phase 4B 留存后端减半，避免重复计算 |
| **Phase 3（安全 `pi-agent` 混合收敛）** | 43,015 | 11,500 | **-31,515** | **117,536** | 删 ~37k 旧循环/压缩/工作区工具/stdio MCP；增 ~5.5k 进程池/代理/桥接/投影器与内置 TS 扩展（计入统计） |
| **Phase 4A（`cua-driver` 替换 `agent-desktop`）** | 0 | 0 | **0** | **117,536** | 复用统一 stdio JSON-RPC 帧层并同波次删除 `AgentDesktopDriver` |
| **Phase 4B（诚实口径前后端减半）** | 106,036 | 56,600 | **-49,436** | **68,100** | 前端 `59,272 -> 33,200`（`-26,072`）+ 留存后端 `46,764 -> 23,400`（`-23,364`）；累计净减 `54.3%`，距 `74,525` 预留 `6,425` 行余量 |
| **Phase 5（`ai.noexp.net` GTM 闭环 + 首屏瘦身）** | 0 | <= 600 | **<= +600** | **<= 68,700** | 共享账户状态层、首屏一键登录/就绪条、常驻余额与对话内充值恢复，抵消默认首屏减负 |
| **Phase 6 到 7（主链路与存储 50x 到 1000x 提速）** | 0 | <= 400 | **<= +400** | **<= 69,100** | 保守延迟 checkpoint、SWR 目录、60Hz 流式切片、投影 FTS5、Qdrant 服务端索引 |
| **Phase 8（属性测试与 Kani / TLA+ 形式化证明）** | 0 | 0 | **0** | **<= 69,100** | 测试、`#[cfg(kani)]`、`formal/tla/` 与映射文档不计入运行时产品 LOC |
| **Phase 9（聚焦 Cursor / CREAO 对标 + `noexp` CLI / RPC）** | 0 | <= 5,000 | **<= +5,000** | **<= 74,100** | 含 `~450` 行 `crates/server/src/cli/`、`portable-pty`、`@file`/`@diff`、逐 hunk Review、WAL `/undo` 与 CREAO 外框 |
| **最终诚实产品代码总量** | **149,051** | **<= 74,100** | **>= -74,951** | **<= 74,100** | **严格满足 `<= 74,525` 硬上限（净减 `>= 50.3%`）** |

*(历史档案注：已放弃的备选方案 B 纯 Rust 在对标新增前即达 ~73.6k 行，无法在 50% 红线内容纳 Phase 5 GTM 与 Phase 9 对标/CLI；2026-12-03 已锁定方案 A-Hybrid 为唯一主线。)*

## 2. 安全 `pi-agent` 混合架构契约（已锁定 Option A-Hybrid）

已有原型分支 `claude/pi-only-20261203`（`de3111ee`）已实测验证性能收益：冷启动 46.6 ms、热发送至首字本地 RPC 约 8.7 ms、读延迟 p50 约 0.65 ms。Phase 3 起在保留速度与生态红利的同时，彻底修复该原型的全部安全、边界与存储缺陷：

| 边界 | Crate 归属（严守 `AGENTS.md` 单向图） | 锁定契约 |
|---|---|---|
| **固定 `pi` 二进制与进程池** | `crates/drivers/src/pi/`（经 `process.rs` 派生，ADR 更新 Rule 2）+ `crates/app/src/pi/` | 派生前校验 `third_party/pi/manifest.json` 的 SHA-256；维护 `<= 4` 温进程池，满载（fanout、群聊、定时任务、`delegate`）走显式 LRU 驱逐或排队背压；会话级文件锁防止 `/fork`/fanout 并发写同一 JSONL。 |
| **工具与门禁回调（`pi_bridge`）** | 零新增特权环回端口：复用 `pi` 既有 stdin/stdout JSONL 通道，由 `crates/app/src/pi/bridge.rs` 分发至 `core`/`store`/`drivers` | 暴露 `beforeToolCall`、`remember`、`ego_browser`、`ssh_exec`、`computer_*`（Phase 4A 切换至 `cua-driver`）、`delegate` 与记忆召回，不引入本地特权 HTTP 攻击面，不破坏 `net`/`store`/`drivers`/`core -> kernel` 单向 DAG。 |
| **默认 `Yolo` + 强制 fail-closed `Plan` + OS 沙箱** | 内置固定第一方 `pi` TS 扩展 + `crates/drivers/src/pi/` OS 沙箱 + `crates/core/src/guard/mode_policy.rs` | 默认交互模式锁定为 `Yolo`；`Plan` 只读模式强制保留且对超时、断连、加载失败与未知工具严格 fail-closed；默认禁用未审批工作区 `.pi/` 自动执行；OS 沙箱（macOS `sandbox-exec` / Linux Landlock / Windows 受限作业）禁读 `.noexp_secret`、`0600` 宫殿密钥与 `~/.ssh`，并从 `bash` 子环境剥离代理令牌；`AskGate` 保留用于 `--lan`、Computer Use 逐窗口审批与 RPC `ResolveAsk`。 |
| **唯一环回 LLM 网关代理** | `crates/net/src/pi_gateway_proxy.rs`（仅依赖 `app` 注入的 `kernel::CredentialProvider` trait） | 绑定 `127.0.0.1`、校验 Host/Origin、使用单回合 bearer token；由 Rust 内存注入 OAuth / App Key（原始密钥永不离开 Rust 内存），完整保留 `NET-050..062` 拒答码、OAuth 刷新、作用域 WS 连接池与 SSE 降级，并同步 `sub2api` 的 `docs/noexp-client/` 契约。 |
| **两层存储与旧历史迁移** | `crates/store/src/pi_sessions.rs`（经 `kernel::TranscriptEvent` DTO，由 `app` 驱动投影） | 第一层（对话记录）：`pi` JSONL v3 为唯一主源（直接获得 `/tree`、`/fork`、分支摘要、HTML/JSONL 导出），SQLite 维护带 `(session_id, byte_offset)` 游标的可重建 FTS5 与侧边栏索引，提供一次性幂等 `message_nodes -> JSONL v3` 迁移工具。第二层（产品元数据）：SQLite 继续作为草稿、定时任务、工作流、记忆宫殿与群聊路由主源。 |
| **统一 `AppContext` 复用（Desktop / Web / CLI）** | `crates/app` + `crates/server/src/cli/`（`[[bin]] name = "noexp"`，零新 crate） | 桌面壳、Web/LAN 服务与 Phase 9 `noexp` 终端 CLI / `--rpc` 装配同一套 `AppContext`，共用同一把 `ai.noexp.net` 钥匙串 App Key、`pi` 混合内核、`ego lite`、`cua-driver` 与 OpenSSH。 |

## 3. 全景对标矩阵（`pi` 原生 + Phase 4A/5/9 补建）

| 能力域 | Phase 3（`pi` 混合）直接获得 | Phase 4A / 5 / 9 补建（预算锁死在红线内） | 明确延后（独立后续计划） |
|---|---|---|---|
| **增长与商业闭环（`ai.noexp.net` GTM）** | 完整保留 `NET-050..062` 与 OAuth 刷新 | **Phase 5（`<= +600` 行）：** 共享账户状态层、首屏一键 "Sign in with NOEXP" 与能力就绪条、常驻余额胶囊、对话内 `NET-055`/`058`/`059` 直达充值与可分享配方 | 邀请返佣、渠道归因、在线配方广场、云端团队计费 |
| **后台桌面控制（Computer Use）** | 经 `pi` stdio JSONL 桥接与 `beforeToolCall` 拦截 | **Phase 4A（`~0` 净增）：** 持久化 `cua-driver mcp` 替换 `agent-desktop`，默认 `background` 投递、封闭解析 `ActionResult.effect`、保留全部 M7 隐私/逐窗口审批/急停护栏 | 无 |
| **编辑与主循环（对标 Cursor）** | 多处模糊 `edit`、无步数上限、steering/followUp、`/tree`、`/fork`、`Esc` 中断、内联 `!cmd` | **Phase 9：** `@file`/`@folder`/`@diff` 模糊补全与祖先 `AGENTS.md` / `.noexp/rules/*.md` 路径 glob 规则 | 完整 VS Code 编辑器、投机 Tab 补全 |
| **评审与回滚（对标 Cursor）** | JSONL v3 分支历史 | **Phase 9：** 统一 `ReviewPane` 逐 hunk 接受/拒绝；基于 SQLite WAL `UndoIntent` 的崩溃安全 `/undo` 与 `/redo` | 云端后台 Agent |
| **交互终端与无头 CLI（对标 Cursor / Claude Code / Codex）** | `bash` 尾部截断、`shellPath`、内联 `!cmd` | **Phase 9：** `portable-pty` 交互终端与 `DetachedSessionRegistry`；同内核 `noexp` CLI（`login`/`status`/`diagnose`/`-p`/`--rpc`） | 无 |
| **连接器与交互壳层（对标 CREAO）** | Streamable HTTP + OAuth MCP 连接器（`mcp.json`） | **Phase 9：** 50px 折叠图标侧边栏、居中 Settings 弹窗、通知铃铛浮层（待审批 Ask + 定时任务结果）、核心抽屉升格为共享 `EntityView` 整页 | tree-sitter 监听索引、LAN webhook、PDF/Office 解析、Mermaid/LaTeX |
