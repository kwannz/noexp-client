# 计划 02：面向 Agent 工作流的 UI 交互优化（对标 Cursor、Codex 与 Claude Code）

## 背景

`noexp` 的 Paper & Ink 默认主题、4 套开源可变字体、统一 `--dur-*` 动效令牌和 `usePresence` 退场体系已经成型，视觉识别度并不弱。影响日常编码效率的是四类交互短板：

1. **工具执行黑盒化。** Agent 执行工具期间，聊天流只展示单行耗时胶囊，看不到工具名、参数摘要和结果。
2. **右侧审查分裂且渲染器三写。** 右侧并存 `diff` 与 `review` 两个标签，且 `DiffFileBlock`、`WorkspaceDiffPanel`、`FanoutComparisonBar` 各自维护一套 Diff 渲染器。`DiffFileBlock` 用 `<button>` 包裹代码行阻断拖选复制，批注堆叠在文件末尾，无变更时 `CommitFooter` 常驻占屏，`subtle` 与 `hairline` 缺少 RGB 通道定义导致 25 处 `/opacity` 修饰符失效。
3. **顶部与输入框过密。** 非欢迎态对话上方连叠 4 层横向条，`EnvironmentSwitcher` 与 `WorkspaceBar` 重复显示路径，`Composer.tsx` 体积已达 962 行（逼近 1,000 行红线）。
4. **键盘流断裂与显式交互 Bug。** `⌘K` 打开的 `ModelCommandPalette` 无搜索框也无键盘导航；同时已证实 5 处现存交互 Bug（`Escape` 绕过设置未保存拦截、`TopNav` `new URL()` 缺容错、`ReasoningEffortPill` 点外部不关闭、流式入队绕过 `submitDraft()`、中屏打开分屏绕过侧栏自动收起）。

经外部 `claude -p` 三视角（Skeptic、Architect、Minimalist）对抗性评审并结合 [[plans/01-radical-overhaul/overview]] 的在途进度，本计划收口为 **双轨 6 阶段**，彻底消除与计划 01 的重复建设与返工。详见 [[plans/02-ui-agent-ergonomics/adversarial-review-verdict]]。

## 范围与双轨排期

### 轨道 A：零返工纯前端立即可执行（阶段 1 到 4）

直接基于当前 `main` 落地，与计划 01 零冲突，且提前承接计划 01 阶段 4B 中“合并 `WorkspaceDiffPanel` 进 `ReviewPane` 与精简 `Composer`”的前端工作：

- 阶段 1：以“一问题一台账编号一失败测试一提交”修复 5 处已证实前端交互 Bug 并清理死 `AskBanner` 挂载。
- 阶段 2：根治 `subtle`/`hairline` 的 RGB 透明令牌，沉淀 `src/core/diff.ts` 与 `src/ui/DiffView.tsx`，合并 `diff` 与 `review` 标签页，对齐 Codex / Claude Code 右侧能力（保留 `working_tree` 原始改动视图、展示当前 branch/worktree 上下文、文件头一键跳转 `Files`、可折叠检查点与 Hooks 区块、修复最大化顶栏错位与激活下划线色）。
- 阶段 3：去掉顶部重复路径展示与欢迎页多余 `WorkspacePanelHeader`，修补全局审批和工作流误关欢迎页的边界条件，收敛流式多按钮并瘦身 `Composer.tsx`（保留 `@` 菜单中的技能项以对齐计划 01 阶段 9）。
- 阶段 4：抽出无头键盘列表 Hook `src/ui/useCommandList.ts` 供 `GlobalSearch` 与 `ModelCommandPalette` 共用，升级 `⌘K` 为带搜索、滚动与注入式工具跳转的键盘命令面板。

### 轨道 B：对接 `pi` 内核与流式切片（阶段 5 到 6，排在计划 01 阶段 3 与阶段 6 之后）

严禁在计划 01 阶段 3 即将删除的旧 Rust `crates/core/src/run/*` 循环里写一次性事件发射，也不在已决定压平迁移的数据库上新增 v053 增量迁移。待计划 01 阶段 3（`pi --mode rpc` 混合内核）与阶段 6（`StreamingBufferSlice` 独立流式切片）就位后，一次性落地：

