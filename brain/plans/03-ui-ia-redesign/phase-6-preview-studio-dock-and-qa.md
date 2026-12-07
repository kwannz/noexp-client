Back to [[plans/03-ui-ia-redesign/overview]]

# 阶段 6：裁撤旁白/转录、统一「对话 + 创作画布」、按需 Dock 及全量视觉终验

## 目标

完成最后一块高频体验收口与全量发布级验收：按用户决策**彻底删除语音旁白（Narration）与离线转录（Transcription）**前后端代码、IPC 命令与测试；将 **AI 生图（真实生图模型）、幻灯片（Slides）与本地视频工坊（LocalVideoStudio）** 三合一整合为类 Grok 网页版 Agent 模式的**「对话 + 统一创作画布（Studio Canvas）」**，左侧对话流驱动迭代并联动右侧空间画布与资产流转，与纯代码 `Preview` 物理分离；堵死空白幻灯片防剪枝、流式代码不打断视频录制及侧聊草稿归属漏洞；落地零额外配置开关的上下文按需右侧 Dock；执行全量门禁、百场景基准、对抗复审与 4 主题双端真机视觉终验。

## 变更范围

- **彻底删除语音旁白与离线转录（无死代码残留）**：
  - 前端删除：`src/features/preview/NarrationPane.tsx`、`narration.ts`、`TranscriptionPane.tsx`、`transcription.ts`、`/narrate` 命令、顶栏/消息气泡/预览中的旁白与转录分支、对应三语 i18n 键（同步 `tests/data/i18n-catalog-snapshot.json`），以及 `tests/creao-narration-real.test.mjs`、`tests/creao-transcription-real.test.mjs`。
  - 后端删除：`crates/drivers/src/narration.rs`、`crates/drivers/src/transcription.rs`、`crates/drivers/tests/creao_09_narration.rs`、`crates/drivers/tests/creao_15_transcription.rs`，从 `crates/app/src/dispatch_studio.rs` 与 `crates/app/src/command_registry.rs` 移除 `check_narration` / `render_narration` / `check_transcription` / `transcribe_audio` 及对应契约结构体，运行 `node scripts/gen-bindings.mjs` 同步 `src/core/bindings.ts`。
- **统一入口与斜杠命令（`src/features/chat/composerCommands.ts`、`src/app/useMediaStudioActions.ts`、`src/app/TopNav.tsx`、`src/app/ChatWorkspace.tsx`）**：
  - 移除顶栏旧 5 项媒体下拉菜单，收敛为顶栏/输入框/侧栏的**唯一「创作画布」入口**。
  - `/image` 优先切换至实时目录中首个 `kind === "image"` 模型并在群聊切单聊时保留用户输入草稿；`/slides` 打开会话级幻灯片画布（修复原无助手回复误填描述文案的缺陷）；`/video` 直达视频时间轴；新增显式 `/svg` 承接代码 Preview 矢量图绘制与 PNG 导出。
- **类 Grok 网页版「对话 + 统一创作画布」与纯净 `Preview` 解耦（`src/features/preview/`、`src/core/slideDrafts.ts`、`src/app/usePreviewSelection.ts`、`src/app/useRunEvents.ts`）**：
  - `LiveStudioPane.tsx` 纯化为代码产物（HTML/React/SVG）沙箱渲染、视口切换、控制台错误捕抓与本地回环端口预览。
  - 新增 `src/features/preview/StudioCanvasPane.tsx`（归属 `features/preview`，纯 CSS/SVG 零重型画布依赖），在 `SplitWorkspace` 内**无条件常驻挂载**（`inert` + `aria-hidden` 切换显隐以保活 `LocalVideoStudio` 的 `ObjectURL`），仅保留 **2 个紧凑视图** 彻底消除生图与视频间来回切页：
    1. **画布 · 生图与视频（Media Canvas，默认主视图）**：上区点阵画布同屏呈现 **16:9 实时舞台**（无缝切换视频成片预览 / 选中生图原图审看）与 **AI 生图画廊**（选中即挂接左侧对话上下文继续迭代，支持一键 `+ 入时间轴` 或 `入幻灯片`）；下区贴底内置**可折叠视频时间轴胶片条**（复用 `LocalVideoStudio` 1280×720 渲染、调序、删帧、调时长、实时播放与浏览器/FFmpeg MP4 导出），生图与视频合成零切页直连；
    2. **幻灯片（Slides）**：复用 `SlideEditor` 全量 16:9 渲染、主题切换、大纲源码与 PPTX/PDF/HTML/MD 导出，支持引入画布 AI 图并经 `paintSlide()` 渲染页画面一键送入主视图的底部视频时间轴。
  - **修复 3 项关键生命周期漏洞**：
    1. **`slideDrafts.ts` 空白草稿免误删**：为会话级空白幻灯片草稿定义独立键格式（`noexp-slides-conv:<convId>/<artifactId>`），使 `transport/index.ts:119` 触发的 `keepSlideDraftsOfMessages` 跳过会话级草稿，同时按会话删除正常清理；
    2. **防流式代码打断视频录制**：`useRunEvents.ts` 收到带代码块 `run:done` 时，若当前右侧正处于活跃 `"studio"` 创作画布，仅点亮 `preview` 就绪圆点而不强切页签中止录屏；
    3. **双槽归属与刷新恢复**：`usePreviewSelection.ts` 明确区分 `codeArtifact`（`preview`）与 `studioCanvas`（`studio`）两槽、`sessionStorage` 按最后打开页签恢复，且 `draftForPreviewOwner` 严格按当前激活页签取真实 `conversationId`。
