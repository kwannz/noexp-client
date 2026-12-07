Back to [[plans/03-ui-ia-redesign/overview]]

# 阶段 1：视觉令牌收敛、暗色对比度根治与 4 套主题统一

## 目标

彻底清除前端外壳中的硬编码十六进制色值与 Tailwind 字面量调色板泄露，修复 `src/index.css` 默认回退错位与 4 处已证实的暗色对比度缺陷，在不新增冗余抽象与不破坏 `index.css` 精确 8 块声明约束的前提下，让 `paper`、`warm`、`codex`、`orchid` 四套主题 × 亮暗全部达到统一视觉质量。

## 变更范围

- **CSS 令牌与 Tailwind 映射（`src/index.css`、`tailwind.config.ts`）**：
  - 将 `:root, html.light` 合并至 `paper.light`，将 `html.dark, .dark` 合并至 `paper.dark`（**严守 `src/index.css` 中 `--bg-subtle-{rgb,alpha}` 与 `--border-hairline-{rgb,alpha}` 精确 8 块声明计数**，满足 `tests/ui-erg-06-unified-review.test.mjs`）。
  - 将原先位于第 294 行的通用 `:root` 字体与默认变量推导块移至具体预设块之前，根治无 `data-theme-preset` 时反覆盖 `paper` 主色的级联缺陷；不向其余 3 套预设重复复制 36 行已由 `:root` 推导的变量。
  - 仅补充真实缺失的语义告警令牌 `--accent-amber` / `--accent-amber-soft`（消除 `codex` 钴蓝与告警琥珀混用），并在 `tailwind.config.ts` 暴露 `--accent-*-soft` 与 `--bg-backdrop`；继续沿用既有 `--border-strong`、`bg-subtle`、`bg-elevated` 与 `Button variant="accent"/"outline"`，不造冗余变体。
- **清除硬编码色值与 4 处暗色对比度缺陷**：
  - `src/app/WorkspaceHome.tsx`、`src/app/workspaceHome.css`、`src/app/TopNav.tsx`、`src/app/SidebarRail.tsx`、`src/app/SidebarNav.tsx`、`src/features/skills/SkillsDrawer.tsx`、`src/features/chat/Composer.tsx`：删除局部 `CHARCOAL_BUTTON`/`CHARCOAL_XS_BUTTON`/`NEUTRAL_PILL_BUTTON` 常量并复用 `Button` 原语，清零 `#1f1f1f`/`#18181b`/`#e8e5df`/`#e5e2dc`/`#faf9f7`/`#f6f5f2`、`neutral-*`、`stone-*`、`amber-*`、`bg-black/` 泄露。
  - **修复 4 处真实暗色对比度 Bug**：
    1. `src/ui/BrandMark.tsx:37,44`：`inverted` 改用 `text-primary-ink` / `currentColor`（根治 `SidebarRail` 暗色 `bg-primary` 上白字叠米白仅 1.1:1 失明问题）；
    2. `src/app/NotificationsPopover.tsx:96`：未读红点改用高对比语义字色或深红背景，确保亮暗双模 >= 4.5:1（修复暗色白字叠 `rgb(244 120 124)` 仅 2.57:1）；
    3. `src/features/chat/GroupRoomModal.tsx:414,463`：主按钮与复选框改为 `bg-primary text-primary-ink` 与 `accent-primary`（修复暗色下无覆盖与背景混融）；
    4. `src/features/chat/ChatMessageItem.tsx:248` 与 `src/features/chat/ChatStream.tsx:485`：`bg-accent-warm text-white` 改为 `bg-accent-warm text-accent-warm-ink`。
  - 保留合理静态色值白名单：`SettingsDrawer.tsx` 的 `PRESET_SWATCHES`、`groupBotMeta.ts` 的 6 色头像色板、`InteractiveTerminal.tsx` 终端暗底、`TokenBudgetDrawer.tsx` 图表分段色。
  - 本阶段触及文件内若含绕过词典的内联 `tr(locale, ...)`（如 `SidebarNav.tsx`、`WorkspaceHome.tsx`、`SkillsDrawer.tsx`），同步收口至 `src/core/i18n/catalog/` 并更新 `tests/data/i18n-catalog-snapshot.json`。

## 数据结构与契约

- 8 套主题块（4 预设 × 亮暗）共享统一语义令牌集；卡片遵循 `references/app-screens.md`（1px `border-hairline` 或一层色阶，不叠加边框与重阴影）。
- 不新增源码扫描型单测（严守 `scripts/check-test-truthfulness.mjs` 门禁 #11）。

## 验收标准

### 静态检查
- `pnpm check` 24 项全过（重点验证门禁 #11、#14、#16 零告警）、`pnpm typecheck`、`pnpm build` 通过。
- `tests/ui-erg-06-unified-review.test.mjs`、`tests/ui-redesign.test.mjs`、`tests/i18n-catalog.test.mjs` 全过。

### 运行时验证
- 新增真实渲染行为回归测试（SSR 类名验证 + 隔离 Chromium 遍扫 4 预设 × 亮暗共 8 态的 `getComputedStyle` 背景/前景对比度 >= 4.5:1，重点断言 `SidebarRail` 品牌标、`GroupRoomModal` 提交按钮、`NotificationsPopover` 徽章与 `WorkspaceHome` 主按钮）。
- 用 `ego-browser` 在 1440×900 与 390×844 下截屏检查 `paper`/`warm`/`codex`/`orchid` 亮暗 8 态，确认 `codex` 与 `orchid` 浅色不再混入暖米色或纯黑硬编码。
