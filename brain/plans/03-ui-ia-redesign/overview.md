# 计划 03：noexp 统一 UI 与信息架构重设计规划（对抗评审修订版）

## 背景

`noexp` 当前产品代码规模 121,558 行（前端 `src/` 40,903 行、26 个特性目录，后端 192 个统一 IPC 命令，3 套运行外壳）。多轮叠加演进在源码层面形成了 7 项结构性问题：

1. **三种产品心智同屏争夺注意力。** 通用多模型助手（CREAO 风）、多 Bot 群聊房间（Orca 风）与重型本地 Agent IDE（Codex / Cursor 风）以同等权重堆叠。
2. **容器形态四套混用。** 15 个工具分别使用全屏页（`/skills` `/integrations` `/apps`）、右侧 620px 滑出抽屉、居中 800px 模态框、右侧 6 页签分屏 Dock，交互预期割裂。
3. **概念与入口重叠。** Role 与 Group Bot 分散；Todo / WorkTask / Workflow / Background / Schedule 5 套任务概念同框；登录状态在 4 处重复；`/image` 填充 SVG 提示词与顶栏「AI 生图」切换生图模型互相矛盾。
4. **Preview 职责过载。** 单一 `preview` 页签混装代码沙箱预览、本地端口预览与 4 个强依赖外部工具链的本地创作工具（幻灯片、TTS 旁白、Whisper 转录、Canvas+FFmpeg 视频导出），且流式代码回复会强切页签中止视频录制。
5. **Settings 沦为无分类长单页。** 480 行垂直堆叠 11 个区块，缺乏单域聚焦。
6. **首屏暴露未就绪外置依赖。** 欢迎页默认铺设 `ego`/`cua-driver`/`SSH`/`Git` 灰点探测条与 4 张重依赖引导卡，新用户首屏即见未就绪告警。
7. **主题视觉被硬编码击穿。** `src/` 存在 69 处生效十六进制色值与 74 处字面量色板泄露，`index.css` 默认回退错位（`warm` 对 `paper`），暗色模式下 `GroupRoomModal` 按钮、`BrandMark(inverted)`、`ChatMessageItem` 与 `NotificationsPopover` 存在真实对比度缺陷。

## 已锁定产品与架构决策（2026-12-07 拍板，经对抗评审校准）

1. **纯净对话默认 + 仅保留「IDE」与「画布」两模式切换。** 默认进入纯净通用 AI 对话（绝不强制打开创作画布或 IDE 面板）；需要操作代码或图像/视频时，顶栏仅保留两个按需工作模式开关：**`IDE` 模式**（绑定本地目录或 SSH，展开 `Files`/`Review`/`Terminal`/纯代码 `Preview` 及按需 `Browser`/`Desktop`）与 **`画布` 模式**（切换进入图像与视频一体画布及幻灯片），再次点击或关闭即可随时回到纯净对话。
2. **五大核心卖点全保留，外置能力按需显露。** 保留 `ai.noexp.net` 多模型与透明计费、本机/远端执行力、多 Bot 群聊与 Fanout 对比、`ego`/`cua-driver` 自动化、本地优先三壳同核；`ego`、`cua-driver` 与本地音视频工具平时不占首屏，仅在活跃或用户主动触发时显露。
3. **按用户拍板精准减负，保留其余全部能力与 4 套主题。** 依 2026-12-07 视觉原型评审拍板，**彻底删除语音旁白（Narration）与离线转录（Transcription）**（含前后端驱动、IPC 命令、测试与三语键）；其余全部前端特性模块、后端 IPC 命令、4 套主题预设（`paper`/`warm`/`codex`/`orchid` × 亮暗）与三语支持完整保留。
4. **两层容器 + 5 域纯保存模型分类设置 + 克制视觉层次。** 废除所有管理型右侧滑出抽屉，收敛为「左侧导航驱动的主视图层 + 跟随当前会话的右侧上下文 Dock / 创作画布」；界面减少冗余边框与胶囊噪声，采用色调平面与留白建立层级，支持宽松/均衡/紧凑密度校准；设置中心保留居中宽弹窗并升级为 **5 个保存模型纯净的分类**（账号与模型 / 常规与外观 / 指令与权限 / 安全护栏 / 开发者与诊断），彻底移除空壳页与未来占位。
5. **概念归并与类 Grok 网页版「对话 + 统一创作画布」。** Role 与 Group Bot 归入统一「智能体中心（`/apps`）」，单智能体私聊（Home）采用零 DDL 的单 Bot 房间真实执行角色策略；5 套任务全页化并重排主次（定时任务 / 运行与计划 / 工作任务）；**AI 生图（真实生图模型）与本地视频工坊彻底合二为一为「画布 · 生图与视频」主视图（上方 16:9 实时舞台 + AI 生图画廊，底部常驻可折叠视频时间轴，零切页直接入轨合成 MP4）**，并与「幻灯片」视图在右侧同一创作画布内共享素材、联动左侧对话流，与纯代码 `Preview` 物理分离；原 SVG 命令显式改名 `/svg`；诊断、监控、版本里程碑、反馈与本机能力自检统一归入「设置 → 开发者与诊断」。