- **零额外配置开关的双模式右侧工作区（`IDE` 与 `画布`，`src/core/dockVisibility.ts`、`src/app/TopNav.tsx`、`src/app/SplitWorkspace.tsx`、`src/app/useWorkspaceActions.ts`）**：
  - 采纳极简设计，**不新增冗余状态源**：复写/映射既有 `useLayoutStore`（`!splitOpen` = 纯净对话，不强制开画布；`splitOpen && splitTab !== "studio"` = **`IDE` 模式**；`splitOpen && splitTab === "studio"` = **`画布` 模式**），顶栏仅暴露一对安静的 **`IDE` | `画布`** 模式切换按钮，再次点击当前激活态即收起回到纯净对话。
  - 纯函数 `resolveVisibleDockTabs(ctx)` 决定 `IDE` 模式内可见页签：
    - 绑定本地目录或 SSH 时：显示 `files`、`review`、`terminal`、`preview`；
    - 未绑定目录切入 `IDE` 模式时：始终保底显示 `preview`（保证页签数组恒 `>= 1`，杜绝 `SegmentedControl` 空态错位）；
    - 按需能力（`browser`、`desktop`[仅桌面端]）：当当前会话存在活跃态或 `activeTab === tab` 时自动显现；其余时刻可通过 `IDE` 页签栏末端的紧凑 `+` 菜单或 `⌘K` 一键唤出。
  - 切入 `画布` 模式时直达 `StudioCanvasPane`（默认 `画布 · 生图与视频` 一体视图，内含 `幻灯片` 视图），不与 `IDE` 工程页签混排；会话切换回普通无目录对话时保持纯净对话，不把旧 `IDE` 或 `画布` 面板强行带入。
- **全量收尾验收与文档登记**：
  - 核对全仓 `pnpm metrics`（确保产品总 LOC 净减或零膨胀、单文件 `<= 1,000` 行）；
  - 按 `AGENTS.md` 更新 `docs/fix-ledger.md`、`docs/CHANGELOG.md`、`README.md`（版本锁 `0.1.0`，严禁 `git tag` / 未授权 `git push`）；
  - 执行实施后 `adversarial-review` 与 `ego-browser` + `pnpm tauri:dev` 全套视觉走查。

## 数据结构与契约

- `SplitPaneTab = "files" | "preview" | "review" | "terminal" | "browser" | "desktop" | "studio"`
- `DockContextInput = { hasWorkspace: boolean; hasRemote: boolean; isDesktop: boolean; activeTab: SplitPaneTab; hasActiveBrowserSpace: boolean; hasStudioTool: boolean }`
- 不变量（由新增 `tests/props/dock-visibility.prop.test.mjs` 以 `fast-check` 验证）：① 返回列表恒非空（`length >= 1`）；② 非桌面环境永远不含 `"desktop"`；③ 无重复且 `activeTab` 永远存在；④ 顺序确定性稳定。
- 所有三语用户可见文案严禁出现 `Live Studio` 禁用词（门禁 #8）。

## 验收标准

### 静态检查
- `cargo fmt --all -- --check`、`node scripts/gen-bindings.mjs --check`、`pnpm typecheck`、`pnpm build`、`pnpm check`（24 项零错误零警告）。
- **同阶段同步更新测试与基准**：移除旁白/转录测试，同步 `tests/creao-svg-png.test.mjs`、`tests/creao-video.test.mjs`、`tests/creao-slides.test.mjs`、`tests/creao-composer-commands.test.mjs`、`tests/ui-audit-fixes.test.mjs`、`tests/ui-erg-06-unified-review.test.mjs`、`tests/command-palette-real.test.mjs`、`tests/props/dock-visibility.prop.test.mjs`、新增创作画布资产流转回归及 `bench/app-eval/*`、`bench/scenarios-100/*`。

### 运行时验证
- `pnpm test` 全量通过（Node 零跳过 + Rust 全工作区）；`node bench/run.mjs --strict` 必过项零新增失败（缺环境项如实记“未测”）。
- 真实 Tauri 桌面端与 Web/LAN（1440×900 与 390×844）完成四态与视觉终验：
  1. 创作画布全链路：对话触发 `/image` 生成图直显画布总览 -> 选中画布节点引用回对话精修 -> 一键插入幻灯片并导出 PPTX/PDF -> 一键将 AI 图与幻灯片帧送入视频时间轴播放并导出 MP4；
  2. 空会话开空白幻灯片编辑大纲 -> 发送消息并刷新页面 -> 草稿完好保留不被剪枝；
  3. 视频工坊播放/录制期间原会话收到 HTML 产物回复 -> 仅点亮 `Preview` 提示点，录屏不中断；切会话再切回帧与 `ObjectURL` 存活；
  4. 确认界面、命令面板、设置诊断与 IPC 绑定中已零残留语音旁白与离线转录；
  5. 无目录会话默认落到纯净 `Preview` 且 `+` / `⌘K` 随时唤出 `Browser`/`Desktop`/创作画布；4 套主题预设 × 亮暗 × 三语在 1440/390 下无裁切、无横向溢出、对比度 >= 4.5:1。
