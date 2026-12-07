Back to [[plans/03-ui-ia-redesign/overview]]

# 对抗性评审裁决（计划 03 初稿）

## Intent

设计一套无功能删减、无主题删减、零 Rust/SQLite 破坏的 `noexp` UI 与信息架构重设计规划，将「通用 AI 助手优先」与「基于 `pi-agent` 的开发者本地 Agent IDE」融合为单一上下文自适应工作台，收敛容器形态、统一 4 套主题视觉令牌、归并重叠概念并同步全部测试与基准契约。

## Verdict: REJECT（修订后通过）

初稿 9 阶段规划在跨阶段可交付性、设置分域保存模型、嵌套模态框键盘焦点、智能体私聊后端语义一致性、空白幻灯片防剪枝、暗色对比度与门禁 #11 合规性上存在多项高危阻塞缺陷，经 3 位独立评审（Skeptic、Architect、Minimalist）交叉核验后已全部定位并收敛修订为 6 阶段定稿。

## Findings

1. **[high] 跨阶段交付断裂（阶段 2 提前改 `EntityPageId` / 删 `diagnostics` 与 `rules` 抽屉，阶段 3/4 才补壳层）且基准更新滞后至阶段 9**
   - Lens: Skeptic, Minimalist
   - Principle: `prove-it-works`, `outcome-oriented-execution`, `check-exports.mjs`
   - 详情：初稿阶段 2 把 `memory`/`tasks` 放进 `EntityPages` 会立即隐藏主区并弹出旧 `<Drawer>`，同时删除 `diagnostics`/`rules` 会导致功能消失并触发门禁 #10（0 生产调用者）；`bench/` 推迟到阶段 9 造成阶段 2–8 无法通过 `bench/run.mjs --strict`。
   - Recommendation: 合并为 6 个原子垂直切片，消除一次性过渡代码，每个阶段同提交同步对应测试与 `bench/` 断言。

2. **[high] `tasks` 入口违反单入口不变量，且移出顶栏 `BackgroundTasksPill` 会静默断开全局后台任务订阅**
   - Lens: Architect, Skeptic, Minimalist
   - Principle: `boundary-discipline`, `serialize-shared-state-mutations`
   - 详情：`BackgroundTasksPill.tsx:26-38` 是全前端唯一订阅 `background:task_updated` 的挂载点；同时在侧栏和顶栏挂 `data-tool-entry="tasks"` 违反 `toolRegistry.tsx:4`。
   - Recommendation: 将 `subscribeBackgroundJobs()` 提升至 `src/app/useRunEvents.ts`；`tasks` 唯一 `data-tool-entry` 归属侧栏，顶栏仅在 `activeBgCount > 0` 时展示不带 `data-tool-entry` 的运行状态指示器。

3. **[high] 7 分类设置过度切分：含 Web 空壳页、M9/M10 未来占位、双保存模型混屏、重复能力探针与嵌套 `<Dialog>` 焦点/Escape 劫持**
   - Lens: Minimalist, Architect, Skeptic
   - Principle: `subtract-before-you-add`, `boundary-discipline`, `fix-root-causes`
   - 详情：`CompactionSection` 为全禁用只读区、`DesktopUpdates` 在 Web 返回 `null`；「指令与安全规则」混装草稿保存与即时 SQLite CRUD；「本机能力」与 `DiagnosticsDrawer` 重复调用 `runDiagnose()`；`RulesDrawer`/`FeedbackDrawer` 内 `ConfirmDeleteModal` 嵌套在 `SettingsDrawer` 的 `<Dialog>` 内会被 capture 阶段 `Escape` 劫持且被 `transform + overflow-hidden` 裁剪；跨分类切换会隐藏 `SaveErrorNotice` 与 `updates.invalid`。
   - Recommendation: 收敛为 5 个单一保存模型分类（账号与模型 / 常规与外观 / 指令与权限 / 安全护栏 / 开发者与诊断），删去 M9/M10 占位与重复探针分类；为 `primitives.tsx` `Dialog` 增加 Portal 与全局 LIFO 模态栈；固定错误提示与 D-04 确认条在非滚动页眉/页脚。