- 阶段 5：建立内核无关的轻量工具摘要投影契约（`RunEvent::Tool` 仅传脱敏摘要、写入 `StreamingBufferSlice` 不触碰 `setTreeView`、树视图只带摘要、展开卡片按需懒加载完整参数与输出、显式 `Interrupted`/`NotRun` 状态，发射端与前端消费端同阶段原子交付）。
- 阶段 6：落地聊天流 `ToolCallTimeline` 行内工具时间线、多回合安全的 `ReasoningCard` 自动折叠与 `run:tool` 驱动的实时委派卡片刷新。

### 明确排除

- 推翻 ADR-019 的 Paper & Ink 默认主题、左侧栏（232px）、中间栏（680px、24px 输入框圆角、衬线问候）及 4 套字体。
- 引入 Monaco、CodeMirror、xterm 或 Radix 重型依赖来把 `FilesPane` 改造成多标签 IDE 编辑器。
- 将模型选择器从 `TopNav` 搬入 `Composer`。
- 在计划 01 阶段 3 前改动 `crates/core/src/run/*` 或新增数据库增量迁移。
- 本计划不含逐 Hunk 接受/拒绝、双栏 Diff（归属计划 01 阶段 9 统一实施，阶段 2 的 `DiffView` 设计为其留出清晰边界），以及列举/切换已有 Git worktree 与主仓 Handoff（当前后端仅有 `create_git_worktree`，缺少 `list_git_worktrees` 命令，记为独立后端后续项）。

## 约束与架构方案对比

### 硬性约束

- **ADR-010 与台账纪律（`AGENTS.md`）。** 设计获批后实施；每项独立缺陷或特性在 `docs/fix-ledger.md` 登记编号（如 `UI-ERG-01..`），遵循“一个问题一个编号、一条先红后绿测试、一次提交”，完成后同步更新 `docs/CHANGELOG.md` 与 `README.md`。
- **ADR-019、ADR-013 与 ADR-014 边界。** 延续 Paper & Ink 与 CREAO 左中栏，模型目录仅取实时同步结果且诚实标注价格不可用，运行写文件期间拒绝回滚、单文件撤销与提交。
- **层边界与零死代码（`AGENTS.md`）。** 前端 `src/features/*` 之间零互引，且 `src/features/*` 不反向导入 `src/app/*`（跨 feature 能力由 `src/app/` 经 `ReactNode` 插槽或回调注入）；共享纯逻辑放 `src/core/`，共享组件放 `src/ui/`；单文件不超过 1,000 行，新增导出须有同提交产品调用者；i18n 三语与 `tests/data/i18n-catalog-snapshot.json` 同步；TS 绑定经 `scripts/gen-bindings.mjs`（`cargo test -p app --lib`）生成且零 `bigint`。
- **`fast-check` 依赖前提。** 当前 `package.json` 尚未安装 `fast-check`。轨道 A 的解析器与状态机先用 Node 内置测试框架覆盖边界与随机样例；属性测试接入统一等待计划 01 阶段 2 引入 `fast-check` 后补齐，不在本计划擅自新增依赖。

### 关键架构取舍

**工具卡片落点与载荷边界（轨道 B）。**
1. 方案 A（已选）：在计划 01 阶段 3 的 `pi` RPC 桥接与阶段 6 的 `StreamingBufferSlice` 上实现一次。流式事件与对话树仅带脱敏摘要，展开时懒加载完整输出，发射端与消费端同阶段交付。零返工、零 MB 级树刷新膨胀、零 `checkSequence` 断层、零局域网明文泄密。
2. 方案 B（已否决）：立即在旧 Rust `tool_batch.rs` 加事件并在 `run_items` 加 v053 迁移、在树视图里直塞完整 `arguments`/`output`。对抗评审证实会造成 100% 返工、树刷新膨胀、跨分叉丢列与明文参数外泄。

**Diff 与 Review 合并策略（阶段 2）。**
1. 方案 A（已选）：直接合并原 Diff 基础设施与单一 Review 面板为一个交付阶段，在 `ReviewPane` 内保留 `working_tree` / `this_turn` / `conversation` 三种范围（杜绝用户盲提交未纳入 checkpoint 的改动），用可折叠 Checkpoints 与 Hooks 区块替代嵌套二级标签页，从 `SplitWorkspace` 传入 `hooksSlot: ReactNode`。
2. 方案 B（已否决）：拆分两个阶段先写预留插槽 props，或丢弃 `working_tree` 视图只留 checkpoint diff。前者违反“不为将来写代码”，后者会导致提交前看不到真实工作区改动。

