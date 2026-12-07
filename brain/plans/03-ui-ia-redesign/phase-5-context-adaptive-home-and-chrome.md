Back to [[plans/03-ui-ia-redesign/overview]]

# 阶段 5：上下文自适应欢迎页、顶栏去重与工作区渐进显露

## 目标

实现「未绑定目录为纯净通用 AI 助手，绑定本地目录或 SSH 后自然显露 Agent IDE 工程能力」的上下文自适应体验；移除默认首屏暴露的外置依赖灰点条，消除账户控件四处重复，同时完整保护所有 OAuth 授权态与异常报错不被静默隐藏。

## 变更范围

- **欢迎首屏精简（`src/app/WorkspaceHome.tsx`、`src/app/workspaceHome.css`）**：
  - 移除首屏默认渲染的 `home-readiness-strip`（`ego`、`cua-driver`、`SSH`、`Git` 探测统一归口阶段 3 的「设置 → 开发者与诊断」自检，首屏启动不再无谓探测外置二进制并亮出一排灰点/橙点）。
  - **严格保护全部非正常账户状态（关键修复）**：`data-testid="home-account-hero"` 在 `signed_out`、`signing_in`（保留浏览器授权链接、复制链接与取消登录按钮，绝不吞掉 OAuth 流程）、`lan`（手动配置提示）、`balance_low`、`balance_unavailable`（保留真实报错）以及 `setupNeeded` 共 5 类需关注态下**必须完整渲染**；仅在 `balance_ok && !setupNeeded` 时收起首屏横幅，由顶栏余额胶囊承担日常展示。
  - 将原 4 列重依赖引导卡收敛为安静、零外置灰点的「起步场景条」（打开本地项目、新建多智能体房间、浏览技能模板、配置与诊断），保留配方导入导出（`home-export-recipe`/`home-import-recipe`）在简洁动作区，零功能删减；清理废弃 `.workspace-home-secondary` 死 CSS 与内联 `tr()`。
- **顶栏与侧栏账户去重（`src/app/TopNav.tsx`、`src/app/SidebarNav.tsx`、`src/app/SidebarRail.tsx`）**：
  - 已登录态：顶栏常驻极简余额与低余额充值胶囊（`topnav-balance-pill`，1440px 与 390px 均可见），侧栏底栏呈现账户摘要与设置入口；移除与模型选择器/账户胶囊冗余重叠的 `topnav-status-pill`（网关主机与已同步模型数收纳进模型选择器下拉头部与状态点 Tooltip）。
  - 未登录态：欢迎页由首页横幅承担一键登录/注册；非欢迎页（对话或中心页）由侧栏展开底栏承担登录/注册，且 50px 折叠 `SidebarRail` 与 390px 窄屏顶部保留直达登录入口，确保任何视口与折叠态下未登录用户均不丢失入口。
