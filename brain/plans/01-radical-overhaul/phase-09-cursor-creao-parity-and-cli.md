# 阶段 9：聚焦 Cursor / CREAO 对标与同内核 `noexp` CLI / RPC（硬顶 `<= +5,000` 行）

返回 [[plans/01-radical-overhaul/overview]]

## 目标

补齐 `pi-agent` 尚未自带的高频日常体验差距：Cursor 交互终端、`@file`/`@diff` 与逐 hunk 评审回滚、CREAO 外框交互，以及对标 Claude Code / Codex / Pi 的同内核 `noexp` 终端 CLI / `--rpc`。本阶段新增产品代码硬顶 **`<= +5,000` 行**，确保全仓库最终诚实产品代码 **`<= 74,100` 行**，严格守住 **`<= 74,525` 行（较 `149,051` 净减 `>= 50.3%`）** 红线。

*(以下重型扩展继续排除在主线之外：tree-sitter 文件监听索引、暴露局域网的本地 webhook、PDF/docx/xlsx 解析器与 Mermaid/LaTeX 渲染。)*

## 改动内容

- **交互式 `portable-pty` 终端与脱离会话注册表（对标 Cursor，`crates/drivers/src/terminal/`、`src/features/terminal/`）：**
  - 将 `drivers/src/terminal/` 从非 PTY 的 `sh -c` 升级为 `portable-pty`，支持交互式 CLI/TUI、窗口尺寸调整与用户显式批准的长时任务后台脱离。
  - 与类别 4 清理不变量保持自洽：脱离的 PTY 移交至 Terminal 面板可见的 `DetachedSessionRegistry`（提供 Stop/Kill 控件并在应用退出时整组终止进程树；未脱离回合仍严格满足 `owned_resources(run_id) == ∅`）。
  - `--lan` 模式下统一受远程安全策略管控并在界面显式提示。
- **`@file` / `@folder` / `@diff` 模糊补全与祖先/路径 glob 规则（对标 Cursor，`crates/app/`、`src/features/chat/`、内置 `pi` 扩展）：**
  - 扩展 Composer 的 `@` 选择器，除角色、技能、MCP 外支持工作区文件、目录与 `@diff` / `@git` 即时模糊补全。
  - 当匹配文件进入 `pi` 上下文时，动态加载祖先 `AGENTS.md` 与路径 glob 规则 `.noexp/rules/*.md`。
- **逐 Hunk 评审与 WAL 崩溃安全 `/undo` / `/redo`（对标 Cursor，`src/features/review/`、`crates/drivers/src/workspace_git/checkpoint.rs`、`crates/store/`）：**
  - 在统一 `ReviewPane` 中提供逐 hunk 接受/拒绝与按回合筛选差异。
  - 用 SQLite 预写意图记录（`UndoIntent`）绑定 `pi entryId` 与 `refs/noexp/checkpoints/*`：若 `/undo` 或 `/redo` 在分支切换与 Git 恢复之间崩溃，重启时按意图阶段自动补全或补偿，消除跨存储裂脑。
- **CREAO 外框与高频视图对标（`src/features/`、`src/ui/`）：**
  - 新增 50px 折叠图标侧边栏，将 Settings 抽屉升级为居中弹窗，新增通知铃铛浮层（汇总待审批 Ask、定时任务运行结果与真实模型指标），将最高频抽屉（`/apps` 角色、`/integrations` MCP 目录、`/skills`）升格为共享 Phase 4 `EntityView` 整页。
- **同内核 `noexp` 终端 CLI 与 `--rpc`（对标 Claude Code / Codex / Pi，`crates/server/Cargo.toml`、`crates/server/src/cli/`，约 450 LOC，零新 crate）：**
  - 在 `crates/server/Cargo.toml` 新增 `[[bin]] name = "noexp"`，不引入第 9 个 crate，直接装配同一套 `AppContext`，共用同一把 `ai.noexp.net` 系统钥匙串 App Key、`pi` 混合内核、`ego lite`、`cua-driver` 与 OpenSSH。
  - 提供子命令与模式：`noexp login`、`noexp status`、`noexp diagnose`、`noexp -p "<prompt>" [--cwd] [--ssh] [--model] [--mode]` 与 `noexp --rpc`（stdin/stdout JSON-line 事件流与 `ResolveAsk` 审批交互）。

## 关键数据结构

- `DetachedPtyEntry`（`crates/drivers/src/terminal/`）：`{ sessionId, masterPty, childPgid, label, startedAt }`，由应用级 `DetachedSessionRegistry` 托管并在退出时清理。
- `UndoIntent`（`crates/store/`）：`{ intentId, conversationId, targetPiEntryId, targetGitRef, stage: "pending" | "git_done" | "committed" }`，保证跨存储 `/undo`/`/redo` 崩溃安全。
- `MentionTarget`（`src/features/chat/`）：可辨识联合类型 `File | Folder | Diff | Role | Skill | McpTool`。
- `RpcInboundFrame` 与 `RpcOutboundFrame`（`crates/server/src/cli/rpc.rs`）：
  - `RpcInboundFrame = Prompt | Steer | FollowUp | ResolveAsk | Cancel`
  - `RpcOutboundFrame = Event(RunEvent) | Done { outcome } | Error { code, message }`

## 验证方式

### 静态检查
- `pnpm check` 21/21 通过（新增三语文案齐备、零内部词、零 `as` 断言、8-crate 单向依赖无破坏、`bindings.ts` 零 `bigint`）。
- **最终硬红线门禁：** `node scripts/metrics.mjs` 确认全仓库诚实产品代码 **`<= 74,525` 行**（规划目标 `<= 74,100` 行，较 `149,051` 净减 `>= 50.3%`）。

### 运行时验证
- 全量 `pnpm test`（含 `proptest`、`fast-check`、`KernelContractFixture`）与 `pnpm verify:formal`、`node bench/run.mjs` 全部通过（必过项零新增失败）。
- `ego-browser` 视觉与交互验收：50px 折叠边栏、居中 Settings 弹窗、通知铃铛、逐 hunk `ReviewPane` 与交互式 PTY 终端（三语 `en`/`zhCN`/`zhTW`）。
- `control-cli` 终端验收：`noexp status`、`noexp diagnose`、`noexp -p` 与 `noexp --rpc`（含 `ResolveAsk` 与取消）覆盖成功、失败、取消、空状态。
- 桌面与浏览器/LAN 双模真机实测（`ai.noexp.net` 与 `NOEXP_ACCEPT_SSH_HOST`）：`@file` 提问 -> 多处模糊编辑 -> 逐 hunk 评审 -> 崩溃安全 `/undo` -> 交互 PTY -> Streamable HTTP/OAuth MCP -> 同钥匙串 `noexp -p` 续跑。
