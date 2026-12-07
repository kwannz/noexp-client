# 阶段 1：5 个原子提交修复已证实前端交互 Bug 并清理死挂载（轨道 A）

返回 [[plans/02-ui-agent-ergonomics/overview]]

## 目标

在不改变任何视觉布局或后端协议的前提下，按 `AGENTS.md`“一个问题一个编号、一条先红后绿测试、一次提交”纪律，通过 5 个独立小提交一次性修掉审计中已证实的 5 处前端交互 Bug，并清理右侧死 `AskBanner` 挂载。

## 改动范围（5 个独立原子提交）

1. **`UI-ERG-01`（`Escape` 恢复 Settings 未保存拦截）：** `src/App.tsx` 传给 `useGlobalShortcuts` 的 `onCloseDrawer` 由 `closeTool` 改为 `requestCloseTool`，使键盘 `Escape` 与点击遮罩一致触发脏表单确认。
2. **`UI-ERG-02`（`TopNav` 网关地址解析容错）：** `src/app/TopNav.tsx` 解析 `config.gatewayBaseUrl` 时提取安全 host 解析辅助函数，畸形地址不再击穿顶栏渲染。
3. **`UI-ERG-03`（`ReasoningEffortPill` 弹层关闭补全）：** `src/features/chat/ReasoningEffortPill.tsx` 接入与同排 `PermissionModePill` 一致的 `dismissSignal?: boolean`、点击外部收起、`Escape` 关闭与 `!onChange` 禁用态。
4. **`UI-ERG-04`（流式入队与发送校验统一）：** `src/features/chat/Composer.tsx` 的流式入队按钮与 `Enter` 共用 `submitDraft()` 守卫，拦截 `/slide`、`/compact` 等本地命令误入队列；群聊无 `onQueueSend` 时不静默吞掉回车；`Inject now` 在仅带附件无文本时按显式边界处理。
5. **`UI-ERG-05`（分屏打开路径统一、快捷键修饰键修复与死挂载清理）：**
   - 将 `shouldAutoCollapsePeerPane`（`<1240px` 自动收起侧栏）与 `browser` 自动分配收口到统一分屏打开入口（不把新逻辑硬塞进已经 892 行的 `src/App.tsx`，封装在 `src/app/useCodeWorkspaceActions.ts` 或 `toolRegistry.tsx` 协调层）。
   - `src/app/useGlobalShortcuts.ts` 为 `⌘K` 与 `⌘B` 补齐 `!e.shiftKey && !e.altKey` 及 IME 组合态检查，保留 `⌘\` 对需要 Option 键的欧式键盘布局兼容。
   - 删除 `src/App.tsx:778` 永远传空数组且在 `src/app/SplitWorkspace.tsx:484-487` 永不触发的死 `AskBanner` 挂载。

## 关键数据结构

- `ReasoningEffortPillProps`：新增 `dismissSignal?: boolean`（与 `QuickSkillPicker.tsx:14` 和 `ComposerActions.tsx:32` 保持布尔信号一致）。
- `OpenSplitRequest`：`{ tab: SplitPaneTab; autoAllocateBrowser?: boolean }`，统一由单一打开处理器执行视口折叠与浏览器分配。

## 验证

### 静态检查

- 每条提交独立通过 `pnpm check` 与 `pnpm typecheck`，并同步登记 `docs/fix-ledger.md` 与 `docs/CHANGELOG.md`。
- 严格区分测试载体（绝不在无 DOM 的 SSR 测试里假测交互）：
  - SSR 回归：`tests/shell-ux.test.mjs` 测 `TopNav` 畸形 `gatewayBaseUrl` 不崩溃；`tests/ui-audit-fixes.test.mjs` 补齐快捷键纯函数断言。
  - 真实 Chromium 回归（`tests/helpers/chromium.mjs`）：`tests/tool-registry-real.test.mjs` 测脏 Settings 按 `Escape` 触发保护；新增真实 DOM 用例测 `ReasoningEffortPill` 点外部与按 `Escape` 收起、`1180px` 视口经 `openTool` 打开分屏自动收起侧栏、流式点击入队拦截本地命令。

### 运行时验证

- 用 `ego-browser` / `control-ui` 在桌面与 Web 壳实测上述 5 个故障路径，确认修复前可稳定复现、修复后彻底消除，覆盖成功与取消态。
