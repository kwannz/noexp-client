Back to [[plans/03-ui-ia-redesign/overview]]

# 阶段 2：两层容器外壳、`/memory` 与 `/tasks` 同切片全页化及状态机加固

## 目标

先为逼近 1,000 行门禁的 `src/App.tsx` 轻量减负，随后在一个零断层切片内完成两层容器外壳搭建：同步将 `MemoryPalaceDrawer` 与 `TasksHubDrawer` 升级为 `/memory` 与 `/tasks` 全页视图（绝不留“主区隐藏+弹抽屉”的坏中间态），提升全局后台任务订阅解决 `tasks` 单入口冲突，并彻底堵死 `useLayoutStore` 覆盖层切换绕过设置 D-04 脏草稿、隐藏页面按键重渲染与悬空弹窗的竞态。

## 变更范围

- **`src/App.tsx` 前置减负（守住 1,000 行门禁）**：
  - 从 `src/App.tsx`（现 856 行）抽出 `src/app/useGroupRoomActions.ts`、`src/app/useMediaStudioActions.ts` 与 `buildSidebarAccountSummary`，并对 `toolServices` 做稳定 `useMemo`，将 `App.tsx` 压至 650 行以内，消除顶层 context 抖动。
- **两层容器路由与同切片全页化（`src/core/layoutStore.ts`、`src/app/EntityPages.tsx`、`src/app/toolRegistry.tsx`）**：
  - 扩展 `EntityPageId = "roles" | "skills" | "memory" | "plugins" | "tasks"`，映射 `/apps`、`/skills`、`/memory`、`/integrations`、`/tasks`。
  - **同切片完成两页外壳切换**：
    - `src/features/memory/MemoryPalaceDrawer.tsx`：外层 `<EntityDrawer>` 换为 `<EntityView>`，桌面采用两栏主从布局（左宫殿与会话挂载，右检索录入与全高条目列表，告别 `max-h-[300px]` 裁切），保留全部 SQLite/Qdrant 与 0600 密钥逻辑。
    - `src/app/TasksHubDrawer.tsx`（原地升级不留兼容重导出，避免触碰门禁 #10）：外层 `<Drawer>` 换为 `<EntityView>`；子页签按高频重排为 `schedules`（定时任务）/ `workflows`（运行与计划）/ `tasks`（工作任务，无损保留 Todo 与 WorkTaskTree）。默认落点逻辑**仅在无显式目标页签的入口回调（`onEntry`）执行一次**（若当前 `activeBgCount > 0` 或有待批计划则落 `workflows`，否则 `schedules`），严禁写入 `useEffect` 避免后台 SSE 劫持用户表单。
  - **解决 `tasks` 单入口冲突与全局后台订阅（关键修复）**：
    - 将 `useWorkflowStore.subscribeBackgroundJobs()` 与初始刷新提升至 `src/app/useRunEvents.ts`（确保后台任务流永不断开）。
    - `tasks` 在 `TOOL_REGISTRY` 中唯一归属 `entry: "sidebar"`（持唯一 `data-tool-entry="tasks"`）；顶栏 `BackgroundTasksPill` 降级为纯条件状态指示器（仅 `activeBgCount > 0` 时显现，**不带 `data-tool-entry`**，点击调用 `openTasksTab("workflows")`）。
  - 注意：`diagnostics` 与 `rules` 仍在本阶段保持既有抽屉正常工作，留待阶段 3 与分类设置原子合入，保证本阶段零功能空窗、零孤立导出。
- **覆盖层互斥、D-04 防绕过与性能收口**：
  - 在 `toolRegistry.tsx` / `layoutStore.ts` 统一收口所有会关闭或替换 `"settings"` 的入口（含 `⌘K`、点顶栏 `budget`、切全页）：当 `activeDrawer === "settings"` 时，所有覆盖层切换均经由 `requestSettingsClose()` 触发 D-04 脏草稿确认（同时保留浏览器 `popstate` 历史导航下设置草稿不丢失的既有契约）。
  - `openTool(page)` 自动关闭会话抽屉 `"budget"` 与 `modelPaletteOpen`；`TopNav`、`SidebarNav`、`NotificationsPopover`（补齐 `dismissSignal`）与 `EnvironmentSwitcher` 均监听 `activePage`/`activeDrawer`/`modelPaletteOpen` 自动收起。
  - `EntityPages` 内的重型订阅（如 `TasksHubDrawer.tsx:33` 对主输入框草稿 `mainDraft` 的订阅）下沉至 `open` 守卫内部子组件，消除隐藏页随打字重渲染。
  - 50px `SidebarRail` 与侧栏一级导航同步展示 5 大中心页（`/apps` `/skills` `/memory` `/integrations` `/tasks`），并更新 `TopNav.tsx:264` 兼容 `activePage`。

## 数据结构与契约

- `EntityPageId = "roles" | "skills" | "memory" | "plugins" | "tasks"`
- 本阶段 `DrawerId = "settings" | "budget" | "diagnostics" | "rules"`（阶段 3 再收口为 `"settings" | "budget"`）。
- `Escape` 弹栈顺序：`modelPalette > activeDrawer > activePage > compactSplit > compactSidebar`。

## 验收标准

### 静态检查
- `pnpm check` 24 项全过（`App.tsx <= 700` 行，零孤立导出，零跨 feature 引用）、`pnpm typecheck`、`pnpm build` 通过。
- **同阶段同步更新测试与基准**：`tests/layout-store-single-owner.test.mjs`、`tests/tool-registry-topnav.test.mjs`、`tests/tool-registry-real.test.mjs`、`tests/ui-redesign.test.mjs`、`tests/web-shell-monitor.test.mjs`、`tests/p9-chrome-real.test.mjs`（扩展验证 `/memory` `/tasks`）、`bench/app-eval/fixture.mjs` 与 `bench/scenarios-100/lib/ui.mjs`（`S081`/`S083`/`S084`）。

### 运行时验证
- 在 1440×900 与 390×844 下实测：
  - 5 个中心页均全页打开并同步 URL、前进/后退与 `Escape` 焦点归还，零空屏与旧抽屉错位；
  - 在「设置」修改 API Key 后按 `⌘K` 或点顶栏 Budget，确认 D-04 确认条拦截且明文草稿不丢失；
  - 未打开 `/tasks` 时在对话启动后台任务，验证顶栏条件指示器实时亮起，点击直达「运行与计划」；从通知弹层点击定时任务结果直达「定时任务」不被拉走；
  - 50px `SidebarRail` 宽度恒为 `50px`，每个工具 `data-tool-entry` 计数严格等于 `1`。