**`⌘K` 命令面板归属（阶段 4）。**
1. 方案 A（已选）：抽象共享无头 Hook `src/ui/useCommandList.ts` 给 `GlobalSearch` 与 `ModelCommandPalette` 共用；应用级工具跳转动作由 `src/app/AppDrawers.tsx` 注入 `ModelCommandPalette`，保持 `features/` 零依赖 `app/`。
2. 方案 B（已否决）：在 `features/models/` 内直接导入 `src/app/toolRegistry.tsx`，或把异步全局搜索与本地模型列表揉成单个弹窗。

## 适用技能

仅列出当前环境实际安装的技能：

- `how` 在进入不熟悉模块（尤其是阶段 5 对接 `pi` 桥接与 `StreamingBufferSlice`）前建立完整心智模型。
- `typescript-best-practices` 贯穿全部前端 `.ts`/`.tsx` 阶段（阶段 1 到 6）。
- `ego-browser` 与 `control-ui` 用于真实浏览器截图、DOM 键盘流与视口验收。
- `adversarial-review` 在阶段 2（合并审查面板）与阶段 5（跨端工具投影契约）完成后运行外部跨模型复审。
- `deslop` 与 `unslop` 用于提交前代码瘦身与界面文案打磨。

## 实施阶段

1. [[plans/02-ui-agent-ergonomics/phase-1-shell-interaction-bugs]] 轨道 A：5 个独立原子提交修复已证实前端交互 Bug 并清理死挂载（`UI-ERG-01..05`）
2. [[plans/02-ui-agent-ergonomics/phase-2-unified-review-and-diff]] 轨道 A：根治透明色令牌、沉淀 `src/core/diff.ts` 与 `src/ui/DiffView.tsx`、合并 `diff`/`review` 并保留 `working_tree` 视图（`UI-ERG-06`）
3. [[plans/02-ui-agent-ergonomics/phase-3-chrome-and-composer-subtraction]] 轨道 A：消除顶部重复工作区路径与欢迎页干扰、修全欢迎页守卫并瘦身 `Composer.tsx`（`UI-ERG-07..08`）
4. [[plans/02-ui-agent-ergonomics/phase-4-command-palette-upgrade]] 轨道 A：沉淀 `useCommandList` 无头 Hook 并升级 `⌘K` 为带搜索、滚动与工具跳转的键盘命令面板（`UI-ERG-09`）
5. [[plans/02-ui-agent-ergonomics/phase-5-pi-tool-projection-contract]] 轨道 B（计划 01 阶段 3 与 6 之后）：基于 `pi` RPC 与 `StreamingBufferSlice` 原子落地轻量工具摘要投影契约与懒加载详情（`UI-ERG-10`）
6. [[plans/02-ui-agent-ergonomics/phase-6-inline-tool-timeline-ui]] 轨道 B：落地聊天流行内 `ToolCallTimeline`、多回合安全的思考块折叠与 `run:tool` 驱动的实时委派刷新（`UI-ERG-11`）

参考文档：
- [[plans/02-ui-agent-ergonomics/adversarial-review-verdict]] 外部 `claude -p` 三视角对抗性评审裁决与 Lead Judgment。
- [[plans/02-ui-agent-ergonomics/testing]] 分层测试、Chromium 真实 DOM 回归与真机双模验收矩阵。

## 全局验证命令

- 静态与契约门禁：`pnpm check`、`pnpm typecheck`、`pnpm test:ts`、`pnpm test:rust`（阶段 5 同步核对 `pnpm gen:bindings` 零漂移）。
- 性能与必过基准：`node bench/run.mjs`（必过项零新增失败）。
- 双模真机与视觉验收：桌面端（`pnpm tauri:dev`）与浏览器/局域网端（`crates/server`）按各阶段触及面在真实 Chromium/桌面窗口验收成功、失败、取消、空状态四种场景。
