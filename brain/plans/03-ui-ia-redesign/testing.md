Back to [[plans/03-ui-ia-redesign/overview]]

# 测试、逐阶段契约迁移与视觉验收策略

## 1. 四层验证体系（每阶段自闭环，禁止把回归债拖到终期）

| 层级 | 覆盖对象 | 工具 / 命令 | 通过条件 |
| --- | --- | --- | --- |
| L1 静态与架构门禁 | 24 项规则（文件 `<= 1,000` 行、层 DAG、零孤立导出、禁源码扫描测试、三语词典、禁用词、动效令牌、CSS 精确 8 块预设） | `pnpm check`、`pnpm typecheck`、`pnpm build`、`node scripts/gen-bindings.mjs --check` | 24/24 零错误零警告 |
| L2 行为单测与属性测试 | 8 套主题渲染对比度、布局/D-04 状态机、`core/groupBotMeta` 双射编解码、`slideDrafts` 会话级防剪枝、`resolveVisibleDockTabs` 按需 Dock 不变量、`/image` 与 `/svg` 命令解析 | `pnpm test:ts`（Node + `fast-check`） | 100% 通过，严禁源码字符串断言 |
| L3 真实服务 + Chromium 回归 | `crates/server` + 真实 SQLite/Git + 隔离 Chromium 走通 5 大全页路由、5 域设置与嵌套确认框、单 Bot 私聊、工作区、390px 窄屏与焦点归还 | `pnpm test` + 对应 `bench/app-eval/` 与 `bench/scenarios-100/` 子集 | 每阶段受影响套件当场全绿 |
| L4 双模真机与视觉走查 | Tauri 桌面端 + HTTP Web/LAN，覆盖 4 套主题 × 亮暗 × 三语 × 1440/390 双视口及四态（成功/失败/取消/空态） | `pnpm tauri:dev` + `ego-browser` 截图核验 | 符合 `app-screens.md` §2.7 清单，零裁切、零横向溢出、对比度 >= 4.5:1 |

## 2. 受影响契约测试与基准同步更新表（按阶段当场清账）

| 阶段 | 必须同提交同步验证 / 更新的测试与基准 | 关键契约要点 |
| --- | --- | --- |
| 阶段 1 | `tests/ui-erg-06-unified-review.test.mjs`、`tests/ui-redesign.test.mjs`、`tests/i18n-catalog.test.mjs`、新增 Chromium 8 主题计算样式对比度测试 | `index.css` 保持精确 8 块声明；验证 `BrandMark(inverted)`、`NotificationsPopover` 徽章、`GroupRoomModal` 按钮暗色 >= 4.5:1；零源码读取单测 |
| 阶段 2 | `tests/layout-store-single-owner.test.mjs`、`tests/tool-registry-topnav.test.mjs`、`tests/tool-registry-real.test.mjs`、`tests/ui-redesign.test.mjs`、`tests/web-shell-monitor.test.mjs`、`tests/p9-chrome-real.test.mjs`（`S083`）、`bench/app-eval/fixture.mjs`、`bench/scenarios-100/lib/ui.mjs`（`S081`/`S084`） | 5 大全页路由（含 `/memory`、`/tasks`）、`tasks` 单入口 + 后台订阅不中断、覆盖层切换经 D-04 保护、50px `sidebar-rail` 恒定 |
| 阶段 3 | `tests/helpers/settingsDraft.mjs`（`S082`）、`tests/shell-ux.test.mjs`、`tests/p9-chrome-real.test.mjs`、`tests/settings-runtime-copy-real.test.mjs`、`tests/compaction-availability-real.test.mjs`、`tests/reasoning-metadata-real.test.mjs`（`S012`）、`tests/motion-app-real.test.mjs`、`tests/tool-registry-topnav.test.mjs`、`tests/tool-registry-real.test.mjs`、`bench/app-eval/visual.mjs`（`S085`） | 5 域纯保存模型、嵌套 `ConfirmDeleteModal` LIFO `Escape`、非滚动全局错误/D-04 确认条、`openSettingsForGateway()` 跨分类聚焦 |
| 阶段 4 | `tests/props/group-bot-meta.test.mjs`、`tests/creao-orca-room-and-skills-real.test.mjs`、`tests/p9-chrome-real.test.mjs`、新增单 Bot Home 策略与复用回归 | `useSavedBotsStore` 跨组件同步、`homeConversationId` 从 `/apps` 无条件持久化、单 Bot 房间真实执行后端角色白名单与提示词 |
| 阶段 5 | `tests/creao-home-real.test.mjs`、`tests/gtm-and-streaming-real.test.mjs`（`S006`）、`tests/props/gtm-and-streaming.prop.test.mjs`、`tests/ui-erg-07-chrome-welcome.test.mjs`、`tests/ui-audit-fixes.test.mjs`、`tests/project-workspace-real.test.mjs`、`bench/scenarios-100/lib/account.mjs`（`S001..S007`） | `home-account-hero` 保留 `signing_in`/`lan`/`balance_unavailable` 等 5 态、`FolderPicker` 独立常驻、SSH 侧栏新建走两步绑定、390px/50px 未登录可达 |
| 阶段 6 | 删除旁白/转录测试；同步 `tests/creao-svg-png.test.mjs`、`tests/creao-video.test.mjs`、`tests/creao-slides.test.mjs`、`tests/creao-composer-commands.test.mjs`、`tests/ui-audit-fixes.test.mjs`、`tests/ui-erg-06-unified-review.test.mjs`、`tests/command-palette-real.test.mjs`、`tests/props/dock-visibility.prop.test.mjs`、全量 `node bench/run.mjs --strict` | 旁白/转录零残留、类 Grok「对话 + 创作画布」三合一资产流转、`/image` 切真生图保留草稿、`/svg` 绘矢量图、`slideDrafts` 会话级免误删、`StudioCanvasPane` 常驻不中断录屏、`resolveVisibleDockTabs` 属性测试与全量视觉终验 |
| 每阶段必做 | `src/core/i18n/catalog/*.ts` + `tests/data/i18n-catalog-snapshot.json` + `tests/i18n-catalog.test.mjs` | 文案变动当场三语同步更新字节快照并逐步清除内联 `tr()` 旁路 |

## 3. 视觉验收检查表（基于 `app-screens.md` §2.7）

在阶段 1、3、5、6 完成后分别截取 1440×900 与 390×844 画面核对：
1. **主题一致**：切换 `paper` / `warm` / `codex` / `orchid` × 亮/暗共 8 态，零突兀的暖米/纯黑硬编码残片。
2. **对比度达标**：所有正文、占位符、暗色按钮、`BrandMark(inverted)` 与未读红点均 >= 4.5:1。
3. **保存模型与错误可见**：5 域设置各自单保存模型；任意校验错误与 D-04 确认条固定可见，绝不被滚动或切分类吞没。
4. **低噪声高信号**：无边框叠加重阴影、无首屏外置依赖灰点墙、无重复状态胶囊、每行至多一个状态标记。
5. **窄屏零溢出**：390×844 下遍历 5 个全页、5 个设置分类与右侧 Dock，`scrollWidth <= clientWidth`，键盘焦点归还完整。