## 目标信息架构（Before -> After）

```mermaid
flowchart TD
  App["noexp 统一壳层 (两层容器模型)"]
  App --> Nav["左侧导航 (232px 展开 / 50px Rail 折叠)"]
  App --> Main["第一层: 主视图层 (URL 同步, 全页无遮挡)"]
  App --> Dock["第二层: 右侧上下文 Dock (仅跟随活跃会话)"]
  App --> Float["瞬时浮层: 分类设置 / ⌘K / ⌘⇧F / 建群 / Fanout / AskBanner / 急停 / 通知"]

  Nav --> N1["工作台: 新对话 · 群聊房间(Rooms) · 对话与项目(Threads/Workspaces)"]
  Nav --> N2["5 大中心页(唯一入口): 智能体(/apps) · 技能(/skills) · 记忆(/memory) · 集成(/integrations) · 自动化(/tasks)"]
  Nav --> N3["底部唯一入口: NOEXP 账户摘要 + 设置中心(⌘,)"]

  Main --> M1["/ 统一工作台: 默认纯净对话(不强制开画布/IDE) · 顶栏按需切换 IDE 模式 或 画布模式"]
  Main --> M2["/apps 智能体中心: 可复用智能体预设 + 能力与委派角色"]
  Main --> M3["/skills 双栏技能库 (内置模板 + 自定义技能)"]
  Main --> M4["/memory 记忆宫殿两栏全页视图"]
  Main --> M5["/integrations MCP 插件两阶段安全审批"]
  Main --> M6["/tasks 自动化中心 (定时任务 / 运行与计划 / 工作任务)"]

  Dock --> D1["模式 1 - IDE 模式: Files / Review / Terminal / 纯代码 Preview (+ 按需 Browser / Desktop)"]
  Dock --> D2["模式 2 - 画布模式: 图像与视频一体画布(16:9舞台+AI生图+贴底视频时间轴) + 幻灯片"]
  Dock --> D3["下方可选 Side Chat 关联侧聊 · 会话级轻量上下文预算抽屉(Budget)"]

  Float --> Settings["5 域分类设置弹窗 (Portal + LIFO 模态栈 + 固定 D-04 保护栏)"]
  Settings --> S1["账号与模型(草稿) | 常规与外观(即时) | 指令与权限(草稿) | 安全护栏(即时) | 开发者与诊断(即时)"]
```

## 全量 26 个特性模块新归属对照（证明零功能删减）

