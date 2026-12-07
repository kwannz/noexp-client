# 阶段 3：中间栏顶部减法与 Composer 收敛瘦身（轨道 A）

返回 [[plans/02-ui-agent-ergonomics/overview]]

## 目标

在不发明额外抽象包装层、也不破坏计划 01 阶段 9 `@` 补全规划的前提下，删掉顶部重复路径显示与欢迎页干扰顶栏，修补欢迎页两处全局状态误关条件，同时收敛 Composer 底部流式控件并把 962 行的 `Composer.tsx` 沿自然职责边界瘦身（台账编号 `UI-ERG-07` 与 `UI-ERG-08`）。

## 改动范围

1. **`UI-ERG-07`（顶部重复路径删除与欢迎页边界修复）：**
   - 直接做减法而非新建包装组件。非欢迎态本地会话下，`src/features/workspace/WorkspaceBar.tsx` 不再重复渲染与上方 `EnvironmentSwitcher` 完全相同的文件夹路径按钮，只保留 Git 分支、脏文件徽章、`Worktree`、`Review`、`Fanout`、`Terminal`、`Init Git` 等紧凑工作区动作，并与 `EnvironmentSwitcher` 同排收紧为单行自适应布局。
   - 严守 `FLAKY-FANOUT-01` 约束：欢迎态弹窗内 `localTools` 始终保持在异步 `recent` 列表上方，防止 `workspace-fanout-button` 垂直跳动。
   - 在 `showMainWelcome === true` 时隐藏 `WorkspacePanelHeader`（避免空白首页顶着 `Group` / `Side` 干扰栏），并删除右侧 Dock 底部重复的 `openSideAction` 按钮，只保留主聊天区单一 `Side` 入口。
   - 同时修补 `src/App.tsx:626-627` 两处全局态误关空白新会话首页的缺陷：`pendingApprovals` 仅过滤当前 `activeConvId`，`activeWorkflow?.stage === "awaiting_approval"` 同样校验归属当前会话；修正 `WorkspaceBar.tsx:63-68` 在 `conversationId === null` 时发起 `refreshStatus("")`。
   - 保持 `src/App.tsx` 行数低于当前 892 行（将欢迎态判定条件放进 `src/app/WorkspaceHome.tsx` 的 `showMainWelcome`）。
2. **`UI-ERG-08`（Composer 重复入口收敛与流式控件拆分）：**
   - **对齐计划 01 阶段 9：** 保留 `@` 菜单（`AtMentionMenu.tsx`）中的技能项，不与计划 01 阶段 9 扩展的统一 `MentionTarget` 发生冲突；改为移除 `@` 菜单中与底部开关重复的 `@ego lite` 条目，并把 `commandNotice` 与 `skillInjectNotice` 合并为单一轻量行内状态槽。
   - 将流式带草稿态并排的 `Inject now`、`Enqueue`、`Stop` 三个按钮收敛为“主发送动作（含快捷切换立即注入）+ 停止”双按钮组，减少窄屏折行。
   - 沿流式动作栏的自然边界将控制栏抽入同目录既有 `src/features/chat/ComposerActions.tsx`（或内部单职责子组件），使 `Composer.tsx` 明显远离 1,000 行上限，不设拍脑袋行数指标。

## 关键数据结构

- `showMainWelcome` 判定入参（`src/app/WorkspaceHome.tsx`）：收窄为当前会话专属的 `hasActivePendingApproval` 与 `hasActivePendingPlan`。
- `ComposerInlineNotice`：`{ kind: "command" | "skill"; text: string } | null`。

## 验证

### 静态检查

- `pnpm check` 与 `pnpm typecheck` 通过，确认 `src/App.tsx` 与 `Composer.tsx` 均健康低于 1,000 行上限，三语 i18n 与快照同步。
- 更新并通过：`tests/tool-panes-real.test.mjs`（含 `FLAKY-FANOUT-01` 垂直稳定断言）、`tests/ui-audit-fixes.test.mjs`、`tests/ssh-environment-real.test.mjs`、`tests/review-ws01.test.mjs`、`tests/review-plain-folder-real.test.mjs`、`tests/files-real.test.mjs`、`tests/permissions-terminal.test.mjs`、`tests/creao-composer-commands.test.mjs`、`tests/creao-composer-files-real.test.mjs`。
- 新增真实回归用例：后台其他会话存在待审批 Ask 或待审批 Workflow Plan 时新建空白会话仍展示 `WorkspaceHome`；`conversationId === null` 不请求空 ID。

### 运行时验证

- 用 `ego-browser` / `control-ui` 在 1440px 与 820px 视口截图核对欢迎页、本地 Git 会话、普通目录会话、SSH 会话以及流式带草稿态，确认顶部无重复路径、欢迎页留白干净、Composer 底部不乱折行。
