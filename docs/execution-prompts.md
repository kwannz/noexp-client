# noexp 执行卡

每张卡对应一项现行契约。卡给出依赖、第一条失败检查和交付证据。产品行为由手册规定，实际完成度按进度表查阅。[交付范围](repair-plan.md#current-scope) · [行为契约](execution-manual.md#current-contract) · [当前状态](integration-progress.md#current-status)

<a id="current-cards"></a>

## 派发入口

**界面执行前置条件已满足：** 用户已明确批准具体设计版本；按该版继续首页、侧聊、单一右工具区、窄屏及更新设置接线，复用现有能力并保留数据。批准文件快照、此前暂停及分工见 [ADR-010](architecture-governance.md#adr-010)，实现后仍需逐项真实验收。

本轮先完成 DOC-01 文档统一，随后优先完成 SIDE-01，再按依赖继续其余功能。侧聊需要的网关、已有工作区和聊天分叉基线修复可随 SIDE-01 先行。一次提交处理一个有编号的问题。独立问题可以并行复审，每棵工作树由一个人写入。[执行方规范](executor-spec.md#x0) · [工程规则](../AGENTS.md)

本轮侧聊重写和跨线程接入按 [ADR-009](architecture-governance.md#adr-009) 派发。界面线程交付可复用呈现，平台线程交付发行与更新，主集成统一数据/接口/状态和最终验收。不得继续扩展两套侧聊、为旧界面增加兼容双写，或整分支覆盖已验证底层。每批提供可复核提交/内容快照、调用方清单、删除清单和独立验证；用户数据始终保留。

| 卡 | 开始实施前需要 | 交付时核对 |
|---|---|---|
| [GW-01](#gw-01) | 现有模型调用入口、Responses 客户端、凭据存储 | 两种传输与五个强度值，网关及双壳四态 |
| [WS-01](#ws-01) | 对话目录绑定、权限判定、工作区驱动 | 目录生命周期、真实文件、Git 与终端 |
| [SSH-01](#ssh-01) | 现有 OpenSSH 驱动、统一询问、终端与文件操作 | 指纹与环境隔离、真实远端操作、转发、重连与取消 |
| [PLAT-01](#plat-01) | 同一版本的桌面、HTTP 构建和隔离数据目录 | 三个系统分别构建、安装、启动和验证 |
| [M7-01](#m7-01) | 桌面驱动、统一询问入口、运行取消 | 逐应用授权、仅桌面可用、临时截图、停止 |
| [M9-01](#m9-01) | HTTP 握手、Host 检查、命令分派、事件补发 | 配对设备与本机的权限、撤销、窄屏 |
| [M10-01](#m10-01) | M9 的身份与撤销、事件补发、工作树与任务 | 两成员的读写边界、共享记忆、用量与看板 |
| [SIDE-01](#side-01) | 现有消息分叉、会话存储、GW-01、WS-01 | 父任务持续、上下文截止、独立流与取消、显式回传及恢复 |
| [UX-01](#ux-01) | 受测流程已有真实后端 | 双壳逐流四态、窄屏、键盘、主题、三语 |
| [MOTION-01](#motion-01) | UX 流程可重复操作、可采集真实渲染帧 | 正常和减弱动效、帧间隔、焦点与操作反馈 |
| DOC-01 | 同步工程规则、总目标、契约、执行和验收口径 | 十份文档交叉引用有效，历史与现行明确，状态统一记录于[当前状态](integration-progress.md#current-status) |
| GOV-01 | 已盘点公开入口、所有者和实际调用者 | 依赖方向、重复实现、文件预算和删除检查按[架构治理](architecture-governance.md)及工程规则执行 |
| GATE-01 | 受影响契约具有可复核证据 | 全量检查、完整 strict 基准、逐平台及真实人工验收按[交付门禁](benchmark.md#current-acceptance)登记 |

<a id="e0"></a>

## E0 在拥有输入的边界判断一次

- 用户输入、网关事件、驱动输出和持久化数据在所属入口解析成类型。后续模块直接使用这个类型。无法解释的数据返回带编号的错误。
- 能用类型表达的约束写进类型。有限状态逐个匹配。遇到内部不变量失效时结束受影响的运行，保存脱敏的运行编号、对话编号和错误码。
- 生产代码禁止用 `unwrap_or_default()`、`unwrap_or(…)`、`.ok()`、`let _ =`、`catch {}`、`catch { return null }` 或 `?? 默认值` 抹去可能失败的结果。禁止对外部输入使用 `unwrap()` 或 `expect()`，禁止用 `_ =>` 遮蔽枚举分支、用空成功冒充实现或以未命名的超时/重试/上限掩盖规则。对新增违规行必须修复。适用例外必须有明确授权出处、范围和理由，既往单项授权仅限原项。
- 禁止在必需值缺失时跳过守卫或检查。由边界显式返回失败，内部只消费已经验证的值。
- 允许的降级须同时告知用户并记日志。进程、页面、临时目录、工作树与锁有明确的释放者。
- 改前找同一能力的产品入口。改后做删除检查，找出已被取代的调用、注册项、状态和文案。只为真实产品调用者保留公开项。运行差异审查与真实入口测试，日志对运行内容和凭据脱敏。

## P0 开工与收工

读工程规则及对应契约，找出现有调用链。在改动前从真实入口复现差异，保存失败输出。修正后重跑同一条检查，并记录相邻流程。运行 `pnpm check`、`pnpm test` 和完整严格基准。当前文档统一本身属于已授权交付，先校对范围、契约、派发、基准与状态的引用，再继续产品改动。人机验收在受控配置下操作真实发行形态。未获得的环境或观测写明原因。[基准与证据口径](benchmark.md#current-benchmark) · [回报格式](executor-spec.md#report)

<a id="gw-01"></a>

## GW-01 网关、模型与推理

1. 用真实套接字发送一轮带工具的 Responses 请求，先让错误路径、模型或强度、丢失的工具结果或重复终态中的一个具体问题出现。保存脱敏的请求结构、事件顺序和请求次数。
2. 从一个模型入口覆盖普通对话、子运行、压缩、增强、标题和提交说明。检查旧设置的迁移、只允许固定网关和 Terra、凭据来源显示，以及两种传输的选择、取消和降级通知。主运行与辅助调用按手册各自适用的强度发出请求。传输不可用时保留请求的模型和强度，处理已有部分输出及工具副作用。
3. 用应用已保存的凭据，经实际 NOEXP 网关分别验证 HTTP SSE 与 WebSocket，覆盖文字、图片、工具回传、真实用量、成功、失败、取消和空状态。保留网关未报告字段的空缺。双壳观察到的终态与恢复情况一并登记。[GW-01 取证](benchmark.md#gw-evidence)

<a id="ws-01"></a>

## WS-01 文件夹开发环境

1. 从同一个未绑定对话并发发出首次需要目录的本地操作，核对磁盘目录、数据库关联和位置通知。分别复现失败恢复、已有目录失效及拒绝操作。通过真实 HTTP、IPC、模型工具或手动终端进入同一创建或复用路径。
2. 用临时 OS 文档目录覆盖本地日期、重定向目录、跨午夜、改名和进程重启。打开原目录、最近列表、绑定同目录的两个对话、普通非 Git 目录、显式初始化 Git 逐项查实际文件和仓库状态。检查已有文件夹和纯聊天均无额外目录副作用。
3. 在两个壳里完成文件树、文本编辑及保存冲突、二进制或大文件反馈、目录/文件增删改、引用、终端、Git 差异与回退。检查授权前和拒绝后的目录状态，检查失效绑定的可理解错误。通过应用的单一入口创建或打开目录，在文件管理器核对提示位置。
4. 在浏览器和并行子运行流程中检查工作区归属、反馈和资源释放。[工作区取证](benchmark.md#ws-evidence)

<a id="ssh-01"></a>

## SSH-01 远程开发

1. 用真实临时 sshd 和专用配置，复现未知或变化的主机指纹、连接失败或转发中断中的一项。从统一询问和现有 OpenSSH 驱动观察实际握手与用户决定。
2. 经同一环境入口切换本地与远程。验证远端文件、工作目录和终端，建立转发，断线再连后通过实际服务收发数据，取消与退出后检查自建连接、端口和进程。Unix 的 ControlMaster 与 Windows 的可用连接方式分平台取证。
3. 人工只连 `NOEXP_ACCEPT_SSH_HOST` 指定的别名。记录远端平台、脱敏命令输出、文件内容对照、取消时本地客户端与远端进程各自可证实的终态，及清理结果。[SSH 取证](benchmark.md#ssh-evidence)

<a id="plat-01"></a>

## PLAT-01 macOS、Windows、Linux 客户端

1. 从同一修订构建真实安装产物。对缺失产物、客户端启动失败或平台路径错误选一项先复现，记录平台、架构、依赖与进程退出状态。
2. 在各自系统安装并启动，走隔离数据目录、真实 SQLite、文件夹选择与揭示、系统文档目录、终端与 Git、网关、桌面权限和取消。验证 HTTP 默认回环以及显式开启的局域网流程，保留设备与系统版本。系统无法提供某项能力时，观察用户提示和日志。
3. 分别交付三平台构建记录、安装包、启动和 GUI 观察。用于 Linux 服务进程的容器、异平台编译和 CI 配置各自只提供相应层面的证据。[三平台取证](benchmark.md#platform-evidence)

<a id="m7-01"></a>

## M7-01 桌面应用操作

1. 从已鉴权 HTTP 壳和模型工具入口请求电脑能力，确认命令、工具与 UI 入口的一致性。在专用图形会话选择两个可控制且无私密内容的应用，用真实窗口观察授予一个应用后另一个仍需询问。
2. 对模型和原生 IPC 使用同一个权限入口。覆盖敏感目标默认拒绝，批准等待期间目标或权限改变时重新判断，Plan 仅允许已授权窗口截图，YOLO 保留逐应用批准。驱动只能对已证明归属的目标交付动作。屏幕文字和图片进入不可信的模型输入。
3. 观察动作标识、真实窗口状态、截图尺寸与坐标、循环停止条件。检查数据库与日志中仅有允许记录的动作信息。在 noexp 失焦时触发系统停止键，测从按键到停止的时间，以及后续动作、待批准操作与实际子进程状态。[M7 取证](benchmark.md#m7-evidence)

<a id="m9-01"></a>

## M9-01 已配对的远程设备

1. 启动独立服务与两个独立客户端。从未配对设备发出请求作为第一条权限回归，随后验证本机显示的一次性短码、次数和期限、凭据哈希、闲置过期和逐台撤销。使用配置的通道和 Host 校验。
2. 将设备身份带入命令分派、询问响应、轨迹、事件订阅和历史补发。在两端分别处理普通询问和只能在本机确认的操作，检查远程连接存活期间的 YOLO 约束。
3. 在 390 像素宽的真实界面看进度、发送、回答允许的询问和停止。保持一个活动订阅后撤销设备，并检查下一次请求与重连后的可见事件。核对主机显示的设备、断开反馈及来源。[M9 取证](benchmark.md#m9-evidence)

<a id="m10-01"></a>

## M10-01 项目成员与协作看板

1. 复用 M9 的已配对身份，以两个客户端和主机进入一个项目。先用真实命令或事件补发复现一个与会话所有者、私有可见性或询问归属有关的权限缺口。
2. 按成员和项目验证真实 Git 工作树、各自运行和任务归属，保留人工合并。覆盖待确认记忆、作者或拥有者批准后的检索、对别人的询问与负责人操作的限制。检查费用和 token 取自实际运行，区分缺失与零。
3. 掉线再连，比较两端对任务、运行和询问的即时事件与补发。记录另一端看到任务变化的时间。分别检查个人普通工作区和团队写入工作树的目录树。[M10 取证](benchmark.md#m10-evidence)

<a id="side-01"></a>

## SIDE-01 父任务运行中的关联侧聊

1. 让父对话在真实运行中持续产生事件。从当前上下文和一条指定消息分别打开侧聊。令较晚的模型回复进入父对话滚动摘要，再从较早节点开侧聊。用真实套接字捕获侧聊送给模型的输入，只应含所选节点及其祖先允许带入的内容。后续独有文本在摘要、记忆拼装或历史中出现时，这条检查失败。
2. 沿用现有 `ForkConversation`、Store、消息树和桌面或 HTTP 的同一 IPC。侧栏复用聊天视图、网关、对话状态和单一数据库。登记父对话、来源消息与已有工作区的关联，以各自的对话和运行身份保存草稿、流、历史、取消与重开状态。复用 [消息树分叉](../crates/store/src/tree.rs) 和 [现有前端分叉入口](../src/app/useWorkspaceActions.ts)。
3. 双壳验证父任务继续、两份草稿独立、取消侧聊后父流仍在、关闭和重启后能回到关联侧聊。父任务未完成的事项只作为截至来源处的参考。以侧聊的明确写请求作正对照，穿过同一权限守卫后观察实际文件变化。提交侧聊、分开执行和明确回传逐项核对真实消息、工具次数、目录及授权范围。覆盖纯聊天、共享已绑定目录、三语、窄屏与四态。[侧聊取证](benchmark.md#side-evidence)

<a id="gc-01"></a>

## GC-01 多 Bot 群聊

1. 先用已保存的网关凭据确认 `/v1/models` 真实列出的模型。只有一个模型时，按 [GC-01 取证](benchmark.md#gc-evidence) 记未测，只做存储、调度与协议对端测试。
2. 按层次提交：模型 ID 进入唯一模型入口及目录校验；迁移新增成员表与回复作者；`core` 的发言调度（含主持人模式）与上下文边界；事件带成员标识；聊天界面的成员栏、@ 菜单和多路流。每项先写会失败的测试。
3. 复用现有对话、消息树、角色、运行取消、提示词边界和聊天组件。不新建第二个模型客户端、消息库或角色表。双壳四态按 [GC-01 取证](benchmark.md#gc-evidence) 验收。

<a id="ux-01"></a>

## UX-01 桌面和网页交互

选一个真实流程，以失败、取消或空状态复现可见问题，再补成功对照。覆盖聊天与流式消息、工作区与 Files、终端、SSH、浏览器、审查、多 agent、设置及相应的权限询问。检查切换、重载、连续操作、焦点返回、中文输入法、键盘可达、三语、窄屏与宽屏、亮色与暗色。记录实际操作、可见状态、后端事件和有代表性的截图。在失败时检查草稿和可恢复入口，在空状态检查是否错误呈现为成功。[UX 取证](benchmark.md#ux-evidence)

<a id="motion-01"></a>

## MOTION-01 动作反馈与帧率

从流式聊天、面板开合或对话框连续切换中选定可重放的操作片段，保存改前真实帧时间。沿用已有动效时长与曲线、逐帧合并更新及减弱动效能力。检查中途反向、焦点、输入与指针命中，在双壳测量普通与减弱动效。将原始样本、录制条件与逐场景统计和改前结果一起提交。[帧率计算及阈值](benchmark.md#motion-evidence)

## 历史执行卡

2026-12-01 版完整保存在提交 `ad6067c9cf924fa04b3c72356599b1148c145cdf`。旧卡 0–6 的逐项设计、E0 原文和卡 7 的旧派发顺序用于核对历史提交。旧协议、模型路由、平台与 SSH 范围、卡 7 的暂缓安排均已由本页入口取代。可在仓库内读取当时的完整文档。

```bash
git show ad6067c:docs/execution-prompts.md
```

<details>
<summary>展开 2026-12-01 历史原文（非现行执行指令）</summary>

# noexp 执行卡：每一步的规划、进攻性检查与提示词

2026-12-01 · 每一步的执行提示词

这份文档把 [repair-plan.md](repair-plan.md) 11.6 的每一步写成一张卡。每张卡三部分并排：

- **规划**：这一步做什么、不做什么、做到什么算完。
- **必须成立的事**：这一步的代码里要用断言或类型守住的假设。被打破就当场失败。
- **提示词**：整段复制发给执行方。

逻辑细节仍在 [execution-manual.md](execution-manual.md)，这里只引用编号，不重复。硬规则在 [AGENTS.md](../AGENTS.md)。

**用法：** 每次发给执行方的内容 = [executor-spec.md](executor-spec.md) 的 X0 规范 + 指定卡（执行方开始前同时读本文 P0 与 E0）。派发入口与 6 段固定回报格式以 `executor-spec.md` X0 为准；一次只发一张卡，上一张卡经规划方审过（手册 M16）再发下一张。（规划方修订 2026-12-01：U16）

---

## E0 进攻性编程在这个仓库里的写法

原则只有一句：**假设被打破就立刻失败并留下现场，不悄悄兜底。** 下面是它落到代码里的样子。

### 该怎么写

| 情况 | 写法 |
|---|---|
| 外部输入（用户、模型、网关、插件、文件、网络） | 在进入系统的那一处解析成类型。解析失败返回带错误码的错误。进来之后内部不再重复检查 |
| 内部假设（"这里一定有运行编号""这个状态只能从 A 到 B"） | 能用类型表达的用类型：非空用非 `Option`，有限状态用枚举，状态迁移用一个函数集中判断。类型表达不了的，用断言 |
| 断言失败 | 调试构建直接崩。正式构建：结束当前这一个运行，写一条带错误码和现场的日志，告诉用户是哪个模块出了问题。不让整个应用崩，也不继续往下跑 |
| 枚举匹配 | 写全每一个分支。不写 `_ =>` 兜底，这样新增一个值时编译器会指出所有要改的地方 |
| 拿不到值 | 返回错误或明确的"未知"。不用默认值顶替 |
| 退回较弱的行为（沙箱不可用、嵌入模型不可用、不是 git 仓库） | 必须同时做两件事：告诉用户，记日志。少一件就是缺陷 |
| 资源（进程、连接、工作树、锁、浏览器页面、临时文件） | 获取和释放成对。用作用域结束自动释放的守卫对象，不靠"记得调用清理函数" |

### 不许出现的写法

产品代码里出现下面任何一种，这一项不算完成：

| 写法 | 为什么 |
|---|---|
| `unwrap_or_default()`、`unwrap_or(…)`、`.ok()`、`let _ =` 用在可能失败的操作上 | 把错误变成了一个看起来正常的值 |
| `catch {}`、`catch { return null }`、`?? 默认值` 用在后端返回的数据上 | 同上，前端版 |
| `unwrap()`、`expect()` 用在外部输入上 | 外部输入出错是正常情况，不该让进程崩 |
| "没有就跳过"的分支（`if let Some(x) = … { 检查 }`，没有时不检查） | 检查被悄悄绕过。拿不到就该报错 |
| 超时、重试次数、上限写成没有名字的数字 | 出问题时找不到是哪个值 |
| 返回 `Ok(())` 但什么都没做 | 假功能 |

### 每一处断言要带的现场

```
错误码（哪个模块的哪一种失败）、运行编号、对话编号、
被打破的那个假设用一句话写出来、当时的关键值（脱敏后）
```

密钥、令牌、文件内容不进现场。

### 提交前自查

```bash
git diff main --stat
```

```bash
git diff main -- crates src | grep -nE '^\+.*(unwrap_or_default|unwrap_or\(|\.ok\(\)|let _ =|_ =>|catch \{\s*\}|expect\()' 
```

第二条有输出时，逐行说明为什么这一处是对的，写进提交说明；说不出理由就改掉。

---

## P0 通用前缀（每次都放在最前面）

```
你在 noexp 仓库里工作。noexp 是一个本机运行的 AI agent 工作台：Rust 后端（8 个 crate），
React 加 TypeScript 前端，Tauri 桌面壳和一个本机 HTTP 壳。个人自用，不是商业产品。

开始之前按顺序读：
1. AGENTS.md —— 硬规则，与任何文档冲突时以它为准。
2. docs/execution-prompts.md 的 E0 节 —— 进攻性编程的写法和不许出现的写法。
3. 下面这张卡指到的 docs/execution-manual.md 的章节。

怎么干：
- 这张卡里的每一项单独做：先写一条现在会失败的检查（测试或基准项），确认它失败，
  再改代码让它通过。一项一次提交，提交说明写编号。
- 写之前先在仓库里找有没有现成的实现。有就复用或补齐，不写第二份。
- 卡里"必须成立的事"每一条都要落到代码里：能用类型就用类型，否则用断言。
  断言失败时结束当前运行、写带错误码的日志、告诉用户，不继续往下跑。
- 只做卡里列的。想到别的问题，写进 docs/fix-ledger.md 末尾，不写进代码。
- 文档和代码现状对不上时，代码是现状，文档是目标；按文档改代码（符号或结构与现状对不上时按文档意图在现有结构上实现），并在提交说明与回报的"差异"一节写明差异（同 executor-spec.md X0 第 1 节与 U0）。

不许做：
- 不放假数据、假功能、替身实现。做不到的如实说做不到。
- 测试不写真实钥匙串、不连用户的 SSH 主机、不启动用户的浏览器。
- 不打 tag，不 push。不把任何密钥写进代码、日志或提交。
- 不为了通过检查而改检查的阈值。

回报格式：
- 严格按 docs/executor-spec.md X0 第 7 节的 6 段固定格式（结论 / 逐项 / 检查结果 / 人工验收 / 差异 / 未解决）输出，不另起格式，也不只说"已完成"。
```

> 规划方修订 2026-12-01：U16 — 对齐 P0 与 `executor-spec.md` X0 的权威口径（代码是现状、文档是目标）及 6 段固定回报格式。

---

## 卡 0 验证

> 状态：已完成（规划方修订 2026-12-01：U16 — 保留为历史记录，不再派发）。

**规划。** 在当前提交上重跑基准，得到一份新的记分卡。不改任何产品代码。

**必须成立的事。** 基准跑在临时目录和临时钥匙串配置上；跑完后系统钥匙串没有新增条目。

**提示词。**

```
任务：只验证，不改产品代码。
1. 运行 pnpm check、pnpm test、node bench/run.mjs，保存完整输出。
2. 对照 docs/benchmark.md 第一次运行的结果，列一张表：每个必过项，上次的结果、这次的结果。
3. 运行前后各列一次系统钥匙串里服务名为 ai.noexp.workspace 的条目数，报告差值。
4. 上次不通过的 9 项（I2、I3、I4、I6、F3、B8、B9、D1、D8），每一项给出结论：
   已修好（附通过的输出），或仍然不通过（附失败的输出）。
不要修任何东西。发现的问题只列出来。
```

---

## 卡 1 稳定

> 状态：已完成，合并于 `9f72cec`（37/37 必过项 PASS；残留 extra 项 `P1`/`F4b`/`X2`、计分项 `I5a` 与 `scorecard.mjs` K/R/S 分组展示移入卡 2.5，规划方修订 2026-12-01：U16 — 保留为历史记录，不再派发）。

**规划。** 卡 0 里仍不通过的必过项；界面在运行失败后卡在"生成中"；测试写真实钥匙串；并发上限不恢复；失败后留下空的助手消息；R1 沙箱；R5 崩溃恢复；M4 的报错文案与未配网关引导。逻辑：手册 M3、M4、M18 的 R1 和 R5。做完的标准：必过项全部通过。

> 规划方修订 2026-12-01：U2 — 加上"M4 的报错文案与未配网关引导"（第 8 项）。U1 — 卡 0 里的 D8 已拆成基准 D8a、D8b，按新的两条判定。

**必须成立的事。**

| 假设 | 守住的办法 |
|---|---|
| 每个运行恰好有一个终止事件 | 运行状态是枚举，迁移集中在一个函数；从终止状态再迁移时断言失败 |
| 界面的"生成中"只由后端事件决定 | 前端不自己推断运行是否结束；收到序号不连续的事件时请求补发，不忽略 |
| 所有终端命令都经过 `spawn_sandboxed` | `crates/drivers` 之外没有进程派生（已有检查）；`drivers` 内部直接派生的调用点用检查列出，只允许一处 |
| 工具拿得到它需要的约束 | `RunCtx` 的字段不是 `Option`；没有工作区时用一个明确的"无工作区"值，而不是空 |
| 用户规则加载失败等于全部拒绝 | 加载函数返回策略本身，失败时返回"全部拒绝"策略并告诉用户 |
| 测试不碰真实钥匙串 | 钥匙串后端由配置注入；测试配置下访问真实后端直接崩 |
| 不论怎么启动测试，都碰不到真实钥匙串 | 只有 desktop、server 两个程序的入口会选系统钥匙串；测试和测试辅助函数里没有选它的写法，直接 `cargo test` 也走不到它；基准启动的服务端显式用文件后端 |
| 每个进程最多读一次真实钥匙串 | 密钥在第一次读取后缓存在内存里，之后的读取只走缓存；写入和删除同时更新缓存。读取次数用计数器守住，第二次真实读取时断言失败 |
| 整个应用只有一个钥匙串条目 | 账户名是固定常量，不再按数据目录生成哈希；旧的哈希条目在迁移时读出一次、写入固定条目、删除旧条目 |
| 启动时没有"进行中"的运行 | 启动恢复之后断言数据库里进行中的运行数为零 |
| `UI-001` 只表示前端自己的异常 | 错误显示按"翻译、后端 message、通用文案"的顺序取，集中在一个函数里；后端给了错误码的错误不会落到 `UI-001` |

> 规划方修订 2026-12-01：U5 — 新增"不论怎么启动测试"一行；U2 — 新增 `UI-001` 一行，对应第 8 项。

**提示词。**

```
任务：稳定。依据 docs/execution-manual.md 的 M3、M4，以及 M18 里的 R1、R5。
按这个顺序逐项做，每项一次提交：
1. 卡 0 报告里仍不通过的必过项，逐个修。D8 按 docs/benchmark.md 拆成的 D8a、D8b 判定。
2. 运行失败、取消、网关超时之后，界面在 1 秒内回到可以发送的状态。
   运行状态只来自后端带序号的事件，前端不自己猜。
3. 测试用的钥匙串后端由配置注入。测试配置下如果代码走到真实钥匙串，直接崩。
   真实钥匙串在每个进程里最多读一次：第一次读到的值缓存在内存里，之后只读缓存；
   写入、删除同时更新缓存。账户名改为固定常量，旧的按路径哈希的条目迁移一次后删除。
   测试配置不依赖启动方式：只有 desktop、server 两个程序的入口选系统钥匙串，直接 cargo test
   也碰不到；基准启动的服务端显式用文件后端。测试配置同时接替卡 0 的外层隔离（macOS 不允许
   嵌套沙箱，R1 之后外层隔离不能再用）：测试只用临时数据目录；测试配置下不去找用户安装的
   ego-browser，只用显式给出的 EGO_BROWSER_BIN。
4. 并发上限：限流后减 1，之后每连续 5 次成功加 1，回到默认值为止。
5. 运行失败时不留下空的助手消息。
6. R1：所有终端命令经过 crates/drivers 里唯一的 spawn_sandboxed。
   macOS 用 sandbox-exec，参数以本机手册页为准。Windows、Linux 本机按"沙箱不可用"处理，
   不写 bubblewrap；SSH 远端不在这一项里。
   沙箱不可用时：告诉用户原因，所有命令先问，YOLO 模式也一样，并记日志。
7. R5：启动时把还标着进行中的运行改成被中断并写终止事件；界面提供"继续"。
   不自动继续。
8. 报错文案与未配网关（M4 最后两段）：有翻译用翻译，没有用后端的 message，都没有才用通用
   文案；UI-001 只用于前端自己的异常；401、403 显示"网关拒绝了密钥"并带"打开设置"。
   未配网关时点发送：不弹错误，打开设置并聚焦密钥输入框，草稿保留，保存成功后自动发出。
这张卡必须守住的假设（见 docs/execution-prompts.md 卡 1 的表）每一条都要有对应的
类型或断言，并在回报里指出它在哪个文件。
验收：基准的必过项全部通过；docs/benchmark.md"待加入的检查"里与本卡有关的几条
加进基准并通过。
```

> 规划方修订 2026-12-01：U1、U5、U6、U7、U2 — 提示词第 1 项加 D8a、D8b；第 3 项加"不依赖启动方式"和"接替外层隔离"；第 6 项去掉 Linux 的 bubblewrap（手册 M1）；新增第 8 项。

---

## 卡 2 整理

**规划。** 只改名字和位置，不改行为。按内容重命名，术语统一，分发合并成一张表，状态只留一份，处理没被用上的代码（含删除 `crates/drivers/src/cli_agents/mod.rs` 中的 3 个仅测试调用函数），删除远程上报，读同一批数据的外围功能合并，并守住 `crates/kernel <= 1,500` 行与单文件 `<= 1,000` 行护栏。逻辑：手册 M12。做完的标准：基准结果与整理前逐项相同。

> 规划方修订 2026-12-01：U2、U19、U20 — 加上"外围功能合并"（方案 11.5，手册 M12 第 7 点，第 7 项）；第 5 项明确删除 `cli_agents/mod.rs` 中的 3 个仅测试函数（不改行为）；新增 `crates/kernel <= 1,500` 行与单文件 `<= 1,000` 行不变量。

**必须成立的事。**

| 假设 | 守住的办法 |
|---|---|
| 行为没有变 | 整理前后各跑一次基准，两份记分卡逐项比较，不同就退回 |
| 每个命令只在一处登记 | 分发表是一张静态表；启动时断言没有重名 |
| 每个公开项都有产品代码里的调用者 | 检查脚本列出只被测试调用的公开项，结果必须为空 |
| 同一份状态只有一个持有者 | 前端每个 store 写明它是哪份数据的唯一来源；重复的删除 |
| kernel 与单文件体量不超硬门禁 | `crates/kernel/src/*.rs` 总行数 `<= 1,500` 且 `ts-rs` 绑定零 `bigint`；任意代码文件 `<= 1,000` 行 |

**提示词。**

```
任务：整理代码，不改行为。依据 docs/execution-manual.md 的 M12。
开始前先跑一次 node bench/run.mjs，把记分卡存为整理前的基线。
逐项做，每项一次提交：
1. 按阶段、轮次命名的文件（stage、round、phase 之类）按内容重命名。
2. 术语统一到 docs/glossary.md；把术语检查加进 pnpm check。
3. 命令分发合并成一张表，启动时断言没有重名。
4. 前端重复保存的状态只留一份。
5. 没有产品代码调用者的公开项：要么接上，要么删除。明确删除 crates/drivers/src/cli_agents/mod.rs
   中的 3 个仅测试调用函数（map_permission_to_claude_args、map_permission_to_codex_args、
   build_external_cli_command_args）及其单元测试（保持零行为变化；装饰性 ProbeExternalClis 链路
   留到卡 2.5 原子清理）。写一个检查脚本列出只被测试调用的公开项，结果必须为空，并加进 pnpm check。
6. 删除远程上报的全部代码、配置和文案（同时回收 crates/kernel 约 18 行）。
7. 读同一批数据的外围功能合并（手册 M12 第 7 点）：诊断、监控、反馈合成一个入口；任务、
   工作流、定时合成一个入口。只合并入口和重复的读取，不加能力；入口沿用现有的名字（诊断、
   任务），需要新名字时在回报里提出，由规划方加进 glossary.md。
每次提交后重跑基准，与基线逐项比较。任何一项不同，这次提交退回重做。
全程确认 crates/kernel/src/*.rs <= 1,500 行、ts-rs 零 bigint、单文件 <= 1,000 行。
这张卡不许修缺陷、不许加功能。看到缺陷记进 docs/fix-ledger.md。
```

---

## 卡 2.5 测试说真话与对齐声称

> 规划方修订 2026-12-01：U2、U16、U17、U20 — 新增这张卡并补齐第 5 项：闭合 `<untrusted_project_context>` 进 `system_prompt` 的 S-08 违规（`S2`）、卡 1 残留项（`P1`/`F4b`/`X2`/`I5a` + `scorecard.mjs` K/R/S 分组渲染）以及装饰性外部 CLI 探测链路（`ProbeExternalClis`/`cli_agents/mod.rs`/`README.md` 与测试）的原子清理。顺序排在卡 2 之后、卡 3 之前。

**规划。** 查源码的前端测试改成运行代码；权限测试用真实终端；评测基准进 CI；逐条过方案 4.5；补齐安全边界修复（`<untrusted_project_context>` 移出 `system_prompt` 到 `role: "user"`，基准 `S2`）、卡 1 残留项（`P1`/`F4b`/`X2`/`I5a` + `bench/lib/scorecard.mjs` K/R/S 分组展示）与外部 CLI 探测装饰代码/`README.md` 原子清理。逻辑：方案 4.5、4.6、第三步、第九步，手册 M3、M12、M20 第 1 节，AGENTS.md"测试里"一节。不做：钥匙串（卡 1）、台账断言（已在 `3a8ba2d` 解除）、只被测试调用的函数（卡 2）、插件两条（卡 5）、ego lite 两条（卡 4）。做完的标准：`tests/` 下没有读源码文本或比较代码位置的断言；权限测试不再用固定返回 0 的终端；CI 有一个跑基准必过项的任务；4.5 的每一条要么做到并有基准检查，要么不再被 README 和界面声称；`S2`、`P1`、`F4b`、`X2` 全部通过（`I5a` 已切为 `record`、`I5b` 计分通过），`latest.md` 完整呈现 K/R/S 分组，挂载 `WorkspaceBar` 派生 0 个外部 CLI 进程。

**必须成立的事。**

| 假设 | 守住的办法 |
|---|---|
| 测试执行的是被测代码 | `pnpm check` 新增一项：列出 `tests/` 下读取 `.ts`、`.tsx`、`.rs` 源文件内容的位置，结果必须为空 |
| 权限测试测的是真实执行 | 经 `crates/drivers` 的真实终端在临时目录的真实 git 仓库里执行；断言看文件系统的结果，不看桩的返回值 |
| 必过项挡住合并 | CI 任务执行 `node bench/run.mjs --strict`，必过项不通过时失败；必过项里的 SKIP 逐条写明原因 |
| 声称与实际一致 | 4.5 的每一条：要么有一项基准检查通过，要么 README 和界面里不再有那句话 |
| 不可信项目上下文绝不进 `system` 角色 | 网关请求体里仓库 `AGENTS.md`/`CLAUDE.md` 内容从不出现在 `system` 角色，只以 `user` 角色 `<untrusted_project_context>` 出现，且伪造闭合标签被转义（基准必过项 `S2`） |
| 跨对话隔离、不可信记忆与本机回环同步闭合 | `fetch_ref` 强制校验 `conversation_id`（`P1`）；与不可信来源重合的 `remember` 必走 Ask（`F4b`）；本机回环网关无密钥调用 `sync_gateway_models` 成功（`X2`） |
| 无装饰性外部 CLI 探测且 `kernel` 体量达标 | `WorkspaceBar` 挂载派生 0 个外部 CLI 子进程；`cli_agents/mod.rs`、`ProbeExternalClis`、`README.md` 与对应测试原子清理；`crates/kernel/src/*.rs <= 1,500` 行 |

**提示词。**

```
任务：让测试说真话，对齐声称与实际，并收口卡 1 残留项与项目上下文安全边界。
依据 docs/repair-plan.md 的 4.5、4.6、第 8 节第三步和第九步，docs/execution-manual.md 的 M3、M12、M20 第 1 节，
以及 AGENTS.md 的"测试里"一节。
逐项做，每项一次提交：
1. tests/ 里读源码文本再做正则匹配、或比较两段代码先后位置的断言：改成运行被测代码；改不了的
   删掉，提交说明里每条写一行理由。在 pnpm check 里加一项，列出 tests/ 下读取源文件内容的位置，
   结果必须为空。
2. 权限测试：把固定返回退出码 0 的终端桩换成 crates/drivers 的真实终端，在临时目录里的真实 git
   仓库中执行；断言看文件系统的结果（文件还在不在）。
3. CI：.github/workflows/ci.yml 新增一个在 macOS 上运行的任务，执行 node bench/run.mjs --strict，
   必过项不通过时任务失败。你不能 push：在本机用同一条命令跑一次，结果写进回报；CI 上的实际
   运行记为"未测：需要推送"。
4. 逐条过方案 4.5：先在当前代码上复核每一条。已经做到的，按 docs/benchmark.md"待加入的检查"里
   对应的那一行加一项基准检查；没做到的，做到再加检查；决定不做的，把 README 和界面上声称它的
   那句话删掉。写死的版本里程碑文案删除。插件两条在卡 5，ego lite 那条在卡 4，只被测试调用的
   函数在卡 2，这里不重复做。
5. 安全边界修复、卡 1 残留项与外部 CLI 探测清理（U16、U17、U20，按子项逐次提交）：
   5a. 修复 <untrusted_project_context> 进 system_prompt 的 S-08 违规（手册 M20 第 1 节）：
       移除 workspace_hooks.rs（runner.rs / sub_run.rs 调用处）向 system_prompt 追加的逻辑，改为
       role: "user" 消息块（位于 L4/L5 用户消息后、对话历史前）；在 templates.rs escape_untrusted_boundary
       补全全部 <untrusted_ / </untrusted_ 边界标签转义（覆盖 <untrusted_project_context>、
       <untrusted_element>、<untrusted_diff>、<untrusted_history>、<untrusted_draft>、
       <untrusted_user_message>）；在 project_context.rs 清洗 active_dir/branch/changed_files 的
       控制字符与 < / >；更新 round3_full_e2e.rs:459 断言，并在 bench/ 加入必过项 S2 验证通过。
   5b. 修复卡 1 残留项与记分卡展示：修 P1（fetch_ref 校验 conversation_id）、F4b（不可信内容重合的
       remember 走 Ask 关口）、X2（本机回环网关无密钥调用 sync_gateway_models）；按 docs/benchmark.md
       修订口径将 bench/scenarios/guards.mjs 中 I5a（逐步确认模式按设计每条都问）从 scored 改为
       record（不计分），由 I5b 唯一承担自动/YOLO 模式无害命令免询问计分；在 bench/lib/scorecard.mjs
       renderMarkdown() 的 groups 数组补上 K、R、S 分组，使 bench/results/latest.md 完整展示
       K1–K4、R1a/R1b、S1。
   5c. 原子删除装饰性外部 CLI 探测链路（U20）：删除 crates/drivers/src/cli_agents/mod.rs、
       WorkspaceHost::probe_cli_agents、Command::ProbeExternalClis、ExternalCliTool、
       ExternalCliHealthProbe、desktop bridge_workspace 转发、WorkspaceBar CLI 徽章与 3 语言文案，
       并同步清理 README.md 中的 claude/codex 探测声称与 tests/round3-phase2-grounding-workflows.test.mjs
       中的对应断言（回收约 7 行 kernel LOC 与 353 行 drivers LOC；验证 WorkspaceBar 挂载派生 0 个 CLI 进程）。
不改除 docs/benchmark.md 已登记修订（I5a）之外的基准阈值。测试不写真实钥匙串、不连用户的 SSH 主机、不启动用户的浏览器。
```

---

## 卡 3 低延迟

**规划。** 先在基准里加"首字延迟分解"，再按手册 M13 逐条改。做完的标准：挂着一个记忆宫殿、绑着工作区时，从发送到网关收到请求不超过 150 毫秒；流式时每帧最多更新一次界面。

**必须成立的事。**

| 假设 | 守住的办法 |
|---|---|
| 每一项优化都有前后数字 | 提交说明里没有基准数字的提交退回 |
| 发送路径上没有固定的等待 | 发送到请求发出之间不允许出现 sleep；用检查列出热路径上的 sleep |
| 并行取回的东西有各自的超时 | 记忆、工作区信息的取回各带一个有名字的超时；超时后如实标"这次没带上"，告诉用户，不静默省略 |
| 流式增量不丢不乱 | 增量带序号；前端收到乱序或缺号时断言失败并请求补发 |

**提示词。**

```
任务：降低首字延迟。依据 docs/execution-manual.md 的 M13。
1. 先做测量，不改产品逻辑：在基准里加一项"首字延迟分解"，量出从发送到网关收到
   请求之间每一段的耗时（读历史、取记忆、组装提示词、建连接等）。回报这张分解表。
2. 按分解表从最大的一段开始，照 M13 逐条改。每条一次提交，提交说明里写改前和
   改后的数字。数字没有变好的改动撤回。
3. 前端：流式时每一帧最多更新一次界面。
目标：挂一个记忆宫殿、绑一个工作区时，发送到网关收到请求不超过 150 毫秒。
不许用缓存一个可能过期的值来换速度，除非同时写清楚它什么时候失效。
不许为了速度跳过任何安全检查。
```

---

## 卡 3.5 编程工具、提示词升级与模型配置

> 规划方修订 2026-12-01：U17、U18、U19、U22 — 新增这张卡，把 R13 核心代码工具、R14（含提前落地的 M8 v2 核心提示词、T3 Code 启发式辅助模型路由与推理配置）以及 R16 轻量生命周期钩子核心提前到卡 4（R2 并行工作树）与卡 5.5（R3/R4/R10）之前，让模型先具备检索/局部编辑、决策完备规划模式、编译器诊断钩子与辅助模型路由能力。

**规划。** 落地 `R13`（`workspace_glob`、`workspace_grep`、`workspace_edit_file`，明确暂缓内置常驻 LSP）、`R14`（L1 协议 v2、三阶段决策完备 `[PLAN MODE]`、`submit_plan`/`update_plan_step` ↔ `WorkflowState` 闭环、`approve_workflow_plan` 硬检查点门禁、`PromptCompileInput` 单次编译与 `TokenBudget`/`remember` 收口、`ReasoningEffort` 枚举与 OpenAI/Claude 线协议映射、辅助模型路由与单一 `ModelClient::stream_turn`、`text_gen.rs` 增强/压缩管线、SQLite 迁移 `v011_model_routing_plan_hooks.rs` 与设置/输入框 UI）以及 `R16` 核心生命周期钩子（`pre_tool`/`post_edit`/`post_turn` + `.noexp/hooks.json` SHA-256 `AskGate` 信任确认 + R1 沙箱与 M3 守卫）。严格遵守 `AGENTS.md`"不为将来写代码"：R2/R10/R15/异步标题的 `kernel` 符号、`v012` 迁移与 `text_gen.rs` 模板分别留在卡 4 / 5.5 / 6 随其生产调用者新增。逻辑：手册 M5、M8、M19、M20、M21。不做：角色模板 v2 JSON 与 Verifier 严格 JSON（卡 4）、`pre_commit` 钩子与 R10/R15（卡 5.5）、异步会话标题精炼与 M5 三种模式全面切换（卡 6）。做完的标准：基准 `R13a/R13b/R13c`、`R14a/R14b`、`R16a` 与 `R16b（post_edit/pre_tool）` 全部通过，`crates/kernel/src/*.rs <= 1,500` 行且 `ts-rs` 零 `bigint`，所有新增模块单文件 `<= 1,000` 行。

**必须成立的事。**

| 假设 | 守住的办法 |
|---|---|
| 代码检索不泄露敏感路径且不绕过先读后改 | `workspace_glob`/`workspace_grep` 全部候选路径过 `resolve_sandboxed_path` + `check_sensitive_path`（拦截 `.env*`/`.ssh`/路径穿越 `GRD-030`/`GRD-031`），不派生子进程，且不向 `RunGroundingLedger` 写已读 |
| 局部编辑先读后改且拒绝歧义匹配 | `workspace_edit_file` 无条件执行 `check_read_before_edit`（`GRD-040`）；0 匹配报 `WKS-020`，非 `replace_all` 多匹配报 `WKS-021`；原子写入并更新 `RunGroundingLedger` |
| 规划模式不注册写工具、批准必须过硬检查点 | `PermissionMode::Plan` 下工具注册表不含 `workspace_write_file`/`workspace_edit_file`；`submit_plan` 写 `WorkflowState(AwaitingApproval)` 并结束本轮；`approve_workflow_plan` 在 git 仓库下存档点失败直接返回 `Err`，绝不升级模式 |
| 单次编译与不可信项目上下文预算准确 | `compile_prompt_with_segments` 经 `PromptCompileInput` 单次编译；`escape_untrusted_boundary` 中和全部 `<untrusted_` / `</untrusted_` 标签；`project_context` 仅以 `role: "user"` 发送、计入 `TokenBudget`，且接入 M3 `remember` 不可信重合检查 |
| 模型调用只有唯一入口、不跨 crate 依赖、辅助任务不走推理链 | 删除 `crates/net/src/enhancer.rs` 重复 HTTP 客户端与重复 `is_loopback_gateway_url` 并移除 `ModelClient::enhance_prompt`（`crates/net` 不依赖 `crates/core`）；`compiler.rs:486-527`（`enhance_prompt_via_gateway`）与 `compactor.rs` 统一经 `resolve_auxiliary_model` + `ModelClient::stream_turn` 调用，固定 `enable_thinking = false`、`reasoning_effort = Default`；`text_gen.rs` JSON 解码失败显式报错，绝不返回占位字符串 |
| OpenAI 400 降级不静默且不超首字上限 | `stream_openai` 遇到不支持 `reasoning_effort` 的 HTTP 400 时仅去该字段重试一次，记 `NET-014` 警告并告知用户，总耗时仍受 `first_byte_deadline`（B9 `<= 70s`）约束 |
| 仓库钩子未确认不执行、改动即失效、全程在沙箱内 | `.noexp/hooks.json` 未经 `AskGate` 批准前拒绝执行，文件 SHA-256 变化立即重新确认；每条钩子必过 R1 `spawn_sandboxed` + M3 固定底线/用户拒绝规则 + `NOEXP_HOOK_ACTIVE=1` + 超时 `<= 60s` + 每事件 `<= 3` 条 + 取消 `< 1s` |
| 体量、分层与"不为将来写代码"守住硬门禁 | `crates/kernel/src/*.rs <= 1,500` 行且 `ts-rs` 绑定零 `bigint`；所有新增公开项在同一次提交内均有产品调用者（通过卡 2 死公开项门禁）；不在 `runner.rs`/`sub_run.rs`/`compiler.rs`/`workspace_sandbox.rs` 追加大段逻辑，新功能建独立子模块且单文件 `<= 1,000` 行、遵守 `CORE_LAYER_ORDER` |

**提示词。**

```
任务：编程工作区核心工具、提示词 v2 升级、辅助模型路由与推理配置、轻量生命周期钩子核心。
依据 docs/execution-manual.md 的 M5、M8、M19、M20、M21。
所有新增实现放到独立子模块，不要撑爆接近 1,000 行上限的 runner.rs / sub_run.rs / compiler.rs / workspace_sandbox.rs；
严格遵守"不为将来写代码"（每个新增公开项在同一次提交里必须有生产代码调用者）。
逐项做，每项一次提交：
1. R13 本地代码检索与局部编辑工具（手册 M19）：
   - 新建 crates/core/src/tools/workspace_search.rs（workspace_glob、workspace_grep，纯 Rust 实现，
     遵守 .gitignore、跳过 .git/.worktrees/二进制/>5MiB、过 resolve_sandboxed_path + check_sensitive_path、
     只读无锁、不记入 RunGroundingLedger）和 crates/core/src/tools/workspace_edit.rs
     （workspace_edit_file，强制 check_read_before_edit GRD-040、拒绝空/无变化/0 匹配 WKS-020/
     非 replace_all 多匹配 WKS-021、原子写并记入 RunGroundingLedger）。
   - 更新 workspace_hooks.rs、tools/spec.rs 与 grounding_gate.rs:249,439；按 M19 明确暂缓内置 LSP 守护进程。
   - 在 bench/ 加入 R13a/R13b/R13c 检查并通过。
2. R14 提示词 v2 与规划闭环（手册 M5、M8、M20 第 1–2 节）：
   - 新增 crates/core/src/prompt/templates/l1_protocol_v2.md（严格使用 M8 文本，含 {{MODE}}、
     单行脱敏 {{RUNTIME_INFO}}、完整 <untrusted_*> 标签清单、工作区检索与局部编辑纪律）并将
     L1_PROTOCOL_VERSION 升至 "v2"；仅 mode == Plan 时追加 M8 三阶段决策完备 [PLAN MODE]。
   - 新建 crates/core/src/tools/plan_tools.rs 实现 submit_plan（仅 Plan 模式注册，写入 WorkflowState
     为 AwaitingApproval 并返回 ToolExecOutcome::PlanSubmitted 结束本轮）与 update_plan_step
     （仅 Execute/Verify 注册，完成需非空证据）。
   - Plan 模式下 workspace_hooks.rs 不向模型注册 workspace_write_file / workspace_edit_file；
     Execute/Verify 阶段将 [ACTIVE APPROVED PLAN] 注入 L3；approve_workflow_plan 在 git 仓库下
     存档点失败时直接返回 Err（绝不升级模式）。
   - 将 compile_prompt_with_segments 收口为 PromptCompileInput 单次编译，确认 templates.rs
     escape_untrusted_boundary 中和全部 <untrusted_ / </untrusted_ 标签（覆盖
     <untrusted_project_context>、<untrusted_element>、<untrusted_diff>、<untrusted_history>、
     <untrusted_draft>、<untrusted_user_message>），确保 project_context 仅以 role: "user" 出现、
     计入 TokenBudget，并接入 M3 remember 不可信重合检查；加入基准项 R14a。
3. R14 辅助模型路由、推理强度与配置体系（手册 M8、M20 第 3–5 节）：
   - 在 crates/kernel 按 M20 分卡账本仅新增本卡有真实生产调用者的符号：ReasoningEffort、
     GlobalConfig/Conversation/ModelSpec/WorkflowPlanStep/WorkflowState 扩展字段与
     ModelStreamRequest.reasoning_effort（并从 ModelClient 移除 enhance_prompt；断言
     crates/kernel/src/*.rs <= 1,500 行且 ts-rs 零 bigint）；新增 SQLite 迁移
     v011_model_routing_plan_hooks.rs（仅含 global_config/conversations/workflow_states/
     hook_approvals，不含未来 fanout 表）并更新 store。
   - 在 crates/net/src/sse.rs 与 catalog.rs 实现 ReasoningEffort 线协议映射（stream_openai 传
     reasoning_effort，遇 400 未知字段仅降级重试一次并记 NET-014 警告、受 first_byte_deadline 约束；
     stream_claude 映射 thinking.budget_tokens 与 max_tokens）。
   - 删除 crates/net/src/enhancer.rs 中重复的 HTTP 客户端与重复 is_loopback_gateway_url（crates/net
     不依赖 crates/core）；新建 crates/core/src/prompt/text_gen.rs，本卡先落地 resolve_auxiliary_model
     （AuxTaskKind::{PromptEnhance, ContextCompaction}）、extract_json_object 与 build_enhance_prompt
     （输入经 wrap_untrusted_block 包在 <untrusted_draft> 内，失败显式报错），并将
     crates/core/src/prompt/compiler.rs:486-527（enhance_prompt_via_gateway）与 compactor.rs
     统一迁移至 resolve_auxiliary_model + ModelClient::stream_turn（Commit/Branch/Title 模板与枚举
     分别在卡 5.5 与卡 6 随其生产调用者新增）。
   - 前端 SettingsDrawer 与输入框 Composer 增加辅助模型、提交说明模型、推理强度与提交风格配置
     （3 种语言同时加，features 零跨引用）；加入基准项 R14b（验证增强/压缩路由与 OpenAI/Claude
     ReasoningEffort 线协议映射）。
4. R16 轻量生命周期钩子核心（手册 M21）：
   - 在 crates/kernel 新增 WorkspaceHookSummary 与 Command::{ListWorkspaceHooks, ApproveWorkspaceHooks}
     （随本项生产调用者同步落地，断言 kernel <= 1,500 行）；新建 crates/core/src/run/hooks.rs
     实现 pre_tool、post_edit（挂载在 workspace_edit_file / workspace_write_file 后以
     <untrusted_tool_output kind="hook"> 回传编译器诊断，替代常驻 LSP）、post_turn。
   - 区分用户全局 <data_dir>/hooks.json 与不可信仓库 .noexp/hooks.json（首次经 AskGate 展示命令与
     SHA-256 确认并落库 hook_approvals，文件改动即失效重问）；每条钩子强制过 R1 spawn_sandboxed +
     M3 固定底线/用户拒绝规则 + NOEXP_HOOK_ACTIVE=1 防递归 + 超时 <= 60s + 每事件 <= 3 条 +
     < 1s 取消 + run_trace 记录；加入基准项 R16a 与 R16b（post_edit/pre_tool 部分）。
验收：R13a/R13b/R13c、R14a/R14b、R16a/R16b（核心）全部通过；桌面与浏览器形态亲手验证设置保存、
规划模式 submit_plan 审批（含存档点失败阻断）、局部编辑与 post_edit 诊断回传。
```

---

## 卡 4 ego lite 与并行

**规划。** 空间跨回复保留；每个子运行一个页面；锁按页面与工作树；等待确认时释放锁；R2 每个子运行一棵工作树（卡 4 阶段先复用仓库现有的 Round-3 `create_checkpoint`，卡 5.5 落地 R3 后自动切至新引用布局）；R8 点选元素；R11 后台命令唤醒；R12 端口转发与重连；以及 M8 角色模板 v2 JSON 与审核员严格 JSON（删 `PASS` 前缀兜底、按矩阵开放 `glob`/`grep`/`edit_file`）。逻辑：手册 M8、M14、M18 的 R2、R8、R11、R12。做完的标准：三个子 agent 同时浏览三个网站，网关上看到三路请求时间重叠；审核员非 JSON 输出必判未通过。

**必须成立的事。**

| 假设 | 守住的办法 |
|---|---|
| 一个页面同一时间只有一个持有者 | 页面句柄不可复制；锁的守卫对象离开作用域时释放 |
| 等待用户时不持有资源锁 | 进入 Ask 关口的函数入口断言当前运行持有的资源锁数量为零 |
| 子运行只写自己的工作树 | 子运行的 `workspace_root` 就是它的工作树；写工具解析路径后断言在它之内（沙箱是第二道） |
| 工作树、页面、后台命令都有主 | 每个资源记着创建它的运行编号；运行结束时断言它名下的资源数为零，不为零就清理并记一条缺陷日志 |
| 子运行崩溃不拖垮同批 | 子运行的结果是 `Result`，汇总处写全成功和失败两种，不用 `expect` |
| 合并冲突不被吞掉 | 合回的返回值是枚举：已合并、有冲突（附文件列表）、失败。没有默认分支 |
| 重连期间不假装成功 | 连接状态是枚举；"重连中"时工具返回明确的错误 |
| 委派与审核只认严格 JSON、角色工具按矩阵受限 | `delegate_runner.rs` 无 `starts_with("PASS")` 兜底，非 JSON 判未通过并写原文进 `run_trace`（基准 `R14c`）；`verifier`/`researcher` 等只读角色无法调用 `workspace_edit_file`/`workspace_write_file` |

**提示词。**

```
任务：让多个 agent 真的并行，适配 ego lite，并切至 M8 角色模板 v2 JSON 与审核员严格 JSON。
依据 docs/execution-manual.md 的 M8、M14，以及 M18 里的 R2、R8、R11、R12。
先读 ego lite 的官方说明，确认空间、页面、交还控制权的用法与 M14 一致；不一致以
官方说明为准并在回报里写明。
逐项做，每项一次提交：
1. 浏览空间记在对话上，跨回复保留；关闭只在 M14 列出的几种情况下发生。
2. 每个并行的子运行拿自己的页面；锁从"整个对话一把"改成按页面。
3. R2：需要写的子运行各有一棵 git 工作树（在 crates/kernel WorkspaceHost 新增 remove_worktree /
   merge_worktree_branch，随本项生产调用者落地）；父运行未提交改动先复用仓库现有的 Round-3
   create_checkpoint 存档点（卡 5.5 落地 R3 统一引用布局后再切换）；结束后合回，冲突如实交回父运行。
4. 等待用户回答期间释放资源锁，回答后重新获取。
5. R11：后台命令，结束或匹配到正则时经 inject 入口唤醒 agent。
6. R12：经已有的 OpenSSH 主连接做端口转发；断线自动重连并恢复转发。
7. R8：先验证 ego lite 能否在页面里执行脚本并取回结果。能就照 M18 做；
   不能就停下，在回报里写明，不做替代实现。
8. M8 角色模板 v2 JSON 与审核员严格 JSON（手册 M8）：8 个内建角色切至 v2 统一 JSON 模板，
   删除 crates/core/src/orchestrate/delegate_runner.rs:137-138 的 starts_with("PASS") 兜底分支
   （解析失败按未通过处理并把原文记入 run_trace）；按 M8 工作区工具角色权限矩阵更新
   workspace_hooks.rs / delegate.rs / specialist_roles.rs（全部 8 角色允许 glob/grep/read，
   仅 builder/software_engineer/general 允许 edit_file/write_file）；加入基准项 R14c。
对真实的 ego lite 程序写契约测试。ego lite 没有独立的配置目录，空间按 profile 共享 cookie 和缓存，
所以契约测试只用专用 profile noexp-contract：第 0 步按 ego lite 自带说明（ego-browser skill）新建它，
用环境变量 NOEXP_EGO_CONTRACT_PROFILE 指向，标识写进回报。契约测试只在其中打开本机测试站点，结束时
关闭自己的空间；不读、不改、不删主人日常 profile 的任何数据。建不了时，契约测试和基准 J4 记为未测，
写明原因和主人手动创建的步骤，不用替身。pnpm test 和默认的基准运行不碰 ego lite。
SSH 的测试对本机的 sshd 或容器，不连用户配置里的主机。两者都起不来时 SSH 各项记为未测，不阻塞这张卡。
验收：基准里三个子运行各浏览一个本地测试站点，网关记录的三路请求时间有重叠；
两个子运行同时改同一个文件互不覆盖；R14c 验证通过。
```

> 规划方修订 2026-12-01：U10 — "独立的浏览器配置目录"改为"专用的 ego lite profile noexp-contract，执行方在第 0 步新建"（主人决定）（ego lite v2.2.1 的说明：空间创建时选 profile，同一 profile 的 cookie 和缓存与用户自己的标签页共用）。N1、N2、U12 — SSH 相关暂缓，起不来记未测，不阻塞。U16、U19 — 明确 R2 在卡 4 复用现有 Round-3 `create_checkpoint`；新增第 8 项 M8 角色模板 v2 JSON 与审核员严格 JSON（`R14c`）。

---

## 卡 5 插件

**规划。** 惰性拉起与常驻、请求复用、去掉每次调用的校验开销、协议补全。逻辑：手册 M15。若用户确需 IDE 级 LSP 符号跳转/诊断，可通过本卡的 MCP 插件机制接入外部 MCP LSP 插件，不在 noexp 内置常驻 LSP 进程（手册 M19，U18）。做完的标准：重启应用后插件可直接调用；两个 agent 同时调同一个插件互不等待；取消 1 秒内生效。

**必须成立的事。**

| 假设 | 守住的办法 |
|---|---|
| 每个请求恰好得到一个应答 | 请求按编号登记；收到没有登记的编号、或同一编号第二次应答时，记缺陷日志并停用该插件 |
| 插件的输出是外部输入 | 每条消息在入口解析成类型；解析失败算这一次调用失败，不崩主进程 |
| 插件死了不影响应用 | 进程退出时，所有等着它的请求立刻以明确的错误结束，不等超时 |
| 入口文件被换过要被发现 | 启动插件时校验登记时的摘要；不符就停用并告诉用户 |

**提示词。**

```
任务：插件架构。依据 docs/execution-manual.md 的 M15。
逐项做，每项一次提交：
1. 插件在第一次被调用时拉起，之后常驻；应用重启后不需要用户重新启用。
2. 一个插件进程同时处理多个请求，按请求编号对应应答；去掉"每个插件一把大锁"。
3. 去掉每次调用都重复做的校验，改成启动时做一次。
4. 协议补全：取消、超时、进度。取消在 1 秒内生效。
插件的每一条输出都当作外部输入解析。
用仓库里的示例插件做真实进程的测试：正常调用、并发调用、调用中杀掉进程、
替换入口文件。不用进程替身。
```

---

## 卡 5.5 改动审查与并行对比

> 规划方修订 2026-12-01：U19、U21、U22 — R10 显式接入卡 3.5 的 `commit_model`/`text_gen.rs` 结构化 JSON 模板与 R16 `pre_commit` 钩子；新增第 4 项 `R15` 并行对比（Prompt Fanout，复用 R2 工作树 + R3 存档点 + R4 审查面板）。

**规划。** R3 每轮存档点、R4 审查面板、R10 一键提交（接入 `commit_model`/`text_gen.rs` 与 `R16` `pre_commit` 钩子）、以及 R15 并行对比（Prompt Fanout），四项一起做。逻辑：手册 M8、M18、M20、M21。做完的标准：退回后文件逐字节一致，用户的分支和暂存区未变；基准 `R10a`、`R16b（pre_commit）`、`R15a` 全部通过；并行对比 2–3 个模型改同一文件互不干扰且丢弃后零残留工作树与分支；累计 `crates/kernel/src/*.rs <= 1,500` 行且 `ts-rs` 零 `bigint`。

**必须成立的事。**

| 假设 | 守住的办法 |
|---|---|
| 存档点不动用户的分支和暂存区 | 做存档点前后各记一次 HEAD 和索引的摘要，断言相同 |
| 退回可以再退回 | 退回之前先做一个存档点；这一步失败则不执行退回 |
| 审查面板显示的就是磁盘上的改动 | diff 由后端从 git 算出，前端只渲染；前端不自己拼 diff |
| 提交的就是用户勾选的 | 提交后比对提交里的文件列表与勾选的列表，不同则报错并告诉用户 |
| 提交说明严格 JSON 且提交前必过 `pre_commit` 钩子 | R10 经 `resolve_auxiliary_model` + `text_gen.rs` 生成 `{ subject, body }`（diff 包在 `<untrusted_diff>`、分支请求包在 `<untrusted_user_message>`，失败显式报错不放占位，基准 `R10a`）；`git commit` 前触发 R16 `pre_commit`（R1 沙箱 + M3 守卫），非零退出阻止提交（基准 `R16b`） |
| 推送每次都问 | 推送只有一个入口，入口内调用 Ask 关口；没有"记住我的选择" |
| 并行对比工作树隔离、合并冲突不覆写、丢弃零残留 | R15 各分支工作树经 R1 沙箱互不可见；合并前先建 R3 安全存档点，返回显式枚举 `Merged \| Conflict { files } \| Failed` 不自动解冲突；`MergeFanoutBranch` / `DiscardFanout` 完成后断言残留 fanout 工作树与分支数为零（基准 `R15a`） |
| kernel 累计体量不超线且无死公开项 | 新增 DTO/Command/WorkspaceHost 端口均在本项落地生产调用者；累计 `crates/kernel/src/*.rs <= 1,500` 行且 `ts-rs` 绑定零 `bigint` |

**提示词。**

```
任务：改动审查闭环与多模型并行对比。依据 docs/execution-manual.md 的 M8、M18（R3、R4、R10）、M20、M21（R15、R16 pre_commit）。
仓库里已有存档点的实现，先读它，在它上面改，不另写一套。
逐项做，每项一次提交：
1. R3：每一轮开始前自动做存档点，用临时索引文件，不改 HEAD、不改用户的索引；按 M18 U13 迁移
   现有 refs/noexp-checkpoints/<id> 至 refs/noexp/checkpoints/<对话>/<轮次>/<存档点编号>。
   提供"这一轮的改动"和"退回到这一轮之前"。
2. R4：审查面板。后端给结构化的 diff；用户写的行内批注合成一条用户消息，
   走正常的发送入口。面板按 M17 可以和对话左右对调。
3. R10：一键提交。按 M20 分卡账本在 crates/kernel 新增 CommitMessageDraft、
   Command::{GenerateCommitMessage, CommitWorkspaceChanges, PushWorkspaceBranch, GenerateBranchName}、
   WorkspaceHost::{git_commit, git_push}，并在 crates/core/src/prompt/text_gen.rs 新增
   AuxTaskKind::{CommitMessage, BranchName} 与 build_commit_message_prompt（<untrusted_diff>）/
   build_branch_name_prompt（<untrusted_user_message>）。提交说明经 resolve_auxiliary_model（优先
   commit_model）走唯一 ModelClient::stream_turn 生成严格 JSON { subject, body }（风格受 commit_style
   控制；解析或网络失败显式报错让用户自己写，绝不放占位说明）。用户可改说明并勾选文件；执行
   git commit 前触发 R16 pre_commit 生命周期钩子（受 R1 沙箱与 M3 守卫约束，非零退出阻止提交）。
   推送是另一个入口，每次都问。不提供打 tag。加入基准项 R10a 与 R16b（pre_commit）。
4. R15 并行对比（Prompt Fanout，手册 M21）：按 M20 分卡账本在 crates/kernel 新增 FanoutBranchSummary、
   FanoutSessionView、Command::{StartPromptFanout, GetFanoutSession, MergeFanoutBranch, DiscardFanout}
   （断言累计 crates/kernel/src/*.rs <= 1,500 行且 ts-rs 零 bigint），新增 SQLite 迁移
   v012_prompt_fanout.rs（fanout_sessions、fanout_branches）并接入 R5 启动崩溃恢复；在
   crates/core/src/orchestrate/fanout.rs 实现 2..=4 个目标模型的并行独立工作树对比，100% 复用卡 4
   R2 create_worktree 与本卡 R3 基础/合并前存档点；在 R4 审查面板顶部新增候选切换栏（回复、校验状态、
   token/耗时、结构化 diff）；支持择优合并（Merged | Conflict { files } | Failed，绝不自动覆写冲突）
   与整批丢弃（100% 清理工作树与分支）；加入基准必过项 R15a。
界面文案三种语言同时加。新的前端 feature 不引用别的 feature。
测试用临时目录里真实的 git 仓库，覆盖：有未跟踪文件、有已暂存的改动、
空仓库、不是 git 仓库（这种情况下如实告诉用户不可用）、以及 diff 注释内含注入指令不改 JSON 输出。
```

---

## 卡 6 @ 职位、三种模式、面板对调

> 规划方修订 2026-12-01：U8、U17、U19 — 第 1 项含固定底线从"拒绝"改为按 M5"问"；M8 核心提示词 v2 与角色 JSON 已分别在卡 3.5 与卡 4 落地，本卡不再重复重写，新增第 7 项异步会话标题精炼（复用卡 3.5 `text_gen.rs`）。

**规划。** 方案 6.1、6.2、6.6；M5 三种模式（含 U8 固定底线改"问"）；R9 `SKILL.md` 统一；M6 `@职位`（复用卡 4 角色模板 v2 严格 JSON）；R6 运行中输入；R7 用量显示；M17 面板对调；以及基于卡 3.5 `text_gen.rs` 的异步会话标题精炼（`{ title, needsRefinement }`）。逻辑：手册 M5、M6、M8（标题模板）、M17、M18、M20。做完的标准：见方案第 8 节对应步骤和 6.7。

**必须成立的事。**

| 假设 | 守住的办法 |
|---|---|
| 模式只有三种，判定只有一处 | 模式是枚举；"问不问"由一个函数按 M5 的表决定，表里每一格都有测试 |
| 规划模式不产生写入 | 规划模式下写/编辑类工具不进注册表（卡 3.5 已落，保持断言）；沙箱为只读是第二道 |
| `@职位` 委派回复保持严格结构化 | 复用卡 4 M8 角色 v2 JSON 解析；解析失败算这次委派失败并如实报告，不把原文当成功结果 |
| 技能正文按需加载 | 组装提示词时断言里面只有技能的名称和说明 |
| 队列里的消息不丢、不重发 | 队列在后端落库；每条消息有编号，发出后标记，启动时断言没有"已发出但没有对应运行"的消息 |
| 用量数字来自网关 | 字段类型是可空的；空时界面显示"未知"，代码里没有估算的分支 |
| 布局数据损坏不影响使用 | 读本机布局时解析成类型；失败就用默认布局并记日志 |
| 异步标题精炼不阻塞首字且不含推理轨迹 | 首轮保持即时本地标题；异步调用 `resolve_auxiliary_model` + `text_gen.rs` 生成 `{ title, needsRefinement }`，上下文剔除 `system`/`reasoning` 并拒绝字面量 `"title"` 占位符（基准 `R14d`） |

**提示词。**

```
任务：@ 职位、三种模式、面板对调，以及运行中输入、用量显示、技能统一与异步标题精炼。
依据 docs/execution-manual.md 的 M5、M6、M8（标题模板）、M17、M20，以及 M18 里的 R6、R7、R9。
（M8 核心提示词 v2 与角色 JSON 已分别在卡 3.5 与卡 4 落地，直接复用，不要重写。）
逐项做，每项一次提交：
1. 三种模式（规划、协作、YOLO）。原来的"自动"并入 YOLO。判定只在一个函数里，
   M5 的表每一格一条测试。固定底线按 M5：规划拒绝，协作和 YOLO 问（现在代码是拒绝，这里改过来）。
2. R9：技能与职位卡统一成一种格式（SKILL.md），一份加载代码；提示词里只放名称和说明。
3. @ 职位：输入 @ 出菜单，职位和技能分两组；@ 职位即委派，回复复用卡 4 的 M8 严格 JSON 解析。
4. R6：运行中发送默认进队列；可选立即插话，走 inject 入口（卡 4 已建）。
5. R7：每次模型调用后发用量事件；界面显示占用条。网关没给就显示"未知"。
6. 面板对调（M17）：按钮、拖动、快捷键三种入口；布局存本机；窄屏退成一栏。
7. 异步会话标题精炼（手册 M8、M20）：在 crates/core/src/prompt/text_gen.rs 新增
   AuxTaskKind::ConversationTitle 与 build_conversation_title_prompt / format_title_context；
   首轮保留即时本地 derive_conversation_title（0ms 延迟），首轮结束后异步经 resolve_auxiliary_model
   生成严格 JSON { title, needsRefinement }（上下文 <= 8K、剔除 system 与 reasoning 轨迹、拒绝字面量
   "title"），成功更新标题，失败只记日志不打断用户；加入基准项 R14d。
界面文案三种语言同时加，用词查 docs/glossary.md。
亲手验证时桌面和浏览器两种形态都要走，并在 1280 像素宽度下看顶栏是否拥挤。
```

---

## 卡 7 之后

电脑操作、远程控制、团队协作。卡 0 到卡 6 全部经规划方审过之后再写这三张卡，届时依据手册 M7、M9、M10。现在不发给执行方。

</details>