| 现有特性目录 | 旧入口形态 | 新归属位置 | 变化说明 |
| --- | --- | --- | --- |
| `chat` | 主列 + 侧聊 | `/` 主工作台 + Dock 侧聊 | 上下文自适应，统一 `/image` 与 `/svg`，单 Bot 私聊真实执行角色策略 |
| `sidebar` | 左侧栏 + 全局搜索 | 左侧导航（Rooms + Threads/Workspaces）+ `⌘⇧F` | 删空壳「更多」菜单，SSH 会话自然并入工作区分组 |
| `workspace` | 对话顶条 | 仅绑定本地目录/SSH 时显示单行上下文条 | 未绑定对话与纯群聊隐藏，`FolderPicker` 独立常驻挂载 |
| `ssh` | 环境切换弹层 | 环境切换器 + 侧栏项目分组 + Files/Terminal | 由 `App.tsx` 注入只读主机映射与新建回调，零跨 feature 引用 |
| `files` | 右侧 Workpane | 右侧 Dock 核心页签（绑定目录/SSH 优先） | 未绑定对话不空占页签栏，随时可经 `+` 绑定并打开 |
| `review` | 右侧 Workpane | 右侧 Dock 核心页签（绑定 Git 优先） | 保持三档 Diff、Hunk、Checkpoint、Hooks、Commit |
| `terminal` | 右侧 Workpane | 右侧 Dock 核心页签（绑定目录/SSH 优先） | 保持受管流与本机 PTY 双模 |
| `fanout` | 对话顶条 + Review 顶 + 弹窗 | 工程上下文条与 `⌘K` 触发，结果挂 Review 顶 | 仅在绑定 Git 工作区时暴露 |
| `preview` | 右侧 Workpane 混装 6 类工具 | 拆为纯 `Preview`（代码/端口）+ 统一「对话 + 创作画布」（AI 生图 / 幻灯片 / 本地视频） | 删除语音旁白与离线转录；画布节点联动对话并支持资产直入时间轴，常驻保活 `ObjectURL` |
| `browser` | 首页灰点 + 右侧常驻页签 | 右侧 Dock 按需页签 + 诊断自检 | 平时不占首屏，活跃或经 `+` / `⌘K` 一键唤出 |
| `computer` | 首页灰点 + 右侧常驻页签 + 急停条 | 桌面端 Dock 按需页签 + 诊断自检 + 急停条 | 保持全局急停不变，不在首页亮灰点 |
| `skills` | `/skills` 全页 + 输入框快捷 | `/skills` 全页 + 输入框快捷 | 清零硬编码色值，适配全部 4 套主题 |
| `roles` | `/apps` 全页（藏在侧栏更多） | `/apps` 升级为统一「智能体中心」 | 提升至一级导航，整合 `useSavedBotsStore`，编辑复用 `GroupRoomModal` |
| `memory` | 右侧 560px 滑出抽屉 | `/memory` 两栏全页视图 | 消除 300px 窄滚动区 |
| `plugins` | `/integrations` 全页 | `/integrations` 全页 | 统一页面头部与语义色令牌 |
| `schedules` | TasksHub 抽屉子页签 | `/tasks` 全页第一页签 | 突出定时自动化 |
| `workflows` | TasksHub 抽屉子页签 + 审批卡 | `/tasks` 全页第二页签 + 对话审批卡 | 订阅提升至 `useRunEvents`，顶栏仅在运行中显示状态指示 |
| `tasks` | TasksHub 抽屉子页签 | `/tasks` 全页第三页签（工作任务） | 无损保留 Todo 与层级 WorkTask 树 |
| `rules` | 侧栏更多 -> 右侧抽屉 | 设置中心「安全护栏」独立分类（即时保存） | 纯粹单保存模型，嵌套确认框走 Portal + LIFO 模态栈 |
| `settings` | 800px 单页长滚动弹窗 | 居中宽弹窗 5 域分类视图 | 固定页眉/页脚错误与 D-04 保护，删空壳与未来占位 |
| `diagnostics` | 侧栏更多 -> 诊断 Hub 抽屉 | 设置中心「开发者与诊断」+ Toast 快捷直达 | 内含 `run_diagnose` 全量本机能力探针，零重复轮询 |
| `monitor` | 诊断 Hub 子页签 | 设置中心「开发者与诊断」子页签（含版本里程碑） | 零删减 |
| `feedback` | 诊断 Hub 子页签 | 设置中心「开发者与诊断」子页签 + Toast 直报 | 零删减 |
| `context` | TopNav 预算按钮 -> 抽屉 | 唯一保留的会话级轻量侧边 `<Drawer>` 检查器 | 伴随消息流逐条静音/压缩，剥离冗余 `EntityDrawer` 抽屉壳 |
| `models` | TopNav `⌘K` 弹窗 | `⌘K` 命令面板（模型切换 + 5 中心页 + 按需工具唤出） | 保持 ADR-013 实时目录规则 |
| `ask` | 聊天内嵌 + 全局悬浮条 | 保持不变 | 高风险审批与桌面授权安全红线 |

