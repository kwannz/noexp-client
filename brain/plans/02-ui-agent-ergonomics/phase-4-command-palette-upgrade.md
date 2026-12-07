# 阶段 4：沉淀 `useCommandList` 无头 Hook 并升级 `⌘K` 命令面板（轨道 A）

返回 [[plans/02-ui-agent-ergonomics/overview]]

## 目标

对齐 Cursor 与 Codex 的键盘效率，把目前静态无搜索的 `ModelCommandPalette` 升级为带实时过滤、方向键导航、滚动上限与工具快捷跳转的命令面板（台账编号 `UI-ERG-09`），同时保持 `src/features/*` 零反向依赖 `src/app/*`，并把 `GlobalSearch` 与 `ModelCommandPalette` 的键盘状态机收敛为一处。

## 改动范围

1. **沉淀无头键盘列表 Hook `src/ui/useCommandList.ts`。**
   - 从 `src/features/sidebar/GlobalSearch.tsx` 抽取经验证的 `combobox` / `listbox` / `aria-activedescendant`、`ArrowUp` / `ArrowDown` / `Home` / `End` / `Enter`、`isImeComposing` 守卫、滚动跟随与列表缩容索引夹紧逻辑，供 `GlobalSearch` 与 `ModelCommandPalette` 两个真实调用方共享。
   - 同步核验并修补 `Escape` 的双处归属（`src/ui/primitives.tsx:456` 的 `Dialog` 与 `src/app/useGlobalShortcuts.ts:121-141` 的窗口监听），确保 CJK IME 组合态按 `Escape` 不会误关弹窗。
2. **严守层边界升级 `ModelCommandPalette`。**
   - 不在 `src/features/models/ModelCommandPalette.tsx` 导入 `src/app/toolRegistry.tsx`。改为在 `ModelCommandPaletteProps` 中接收可选 `quickActions: CommandPaletteAction[]`，由组装根 `src/app/AppDrawers.tsx` 将 `TOOL_REGISTRY` 中高频面板与抽屉的 `openTool`/`toggleDrawerTool` 动作注入进去。
   - 顶部增加自动聚焦的实时过滤框；列表加最大高度滚动容器防止溢出视口；补齐 `<Dialog ariaLabel>`。
   - 保持聚焦范围，只做两段分组：当前会话模型（严格延续 ADR-013 实时目录校验、上下文窗口、价格不可用标注与 `data-testid="model-option-${id}"`）与工具/抽屉快捷跳转。不夹带未要求的主题切换或新增全局分屏快捷键。
   - 无匹配结果时展示清晰空状态，目录同步失败时复用 `InlineNotice` 展示脱敏错误。

## 关键数据结构

- `CommandPaletteAction`（`src/ui/useCommandList.ts` 或 `src/features/models/`）：`{ id: string; label: string; keywords: string[]; shortcut?: string; onRun: () => void }`。
- `useCommandList<T>(options)`：`{ items, isDisabled?, onSelect }` 返回 `{ activeIndex, setActiveIndex, handleKeyDown, activeOptionId }`。

## 验证

### 静态检查

- `pnpm check` 与 `pnpm typecheck` 通过（确认 `src/features/*` 零导入 `src/app/*`，三语 i18n 与快照同步）。
- 更新并跑通 `tests/models-catalog.test.mjs`、`tests/shell-ux.test.mjs`、`tests/creao-global-search-real.test.mjs`、`tests/layout-store-single-owner.test.mjs`、`tests/web-shell-monitor.test.mjs`。
- 对 `useCommandList` 补充边界单测（列表缩容、全禁用项、跳过禁用项、回车绝不触发禁用项）。

### 运行时验证

- 用 `ego-browser` / `control-ui` 全键盘走查：按 `⌘K` 打开 -> 输入关键字筛选模型 -> 方向键选中并回车切换 -> 再按 `⌘K` 输入工具名跳转 Review / Terminal / Settings -> 测中文 IME 组合态按 `Enter` 与 `Escape` 均不误触发 -> 覆盖未配置网关、同步失败、无匹配空状态与正常切换四种场景。