- **与 Cursor 一致的打开文件夹与项目切换体验（`src/app/WorkspaceEnvironment.tsx`、`src/features/files/FolderPicker.tsx`、`src/features/workspace/WorkspaceBar.tsx`、`src/features/sidebar/Sidebar.tsx`、`src/App.tsx`）**：
  - **任意界面自由选择打开文件夹（`⌘O`，对齐 Cursor）**：
    - 入口覆盖任意视图：全局快捷键 `⌘O`、侧栏「项目 `+`」、`⌘K` 命令面板、IDE 空项目启动页与顶栏项目切换器。
    - **桌面端（`isTauriRuntime()`）直调系统原生选框**：点击「打开文件夹」或按 `⌘O` 直接调用现有 `ipc.pickNativeFolder()` 呼出 macOS Finder / Windows 原生目录框自由挑本机任意目录（零中转网页弹窗）；
    - **Web / 局域网端自由浏览**：自动呼出升级后的 `FolderPicker` 模态框，支持**自由输入任意绝对路径、向上返回上级目录（`↑`）、无限逐级钻入任意子目录、新建文件夹并直接打开**，不局限于预设或最近列表；
    - 同步支持 `⌘R` 最近项目模糊快切弹层，打开任意目录后即刻纳入侧栏项目列表并进入 IDE 工作区。
  - **IDE 模式空项目 Cursor 启动屏**：切入 `IDE` 模式且当前尚未打开文件夹时，呈现与 Cursor 一致的居中启动页（3 联卡片：`打开项目 ⌘O` / `新建工作区` / `SSH 连接` + 紧邻其下的「最近打开的项目」列表一键直开），打开后自动进入完整 IDE 分屏。
  - **侧栏「项目 `+`」与顶栏项目切换器**：移除普通对话输入框内突兀的「打开目录」按钮；在侧栏「项目」分组栏头提供 `+`（`⌘O`）直接打开文件夹；已打开文件夹进入 IDE 后，顶栏左侧作为项目切换器（`项目名 · 分支 ▾`），下拉支持 `打开文件夹… (⌘O)`、`切换最近项目… (⌘R)`、一键切换最近目录与 `关闭当前文件夹`。
  - **独立常驻挂载 `<FolderPicker>`**：Web 回退与新建工作区所用的 `<FolderPicker>` 独立挂载于条件渲染条之外，保证任意视图调用均正常响应。
  - **无目录普通对话与纯群聊**：完全隐藏 `WorkspaceBar`，画布保持纯净通用对话体验。
  - **已绑定本地目录或 SSH 的对话**：展示单行工程上下文条（路径或主机名 + Git 分支 + 脏文件计数徽章兼 `data-testid="workspace-diff-button"` 跳转 Review + Worktree + Fanout + 解绑），移除与右侧 Dock 重复的冗余全宽按钮。
  - **侧栏 SSH 并入既有工作区分组（不增第三层折叠）**：保持侧栏简洁两分区（`Rooms` + `Threads`），由 `src/App.tsx` 向 `Sidebar` 注入只读 `sshProfileMetaById` 映射与独立的 `onNewChatInSshProfile(profileId)` 回调（执行创建会话并调用 `useSshStore.bind` 的真实两步流），零跨 feature 引用。

## 数据结构与契约

- 严守 `home-account-hero` 六态完整覆盖：仅 `balance_ok && !setupNeeded` 静默收起，其余五态零吞错、零吞进度。
- `SidebarProps` 仅接收纯数据映射 `sshProfileMetaById?: Readonly<Record<string, { label: string; remoteDir: string | null }>>` 与回调 `onNewChatInSshProfile?: (profileId: string) => void`。

## 验收标准

### 静态检查
- `pnpm check` 24 项全过（零跨 feature 引用、零死 CSS/孤立导出）、`pnpm typecheck`、`pnpm build` 通过，同步三语快照。
- **同阶段同步更新测试与基准**：`tests/creao-home-real.test.mjs`、`tests/gtm-and-streaming-real.test.mjs`（`S006`）、`tests/props/gtm-and-streaming.prop.test.mjs`、`tests/ui-erg-07-chrome-welcome.test.mjs`、`tests/ui-audit-fixes.test.mjs`、`tests/project-workspace-real.test.mjs` 与 `bench/scenarios-100/lib/account.mjs`（`S001..S007`）。

### 运行时验证
- 在 1440×900 与 390×844 下实测 5 种真实场景：
  1. 未登录空首页 -> 点「一键登录」进入 `signing_in` -> 验证授权链接、复制、取消按钮完整可见不消失；测试 `lan` 与断网 `balance_unavailable` 报错均可见；
  2. 已登录余额正常 -> 首屏无重复账单块与灰点探测条，顶栏常驻真实余额；
  3. 50px 折叠 Rail 与 390px 窄屏进入 `/skills` 未登录态 -> 验证登录入口依然清晰可达；
  4. 无目录对话与群聊 -> 顶部零 Git 工程条，且通过轻入口可正常拉起 `FolderPicker` 绑定目录；
  5. 绑定本地 Git 与绑定 SSH 会话 -> 侧栏按项目/主机分组清晰，点击 SSH 项目 `+` 正常创建并绑定新会话。
