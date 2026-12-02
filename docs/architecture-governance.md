# 架构治理记录

本文件记录源码依赖、状态归属和需要决策的差异。运行是否通过由交付状态表维护。范围、实现契约和验收条件分别见对应的工程文档。[当前范围](repair-plan.md#current-scope) · [当前实现契约](execution-manual.md#current-contract) · [验收口径](benchmark.md#current-acceptance) · [当前交付状态](integration-progress.md#current-status)

## 隔离工作树的实际依赖

下图取自整合工作树的生产装配。进入图中的边表示源码存在相应依赖。测试、真机权限和发布状态需要各自的证据。

```mermaid
flowchart TD
  UI[React app 组合层] --> Features[features 业务界面]
  UI --> Shared[core 类型、状态、传输、翻译]
  Features --> Shared
  Features --> Primitives[ui 公共控件]
  Shared --> Desktop[Tauri desktop]
  Shared --> Server[HTTP server]
  Desktop --> App[app 装配与命令登记]
  Server --> App
  App --> Core[core 运行、提示词、工具、护栏]
  App --> Store[store SQLite 与密钥]
  App --> Net[net 模型和网络协议]
  App --> Drivers[drivers 外部进程与工作区]
  Core --> Kernel[kernel 公共契约]
  Store --> Kernel
  Net --> Kernel
  Drivers --> Kernel
```

上图来自当前 Cargo 装配和 `scripts/check.mjs` 的允许表。同层 `core`、`net`、`store`、`drivers` 的生产依赖只指向公共 `kernel`。core 层级顺序为 orchestrate → run → prompt/tools → guard/context。装配例外与仓库规则的差异见 ADR-007。

## 权威实现与状态归属

| 概念 | 权威拥有位置 | 调用和状态边界 |
| --- | --- | --- |
| 命令数据契约 | `crates/kernel/src/events.rs` | Rust 通过 ts-rs 产生前端绑定 |
| 命令分派 | `crates/app/src/command_registry.rs` | typed/raw 输入进入相同处理器，壳负责身份及传输 |
| 运行状态 | `crates/core/src/run/runner.rs` | RunEngine 驱动工具、取消及终态，前端接收事件 |
| 用户确认 | `crates/core/src/guard/ask_gate.rs` | app 装配一个 AskGate，所有能力复用 |
| 持久状态 | `crates/store/src/sqlite.rs`、领域 SQL 文件 | SqliteStore 持有连接及迁移 |
| 模型调用 | `kernel::ModelClient::stream_turn` | net 实现协议，core 拥有运行重试和上下文 |
| 进程 | `crates/drivers` | 沙箱与生命周期跟随真实进程 |
| 窗口、抽屉、布局 | `src/core/layoutStore.ts` | app 组合层使用，features 互不引用 |
| 布局纯规则 | `src/core/layoutModel.ts` | 尺寸、面板位置、审批遮挡规则与共享标签类型 |
| 前端运行投影 | `src/core/runStore.ts` | 单一后端事件投影，Sidebar 和 Chat 使用相同状态 |
| 三语文案 | `src/core/i18n` | 术语依据 `docs/glossary.md` |

## 当前集成决策

### ADR-001 保留现有标准入口

备份基于旧版目录和命名。直接恢复旧命令链、enhancer 或状态 hook 会形成并行实现。合并将 M7 登记到现有 COMMAND_TABLE，删除其额外 try-dispatch 链，沿用 Run/Ask/StoredOutput。旧 enhancer 的业务调用已经迁入 stream_turn，协议修复移到当前协议模块。

### ADR-002 布局规则属于公共布局模型

备份把 `SplitPaneTab` 放在 `useCodeWorkspaceActions`，该 hook 同时导入 `useLayoutOverlays` 的尺寸规则，后者反过来导入标签类型。共享标签及尺寸、遮挡纯函数统一移入 `core/layoutModel.ts`，调用方直接依赖它。M17 的百分比布局仍由 layoutStore 管理。

### ADR-003 面板动作复用同一交互

聊天与工作区原来各自实现拖动提示、交换按钮、快捷键提示和尺寸样式。`app/WorkspacePanelHeader.tsx` 统一这些行为，两个面板提供自己的标题、标签和附加操作。状态仍由 layoutStore 拥有。

### ADR-004 协议和提示词映射回到各自拥有层

固定模型及努力值属于 kernel 契约。`net/responses/request.rs` 将明确指定的努力值写入 Responses 请求，并在默认档省略此字段，供 HTTP SSE 和 WebSocket 共同使用。`net/protocol.rs` 负责网关错误分类。提示词的显示由 `core/prompt/templates.rs` 负责。计划工具和技能工具名称直接引用既有权威定义，删除 workspace_hooks 中的薄转发函数。

### ADR-005 原生能力属于壳装配边界

ComputerDriver 只由桌面装配入口创建；HTTP 与普通 AppContext 没有该端口。命令表在原登记行声明 HTTP 可用性，raw HTTP 请求先检查来源再解析参数，因此畸形参数也不会暴露桌面功能。服务器拒绝带原生驱动的注入上下文，避免调度器或模型运行绕过 HTTP 命令边界。工具声明和执行共同使用本壳可申请能力集合，旧会话授权不能改变当前壳能力。

### ADR-006 工作区与浏览会话状态跟随拥有者

`features/workspace/store.ts` 按 conversationId 保存目录状态、Diff、钩子与操作反馈，所有面板和 app 调用者使用同一快照。异步读取只提交该资源最新一次结果；绑定成功才让旧读取失效，失败保留旧目录并让已有读取结束。Files 的草稿按对话和目录保存在一个 store，临时弹窗状态跟随该目录组件生命周期。

浏览器空间属于对话，执行结果属于空间。app 组合层统一选择和结果缓存；关闭空间时删除缓存，迟到结果不重新创建已关闭空间。持久绑定通过 SQL 条件更新，仅当关闭的空间仍是当前绑定时才替换，避免覆盖新分配的空间。

### ADR-007 装配依赖与仓库规则待对齐

仓库规则写明 crate 之间只依赖公共 `kernel`。当前 Cargo 依赖与静态检查同时保留了两处装配例外。第一处由 `app` 引用 `core`、`store`、`net`、`drivers`，第二处由 `desktop` 和 `server` 引用 `app`。领域 crate 的生产依赖方向与关系图一致。脚本允许某条边只能证明检查器接受它，仓库规则的文字仍然有效。GOV-01 需要收敛实现或由维护者明确装配例外，当前按待确认差异记录。[工程规则](../AGENTS.md) · [静态允许表](../scripts/check.mjs) · [App 装配依赖](../crates/app/Cargo.toml)

### ADR-008 关联聊天复用对话与运行状态

SIDE-01 的旧分叉入口复制祖先链和整份滚动摘要后跳转主聊天；摘要可能包含分叉点之后的信息。这是本批修改前的行为。现有 `TreeEngine::fork_conversation` 已改为在一个 SQLite 事务内读取分叉点并写入关联对话，不复制整份父摘要。v023 在原 conversations 表保存父关系、原分叉点、克隆后的参考截止点和共享目录拥有者。嵌套侧聊直接关联同一个目录拥有者，第一次需要目录时仍调用现有预留/创建路径；删除拥有者时在事务内把关联移给剩余对话，保留文件与历史。没有第二份消息数据库或项目副本。

前端 `ChatWorkspace` 组合原 ChatStream、Composer、审批和队列，主聊天与侧聊都使用它。现有 chat store 按对话保存草稿和可见树，现有 run store 按运行接收事件。模型仍走唯一 ModelClient 入口。继承的消息在现有提示词编译器中编为不可信参考，只有侧聊新消息进入本地压缩和记忆蒸馏；早于截止点的兄弟分支以共同祖先为参考。只有用户明确回传的内容进入父聊天的发送或排队路径。

长引用通过实际预算检查拒绝，祖先重试不重新执行父任务；两条边界均先用真实 HTTP 复现再修复。队列领取校验会话和运行归属，使用原有队列表保留待确认输入；统一 ModelClient 的受理回调只在实际 Responses 接收事件后触发，SQLite 原子插入历史并确认队列。取消或落盘失败恢复草稿并暂停，不自动重复模型请求。现有 sink 保存最终回复快照，分叉读取与最终落盘保持一致，不增设第二份消息缓存。运行仍聚合到原 assistant ID，插话按实际发送顺序排在该聚合回复之前，历史树不逐段还原实时交错。完整验收尚未完成。[树实现](../crates/store/src/tree.rs) · [聊天组合](../src/app/ChatWorkspace.tsx) · [上下文边界](../crates/core/src/context/history.rs) · [交付状态](integration-progress.md#current-status)

<a id="adr-009"></a>
### ADR-009 统一侧聊界面与跨线程归属

用户最新决定仅重写重复的侧聊、相关界面和状态逻辑，取代“兼容并迁移两套旧侧聊”的方案。既有项目、文件、对话和凭据保留；不重建数据库，不复制项目，不引入双写、旧界面适配器或第二套侧聊状态。各分支旧迁移和旧绿灯仅是历史证据，不能整体覆盖主集成实现或相加作为验收结果。

| 拥有者 | 本批职责与边界 |
| --- | --- |
| 主集成 `codex/noexp-integration` | 当前 docs、唯一侧聊数据/接口/状态/运行契约，复用成果后的调用方迁移、重复实现删除、最终快照和验收；集成树唯一写入方 |
| 界面 `codex/side-chat` | 提交可独立复用的首页、视觉、导航与交互成果，审查统一 ChatWorkspace 的呈现；停止扩展另一套侧聊数据库、运行或状态入口 |
| 平台 `codex/desktop-platforms` | 三平台安装产物、原生启动、签名自动更新与 HTTPS 更新源配置；使用主集成提供的不可变快照复验，设置入口接入统一界面 |

主集成的现有 Store/Command/IPC `ForkConversation`、`ChatWorkspace`、按对话保存草稿/树的 chat store 与按运行接收事件的 run store 是唯一入口。父关系、参考截止点和目录拥有者在现有 conversations 表保存；普通侧聊不触发项目创建。显式回传只走现有发送/排队，未明确操作不影响父任务。只接受同一固定 NOEXP ModelClient，不能带回旧多供应商或旧协议路径。v023/v024 在集成线为新增关系/目录可靠性字段，导入其他分支前逐项核对迁移编号和内容，不拼接两套旧侧聊迁移。

接入采用最小完整功能批次：核对提交与真实调用方，复用单一实现，删除被替代代码，保留原始证据后重跑同一快照。平台线程现有六份安装包属于旧基线，只证明当时的平台层结果；正式更新源尚未提供。最终桌面与 Web/LAN 的四态、重启、窄屏、数据和目录保留及真实 NOEXP 服务单独取证。

<a id="adr-010"></a>
### ADR-010 界面先设计、批准后实施

2026-12-02 用户最新要求：“先确定好ui 设计然后按照设计批准之后开始重新设计ui”。本决定调整 ADR-009 的界面执行顺序，保留其唯一实现、底层复用和数据保护约束。

界面线程负责集中提供设计供用户评审。获得用户明确批准之前，暂停新的首页、侧聊呈现、更新设置视觉调整、相关候选合并与新版界面发布；未合入的预览修复候选保留暂存。已经接入的界面代码、用户数据和既有证据保持现状，不据此回滚、清库或覆盖他人修改。批准记录须指向具体设计版本，之后按该设计实施并逐项验收，不能把旧视觉图或旧测试成绩当作批准。

**后续批准（2026-12-02）：** 用户明确回复“批准设计稿”。批准文件及 SHA-256 已登记于[设计批准快照](../bench/results/integration-2026-12-02/ui-design-approval.json)，本条解除上述等待。按该版本的本地首页、左项目/中主任务/单一右工具区、右侧工具与侧聊上下布局和窄屏三视图继续；各自草稿和显式回传契约不变。设计页的示例仅用于评审，不进入产品数据。设置保存与安装确认同样遵循批准版本。界面线程负责布局呈现，平台线程负责更新设置候选，主集成唯一写入并整合。批准不代表真机验收完成，也不恢复旧协议或云功能。

此前暂停只涉及未批准的 UI 工作。模型协议、消息和目录存储、运行取消、原生更新持久化与签名、平台工具及其隔离测试可继续；涉及界面接线的部分等待设计批准。当前实现和验证层次仍只记录于[交付表](integration-progress.md#current-status)。

<a id="adr-012"></a>
### ADR-012 kernel 合计 2,500 行上限，以模块化收敛

2026-12-02 用户决定（D3）：kernel 行数上限改为 2,500，取代此前的 1,500。用户没有说明按单个文件还是按总量计；在用户另行说明之前采用较严格的读法，即 `crates/kernel/src` 下全部 `.rs` 文件（含子目录）合计不超过 2,500 行，由 `pnpm check` 规则 15（`scripts/check-kernel-total.mjs`）阻断，`scripts/metrics.mjs` 与应用内代码指标报告同一总量。此前同日维护者的决定是“架构治理可以模块化，还是需要控制在 1500 上限”，本条保留其收敛方式，只替换数字。允许的手段是把只有一个拥有者、且不被 `RunEvent` 或公共端口特征引用的类型迁回拥有它的 crate，并在新位置继续导出 ts-rs 绑定，前端契约不变；删除无生产调用的公共项；合并真正重复的定义。禁止压行、挪入子目录充数或复制定义。执行项为 GOV-035、GOV-037、GOV-040。`Command` 是桌面与 HTTP 两个壳到 `app` 的 IPC 契约，core、net、store、drivers 均不使用，故由 `app` 拥有（GOV-040）；最初本条把 `Command` 列为必须留在 kernel，属执行者自设的限制而非维护者决定，已更正。

<a id="adr-013"></a>
### ADR-013 可选模型取自实时 NOEXP 目录

2026-12-02 用户决定：“Yes, all 7 models”。本决定取代集成线程中“`gpt-6.1-terra` 为唯一模型”的锁定。可选模型是最近一次成功同步的 `GET /v1/models` 中的对话模型。目录没有能力字段（每项 `type` 都是 `model`），故 `net::catalog::is_chat_model` 按 id 排除 `gpt-image*` 图像模型（它们走产品未实现的 `/v1/images/*`），其余条目即为对话模型；产品代码中没有静态模型列表。同步成功后由 `AppContext::sync_model_directory` 把对话模型写入 SQLite `model_directory` 表（迁移 v030）；`store::model_directory::require_offered` 是唯一校验，保存设置、新建或修改会话模型、定时任务、重试与 Prompt Fanout 都经它。从未同步时只接受 `kernel::DEFAULT_MODEL_ID`（`MDL-001`，提示去设置测试连接或同步模型）；已同步但不在目录中报 `MDL-002`；两者都不保存。同步失败保留上一次成功的目录。上下文窗口与推理档位（low/medium/high/xhigh/max）按 https://ai.noexp.net/docs/ 对 GPT-6 文本模型统一公布，规则并列于 `kernel::published_context_window` 与 `kernel::published_reasoning_efforts`。Responses 请求的 `model` 为会话自己的模型；辅助生成任务仍固定默认模型（术语表第 31 条）。目录不提供价格，界面显示“未提供价格”。NOEXP 唯一网关限制不变。

<a id="adr-014"></a>
### ADR-014 第一波功能开发的四项默认

2026-12-02 维护者确认（“同意这四个默认，继续”）：

1. 对话草稿只持久化文字；附件、浏览器开关与推理强度仍只保存在内存中，整页刷新后不恢复。
2. 对话有正在写文件的运行时，回滚、单文件撤销与提交直接拒绝并说明原因，不排队。
3. SSH 端口转发不在应用重启后自动恢复，界面明确告知需要重新建立。
4. M10 团队协作不引入账号或组织层级，成员身份来自 M9 配对的设备。

## 优化任务池

| 编号 | 证据与问题 | 完整迁移范围及验证要求 | 状态 |
| --- | --- | --- | --- |
| GOV-001 | 主、子运行使用 Responses 的 `function_call_output.call_id` 续接工具结果 | 已实现协议迁移。完整核验仍须覆盖主、子、工具错误与取消、HTTP SSE 与 WebSocket。主运行、子运行和终止路径仍分别构造工具结果对象，后续复审其重复构造 | 已实现，待全量验证 |
| GOV-002 | command_registry 中命令名称映射与处理器表双写（名称在变体、147 分支 match、147 行表中写三遍） | `command_table!` 一行声明同时生成 `command_name` 与 `COMMAND_TABLE`；sync/async 两个逐字相同的宏合并为 `direct`。保留未知命令 404、坏参数、blocking 分派与 desktop_only 来源限制。新增测试逐项以 serde 真实反序列化核对声明名即线协议名，故意改错一个名称时测试失败 | 已实现：registry 4 条、server computer_http_e2e 与 http_shell 6 条通过；独立复审逐项比对 147 条无差异 |
| GOV-003 | Store 曾有固定成功/空值默认，SqliteStore 又逐项覆盖 | 已移除 92 个默认 body；137 方法全部要求具体实现。删 CountingStore 转发器，以真实 SQLite 表故障和 Node 插件验证已有快照执行，编译器拒绝不完整实现 | 已实现，定向验证通过；全量待验 |
| GOV-004 | 多处拆解 bgcmd/term/fanout 字符串任务 ID；`wiring.rs`、`background_tracker.rs`、`dispatch_fanout.rs` 各自从同一事件推导取消目标且规则不同 | `kernel::RoutedTaskId` 唯一格式化/解析这三种前缀；`record_external_task` 内部推导取消目标，三处调用方只传事件；删除 `BG_CMD_TASK_PREFIX` 与 `stop_job` 的裸 ID 兼容分支。前端 `src/core/backgroundTaskId.ts` 为唯一 TS 解析处，终端、工作流抽屉、扇出栏迁入。`wf:`/`plugin:`/`ssh:`/`run:` 不被解析，保持不透明 | 已实现：新增取消目标测试先编译失败后通过；app lib 17、workflows/workspace/ssh_cancel/plugins/server 后台 e2e 与 17 条 TS 通过。r11 bgcmd 端到端取消测试受 GOV-009 夹具阻塞，迁移后复跑。kernel +13 行（1,733→1,746） |
| GOV-005 | 工具声明、角色资格和执行权限分散 | 统一登记及当前权限检查，保留插件快照、子运行隔离、固定底线 | 待实施 |
| GOV-006 | App 的运行与界面组合耦合仍较多 | 测量渲染与事件订阅，按真实状态所有者收敛，避免纯文件搬迁 | 待测量 |
| GOV-007 | 产品固定 NOEXP 目标，测试构建接受显式回环 Responses 对端 | 核对保存配置、目录同步、连接测试与推理是否共用边界，验证旧配置迁移与错误脱敏。旧基准中任意网关的预期须按现行契约核对 | 已有定向证据，待完整验证 |
| GOV-008 | 旧 UI 测试读源码、旧 SSE 测试替代客户端、旧测试替代本地可运行进程 | 已接入真实模块渲染、HTTP 重连、临时 OpenSSH、本地进程和独立 Chromium 回归。R2 的浏览器契约要求显式专用配置和真实程序，缺执行条件时记未测。其余旧夹具按实际代码路径复核 | 分项证据见交付表，完整验收待完成 |
| GOV-009 | 69 条 Rust 测试在 setup 即失败：旧夹具把回环地址或其他模型写进 `save_config`，并手写 Chat Completions SSE；产品只接受固定 NOEXP 网关、`gpt-6.1-terra` 与 Responses 协议 | 按文件迁到 `tests/support/application.rs` + `tests/support/responses.rs` 真实回环 Responses 夹具，保留断言意图；与现行契约冲突的前提逐条记录。`card55_r15_fanout*` 由集成工作树修改，暂不触碰 | 进行中 |
| GOV-010 | `background_tracker.rs` 同时承载追踪器状态与 `AppContext` 的按类取消路由，已到 1,000 行上限 | 按真实职责拆分（追踪状态 vs. 取消路由），非搬迁凑行 | 待实施 |
| GOV-011 | 布尔环境变量各自手写解析：`NOEXP_TEST_MODE` 三种接受规则，`NOEXP_ALLOW_LAN`/`NOEXP_LOG_CONSOLE`/`NOEXP_HOOK_ACTIVE` 各一套词表，非法值多被静默当作关闭 | `kernel::env_flag`/`kernel::test_mode` 唯一解析：`1`/`true` 开、`0`/`false` 关、未设为默认，其余报 CFG-001 并指出变量名。驱动在 `NOEXP_TEST_MODE=yes` 时曾静默自动发现本机二进制，先红后绿。`init_logging` 错误不再在订阅器安装前丢失，改为阻止启动 | 已实现；`NOEXP_ALLOW_LAN=yes/on` 不再接受（README 文档值 `=1` 不变），见待确认 |
| GOV-012 | PermissionMode 字符串与别名在 serde、store、SKILL.md 解析、提示词标签四处且互不一致 | 枚举旁 `as_str` 与唯一别名表；store 保留“记日志后默认”的旧行兼容，SKILL.md 保留 PRM-022。SKILL.md 新接受 `autoedit`，空串读取会记 STO-040 | 已实现，复审通过 |
| GOV-013 | 单条消息 token 计数、校准与利用率在 core 与 store 各写一遍，另有两处“记录值或估算”规则 | 纯计数规则进 `kernel::text`（`message_token_count`、`path_history_tokens`、`calibrated_tokens`、`context_utilization_pct`），store 只做数据库读取；真实 SQLite 预算前后等值 | 已实现；复审指出 store 行读取遗漏一处，已补 |
| GOV-014 | core 内多份按字符截断并各自拼接标记的函数 | `context::stored_output::clip_chars` 唯一实现，各调用方保留原标记文本；插件描述与参数预览的省略号截断复审后补迁。drivers 的 `ego/script.rs` 因不能依赖 core 保留 | 已实现 |
| GOV-015 | store 中 JSON 列解码三个辅助函数加三处内联，错误码与日志各异 | 一个宽松（记 STO-021 并带完整列名后用默认值）与一个严格辅助函数；真实 SQLite 坏 JSON 行回归 | 已实现，复审通过；日志码由 STO-022/025/026/030 统一为 STO-021 |
| GOV-016 | 七处抽屉手写相同成功/错误横幅；31 处 `duration-[Nms]` 字面量绕过 `--dur-*` 令牌 | `InlineNotice` 原语；Tailwind `transitionDuration` 绑定 CSS 变量，140/150ms 归入 fast（120ms）、200/220ms 归入 base（180ms）。减弱动效覆盖不变 | 已实现，复审通过；动效时长实际变化需真机目测 |
| GOV-017 | “Plan 模式只读”在约 12 处以 `== PermissionMode::Plan` 各自判断，PRM-010/PRM-012 各有两套文案 | `mode_policy::ModeCapability{FileWrite,GitCommit}` + `mode_allows`/`require_mode_capability` 单点回答，app 与 core 共用；同一规则一个文案。计划工作流、提示词、升级流程等语义不同处保留 | 已实现；真实 AppContext + 同一 SQLite 的 app/core 路径同码同文案测试先红后绿 |
| GOV-018 | 重试与退避三处各写；Retry-After 从错误文本反解析；调度器按 NET-001/429/503 字符串判断重试（NET-503 从不产生） | `core::tools::backoff::exponential_backoff` 唯一退避；Retry-After 作为 `StreamAttemptError.retry_after` 类型化传递；调度器按 ErrorClass 判断，删除 NET-503；SSH 1s..30s、B8/B9、NET-014 不变 | 已实现；行为变化：调度器对所有 Transient 终态做一次整轮重试；网关流内错误文本不再被解析出 Retry-After（流内错误无此字段）；base>max 的退避上限按 max 截断 |
| GOV-019 | 技能列表在 App、技能、任务、计划四处各缓存一份，保存后其他处过期 | `src/core/skillsCatalog.ts` 唯一拥有者；编辑原位替换以保持后端 sort_order 顺序 | 已实现；真实 HTTP/SQLite 前端测试覆盖保存、编辑不移位、删除，且无额外 list 请求 |
| GOV-020 | 60 处生产 `console.*` 绕过客户端日志接口 | `src/core/log` 的 `logWarn/logError` 同时写控制台并上报 `report_client_log`；check.mjs 规则 7 禁止 `src/` 其他位置出现 `console` | 已实现；防回归检查先红后绿 |
| GOV-021 | 约 160 个 TS 命令包装重复写命令参数类型 | `CommandArgs<C>` 从 `Command` 绑定推导，125 个带参包装全部迁移；运行时载荷不变 | 已实现；故意拼错参数名 tsc 报错 |
| GOV-022 | core 单元测试自带一份 HTTP 请求读取与模型目录应答 | 复用 `tests/support/responses.rs` | 已实现 |
| GOV-023 | 32 个错误码一码多义（如 NET-011、APP-010/011/050、GRD-001、PRM-020..025、RUN-06x） | 为较新或较少用的含义分配新码，保留被文档、前端、测试或基准引用的含义；check.mjs 新增规则 13（`scripts/check-error-codes.mjs`）：同一码出现在多个生产文件须在共享清单中写明唯一含义，I/O 失败即报错 | 已实现；复审补 GRD-017、WKS-048。drivers 内 9 个码（BRW-001、GIT-004/014/015/016、SSH-001/021/023/024）已由 GOV-029 拆分；规则 13 不检测同文件内两义 |
| GOV-024 | drivers 五处各自查找外部程序；六处各自解析用户主目录（沙箱只看 HOME，Windows 下拒绝路径失效） | drivers `binary_lookup` 唯一查找；`kernel::home_dir`（HOME 后 USERPROFILE、去空白）供 drivers 与 store 共用 | 已实现；行为变化：Windows 沙箱拒绝路径生效；`AGENT_DESKTOP_BIN`/`EGO_BROWSER_BIN` 指向不存在文件时报错而非静默跳过；浏览器缺失改为 BRW-001 编码错误 |
| GOV-025 | message_nodes 子节点与活跃分支不变式在四处手写；会话 `updated_at` 刷新写六遍 | store 内事务级子节点辅助函数与 `touch_conversation` 唯一实现；真实 SQLite 分支、切换、删除、队列确认基线前后一致 | 已实现，复审通过 |
| GOV-026 | 状态到徽章色调映射五处各写且同一状态色调不同；两个手写模态层；手写图标按钮 | `src/ui` 唯一生命周期色调表；FanoutLauncherModal、WebUnlockScreen 迁入 Dialog（解锁页不可关闭）；同类图标按钮迁入 Button | 已实现；色调变化：诊断 running 暖→冷、委派与扇出 pending 中性/冷→暖；解锁层 z-index 提至 60。BackgroundTasksPill 为计数胶囊与图标的同一形变控件，保留 |
| GOV-027 | 测试、基准、脚本三处各自构建并定位 server 二进制，参数不一 | `scripts/lib` 唯一构建/定位辅助，始终 `--locked`，覆盖变量统一为 `NOEXP_SERVER_BIN` | 已实现；基准原始记录中构建步骤字段内容变化 |
| GOV-028 | 17 个事件名在常量与 serde 标签各写一遍；路径分隔符归一化六处内联 | `event_name()` 直接由标签得出并删除 EVENT_* 常量（kernel −35 行）；`kernel::normalize_path_separators` 唯一实现，Windows 反斜杠测试 | 已实现 |
| GOV-029 | drivers 内 9 个错误码一码两义（BRW-001、GIT-004/014/015/016、SSH-001/021/023/024） | 保留被文档、测试或规范引用的含义，其余改用新码（BRW-002、GIT-024..027、SSH-005、SSH-028..031）；规则 13 待拆清单清空 | 已实现 |
| GOV-030 | 会话列表六处写入，部分路径丢失搜索条件或混入侧聊 | `src/app/conversationList.ts` 唯一拥有者：`refresh()` 始终带当前搜索并过滤侧聊，旧请求的迟到响应丢弃，`patch()` 更新标题与标签 | 已实现；真实服务端测试先红后绿；侧边栏标签选项同时排除撤销窗口内的待删会话 |
| GOV-031 | 队列命令在桌面端另传一份 snake_case 参数覆盖 camelCase | 删除 `tauriArgs` 第二参数，所有命令同一编码（Tauri 2 默认驼峰） | 已实现；桌面运行时需真机验收 |
| GOV-032 | 插件快照与 SSH 探测两个缓存依赖约 20 处手动失效 | 插件快照删除缓存，每次运行开始读一次并冻结；SSH 只缓存探测结果并在一处失效 | 已实现；过期窗口缩短为零 |
| GOV-033 | “是否思考”与推理档位四处互推；两套占位标题规则 | `ReasoningEffort` 上唯一规则（kernel +6 行）；首次发送自动命名改用完整占位集合 | 已实现；行为变化：中文“新对话/新對話”等现在也会自动命名 |
| GOV-034 | `export_skills` 是 `list_skills` 的转发；技能 SELECT 两份；发布脚本两处自读公钥变量 | 导出复用列表；一份列清单与行映射；公钥只经 `clients/signing.mjs` 读取并在缺失时指向文档 | 已实现 |
| GOV-035 | kernel 1,811 / 1,500 行（ADR-012） | 单一拥有者类型迁回拥有 crate，绑定由 `app/tests/export_bindings.rs` 统一生成且逐字节不变 | 已实现：1,811 → 1,704 |
| GOV-037 | `Store` 端口 137 个方法，多数只被 app 调用，迫使 kernel 列出整个存储面 | 端口收窄为 core 实际使用的 71 个方法；app 直接持有 `Arc<SqliteStore>` 并在需要处转为 `Arc<dyn Store>`；删除 66 个转发实现与无调用者的 `deduct_balance`；仅 store/app 可达的监控、计划运行、密钥最后操作类型迁入 store，提交说明草稿迁入 core | 已实现：kernel 1,727 → 1,610 |
| GOV-038 | `WorkspaceHost` 端口 13 个默认实现假装成功或固定失败（含一个丢弃沙箱策略的默认）；测试用 `StubAppWorkspaceHost`、`SlowWorkspaceHost` 替身 | 全部方法必须由真实实现提供；测试改用真实 `LocalWorkspaceHost` 与临时 Git 仓库 | 已实现 |
| GOV-039 | drivers 测试的 `MockSshExecutor`、`MockBrowserDriver` 及假 ssh/keyscan/keygen 脚本 | SSH 测试改走 `tests/support/local_sshd.rs` 真实 sshd；ego 替身脚本按真实帧协议通信，属允许的协议对端，改名 `ego-peer`；删除 `test-mocks` 特性。遗留：net `FakeQdrant*` 已由 GOV-041 改名，core `FakePluginHost` 与 store `FakeKeyringProvider` 需换真实进程/文件后端 | 已实现，遗留项待办 |
| GOV-040 | `Command` 枚举只由 app 分派、只由 desktop/server 发送，却占 kernel 151 行 | 迁入 `crates/app/src/command.rs`，`app::Command` 为唯一定义；ADR-012 措辞更正 | 已实现：kernel 1,610 → 1,449 行，`multitask_full_e2e` 预算断言通过；全量 Rust 退出 0 |
| GOV-041 | net `qdrant.rs` 测试中的 `FakeQdrantState`/`spawn_fake_qdrant` 违反禁用 `Fake*` 命名；它是 127.0.0.1 上说 Qdrant REST 协议的本地对端，仅在 `#[cfg(test)]` 中编译 | 改名 `QdrantPeerState`/`spawn_qdrant_peer`/`handle_qdrant_peer_request`，测试名改为 `qdrant_peer_end_to_end_*`，注释说明其为允许的协议对端；`QdrantMemoryStore` 经真实套接字访问，产品代码不变 | 已实现；改名前后同一测试均通过 |
| GOV-038 | `WorkspaceHost` 端口 13 个默认实现假装成功、返回固定失败或忽略参数（如 `remove_worktree` 回 Ok、`exec_terminal_with_policy` 丢弃沙箱策略）；两个测试替身 `StubAppWorkspaceHost`、`SlowWorkspaceHost` | 全部改为必选方法，唯一实现 drivers `LocalWorkspaceHost` 本就全部实现；测试改用真实 `LocalWorkspaceHost` 与临时 git 仓库，超时测试用零预算触发真实 `inspect_workspace` 的超时分支 | 已实现；kernel 行数不变（单行签名变短） |
| GOV-023 | 32 个错误码一码多义（31 个跨文件；NET-011 在同一文件内同时表示目录 HTTP 失败与 Terra 缺失；APP-010/011 同时用于命令表与日志目录） | 被前端、文档、测试或 bench 引用的含义保留原码，另一含义换新码（NET-012、APP-014/015/051、PRM-028/030–035、RUN-017/020/021/028/066/073–079 等）；check.mjs 规则 13 要求生产 Rust 中每个错误码只属一个文件，同义共用码与待拆分码各列一张表 | 已实现；drivers 内 9 个待拆分码（BRW-001、GIT-004/014/015/016、SSH-001/021/023/024）已由 GOV-029 拆分（BRW-002、GIT-024..027、SSH-005、SSH-028..031；BRW-001、GIT-015 同义转入共享清单），待拆分清单清空；同一文件内的一码多义规则 13 不覆盖 |
| GW-MODELS | 产品只允许 `gpt-6.1-terra`（store 的保存设置、会话创建与改模型、定时任务，core 的发送、重试与扇出各自硬编码），而实时目录列出 7 个文本模型与 3 个图像模型；目录解析还保留实际从不下发的价格、倍率与标签字段 | ADR-013：对话模型规则在 `net::catalog`；可选集合为最近一次同步并持久化于 `model_directory`，唯一校验 `require_offered`；Responses 请求携带会话模型；`ModelSpec` 删除价格、倍率与标签；顶栏模型胶囊、模型面板、设置默认模型与扇出各代理模型列出同步模型并标明是否经目录验证 | 已实现；app/net 新契约测试先红后绿，M1 基准改为多模型 |

## 可执行检查与证据范围

`pnpm check` 枚举 15 项静态检查，包括单文件体量、kernel 总行数、生产替身、crate 依赖与权限、core 分层、手写 IPC 类型、前端 feature 引用、吞错与占位、界面术语、术语表对齐、公开项调用者、测试读源码、发送热路径中的 sleep、错误码一码一义和动效属性。各项通过仅覆盖脚本能够匹配的范围。真实行为由测试、基准和真机操作分别验证。[检查实现](../scripts/check.mjs) · [验收口径](benchmark.md#current-acceptance)

`scripts/metrics.mjs` 统计 kernel 行数并输出报告。2026-12-02 一次完整严格基准当时记录了 1,688 行（当时上限 1,500）；GOV-035/037/040 之后为 1,449 行。上限改为 2,500 后，该总量由规则 15 阻断。生成绑定中的 `bigint`、源码总量及单文件上限分别核对。旧批次保存的 1,541 行和更早预算估算继续作为历史读数保留。[该次指标报告](../bench/results/latest-terra-integration.md) · [指标实现](../scripts/metrics.mjs) · [各项当前结果](integration-progress.md#current-status)

## kernel 预算的治理决定

删除无生产调用的公共项、移除固定成功的默认实现、按实际拥有者收窄公共契约。跨边界数据仍须由真实调用者共享，禁止通过压行、挪入子目录或复制定义取得较小数字。若真实契约仍超预算，应把测量、保留理由与可选取舍交给维护者决定。当前上限为合计 2,500 行（ADR-012）。[工程规则](../AGENTS.md) · [当前范围](repair-plan.md#current-scope)

### 2026-12-02 早期复审记录

原记录把 kernel 总量写作“接近或超过 1,500”，当时尚未在该记录中列出精确读数。ADR-004 最初引用 `net/protocol.rs` 的努力值映射，GOV-001 最初覆盖旧 Claude 工具参数与两种供应商协议，GOV-007 最初面向任意网关目标的 DNS、回环及私网策略。相关实现和验收目标随后迁入固定 NOEXP Responses 范围。早期静态检查与运行记录收在进度记录的历史批次中。[历史与现行范围](repair-plan.md#current-scope) · [进度记录](integration-progress.md)
