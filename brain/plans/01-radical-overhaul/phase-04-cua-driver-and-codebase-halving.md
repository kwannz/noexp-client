# 阶段 4：Computer Use 切换至 `cua-driver` 与诚实口径 >=50% 代码库减半

返回 [[plans/01-radical-overhaul/overview]]

## 目标

将 `cua-driver` 替换（Phase 4A）与诚实口径前后端减半（Phase 4B）放在同一波次推进：统一 stdio JSON-RPC 帧层只抽象一次，零重复建设；将产品代码总量从 Phase 3 后的 `~117,536` 行压至 **`~68,100` 行**（硬门禁 `<= 68,500` 行，较基线 `149,051` 净减 **54.3%**），为 Phase 5 到 9 的全部新增预算（合计 `<= +6,000` 行）留出充足余量。

## 改动内容

### Phase 4A：`cua-driver` 替换 `vercel-labs/agent-desktop`（`CUA-01..03`，净增 `~0` 行）

- **环境变量注册表同步（`crates/kernel/src/env.rs`、`README.md`）：**
  - 注册 `NOEXP_CUA_DRIVER_BIN` 并运行 `node scripts/check-env-registry.mjs --write` 同步 `README.md`；删除旧的 `ENV_AGENT_DESKTOP_BIN`。
- **重写 `CuaDriver` 与持久化进程管理（`crates/drivers/src/computer/`）：**
  - 实现 `kernel::ComputerDriver`，复用统一 stdio JSON-RPC 2.0 帧层，经 `crates/drivers/src/process.rs` 懒启并保活单个 `cua-driver mcp` 进程（支持 `CUA_DRIVER_RS_HOME` 隔离状态目录、崩溃后自动重启一次、`cancel_active` 整树终止），握手 `2025-06-18` MCP 协议。
  - 严格映射 `list_windows`、`snapshot`（`get_window_state`，含 `snapshot_id`、`elements`、`observations`）、`execute_action`（`click`/`type_text`/`set_value`/`press_key`/`hotkey`/`scroll`/`drag`，默认 `delivery_mode: "background"`，仅 `req.headed` 时切 `"foreground"`）与 `screenshot`。
  - 封闭解析 `ActionResult.effect`（`confirmed` / `partial` / `unverifiable` / `suspected_noop` / `refused`），遇到畸形或未知载荷必须报 `CMP-068`（绝不吞错）。
- **复用全部 M7 安全护栏并彻底清理旧驱动（`crates/drivers/src/computer/`、`src/features/computer/ComputerPane.tsx`）：**
  - 保留 `tree_diff.rs`、`image.rs`（1568px 缩放）及全部 M7 护栏（`CMP-040..068` 隐私应用黑名单、逐窗口审批、`Plan` 模式阻断、31 步上限、3 连同图停止、`Ctrl+Alt+Shift+Esc` 全局急停），经 Phase 3 的 `pi` stdio JSONL 桥接向模型暴露 `computer_*`。
  - 同波次删除 `AgentDesktopDriver`，更新 `ComputerPane.tsx`、三语 i18n 与真实 `cua-driver mcp` 协议子进程对端测试。

### Phase 4B：诚实口径 >=50% 代码库减半（净减 ~49,436 行）

- **先锁定诚实代码量口径（`scripts/metrics.mjs`）：**
  - 将全部 Rust 产品 `.rs`、前端 `src/` `.ts/.tsx/.css`、压缩三语 `.json` 与内置第一方 `pi` TS 扩展统一纳入产品 LOC 统计，杜绝靠换后缀藏代码。
- **前端代码减半（`src/` `59,272 -> ~33,200`，净减 ~26,072 行）：**
  - **紧凑三语 i18n（`src/core/i18n/`、`scripts/check-i18n.mjs`）：** 将 76 个冗长 TS 语言文件（`9,867` 行）压缩为紧凑三语词典加 `common.*` 命名空间，合并 189 处重复高频词（`Refresh`、`Cancel`、`Delete`、`Retry` 等），同步更新 `check-i18n.mjs` 保持完备性与占位符校验。
  - **自动类型 RPC 代理与单文件 `bindings.ts`（`src/core/transport/`、`src/core/bindings/`、`scripts/gen-bindings.mjs`）：** 用单文件 `bindings.ts` 加强类型 `ipc.<cmd>(args)` 代理替换 173 个手写包装方法与 189 个碎片绑定文件。
  - **声明式错误目录（`src/core/errors/index.ts`）：** 用声明式 `ERROR_MAP` 替代 220 行 `if (code === ...)` 链条。
  - **共享 UI 与状态层（`src/ui/`、`src/core/`、`src/features/*`）：** 抽离 `EntityDrawer`、`FilterSearchBar`、`ConfirmDeleteModal` 与防乱序覆写的 `createResourceStore<T>()`（严守 `src/features/*` 零互引），重构 18 个重复 CRUD 抽屉与 23 个雷同 store；合并 `WorkspaceDiffPanel.tsx` 进 `ReviewPane`；删除开发期残留的 `CodeMetricsTab.tsx`；合并 `useWorkspaceActions` 与 `useCodeWorkspaceActions` 并精简 `App.tsx`/`Composer`/`ChatStream`。