4. **[high] 统一智能体中心存在前后端语义断层与 `homeConversationId` 写回断裂**
   - Lens: Architect, Skeptic, Minimalist
   - Principle: `redesign-from-first-principles`, `fix-root-causes`, `subtract-before-you-add`
   - 详情：`App.tsx:516-533` 仅在活跃群聊内才回写 `homeConversationId`，从 `/apps` 点私聊会每次重复新建会话；普通单聊不经过 `pi/group.rs::resolve_group_bot_turn_policy`，角色提示词与工具白名单均不生效；在 `/apps` 复制第二套 `SavedBotProfile` CRUD 表单制造双写。
   - Recommendation: 下沉 `core/groupBotMeta.ts` 为响应式 Zustand store（`useSavedBotsStore`）并无条件回写 `homeConversationId`；单智能体私聊（Home）采用零 DDL 的单成员 `conversation_bots` 房间以真实执行后端角色策略，UI 隐藏多人群聊控件；`/apps` 不复制第二套编辑表单，编辑复用 `GroupRoomModal`。

5. **[high] 阶段 1 源码扫描单测违反门禁 #11、`BrandMark(inverted)` 暗色失明、`index.css` 8 块计数与第二 `:root` 级联覆盖**
   - Lens: Skeptic, Architect, Minimalist
   - Principle: `prove-it-works`, `fix-root-causes`, `subtract-before-you-add`
   - 详情：`scripts/check-test-truthfulness.mjs` 禁止 `tests/` 读取 `.ts/.tsx` 源码；`BrandMark.tsx:37,44` 硬编码 `text-white` 在暗色 `bg-primary` 上对比度仅约 1.1:1；`NotificationsPopover.tsx:96` 红底白字暗色对比度 2.57:1；`ui-erg-06` 校验 `index.css` 精确 8 块声明且 L294 存在第二 `:root` 块；`index.css` 无需在 4 预设重复声明 36 行派生变量。
   - Recommendation: 合并 `:root, html.light` 至 `paper.light`、`html.dark, .dark` 至 `paper.dark` 并把共用默认推导置前；修复 `BrandMark` 与 `NotificationsPopover` 对比度；改用 SSR 类名校验 + Chromium `getComputedStyle` 对比度实测替代源码读取单测；复用现有 `Button variant="accent"/"outline"` 取代新增按钮变体。

6. **[high] `useLayoutStore` 覆盖层切换绕过设置 D-04 脏草稿保护，且常驻 `EntityPages` 存在高频重渲染与悬空弹窗**
   - Lens: Architect, Skeptic
   - Principle: `serialize-shared-state-mutations`, `boundary-discipline`
   - 详情：`openDrawer` / `toggleModelPalette` 直接覆写 `activeDrawer` 绕过 `requestSettingsClose()`；`openTool(page)` 不关闭 `"budget"` 抽屉；`NotificationsPopover` 缺 `dismissSignal`；`TasksHubDrawer.tsx:33` 隐藏态仍订阅主输入框每次按键。
   - Recommendation: 所有替换 `"settings"` 的入口统一经 D-04 守卫；进入全页自动关闭 `"budget"` 与全部 Popover；将高频订阅下沉到 `open` 守卫子组件内部。

7. **[high] 空白幻灯片草稿会被 `keepSlideDraftsOfMessages` 静默删除，流式回复会打断视频录制，按需 Dock 存在 `splitTab` 初始冲突与假开关**
   - Lens: Skeptic, Architect, Minimalist
   - Principle: `fix-root-causes`, `serialize-shared-state-mutations`, `subtract-before-you-add`
   - 详情：`transport/index.ts:119` 每次加载树都剪枝无 `messageId` 的幻灯片草稿；`useRunEvents.ts:75` 强切 `"preview"` 会中止 `LocalVideoStudio` 录制；`draftForPreviewOwner` 未区分 `preview` 与 `studio` 归属；阶段 3 的 `pinnedCapabilities` 开关在阶段 3–7 是假功能且 `splitTab` 默认 `"files"` 击穿无目录隐藏规则。
   - Recommendation: 删除过度设计的 `pinnedCapabilities` 假开关，按需 Dock 纯由真实会话活跃态 + Dock `+` 菜单 + `⌘K` 驱动；`CreationStudioPane` 无条件常驻挂载（仅 `inert` 切换），`useRunEvents` 在 `studio` 活跃时不抢切；为会话级空白幻灯片草稿增加免误删键格式并修复 `draftForPreviewOwner` 与无目录默认 `splitTab` 收敛。

