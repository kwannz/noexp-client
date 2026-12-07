# 阶段 2：根治透明令牌、沉淀 `DiffView` 并合并右侧单一审查面板（轨道 A）

返回 [[plans/02-ui-agent-ergonomics/overview]]

## 目标

合并原 Diff 基础设施与单一审查面板为一次闭环交付（台账编号 `UI-ERG-06`），严守“不为将来写代码”原则。根治全仓 25 处失效透明色令牌，消灭 3 套重复 Diff 渲染器，移除多余的 `diff` 标签页，同时完整保留 `working_tree` 实时未提交改动视图、手动检查点、Hooks 审批与行号引用能力（为计划 01 阶段 4B 提前减负，并给计划 01 阶段 9 的逐 Hunk 评审留出干净基底）。

## 改动范围

1. **从根因修复 `subtle` 与 `hairline` 透明令牌。**
   - 在 `src/index.css` 全部 4 套预设（浅色与深色）中为 `--bg-subtle` 与 `--border-hairline` 提供 RGB 通道与默认 alpha 组合，并在 `tailwind.config.ts` 接入 `<alpha-value>` 占位，彻底修复全仓 25 处 `bg-subtle/*`、`border-hairline/*` 失效问题，且不改变 ADR-019 Paper & Ink 原本色相。
2. **沉淀共享纯解析与 `DiffView` 原语（零孤儿导出）。**
   - 将 `src/features/workspace/diff.ts` 迁入 `src/core/diff.ts`，完整保留 `parseWorkspaceDiff` 的 C-quote 非 ASCII 路径解码、512 KiB 截断与 Git blob `revision` 锚点，并新增 `fromStructuredDiff` 适配器输出统一 `UnifiedDiffFile[]`。
   - 新建 `src/ui/DiffView.tsx`，只接受单一归一化输入 `UnifiedDiffFile[]`，默认 `sticky` 文件头（无冗余开关），行号槽按钮触发引用/批注，代码区恢复普通文本流以支持自由拖选复制，文件状态徽章走三语 i18n。
   - `src/features/fanout/FanoutComparisonBar.tsx` 改用 `parseWorkspaceDiff` + `src/ui/DiffView.tsx`，删除私有 `classifyDiffLines` 与重复 `<pre>` 渲染。
3. **无损合并 `diff` 与 `review` 标签页，补齐审查闭环。**
   - **保留 `working_tree` 视图防盲提交。** `ReviewPane` 范围选择器扩展为三档，分别是 `working_tree`（直接调用 `ipc.getGitDiff` 经 `parseWorkspaceDiff` 渲染全部未提交改动，含带 Git blob `revision` 的单行引用）、`this_turn` 与 `conversation`（结构化检查点 diff）。确保 `CommitFooter` 将要提交的每一行改动都肉眼可见。
   - **单层折叠结构替代二级子标签：** 不在 `ReviewPane` 顶部再套 3 个子标签，保持改动列表为主视区，下方/顶部以轻量可折叠区块呈现 Checkpoints（含手动命名创建与二步回滚）与 Hooks（通过 `SplitWorkspace` 传入 `hooksSlot: ReactNode`，避免 `features/review` 引用 `features/workspace` 类型）。
   - **收口单一检查点状态所有权：** 明确由 `useReviewStore` 统一驱动检查点列表与回滚（带可选 `truncateConversation`），`useWorkspaceStore` 仅保留工作区状态、绑定、worktree 与 hooks，消除两套 store 并行维护检查点的双写。
   - **修复 3 项审查交互缺陷与右侧壳层对齐 Codex / Claude Code。** 已保存批注通过行附属插槽直接锚定到目标区间末行下方并高亮行号槽；无变更文件时折叠 `CommitFooter` 提交表单；错误与通知横幅统一迁入 `src/ui/primitives.tsx` 的 `InlineNotice`。在 `ReviewPane` 头部直观展示当前 `branch` / `worktreeBranch` 上下文，并在每个文件头增加“在 Files 中打开”按钮（经 `SplitWorkspace` 回调切至 `files` 标签并调用既有 `openFile(scope, path)`，零跨 feature 导入）。同步将 `.workspace-tool-tabs` 激活下划线从孤立的 `--accent-emerald` 统一回主强调色，并修复 `SplitWorkspace.tsx:511` 最大化写死 `top-12` 遇顶部通知条错位遮挡 `TopNav` 的问题。
   - 从 `SplitPaneTab`（`src/core/layoutModel.ts`）与 `TOOL_REGISTRY`（`src/app/toolRegistry.tsx`）移除 `"diff"`（已核实 `splitTab` 不落 `localStorage`），将脏文件圆点迁移至 `review` 标签，删除 `WorkspaceDiffPanel.tsx` 与旧 `DiffFileBlock.tsx`。

## 关键数据结构

- `ReviewDiffScope`：`"working_tree" | "this_turn" | "conversation"`。
- `UnifiedDiffFile`（`src/core/diff.ts`）：统一描述原始 working tree diff 与结构化 checkpoint diff 的归一化模型（含可选 `revision`）。
- `ReviewPaneProps`：新增 `hooksSlot?: ReactNode`、`onQuoteDiffLine?: (quote: string) => void` 与 `onOpenFileInPane?: (relPath: string) => void`，严守 `src/features/*` 零互引。

## 验证

### 静态检查

- `pnpm check` 与 `pnpm typecheck` 通过（确认无跨 feature 导入、无孤儿导出、三语 i18n 与快照同步）。
- 迁移并跑通：`tests/workspace-quotes.test.mjs`（验证 C-quote 路径与 Git blob `revision` 锚点无回退）、`tests/tool-registry-real.test.mjs`（`toolArea` 移除 `"diff"`）、`tests/ui-audit-fixes.test.mjs`、`tests/permissions-terminal.test.mjs`、`tests/review-ws01.test.mjs`、`tests/review-plain-folder-real.test.mjs`、`tests/init-git-single-action.test.mjs`、`tests/i18n-catalog.test.mjs`。
- 对 `src/core/diff.ts` 补齐随机与边界样本校验（截断、非 ASCII 路径、空 diff）；待计划 01 阶段 2 引入 `fast-check` 后升级为属性测试。

### 运行时验证

- 用 `ego-browser` / `control-ui` 在 Paper & Ink 浅色与深色模式验收真实 Git 仓库：验证未打 checkpoint 的人工修改在 `working_tree` 视图完整可见、长文件滚动文件头吸顶、拖选复制代码不被按钮拦截、批注紧贴目标行下方、无改动时 `CommitFooter` 折叠、手动建检查点与回滚、以及非 Git 目录与运行中拒绝回滚的错误态。
- 阶段完成后执行 `adversarial-review`。