- **留存后端减半（`crates/` `46,764 -> ~23,400`，净减 ~23,364 行，含 Phase 2 迁移压平净减）：**
  - **保留 crate 边界 trait、裁剪无调用方死方法（`crates/kernel/src/ports.rs`、`crates/store/`、`crates/drivers/`）：** 保持 8-crate 单向图完整，删除 Phase 3 移除旧 `core` 后失去调用方的端口方法与透传实现。
  - **5 文件密钥子系统合一（`crates/store/src/secrets.rs`）：** 将 `secrets*.rs`（`1,626` 行）收拢为 ~450 行单一模块，完整保留 `SlotRecord` 代际合并（`CE-04`）、单一系统钥匙串条目与按宫殿 `0600` 密钥文件。
  - **留存表泛型 SQLite CRUD（`crates/store/src/`）：** 用强类型 `SqliteRepo<T>` 替代 16 个文件重复的按列号 `row.get(0..N)` 样板。
  - **精简命令分发并移除 `code_metrics.rs`（`crates/app/src/`、`crates/server/src/routes_monitor.rs`）：** 用声明式 `RpcHandlerTable` 替换剩余 5 跳分发仪式代码，将 monitor REST 端点收敛进 `/api/command`，删除内置 `crates/app/src/code_metrics.rs`。
  - **统一驱动 stdio JSON-RPC 帧层（`crates/drivers/src/`）：** 在 `pi`、`ego`、`cua-driver` 驱动间共享子进程 JSON-RPC 帧与生命周期封装，移除 `crates/net/src/sse.rs` 中与 `chrono` 重复的手写 RFC 日期解析。
- **安全合并留存 Rust 集成测试二进制（`crates/*/tests/`）：**
  - 先审计所有留存集成测试的进程全局状态修改（`NOEXP_*`、`OnceLock`、钥匙串模式、`cwd`），涉及全局状态的保留独立二进制，其余纯隔离测试按 crate 合并为单一 `tests/integration.rs`，使 `cargo test` 链接提速 5x 到 10x。

## 关键数据结构

- `CuaActionEffect`（`crates/kernel/src/computer.rs`，独立文件）：封闭枚举 `Confirmed | Partial | Unverifiable | SuspectedNoop | Refused`，畸形响应统一映射 `CMP-068`。
- `TypedCommandMap`（`src/core/bindings.ts`）与 `RpcHandlerTable`（`crates/app`）：Rust RPC 处理函数到前端 `ipc.<cmd>()` 的单一事实源。
- `ResourceStore<T, F>`（`src/core/createResourceStore.ts`）：带请求代际防乱序覆写的泛型 Zustand store 工厂。
- `SqliteRepo<T>`（`crates/store`）：面向留存第二层元数据表与第一层投影索引的泛型 CRUD 辅助。

## 验证方式

### 静态检查
- `pnpm check` 21/21 通过（含更新后的 `check-i18n.mjs`、环境变量注册表、`typescript-best-practices` 零 `as` 断言、`bindings.ts` 零 `bigint`）。
- `node scripts/metrics.mjs` 确认诚实产品代码压至 **`<= 68,500` 行**（目标 `~68,100`，净减 `54.3%`）。

### 运行时验证
- 全量 `pnpm test`（含 `KernelContractFixture`、`proptest`、`fast-check` 与真实 `cua-driver mcp` 协议对端测试）与 `node bench/run.mjs` 全绿。
- 本机安装 `cua-driver` 后在 Tauri 桌面壳针对两个真实窗口实测后台点击、输入、截图、隐私应用拦截与全局急停（未安装则如实记为未测并附协议子进程测试证据）。
- 通过 `ego-browser` 在桌面与浏览器/LAN 双模下对全部整合抽屉、`ReviewPane`、`ComputerPane` 及三语（`en`/`zhCN`/`zhTW`）做视觉与交互验收；本阶段完成后执行 `adversarial-review`。