8. **[high] 欢迎页隐藏已登录态 `home-account-hero` 漏判 `signing_in` / `lan` / `balance_unavailable` 三态**
   - Lens: Skeptic
   - Principle: `prove-it-works`, `fix-root-causes`
   - 详情：仅在 3 态显示横幅会吞掉 OAuth 授权中取消/重开链接、LAN 手动配置提示与真实余额读取报错。
   - Recommendation: 仅在 `balance_ok && !setupNeeded` 时收起首屏横幅，其余 5 态全部完整呈现。

9. **[medium] `src/App.tsx`（856 行）与 `useWorkspaceActions.ts`（822 行）逼近 1,000 行门禁；SSH 侧栏新建触碰层边界；`<FolderPicker>` 随 `WorkspaceEnvironment` 卸载隐患**
   - Lens: Architect, Skeptic, Minimalist
   - Principle: `boundary-discipline`, `subtract-before-you-add`
   - Recommendation: 在阶段 2 前置抽离 `useGroupRoomActions` / `useMediaStudioActions` 与稳定 `useMemo(toolServices)`；`Sidebar` 通过 `App.tsx` 注入 `sshProfileMetaById` 与 `onNewChatInSshProfile`（复用现有工作区分组不增第三层折叠）；将 `<FolderPicker>` 独立挂载于 `WorkspaceBar` 条件之外；一并清理 5 个文件中的内联 `tr()` 旁路、空壳 `SidebarMoreMenu` 与 `EntityDrawer` 冗余抽屉态。

## What Went Well

- 坚持零 Rust/SQLite DDL/192 条 IPC 破坏与安全沙箱红线；
- 保留居中宽模态 `settings-modal` 避免打断会话滚动与 `popstate` 冲突；
- 精准识别 `Live Studio` 禁用词、Tauri CSP SHA-256、`i18n-catalog-snapshot.json` 与 `check-layers.mjs` 约束；
- 提前发现并定位了 `index.css` 回退错位、暗色对比度缺陷、`/image` 语义分裂与 `App.tsx:573` 幻灯片空态 Bug。

## Lead Judgment

1. **Finding 1（合并为 6 阶段零断层切片 + 每阶段同提交更新 bench）**：**ACCEPT**。彻底消灭阶段 2→3→4 的破坏性过渡态与阶段 9 债堆。
2. **Finding 2（提升 `subscribeBackgroundJobs` + 解决 `tasks` 单入口冲突）**：**ACCEPT**。既保住实时后台任务流，又严守 `data-tool-entry` 唯一不变量。
3. **Finding 3（设置收敛为 5 个纯保存模型分类 + Portal/LIFO 模态栈 + 固定错误/D-04 栏）**：**ACCEPT**。删除 Web 空壳页、M9/M10 占位与重复能力探针，根治嵌套 `ConfirmDeleteModal` 劫持。
4. **Finding 4（响应式 `useSavedBotsStore` + 单 Bot 房间真实执行私聊策略 + 复用 `GroupRoomModal` 表单）**：**ACCEPT**。零 DDL 实现真正一致的智能体能力边界，同时消除表单双写。
5. **Finding 5（修复 `BrandMark`/`NotificationsPopover` 暗色对比度 + `index.css` 精确 8 块 + 改用真实渲染测试）**：**ACCEPT**。避免门禁 #11 与暗色隐形 Logo 事故。
6. **Finding 6（覆盖层 D-04 统一拦截 + 隐藏实体页懒订阅 + 通知弹窗 `dismissSignal`）**：**ACCEPT**。封堵明文密钥草稿丢失与按键全树重渲染。
7. **Finding 7（保留 `Preview` vs `Studio` 解耦，接受砍掉 `pinnedCapabilities` 假开关，修补 `slideDrafts` 剪枝、`Video` 常驻挂载与默认 `splitTab` 收敛）**：**PARTIALLY ACCEPT**。驳回 Minimalist 跳过 Preview/Studio 拆分的建议（该项为用户已拍板的明确需求，且拆分后 `run:done` 不再打断视频录制），全部采纳其对按需 Dock 的极简方案与 Skeptic/Architect 的 4 项生命周期防呆修复。
8. **Finding 8（保留 `signing_in`/`lan`/`balance_unavailable` 等 5 态首屏横幅）**：**ACCEPT**。绝不静默吞掉 OAuth 授权进度或错误提示。
9. **Finding 9（前置瘦身 `App.tsx`、SSH 侧栏注入、独立挂载 `FolderPicker`、删空壳 `SidebarMoreMenu` 与 `tr()` 旁路）**：**ACCEPT**。守住 1,000 行门禁并确保重构净减复杂度。