## 范围边界

### 纳入本规划
- 4 套主题视觉令牌统一与暗色对比度修复、两层容器外壳与全页化管理视图、5 域分类式设置中心与模态栈加固、统一智能体中心与单 Bot 私聊策略闭环、上下文自适应首屏/顶栏/工作区、Preview 与创作工坊解耦、生图入口统一、按需右侧 Dock，以及**每阶段同提交同步**契约测试、三语快照与 `bench/` 断言。

### 明确排除
- 不修改 Rust 安全边界、OS 沙箱、0600 凭据存储、Safe pi v1.7.0 协议、SQLite DDL 或除用户明确裁撤项（语音旁白/离线转录）外的既有后端 IPC 命令契约。
- 不新增 Monaco、CodeMirror、Radix 等重型前端依赖。
- 不为未开始的 M9（远程控制）与 M10（团队协作）编写任何占位说明页、假开关或空路由（严守「不为将来写代码」）。
- 不删除 4 套主题预设（全部保留）、三语支持或除用户拍板删除（语音旁白、离线转录）外的既有能力。

## 约束与关键架构取舍

### 硬性约束
- **分层 DAG 门禁（`scripts/check-layers.mjs`）：** `features/<A>` ↛ `features/<B>`，`features/*` ↛ `app/`，`ui|core/` ↛ `features|app/`。
- **24 项静态门禁（`pnpm check`）：** 单文件 `<= 1,000` 行（阶段 2 先给 856 行的 `App.tsx` 减负）；零孤立导出（`check-exports.mjs`）；禁源码扫描单测（`check-test-truthfulness.mjs` 门禁 #11）；禁 `transition-all`；禁 `Live Studio`/`harness`/`HITL`/`Prism`/`rolling summary`；每阶段同步更新 `tests/data/i18n-catalog-snapshot.json` 并逐步清除 9 处绕过词典的内联 `tr()` 函数。
- **视觉与动效准则（`design-taste-frontend/references/app-screens.md`）：** 颜色只用于数据、状态与唯一主操作；每域设置单一保存模型；所有文本与暗色徽章对比度 >= 4.5:1；50px `SidebarRail` 恒定不变；`index.html` 内联脚本未漂移或同步 Tauri CSP SHA-256。

### 关键架构取舍

1. **5 域分类设置居中模态框 vs 7 域设置 / `/settings` 全页路由**
   - 选用 **5 域居中宽模态框**：将强耦合的 Key/网关/默认模型/路由合入「账号与模型」，避免把只读 `CompactionSection` + 桌面专属 `DesktopUpdates` 在 Web 拆成空壳页，将即时写库的 `RulesDrawer` 独立为「安全护栏」分类保证单视图单一保存模型，复用「开发者与诊断」内既有 `run_diagnose` 能力探针不造重复页；保留居中模态框保护上下文连贯与 D-04 草稿拦截，并用 Portal + LIFO 模态栈解决嵌套删除弹窗的 `Escape` 劫持。
