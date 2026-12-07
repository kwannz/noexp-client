Back to [[plans/03-ui-ia-redesign/overview]]

# 阶段 3：Portal 模态栈基建 + 5 域纯保存模型分类设置与规则/诊断收纳

## 目标

先加固 `Dialog` 的 Portal 与全局 LIFO 模态栈以根治嵌套确认弹窗的 `Escape` 劫持和 `transform` 裁剪，再将长单页 `SettingsDrawer` 重构为 **5 个保存模型纯净的分类视图**，同提交收纳 `Rules` 与 `Diagnostics/Monitor/Feedback`（含既有全量本机能力探针），并顺势删除抽空后的冗余 `SidebarMoreMenu` 与 `EntityDrawer` 抽屉壳，实现净减代码与零功能删减。

## 变更范围

- **基础模态栈加固（`src/ui/primitives.tsx`）**：
  - 为 `Dialog` 接入 `createPortal(..., document.body)`（带 SSR 安全降级）并维护全局轻量 LIFO 模态栈，确保仅栈顶 `Dialog` 响应 capture 阶段 `Escape` 与 `Tab` 焦点陷阱，彻底解决设置弹窗内嵌 `ConfirmDeleteModal` 按 `Escape` 误关外层设置及被 `overflow-hidden`/`transform` 裁剪的问题。
- **5 域单一保存模型分类设置（`src/features/settings/SettingsDrawer.tsx`、`src/app/toolRegistry.tsx`、`src/core/layoutStore.ts`）**：
  - 保留居中宽弹窗 `data-testid="settings-modal"`（宽 `min(920px, 94vw)`、高 `min(84vh, 760px)`，`< 640px` 左侧分类转为顶部横向滚动条）。
  - 直接在 `src/app/toolRegistry.tsx` 的 `SettingsTool` 中通过 `rulesSlot` / `developerSlot` 组装跨特性组件（严守 `features/settings ↛ features/rules|diagnostics`，不新造单调用点包装文件）：
    1. **账号与模型（草稿保存）**：NOEXP 账户登录/注册/余额 + API Key + 网关测试 + 默认模型 + 同步目录 + 模型路由（`ModelRoutingSection`），保持“改 Key → 测连通 → 同步模型 → 选默认模型”同屏零跳转。
    2. **常规与外观（即时生效 + 桌面更新独立保存）**：亮/暗/跟随系统 + 4 套主题预设 + 三语切换 + 桌面自动更新（仅桌面端显示）+ 折叠的只读压缩偏好（`CompactionSection`）；零 Web 空壳页、零 M9/M10 未来占位文案。
    3. **指令与权限（草稿保存）**：全局自定义指令（`globalUserRules`）+ 默认权限模式（`PermissionsSection`）+ 高级自愈重试（100% 纯草稿保存型，绝不混入即时写库组件）。
    4. **安全护栏（即时生效）**：嵌入 `RulesDrawer(embedded)`，独立管理护栏规则与例外，保存模型纯粹。
    5. **开发者与诊断（即时生效）**：嵌入 `DiagnosticsHubDrawer(embedded)`，聚合 Trace 与一键自检（复用已有 `run_diagnose` 实时展示存储、凭据、网关、`ego`、`cua-driver`、SSH、pi 状态，零重复探针）/ 监控看板与版本里程碑 / 问题反馈与官方工单上报。
  - **非滚动全局错误与 D-04 保护区（关键修复）**：
    - 将 `confirmDiscard`（D-04 确认条）、`SaveErrorNotice`、以及跨分类校验阻断提示（如 `updates.invalid`）固定在模态框**非滚动页眉/页脚**，防止切到其他分类后静默禁灰保存按钮或确认条滚出可视区。
    - 底部「取消 / 保存更改」栏在草稿型分类或任意时刻 `isDirty === true` 时清晰呈现并标注未保存提示，不在无脏态的诊断/护栏页误导用户。
    - `openSettingsForGateway()` 在 store 事务内原子切换 `settingsSection = "account"` 并递增 `focusApiKeyNonce`，`SettingsDrawer` 在 `"account"` 分类挂载后聚焦 `apiKeyInputRef`。
- **同提交收口与减法清理（零孤立导出）**：
  - 将 `DrawerId` 收敛为 `"settings" | "budget"`；`diagnosticsRouting.ts` 的 6 个入口与 `ErrorToast` 全部改派 `openSettingsSection("developer", subTab)`；`src/App.tsx:704` 同步改派。
  - 删除失去导航意义的 `SidebarMoreMenu`（翻转侧栏与重置布局并入侧栏顶部轻按钮或设置「常规与外观」）；将唯一剩余的会话级抽屉 `TokenBudgetDrawer` 改为直接使用 `<Drawer>`，删去 `EntityDrawer` 不再使用的抽屉分支与单薄透传冗余，并同步清理 `RulesDrawer` / `DiagnosticsHubDrawer` 中的 `tr()` 旁路。

## 数据结构与契约

- `SettingsSectionId = "account" | "general" | "instructions" | "rules" | "developer"`
- `DrawerId = "settings" | "budget"`
- `openSettingsSection(section: SettingsSectionId, diagnosticsTab?: DiagnosticsHubTab)` 纳入 `useLayoutStore`。

## 验收标准

### 静态检查
- `pnpm check` 24 项全过（零孤立导出、零跨 feature 引用、单文件 `<= 1,000` 行）、`pnpm typecheck`、`pnpm build` 通过，三语词典与 `i18n-catalog-snapshot.json` 同提交更新。
- **同阶段同步更新测试与基准**：`tests/helpers/settingsDraft.mjs`（`S082`）、`tests/shell-ux.test.mjs`、`tests/p9-chrome-real.test.mjs`、`tests/settings-runtime-copy-real.test.mjs`、`tests/compaction-availability-real.test.mjs`、`tests/reasoning-metadata-real.test.mjs`（`S012`）、`tests/motion-app-real.test.mjs`、`tests/tool-registry-topnav.test.mjs`、`tests/tool-registry-real.test.mjs`、`bench/app-eval/visual.mjs`（`S085`）。

### 运行时验证
- 在桌面端与 Web/LAN 端（1440×900 与 390×844）实测：
  - 5 个分类切换顺滑，Web 端无任何空壳分类或假预告；
  - 在「安全护栏」或「开发者与诊断 → 反馈」打开 `ConfirmDeleteModal` 后按 `Escape`，确认仅关闭删除确认弹窗，外层设置中心不关闭；
  - 在「账号与模型」编辑 API Key 后切去「指令与权限」再按 `Escape`，确认顶部固定 D-04 确认条立即显现且不随滚条丢失；
  - 在「开发者与诊断」停留并关闭后，触发网关未配置引导 `openSettingsForGateway()`，确认自动切回「账号与模型」并精准聚焦 API Key 输入框；
  - 触发报错 Toast 点「查看轨迹」与「反馈问题」，确认精准落入「开发者与诊断」对应子页签。