2. **单 Bot 房间实现智能体私聊（Home）vs 普通单聊**
   - 选用 **单 Bot 房间（`conversation_bots` 长度 = 1，零 SQLite DDL）**：`crates/store/src/conversations.rs` 原生支持 1–8 名 Bot，`crates/app/src/pi/group.rs::resolve_group_bot_turn_policy` 自动执行 `meta.role` 角色提示词、工具白名单、MCP 开关与独立记忆宫殿；前端对单 Bot 房间隐去群聊模式选择条，实现 100% 真实一致的智能体能力边界。
3. **纯代码 Preview vs 类 Grok「对话 + 统一创作画布」+ 零新增配置按需 Dock**
   - 彻底裁撤语音旁白（Narration）与离线转录（Transcription）；将 AI 生图、幻灯片与本地视频工坊统一至「对话 + 创作画布（`studio`）」，支持空间总览画布节点选中联动左侧对话及跨资产内存直传（图/页直接入视频轨），同时与纯代码 `Preview` 物理分离杜绝 `run:done` 中止录屏；按需页签纯由当前会话活跃态 + Dock `+` 菜单 + `⌘K` 驱动。

## 适用技能

- `design-taste-frontend`（`references/app-screens.md`）
- `typescript-best-practices`
- `ego-browser` / `control-ui`
- `adversarial-review`
- `deslop` / `unslop`

## 实施阶段（6 个零断层、独立可交付切片）

1. [[plans/03-ui-ia-redesign/phase-1-theme-tokens-and-primitives]]：视觉令牌收敛、暗色对比度根治（含 `BrandMark`/`NotificationsPopover`/`GroupRoomModal`）与 4 套主题彻底统一。
2. [[plans/03-ui-ia-redesign/phase-2-two-layer-shell-and-navigation]]：`App.tsx` 减负、两层容器外壳、`/memory` 与 `/tasks` 同切片全页化、全局后台订阅提升与覆盖层 D-04/焦点状态机加固。
3. [[plans/03-ui-ia-redesign/phase-3-categorized-settings-and-diagnostics]]：Portal + LIFO 模态栈基建、5 域单一保存模型分类设置、收纳 `Rules` 与 `Diagnostics/Monitor/Feedback` 并清理空壳抽屉。
4. [[plans/03-ui-ia-redesign/phase-4-unified-agents-center]]：下沉响应式 `core/groupBotMeta.ts`、`/apps` 统一智能体中心与单 Bot 房间私聊（Home）能力闭环。
5. [[plans/03-ui-ia-redesign/phase-5-context-adaptive-home-and-chrome]]：上下文自适应欢迎页（保留全部 5 项异常/授权态）、顶栏去重、独立挂载 `FolderPicker`、无目录极简与 SSH 侧栏工作区分组。
6. [[plans/03-ui-ia-redesign/phase-6-preview-studio-dock-and-qa]]：删除语音旁白与离线转录、统一类 Grok「对话 + 创作画布」（AI 生图 + 幻灯片 + 本地视频）、纯化代码 `Preview`、零配置按需右侧 Dock 与全量 4 主题双端真机视觉终验。

辅助文档：
- [[plans/03-ui-ia-redesign/testing]]：分层测试、逐阶段同步迁移清单与视觉验收检查表。
- [[plans/03-ui-ia-redesign/adversarial-review-verdict]]：三视角对抗性评审完整裁决与修订记录。

## 全局验收命令

- 静态门禁：`cargo fmt --all -- --check`、`node scripts/gen-bindings.mjs --check`、`pnpm typecheck`、`pnpm build`、`pnpm check`（24 项零错误零警告）。
- 自动化测试：`pnpm test`（全量 Node 契约/属性/Chromium 真实回归 + Rust 工作区测试）。
- 基准与视觉：`node bench/run.mjs --strict`（必过项零新增失败，含 `S001..S007`、`S081..S085` 与 `bench/app-eval/visual.mjs`）。
- 双模真机实测：Tauri 桌面端（`pnpm tauri:dev`）与 Web/LAN（`crates/server`）在 4 套主题 × 亮暗 × 1440/390 下走通全部受影响流程四态（成功/失败/取消/空态）。
