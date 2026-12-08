# 问题台账

<a id="multi-provider-deepseek-01"></a>

### MULTI-PROVIDER-DEEPSEEK-01：多模型供应商并行支持与三视角对抗审查缺陷闭环

落地计划 04（内置 DeepSeek 与自定义 OpenAI 兼容供应商并行引擎），并在三视角对抗审查（`brain/plans/04-multi-provider-deepseek/adversarial-review-verdict.md`）后闭环修复全部高/中危边界缺陷：
- **流式工具参数增量拼接**：移除 `chat_completions.rs` 中会误丢独立 `"{"` 分片的 `merge_fragment`，改为直接增量拼接，并补齐 `streaming_tool_call_arguments_preserve_standalone_open_brace_and_nested_json` 属性测试。
- **纯外置源配置保存与凭据生命周期**：`validate_provider_origins` 预占 `GATEWAY_ORIGIN`（`CFG-012`）；`SqliteStore::save_config` 停止把 `auxiliary_model`/`commit_model` 硬写回 `gpt-6.1-terra`、在删源或改址时清理 `.noexp_secret` 孤儿槽位并失效旧目录缓存，`adopt_provider_default_model` 同步更新初始空会话（`pure_external_provider_repeated_saves_never_deadlock_and_purge_orphan_slots` 验证通过）。
- **停用开关、热路径缓存与协议隔离**：`attach_provider_keys`、`resolve_provider_credentials`（`CFG-019`）、`test_gateway_connection`（`CFG-018`）、`build_profile_models` 与 `HttpModelClient::model_spec`（`NET-102`）全链路拦截已禁用供应商；`CatalogSwrCache::provider_directory` 接入内存与 SQLite SWR 缓存消除热路径同步 `/models` 阻塞；非 DeepSeek 严格 OpenAI 兼容源在无推理工具回合不再注入空 `reasoning_content`。
- **公测前真实联调与全量回归 6 项闭环**：`runner::proxy_binding` 同时放行规范 ID 与去前缀上游 ID 并补 `prop_proxy_binding_always_allows_both_canonical_and_upstream_model_id`；`compaction::prepare_compaction_config` 在压缩外置源会话时清除克隆配置上的 NOEXP 密钥并补 32-case `proptest`；`SettingsDrawer`/`ProvidersSection` 对旧版无 `providers` 配置补空数组防护；`SqliteStore::clear_model_catalog_cache` 仅置空 `spec_json = NULL` 使失败同步保留 `model_directory` 上次有效记录；`projector::enrich_assistant_entry` 保留助手 `noexpMeta.attachments` 彻底根治 `gpt-image-2` 生图附件被 `finalize_turn_projection` 覆写丢失并补 `prop_assistant_attachments_survive_finalize_and_jsonl_rebuild`；`net::support::normalize_support_request_id` 与 UTF-16 截断/邮箱校验对齐生产 `/api/v1/support/requests` 严格 `UUIDv4` 契约并补 `prop_support_request_id_and_email_always_satisfy_zod_contract`；`release.yml` 将 `linux/arm64` 切换为 `ubuntu-22.04-arm` 并在 Linux 构建注入 `PATCHELF` 边车字节保护包装器（覆盖 `/usr/local/bin/patchelf` 与 `$PATCHELF`）阻止 `linuxdeploy` 改写 `pi/package/*` rpath，既根治 `linux/arm64` `0x10000` ELF 段对齐损坏崩溃，又保持 Linux AppImage 内 `pi` 的 ADR-018 `binarySha256` 逐字节一致；`stage-release.mjs` 与 `update-manifest.mjs` 统一将全平台发布包按 `noexp-<os>-<arch>-<version>` 重命名后重签，移除 Release 冗余 `.sig` 与 `.app.zip` 干扰文件，并精简 `README.md` 与公开发布页说明。
- **前端收敛与真实端到端验收**：在 `src/core/models.ts` 统一 `groupModelsByProvider`/`formatProviderLabel`，`handleSaveConfig` 等待目录同步后刷新配置再派发待发消息；新增 `tests/providers-and-webpage-e2e-real.test.mjs` 验证多供应商设置、分组面板与真实 `pi` 创建网页并自动渲染 `/__preview_sandbox` 闭环。

<a id="p8-event-meta"></a>

### P8-EVENT-META：新增运行事件必须显式决定序列归属

Phase 8B 的 `RunEvent::run_meta` 用通配分支处理非运行事件，新增事件可能未经审查就失去 `run_id` / `seq`。改为逐一列出全部非运行事件，现有事件行为不变。

验证直接编译生产模块：临时加入 `AuditUnclassified(RunDeltaPayload)` 时，原实现错误地编译通过；修复后同一变异以 `E0004` 失败。移除变异后，`cargo test -p kernel --lib events::formal_tests --locked` 的两项穷举检查通过。日志位于 `bench/results/overhaul/p8-meta-{mutation-before,mutation-after,tests}.log`。这是编译期约束，无新增界面或外部操作；整合门禁另记于 `overhaul-execution.md`。

## 本轮追踪索引

本轮按现行范围登记 16 个需求编号（ACCT-01、GC-01、GC-02 为 2026-12-02 新增），覆盖用户附件 A–E、关联侧聊和最终交付。下表把已有问题编号对应到需求，以便找到复现与修补记录。每个需求的开发余项、验收余项和实证仅在同一张交付表维护。[当前范围](repair-plan.md#current-scope) · [实现契约](repair-plan.md#current-contract) · [验收口径](integration-progress.md#current-acceptance) · [当前交付状态](integration-progress.md#current-status)

| 需求 | 对应的本轮问题或工作项 |
| --- | --- |
| GW-01 | P1-7、UI-Run-Usage，覆盖 Terra Responses 两种传输、工具续接、推理档位与用量收尾；[NC-CL-01](#nc-cl-01)（编译期网关源，[ADR-016](integration-progress.md#adr-016)）；[GWA-WS-01](#gwa-ws-01)、[GWA-ERR-01](#gwa-err-01) |
| WS-01 | B-Files-1、B-Files-2、B-Files-3、B-Workspace-Default、B-Workspace-Notice、UI-State-1、UI-Terminal-Approval |
| SSH-01 | R12 本机 OpenSSH、指纹审批、远端目录、文件与终端、断开重连和取消 |
| M7-01 | INT-M7-01 至 INT-M7-07、INT-M7-Profile |
| M9-01 | 配对限时锁定、凭据持久化、设备撤销、Host 与审批、远端操作来源 |
| M10-01 | 项目成员、对话权限、成员工作树、待审记忆、用量和可见通知补发 |
| SIDE-01 | 关联侧聊。保留父任务、固定上下文截止消息、独立草稿与流、单独停止、明确回传、关闭和重启恢复、共享工作目录及原权限 |
| GC-01 | 多 Bot 群聊：成员与多模型路由、四种发言方式（含主持人）、上下文边界、停止与四态。尚未登记具体问题，见 [ADR-015](integration-progress.md#adr-015) |
| GC-02 | 群成员独立上下文、成员宫殿、成员工具与默认主持人路由，见[契约](repair-plan.md#gc-02) |
| UX-01 | UI-Nav-1、UI-Workspace-Key、UI-Sidebar-1、UI-Audit-4、UI-Audit-10、UI-Browser-1、UI-Web-Session，以及浏览器和多 Agent 的四态 |
| MOTION-01 | UI-Audit-1、UI-Audit-7，响应式分栏、可中断动效、减弱动效和实测帧率 |
| PLAT-01 | CI-Platforms，分平台构建、安装、启动和适用流程 |
| GOV-01 | INT-BASE-01、GOV-001 至 GOV-008，覆盖单一实现、来源、迁移范围及独立复核 |
| DOC-01 | 五份工程文档（DOC-02 起）与 README 的范围、契约、验收、现状和历史索引对齐 |
| ACCT-01 | ACCT-PLAN-01、ACCT-LIVE-01、[ACCT-BAL-01](#acct-bal-01)、[STO-DOC-01](#sto-doc-01)、[EXT-OPEN-01](#ext-open-01)、[NC-CL-05-CALLBACK](#nc-cl-05-callback)、[NC-CL-06](#nc-cl-06)、[NC-CL-07/08](#nc-cl-07-08)、[NC-CL-09](#nc-cl-09)、[NC-CL-10](#nc-cl-10)，NOEXP 账户登录、设备 Key、内测额度、余额与充值 |
| GATE-01 | 完整静态检查、完整测试、非 quick strict 基准、双端真机与本地整合 |

<a id="nc-cl-10-browser-02"></a>

### NC-CL-10-BROWSER-02（GATE-01）：调试连接先释放，清理错误不再遗留测试服务

NC-CL-10 全量复跑暴露上一轮浏览器清理的不完整边界：`Browser.close` 的连接先关闭时，CDP 调用仍等 10 秒超时；`finally` 先等待浏览器的写法会在该错误后跳过 server/gateway/sshd 清理，测试进程因此一直存活。独立四文件并行也复现侧聊草稿用例无 Chrome 但仍遗留真实 server。补充进程采样同时发现另一条真实失败：5 秒关机期限到达时 Chrome 主进程与 utility 仍运行、部分 renderer 已为 zombie，不能简单把进程存在全部忽略或延长超时。

修复统一 Chromium helper：所有 CDP 调用在连接关闭时立即拒绝并移除计时器和监听器；发出 `Browser.close` 后先释放测试持有的调试连接，再等待主进程及记录的所属进程退出。仅当关机请求已发出、错误明确为连接关闭且主进程正常退出、没有强停时接受完成；显式协议拒绝、异常退出与强停继续失败。该批当时认为强停计时器不会误记已退出主进程；这一判断已被 [NC-CL-10-BROWSER-03](#nc-cl-10-browser-03) 的真实 zombie 反例推翻并修正。保留 5 秒期限，没有用重试删除目录或扩大超时掩盖问题。

新增测试公共 `cleanupResources`，逐项释放资源并汇总测试体与清理错误；所有 Chromium 调用方迁移，浏览器失败不再跳过真实后端、网关、本机 sshd 与目录释放。真实在途 `Runtime.evaluate` 回归先失败为 10 秒超时，修复后在关闭连接时拒绝；真实文件系统释放错误回归先留下 HTTP server，修复后仍报告原错误并完整释放。另以真实 `Browser.crash` 确认异常退出仍失败，并保留缓存立即删除及第二个浏览器不受影响的回归。四文件并行在调试连接释放前有 4 项强停失败，修复后 20/20 通过；随后扩展到 13 个文件的真实应用/服务/SSH/浏览器并行回归 71/71 通过、0 跳过并正常结束，另 dialog/motion-presence/LAN 组 12/12 通过。全量门禁由集成树继续执行。仅 macOS 本机 Chromium 实测，未宣称其他系统已验证。

2026-12-03 余项验收重新观察到一次间歇性清理失败：产品 `74674fe8` 完整 strict 的 S1 已全过，但仅合入 M14b 基准/测试后的一次全量 Node 为 393/394，AUTH-OPEN-01 的功能断言通过，`stop()` 在 5 秒后强停而失败。单文件 2/2、专用关闭回归 3/3、四文件并发 10/10 均通过；临时进程时序采样记录 40 次正常退出（另有 3 次测试主动崩溃），关闭回复最大 2.9ms、主进程退出最大 982.2ms，无一次触发强停。固定 official 二进制的诊断全 Node 仅 gray-badge 构建不匹配失败，不能算全量门禁。没有捕获原 AUTH 失败现场，未确定是 CDP 等待或僵尸进程误判，也未做猜测性补丁；本项保留未解决间歇性问题。临时采样已撤回、所属浏览器 PID 全部退出；所有失败和诊断日志归档于本轮证据 `browser-shutdown/`，最终标准环境复跑另记于当前验收。

<a id="nc-cl-09-lan-01"></a>

### NC-CL-09-LAN-01（UX-01、GATE-01）：普通 HTTP 局域网页面的随机 ID 不依赖安全上下文

NC-CL-09 真机验收在非 localhost 的局域网 HTTP 页面发现白屏：浏览器的 `isSecureContext=false`、`crypto.randomUUID` 不存在，`GroupMembersBar` 首次渲染预建成员行时直接调用它并抛异常。仓库另有终端和工作流各自的 ID 回退：时间戳/计数器及 `Math.random`，没有可复用的公共随机 UUID 入口。

修复：新增公共 `core/randomId.ts`，统一用普通 HTTP 仍提供的 Web Crypto `getRandomValues` 生成 16 个随机字节并设置 UUID v4 的版本与变体位；群成员、终端执行和工作流步骤三处全部迁入，删除各自的 `randomUUID` 检测及时间戳/弱随机回退。保留终端 `term-`、工作流 `step-` 与原有短后缀形态，已存 ID 不变。不修改浏览器安全策略，不把局域网地址声明为安全来源。

回归 `tests/lan-random-id.test.mjs` 在真实私网 IPv4 地址上起临时 HTTP 服务，用独立 Chromium 配置运行真实 `GroupMembersBar`（未选择对话的首次渲染路径）以及终端/工作流 ID 函数；先确认非安全上下文、`randomUUID` 缺失、`getRandomValues` 存在，再检查页面无运行异常、周围应用仍挂载，以及各 128 个新 ID 的唯一性与 UUID 形态。原实现先失败并实际捕获 `TypeError: crypto.randomUUID is not a function`；修复后通过。无私网 IPv4 或 Chromium 的环境明确跳过，不把 localhost 当作 LAN 覆盖。Windows/Linux 未执行；全量门禁与完整应用的 LAN 复验由集成树执行。

<a id="nc-cl-10-browser-01"></a>

### NC-CL-10-BROWSER-01（GATE-01）：等待隔离 Chromium 完整退出后再清理配置目录

2026-12-02 NC-CL-10 全量 Node 测试 384 项中，383 项通过；`tests/ui-status-dialog.test.mjs` 的 GOV-026 浏览器用例在 `finally` 删除临时目录时得到 `ENOTEMPTY …/chromium/Default/Cache/Cache_Data`。原断言没有报告失败。单独重跑 GOV-026 三项通过，不能据此宣称全量故障消失。共用 `startTestChromium.stop` 原先先断开 CDP，再发送 SIGTERM，仅等待 Chromium 主进程的 `close`，没有验证缓存/网络子进程已经退出；这一清理边界与观察到的目录仍被写入相符。

修复在唯一的 `tests/helpers/chromium.mjs`：复用 CDP 连接实现，先通过浏览器级连接发送 `Browser.close`，由 Chromium 协调退出；从真实 `SystemInfo.getProcessInfo` 取得本实例的进程 ID，主进程结束后继续确认这些进程均不存在，才返回给调用方删目录。重复或并发 `stop()` 返回同一个关闭 Promise。超时仍保留 SIGKILL 兜底，并明确使测试失败；拒绝正常关闭、子进程未退出也报告失败。没有增加 `rm` 重试、没有吞掉 ENOTEMPTY，也没有操作用户的浏览器配置。

回归 `tests/chromium-shutdown.test.mjs` 运行两份真实隔离 Chromium：通过本机 HTTP 实际读取 24 个 256 KiB 可缓存响应，并发调用关闭，关闭返回后立即删除该实例目录且不重试，再在另一实例执行脚本确认其仍运行。新增用例在原助手上先失败（并发关闭未共享生命周期），修复后通过。连同原 GOV-026、四项 MOTION-01 浏览器用例、HTTP session 与 preview 外部脚本用例，共 10 项通过。验证为 macOS 本机的真实隔离浏览器自动化；Linux/Windows 未执行，不能替代账户流程的桌面/Web 人工验收。全量门禁由 NC-CL-10 集成树统一重跑。

### 历史主表的统计口径

2026-11-30 主表按 T、D、S、R、U、C、A 登记 86 个问题。指标程序计算表内的编号和“已修”文字。主表里的历史证据标签沿用原文，后来新增的需求与问题单独登记。每个当前需求的状态由交付表中的证据决定。[工程统计脚本](../scripts/metrics.mjs) · [当前交付状态](integration-progress.md#current-status)

## 历史主表使用说明

- **一个编号，一条会失败的测试，一次提交。** 提交说明里写编号，例如 `fix(run): 出错路径补发终止状态 [R-01]`。
- **界面问题无法自动化时，** 用一段写明的手动复现步骤代替测试，写在提交说明里。
- **开工前先在当前代码上复核。** 这份台账基于 22:35 到 23:17 的代码。另一个写入方之后改过不少文件，其中一些可能已经修掉，也可能位置变了。
- **新发现的问题先加进这里，再修。**

原主表的“依据”保留当时的分类。

| 标记 | 含义 |
|---|---|
| 实测 | 旧标签曾同时用于实际运行和阅读源码。应查相应运行记录才能确认当时执行过什么。 |
| 审核 | Opus 审核时对照代码确认，我复核过 |
| 阅读 | Haiku 阅读员的结论，没有复核。它出过一次错 |

旧主表以“已修”标记当时处置。T-08/T-09、D-11/D-12、U-02/U-06/U-15、C-02、A-08 中关于任意网关、多模型目录、模型选择与估算窗口的历史说明，已由 GW-01 的单一 Terra Responses 契约取代。R-13 的远端取消仅能证明本地连接结束。A-11 的打包工具单独记作当期交付物，当前三平台按 PLAT-01 验收。[当前范围](repair-plan.md#current-scope)

## T 界面说假话

| 编号 | 问题 | 位置 | 依据 | 阶段 |
|---|---|---|---|---|
| T-01 | **已修。** 设置里显示写死的 15 美元余额，顶栏据此提示余额不足 | 设置、顶栏、存储默认值 | 实测 | 0 |
| T-02 | **已修。** 首次启动写入一台示例 SSH 主机 | 存储的种子数据 | 实测 | 0 |
| T-03 | **已修。** 新建 SSH 主机的表单预填假的主机、用户名、密钥路径 | SSH 抽屉 | 实测 | 0 |
| T-04 | **已修。** 浏览器面板里有面向用户的调试按钮"测试审批" | 浏览器面板、三种语言的翻译 | 实测 | 0 |
| T-05 | **已修。** 浏览器面板写死一个默认网址，输入为空时点运行会去那里 | 浏览器面板 | 实测 | 0 |
| T-06 | **已修。** 浏览器模式下执行 SSH 命令返回编造的成功结果（浏览器版后端 `src/lib/tauri.ts` 已整删，统一走 Rust 后端） | 浏览器版后端 | 实测 | 2，随删除消失 |
| T-07 | **已修。** "压缩对话"实际是按字符截断，没有调用模型；自动压缩与手动按钮都是（`crates/core/src/context/compactor.rs` 落地多级自动压缩与 `compact_conversation_with_model`，`AppContext::compact_conversation` 与 `desktop/bridge.rs` 双路接通真实模型摘要并删除旧同步字符截断入口，附 ~900k 假网关实测） | 消息树、运行器 | 实测 | 4 |
| T-08 | **已修。** 增强提示词失败时悄悄套本地模板并提示成功（彻底删除 `enhance_prompt_local` 与 `enhancer.rs` 全部 `.ok()?` 吞错，改返回带错误码的显式 `AppError` 并兼容本地回环免密网关；`Composer.tsx` 升级前后对比预览与一键撤销并移除手动思考开关） | 提示词 | 实测 | 5 |
| T-09 | **已修。** 模型的价格、上下文长度、标签靠子串猜，不标注是估算（`ModelSpec.is_estimated` 区分 curated 与动态合成模型，顶栏/模型面板/设置抽屉显式标注估算） | 模型目录 | 实测 | 3 |

## D 丢东西与误操作

| 编号 | 问题 | 位置 | 依据 | 阶段 |
|---|---|---|---|---|
| D-01 | **已修。** 输入法选词时按 Enter 被当成发送或确认，共六处输入框 | 输入框、提及菜单、重试弹窗、网址栏、SSH 命令框、模型面板 | 实测 | 0 |
| D-02 | **已修。** 发送失败后输入框里的内容和附件丢失（`handleSend` 防重入并仅在 `ipc.sendMessage` 成功后清空草稿与附件，失败完整保留） | 发送处理 | 实测 | 3 |
| D-03 | **已修。** 点快捷提示会清掉正在写的草稿（有草稿时弹出内联确认，联网发送保留草稿，未联网载入自动暂存并支持一键恢复） | 发送处理 | 实测 | 3 |
| D-04 | **已修。** 设置里未保存的修改，关闭时静默丢弃（`SettingsDrawer` 导出 `isSettingsDraftDirty`，关闭前出现未保存确认条） | 设置抽屉 | 实测 | 3 |
| D-05 | **已修。** 删除对话不可撤销（Zustand `useSidebarStore` 5 秒软删除撤销窗口 + 侧栏 Undo 横幅 + 实时 ref 延迟回调） | 侧栏、删除处理 | 实测 | 3 |
| D-06 | **已修。** 在搜索结果里删掉最后一条匹配项，会误建一个新对话（`resolvePostDeleteAction` 在搜索态删空后保持当前搜索视图不误建） | 删除处理 | 实测 | 3 |
| D-07 | **已修。** 每次回复完成，搜索结果被完整列表替换（`harness:done` 按 `searchQueryRef.current` 刷新会话列表） | 完成事件的处理 | 实测 | 3 |
| D-08 | **已修。** 增强提示词直接覆盖草稿，不可撤销（保存增强前原文并在 Composer 显示内联「撤销优化」条） | 增强处理 | 实测 | 3 |
| D-09 | **已修。** 语音听写覆盖听写期间手动输入的文字（`mergeVoiceRecognitionResults` 增量替换 interim 片段并保留手动编辑） | 输入框 | 实测 | 3 |
| D-10 | **已修。** SSH 命令框连按 Enter 会重复执行远端命令 | SSH 抽屉 | 实测 | 0 |
| D-11 | **已修。** 模型搜索框里的任意字符串按 Enter 就被永久登记（`resolvePaletteEnter` 仅选择已匹配项，自定义 ID 需显式表单确认） | 模型面板 | 实测 | 3 |
| D-12 | **已修。** 重试弹窗里按 Enter，会用半截输入当作模型名发起请求（`resolveRetryEnterModel` 优先选首条匹配项，无匹配不发送） | 重试弹窗 | 实测 | 3 |
| D-13 | **已修。** 附件读取失败没有提示，也没有大小上限（`processAttachmentFiles` 强校验 10MB/25MB/10 文件上限并内联提示失败项） | 输入框 | 实测 | 3 |
| D-14 | **已修。** 导出文件名对中文标题失效，全部同名互相覆盖（`src/ui/download.ts` 保留 Unicode/CJK 字符仅清洗非法路径符号） | 导出处理 | 实测 | 3 |
| D-15 | **已修。** 已保存的工具输出只增不减，删除对话也不清理（`v003` 迁移绑定 `conversation_id` 并在删除对话事务内级联清理） | 存储 | 实测 | 3 |
| D-16 | **已修。** 内置技能改了文案，老用户的数据库永远不更新（`v004` 迁移引入 `builtin_version`/`is_custom`，启动自动升级未修改内置技能；SEED-SKILLS-DEL-01 删除内置技能后，启动种子与升级逻辑随之删除） | 存储的种子数据 | 实测 | 3 |

## S 安全

| 编号 | 问题 | 位置 | 依据 | 阶段 |
|---|---|---|---|---|
| S-01 | **已修。** 预览的"在新标签页打开"与应用同源，生成的脚本能调用任何命令 | 预览面板 | 审核 | 0 |
| S-02 | **已修。** 内容安全策略为空 | Tauri 配置 | 审核 | 0 |
| S-03 | **已修。** 向模型开放任意脚本执行，驱动直接 `eval` | ego lite 驱动 | 审核 | 0 |
| S-04 | **已修。** 网关密钥明文存在数据库里，并原样返回前端（`crates/store/src/secrets.rs` 迁入系统钥匙串并自动清空旧明文列，无钥匙串时显式降级为 `0600` 文件并通知用户；前端仅获脱敏 `hasApiKey`/`apiKeyHint`，`test_gateway_connection` 无副作用测速并支持显式清除密钥） | 存储、配置命令 | 审核 | 3 |
| S-05 | **已修。** 开发服务器带一个不校验来源、可转发任意地址的代理（已整删 `vite.config.ts` 中 `/api/gateway-proxy`，并收紧绑定 `127.0.0.1`） | vite 配置 | 实测 | 2，随删除消失 |
| S-06 | **已修。** SSH 可在未连接的主机上执行；前端可直接把状态写成已连接（全面切换 OpenSSH `~/.ssh/config` 别名配置、Unix 按用户隔离 `/tmp/noexp-ssh-<hash8>` 防符号链接 `0700` 控制套接字与 `ssh -O check/exit` 实时探态及 Drop 清理，Windows 如实显示 `DirectAvailable`） | SSH 管理、存储 | 实测 | 4，随 OpenSSH 改造消失 |
| S-07 | **已修。** 首次连接静默信任主机密钥（恒定强制 `StrictHostKeyChecking=yes`，未知主机经 `ssh-keyscan` + `ssh-keygen -lf` 展示 SHA256 指纹并走 `AskGate(AskKind::TrustHost, RuleLayer::Fixed)` 确认后才 `0600` 写入 `known_hosts` 并重试，拒绝绝不写盘） | SSH 执行器 | 实测 | 4 |
| S-08 | **已修。** 检索资料和摘要以 system 角色注入；工具输出被写进"已确认事实"（L1 外置为版本化模板 `l1_protocol_v1.md` 附字节快照测试；L4 摘要/L5 记忆宫殿改用非 system 的 `user` 角色并包入 `<untrusted_summary>`/`<untrusted_memory>`，L7 工具输出包入 `<untrusted_tool_output>` 并转义伪造闭合标签；`compactor.rs` 禁止工具输出进入 `Confirmed Facts`；第 4 级自动沉淀仅提取纯净 `User` 原话且受污 `remember` 强制 `AskGate`） | 提示词、摘要 | 实测 | 5 |
| S-09 | **已修。** 护栏看到的是跳转之前的页面（`browser_review.rs` 在 `Navigate` 与 `Click`/`Fill` 间切分执行，先完成 `Reviewing` 复查重定向与多标签再把落地页新 URL 与完整快照交给护栏与 `AskGate`，拒绝绝不执行交互或泄露快照；`runner` 与 `dispatch.rs::execute_browser_script` 统一走 `run_guarded_browser_actions`） | 运行器、命令层 | 实测 | 5 |
| S-10 | **已修。** 带登录状态的浏览器没有读取与外泄控制（`site_policy.rs` 拦截非 HTTP/HTTPS 与本机/内网/云元数据 SSRF，`AskKind::SiteAccess` 合并首次访问站点授权并按对话持久化可撤销，跨未授权站点重定向在 `Reviewing` 暂停并隐藏快照；`BrowserPane` 贯通独立 Profile 选择） | ego lite 驱动、护栏 | 实测 | 5 |
| S-11 | **已修。** 表单填入值的前若干字符出现在事件和日志里（`guardrails.rs` 对敏感字段预览掩码 `[REDACTED]`，`summarize_actions_for_log` 在日志与轨迹中无条件剥离所有填表值） | 护栏预览 | 实测 | 3 |

## R 运行可靠性

| 编号 | 问题 | 位置 | 依据 | 阶段 |
|---|---|---|---|---|
| R-01 | **已修。** 多条出错路径不发终止状态，界面永远停在生成中 | 运行器 | 实测 | 0 |
| R-02 | **已修。** 循环超限、审批被拒时丢弃已生成的内容（`finalize.rs` + `runner.rs` 在循环超限先落盘再触发无工具收尾总结，审批拒绝与 `CatchUnwindFuture` 外层 panic 捕获均持久化已生成正文与思考） | 运行器 | 实测 | 4 |
| R-03 | **已修。** 工具执行中无法取消（浏览器与 SSH 工具全程 `tokio::select!` 监听 `cancel_rx` + 子进程 `kill_on_drop(true)`，真实 `sleep 30` 压测 `< 1s` 返回） | 运行器 | 实测 | 4 |
| R-04 | **已修。** 重试前不清掉上一次的半截输出（后端重试前发 `HarnessEvent::AttemptReset { turn, attempt }`，前端 `attemptRollback.ts` 仅回滚本轮当前尝试增量且绝不误清前序已完成轮次） | 运行器 | 实测 | 4 |
| R-05 | **已修。** 解析失败等确定性错误被当成可重试，白白重发三次（损坏 SSE JSON 归类为 `AppError::bug("NET-020/021", ...)` `retryable: false`，单次即止，流内业务错与瞬态过载分离） | 运行器 | 实测 | 4 |
| R-06 | **已修。** 重试退避只有 50 到 150 毫秒，不看服务端给的等待时间（解析 HTTP 429/503 `Retry-After` 秒数/HTTP-date，`limits.rs` 实现指数退避 + ±20% 有界抖动并遵循 `Retry-After` 下限） | 运行器 | 实测 | 4 |
| R-07 | **已修。** 模型请求没有读取超时和空闲超时（`HttpModelClient` 增加按大请求动态缩放的 60s–180s 首包超时与 90s 分块间空闲超时，附真实本地 TCP 超时单测） | 运行器 | 实测 | 4 |
| R-08 | **已修。** 审批超时后待审批项不清理（`AskGate` 移除 300s 静默超时、改用 `PendingAskGuard` RAII `Drop` 100% 清理待决项并支持同 run 合并与非固定规则 `ApproveForRun`） | 运行器 | 实测 | 4 |
| R-09 | **已修。** 验证码与登录的"交给用户"没有实现，相关函数是死代码（`EgoLiteDriver` 落地 `Idle/Agent/HandedOff/User` 状态机、`handOff()`/`takeOverTaskSpace()`、`BRW-030`/`BRW-031` 用户接管停手与防抢回；`runner.rs` 遇 `HandedOff` 代码级直接结束本轮且绝不 `finish_space`，下轮自动 `take_over_space`，正常结束统一 `finish_space`） | ego lite 驱动 | 实测 | 5 |
| R-10 | **已修。** 护栏误报：中文关键词子串匹配；只读命令里的重定向被判成写操作（拆分为固定/默认/用户三层规则 `rules.rs`，修正中文「提交记录/发布时间」误报并放行 `/dev/null` 重定向同时拦截真实写文件） | 护栏 | 实测 | 4 |
| R-11 | **已修。** 吞错误：丢弃返回的错误、用默认值顶替失败、空的异常处理（清零全仓前后端 40+ 处吞错与调试输出，补齐结构化 `tracing` 按天日志、`run_trace` 持久化与 `DiagnosticsDrawer`，并将 `pnpm check` 全部 8 项升为阻断级 `ENFORCED` 达成 0 error / 0 warning） | 消息树、驱动、存储、前端桥接层 | 实测 | 3 |
| R-12 | **已修。** 失败的回复文本被当作历史再次发给模型（浏览器版后端 `src/lib/tauri.ts` / `gateway.ts` 已整删，统一走 Rust 后端） | 浏览器版后端 | 实测 | 2，随删除消失 |
| R-13 | **已修。** 终止本地 `ssh` 不会停止远端命令，界面没有说明（SSH 取消返回 `SSH-013` 明确说明并通过对话流 `harness:phase(cancelled)` 与 `SshDrawer` 双路展示「已停止等待，远端命令可能仍在运行」） | SSH | 实测 | 4 |

## U 体验

| 编号 | 问题 | 位置 | 依据 | 阶段 |
|---|---|---|---|---|
| U-01 | **已修。** 没接网关也放行发送，然后把同一句报错显示两遍（`isGatewayConfigured` 在发 IPC 前拦截并单次引导，不触发后端双报错） | 发送处理、对话区、输入框 | 实测 | 3 |
| U-02 | **已修。** 重试必须先选模型，没有一键同模型重试（`RetryModelPopover` 拆分为一键同模型重试 + 切换模型下拉） | 重试弹窗 | 实测 | 3 |
| U-03 | **已修。** 空对话时顶栏显示上下文占用（`TopNav` 在 `!hasMessages` 时隐藏上下文胶囊） | 顶栏 | 实测 | 3 |
| U-04 | **已修。** 未连接时同一个入口出现两三处，其中一个持续闪烁（去除顶栏与空对话区 `animate-pulse` 及重复胶囊，空对话仅保留单张配置引导卡） | 顶栏、对话区空状态 | 实测 | 3 |
| U-05 | **已修。** 流式输出时同一个状态在四处显示，文案互相矛盾（收口至 `src/ui/phase.ts::getRunPhaseLabel` 单一来源，流式时仅由 `LiveAgentTrace` 展示） | 对话区、输入框 | 实测 | 3 |
| U-06 | **已修。** 设置里的"同步模型"改过地址后要点两次（`SettingsDrawer::handleSyncClick` 单次点击自动先保存再同步） | 设置抽屉 | 实测 | 3 |
| U-07 | **已修。** 每按一次新建快捷键就多一个空对话（`shouldReuseEmptyConversation` 复用当前已空同技能对话并聚焦输入框） | 新建处理 | 实测 | 3 |
| U-08 | **已修。** 快捷键提示写死 ⌘，其他平台看到的是错的（`TopNav`/`Sidebar` 统一使用 `formatShortcut` 适配平台） | 顶栏、侧栏 | 实测 | 3 |
| U-09 | **已修。** 用户自己点的"拒绝"被显示成红色报错（`isUserApprovalDecline` 识别 `GRD-001`/拒绝确认并展示为中性提示，拒绝按钮采用平静样式） | 审批处理 | 实测 | 3 |
| U-10 | **已修。** 生成出预览时强行打开右侧面板，窄屏下盖住对话（`shouldAutoOpenPreviewSplit` 在 `<1024px` 视口下不自动展开右侧栏） | 完成事件的处理 | 实测 | 3 |
| U-11 | **已修。** 报错把内部英文技术信息原样给用户（7.1 三段式 `describeAppError` + `ErrorToast` 复制诊断与「发生了什么？」直达 `DiagnosticsDrawer`） | 错误类型、错误提取 | 实测 | 3 |
| U-12 | **已修。** 多个图标按钮没有名称；对话框和抽屉不管理焦点（`Dialog`/`Drawer` 统一 `useFocusTrap` 焦点陷阱/恢复/Esc + 补齐各处图标 `aria-label`） | 基础组件、各处 | 实测 | 3 |
| U-13 | **已修。** 倍率和价格没有单位与说明（顶栏倍率 tooltip、估算 `~` 前缀及设置抽屉单位说明） | 顶栏、模型面板 | 实测 | 3 |
| U-14 | **已修。** 同一个概念多个名字（统一按方案第 3 节清理 `Prism`/`Live Studio`/`Space`/`Mute`/`Preset`/`Token Budget`，`ui-internal-terms` 升为阻断级且 0 命中） | 全部界面文案 | 实测 | 3 |
| U-15 | **已修。** 模型面板过滤后光标不归位；行内按钮的回车冒泡成"选中"（查询/过滤变更光标归零，行内 Pin/Copy/Remove 按钮阻断 Enter/Space 冒泡） | 模型面板 | 实测 | 3 |
| U-16 | **已修。** 浏览器动作运行中无法取消（`BrowserDriver::cancel_active` + `Command::CancelBrowserExec` + `BrowserPane` 运行中切换可点击停止按钮 1 秒内中断子进程，并补齐 Profile 选择器、已授权站点撤销与缺失 `ego-browser` 安装指引） | 浏览器面板 | 实测 | 5 |
| U-17 | **已修。** 深色模式下删除按钮的背景色声明写法非法，整条失效（`src/index.css` 补全 `rgba(244, 120, 124, 0.15)` 漏逗号） | 样式表 | 实测 | 3 |
| U-18 | **已修。** 侧栏重命名时按 Esc 可能变成保存（`createRenameGuard` 在 Esc 取消后阻断后续 `onBlur` 提交） | 侧栏 | 实测 | 3 |
| U-19 | **已修。** 界面一半中文一半英文：顶栏和侧栏已接入翻译，对话区、输入框、各抽屉还是写死的英文（全部 16 个功能面板与公共壳层均接入 `useI18n()` 与三语完整词典） | 对话区、输入框、抽屉 | 实测 | 3 |

## C 上下文

| 编号 | 问题 | 位置 | 依据 | 阶段 |
|---|---|---|---|---|
| C-01 | **已修。** 界面拿不到预算时把窗口写死成 20 万（`TokenBudgetDrawer` + `contextLogic.ts` 移除 `?? 200000` 兜底，无预算如实显示未获取态，估算窗口显式标注） | 上下文面板 | 实测 | 4 |
| C-02 | **已修。** 未知模型的窗口按名字猜成 20 万或 12.8 万，不标注（`catalog.rs` 优先读取网关上下文窗，`tree.rs` 为未知模型标 `window_is_estimated = true`，`finalize.rs` 按实报 `prompt_tokens` 持久化滚动校准系数） | 模型目录 | 实测 | 4 |
| C-03 | **已修。** 自动压缩失败时被悄悄忽略（`compactor.rs` 严格遵守规则 15 绝不降级截断：未满窗发非终态告警并记 `compaction_failed_continuing` 继续，超窗显式报错） | 运行器 | 实测 | 4 |
| C-04 | **已修。** 流式输出时每到一个字都重新渲染全部消息（`virtualList.ts` 零依赖变高视口虚拟列表 + `ChatMessageItem`/`MarkdownMessage` `React.memo` 隔离，1,500–5,000 条消息挂载节点恒定 ≤ 30） | 对话区 | 实测 | 4 |
| C-05 | **已修。** 被压缩的内容无法在界面上重新纳入（`compaction_segments` 持久化分级压缩段落且永不删改原文，`TokenBudgetDrawer` 分级展示节省量并提供一键「重新纳入」即时恢复） | 上下文面板 | 实测 | 4 |

## A 结构与交接

| 编号 | 问题 | 依据 | 阶段 |
|---|---|---|---|
| A-01 | **已修。** 后端逻辑有 Rust 和浏览器版两套，已经漂移（已拆为 8-crate Cargo workspace + 双壳 `desktop`/`server` + 单实例锁 + 薄前端传输层 `src/core/transport/`，整删浏览器版后端） | 实测 | 2 |
| A-02 | **已修。** 没有测试命令和 CI（已加 `pnpm test` / `test:ts` / `test:rust` 与 `.github/workflows/ci.yml`） | 实测 | 0 |
| A-03 | **已修。** 11 个源文件超过 1000 行（阶段 1 需拆的 7 个文件已全部拆至 ≤1000 行；剩余 `tauri.ts`/`gateway.ts` 阶段 2 整删，零豁免） | 实测 | 1 |
| A-04 | **已修。** Rust 与 TS 的接口类型手工双写（已用 `ts-rs` 从 `crates/kernel` 生成 35 个绑定至 `src/core/bindings/` 附漂移测试，整删手写 `src/types/ipc.ts`） | 实测 | 2 |
| A-05 | **已修。** 模拟实现编进了正式程序（`MockBrowserDriver`/`MockSshExecutor`/`HarnessRunner::new` 已迁入 `#[cfg(test)]`，E2E 已复用测试夹具） | 实测 | 1 |
| A-06 | **已修。** 无调用者的命令和函数（已移除 2 个死命令、5 处 Rust 死函数/方法及 4 个前端死导出，附回归测试） | 实测 | 1 |
| A-07 | **已修。** 两段流式读取、两份工具声明、三处审批流程是复制粘贴（统一 `read_sse_or_json_stream`、单一 `ToolSpec` 声明表 `tools/spec.rs` 由 `protocol_helpers.rs` 委托调用、以及代理循环/手动浏览器/手动 SSH 三处审批全部收口至 `AskGate::ask_and_wait`） | 实测 | 4 |
| A-08 | **已修。** 三份模型目录；两个同名但签名不同的规格合成函数（已收口为后端 `crates/kernel` + `crates/net/src/catalog.rs` 唯一目录与合成逻辑，整删前端重复目录与猜测函数） | 实测 | 2 |
| A-09 | **已修。** 数据库迁移没有版本号（新增 `crates/store/src/migrations/` 版本化迁移目录 v001–v004 与 `schema_migrations` 表，旧库无损升级） | 实测 | 3 |
| A-10 | **已修。** 没有 README 和词汇表（新增零起步 `README.md` 与 29 条术语 / 15 类错误码前缀 `docs/glossary.md`，附双向脚本一致回归测试 `tests/stage7-packaging-and-docs.test.mjs`） | 实测 | 7 |
| A-11 | **已修。** 没有打包工具，出不了安装包（接入并锁版 `@tauri-apps/cli@2.13.0`、`tauri`/`tauri:dev`/`tauri:build` 脚本、三平台 PNG/ICNS/ICO 图标、`.github/workflows/release.yml` 三平台打包与冒烟流水线，并在本机实测 `pnpm tauri:build --bundles app` 成功产出 `noexp.app` 22.34 MiB 及 release HTTP 壳启动冒烟通过） | 实测 | 7 |
| A-12 | **已修。** 系统改名 noexp：窗口标题、应用标识 `ai.noexp.workspace`、数据库文件名 `noexp_workspace.db`、本地存储键名 `noexp-*`、ego lite 结果标记与前端全部文案已改名 `noexp`，并带旧 `ai.prism.workspace/prism_workspace.db` 与 `prism-*` localStorage 自动迁移 | 实测 | 3 |
| A-13 | **已修。** 基线提交抓到的是另一个写入方改到一半的状态：`gateway.ts` 里留着三个没有调用者的函数，类型检查因此失败；`guardrails.rs` 里有两处未使用的导入。已删除，共减少 103 行 | 实测 | 0 |

## 历史 86 条的统计

按原编号格式逐行计数。

86 条均带历史“已修”标记。分组为 T 9 条、D 16 条、S 11 条、R 13 条、U 19 条、C 5 条、A 13 条。

| 阶段 | 0 | 1 | 2 | 3 | 4 | 5 | 7 |
|---|---|---|---|---|---|---|---|
| 条数 | 13 | 3 | 6 | 38 | 18 | 6 | 2 |

| 依据 | 实测 | 审核 | 阅读 |
|---|---|---|---|
| 条数 | 82 | 4 | 0 |

这组数字统计主表中的标记。82 条沿用混合来源的“实测”标签，4 条标为审核。现有汇总无法确认 86 条逐项都经过真机操作。本轮 13 项需求另行追踪。[当前交付状态](integration-progress.md#current-status)


## 历史执行方记录（不计入主表统计）

以下保留当时的失败、决议与阶段数据。历史上关于从环境或仓库 `.env` 寻找网关密钥、暂缓本机 sshd、多供应商模型和阶段验收的指令已由当前契约取代。真实网关验收只使用应用中已保存的配置，真实远端 SSH 只使用显式指定的 `NOEXP_ACCEPT_SSH_HOST`。[当前实现契约](repair-plan.md#current-contract)

- 2026-12-01、bench/results/2026-12-01T04-50-57-card0-benchmark-core.json（存档 `client@bd7762a:bench/results/2026-12-01T04-50-57-card0-benchmark-core.json`）、卡 0 复测 28 项必过：20 通过、8 失败；D1/I3 由失败转通过，B8/B9/D8/I2/I4/I6/F3 仍失败，C2 本次突发流少 36 个增量事件（落库正文完整）；观察时有其他基准进程并行，不能据此单独归因代码回归。
- 2026-12-01、crates/store/src/sqlite.rs:25 与 crates/store/src/tests.rs:12、文件数据库测试仍走真实 OS 钥匙串且保存测试密钥；本次只能用进程级隔离阻断访问并走现有临时文件降级路径，仓库没有强制测试隔离配置；服务条目计数开始/结束均为 85。
- 2026-12-01、bench/scenarios/external.mjs 与 bench/lib/server.mjs:54、本次全量及两次 J 组运行均因 socket hang up 中止；另测确认隔离内 ps 无法执行（退出 71，Operation not permitted），J 组依赖 ps，故记为该隔离环境下未测而非产品功能失败；基准仍以固定成功的 shell 脚本代替 ego-browser 探针。
- 2026-12-01、浏览器形态未配网关发送流程、临时空数据库中发送后草稿保留，但显示 UI-001 通用错误且没有自动打开设置（证据存档 `client@bd7762a:bench/results/card0-2026-12-01T04-43-48Z/browser-empty-ui.txt`）。
- 2026-12-01、浏览器真实网关失败流程、真实 HTTP 404 后仍留下空助手消息卡；切回有效模型可继续发送并收到 RECOVERED（证据同目录 browser-failure-ui.txt 与 browser-recovery-ui.txt）。
- 2026-12-01、crates/app/src/wiring.rs:39、全量测试时间窗内遗留 18 个 noexp-mem 临时目录；本次核对后清理，运行结束自动回收仍需后续处理。
- 2026-12-01、bench/run.mjs:150、补跑记分卡报告真实应用目录元数据发生变化且系统临时目录有并发新增项；本次人工应用已于补跑前停止，其他验收/基准进程同时存在，无法把目录变化归因本进程，不能把环境完全隔离报告为通过。

## 历史规划方审计记录（不计入统计）

以下是 2026-12-01 的审计与当时决议原文。任意模型网关、辅助模型/多模型、SSH 暂缓、旧卡顺序与从环境/仓库文件寻找密钥的指令均已废弃；当前分别按 [GW-01](repair-plan.md#gw-01)、[SSH-01](repair-plan.md#ssh-01)、[执行卡](repair-plan.md)和 [GATE-01](integration-progress.md#current-acceptance)执行。历史“主人决定”不覆盖本轮更新。

### 卡 0（2026-12-01，基线 65fd033）结论：接受为基线

- 必过项 28 项：20 通过、8 不通过（B8、B9、C2、D8、F3、I2、I4、I6）。D1、I3 已修好。分派：I2、I4、I6、F3、D8 → 1A；B8、B9 → 1C；事件补发（P3 49/120 未交付）与空助手消息 → 1B。
- C2（4964/5000）是在四路基准同时运行时测得，卡 1 合并后在无并发时单独重跑判定，在此之前不算回归。
- D8：本条阈值已知写得过严（见 benchmark.md 修改记录）。1A 修 D8 时不得删除"测试连接"这类由用户配置地址的请求；只允许收紧"调用方在请求里指定任意地址"的那一类。（规划方修订 2026-12-01：U1 已拆成基准 D8a、D8b，"测试连接"对已保存网关地址照常发请求是 D8a 的对照项）
- 钥匙串服务条目 85 条，违反"只占一个条目"。来源是此前测试按数据路径哈希建的条目。1C 追加项实现固定账户与迁移；遗留的 84 条测试条目需要用户同意后另行清理，执行方不得自行删除。（规划方修订 2026-12-01：U4、N3 主人已同意清理，放在卡 1 第 3 项执行；但条目已经没了，见下面的决议）
- 未测、留到后续卡：桌面形态四种情况（开发版窗口无法被电脑操作识别）、真实中文输入法、远端 SSH（未设置 NOEXP_ACCEPT_SSH_HOST）、另一台设备的局域网访问；未配网关时显示 UI-001 且不引导设置（卡 6 前处理）。（规划方修订 2026-12-01：U2 未配网关与 UI-001 改在卡 1 第 8 项；U9 桌面形态见下面的决议；N1、N2、U12 SSH 暂缓）
- 基准中 J 组以固定成功的脚本代替 ego-browser 探针，违反"能运行的用真的"。卡 4 改为真实 ego lite 契约测试时一并移除。

### 规划方决议（2026-12-01，U0 到 U15、N1 到 N5）

规划方修订 2026-12-01：本节新增。完整决策表在规划方的计划目录（client-decisions.md）；这里只记执行方需要知道的事实和规则。

> **U4/N5 历史凭据来源指令已废弃。** 本轮真实网关只从应用已保存配置读取；不得依此扫描环境或仓库 `.env*` 找密钥，直接 API 调用不能替代应用验收。

- 实测（U4、N5）：13:40 计数服务名 `ai.noexp.workspace` 的条目为 0；固定账户 `gateway_api_key` 查不到（`security find-generic-password` 退出 44）；真实数据目录里没有 `.noexp_secret` 降级文件。时间线：卡 0 开始 85 → card1-c 结束 1（约 13:16）→ card1-a 结束 0（约 13:24）→ P0 开始 0（13:38）。删除来源没有核实。84 条遗留测试条目已不存在，卡 1 第 3 项的清理只需计数确认；应用已保存的网关密钥也不在了。主人决定（规划方修订 2026-12-01）：网关相关验收不再依赖它，改为直接调 API，密钥只复用本机已有配置（执行方进程的环境变量或仓库里已有的 `.env*`），找不到记"未测：本机无可复用的网关密钥"；做法见 executor-spec 第 5 节。
- 实测（U6）：在卡 0 的 `automation.sb` 里再套一层 `sandbox-exec` 失败：`sandbox-exec: sandbox_apply: Operation not permitted`，退出码 71。外层配置只要有任何一条 deny 规则就失败（逐条试过 6 条），只有完全不带 deny 的外层才能嵌套。所以 R1 之后，测试和基准不能再跑在 `automation.sb` 里，隔离改由应用自己的测试配置提供（执行卡 1 第 3 项）。
- 实测（U10）：本机 ego lite 是 v2.2.1。命令行只有 `--ego-server-name`（连接一个已命名的浏览器服务），没有独立配置目录的参数；说明写着空间创建时选 profile，同一 profile 的 cookie 和缓存与用户自己的标签页共用。契约测试因此改用专用 profile `noexp-contract`：执行方在计划 P11 第 0 步按 ego lite 自带说明新建，用 `NOEXP_EGO_CONTRACT_PROFILE` 指向，不碰主人日常 profile；建不了记未测（执行卡 4，主人决定，规划方修订 2026-12-01）。
- 实测（U15）：13:40 没有工作目录在 `.worktrees/` 下的 codex 进程。最后写入时间：card1-a 13:24:41，card1-b 12:57:20，card1-c 13:16:03。card1-b 的执行方已停止，分支与 main 相同（0 个提交），只留下未跟踪的证据和 `bench/results/card1-b-evidence/failing-checks.patch`。
- 车道范围（U14）：原始派发文本不在仓库里。下面按车道的提交说明和实际 diff 记录，作为合并前的核对依据。
  - card1-a：负责 I2、I4、I6、F3、D8 和 R1。实际改动：`crates/core/src/guard/{rules,user_rules,workspace_sandbox}.rs`、`crates/core/src/tools/workspace_tools.rs`、`crates/store/src/memory/{embedded,mod,palace_files,tests}.rs`、`crates/core/tests/command_guard_boundary.rs`、`crates/server/tests/round3_phase1c_e2e.rs`、`bench/scenarios/guards.mjs`、`bench/results/*`。自述不在范围内、留给后续的：`crates/core/src/run/**`（RunCtx）、`crates/kernel/src/{types,ports}.rs` 的终端请求契约、`crates/app/src/dispatch_workspace.rs` 的人工终端入口、`crates/app/src/dispatch.rs` 和 `crates/net`（D8）、`src/**`（前端仍显示 `node:*`）、`README.md`、`docs/CHANGELOG.md`。R1、D8 没有做。
  - card1-b：负责运行状态、事件补发、空助手消息、R5。没有提交；会失败的检查在 `failing-checks.patch`，涉及 `bench/scenarios/{reliability,smoke,event-reconnect,run-recovery}.mjs` 和 `crates/app/tests/run_lifecycle.rs`。
  - card1-c：负责 B8、B9、钥匙串注入、并发恢复。实际改动：`crates/net/src/sse.rs`、`crates/net/tests/stage4_retry_timeout.rs`、`crates/store/src/{secrets,sqlite}.rs`、`crates/store/src/memory/embedded.rs`（2 行）、`crates/store/tests/secret_configuration.rs`、`bench/scenarios/keychain.mjs`、`README.md`、`docs/CHANGELOG.md`、`bench/results/*`。自述不在范围内：`package.json`、`bench/run.mjs`（S1 没有接进总入口）、`crates/core/src/run/streaming.rs`（并发恢复只留了复现证据）。
- **历史规则（N5，凭据来源及以直接 API 代替应用验收已废弃）：**网关相关验收直接调 API（临时数据目录加 HTTP 命令接口 `save_config`，或 `curl`），密钥只复用本机已有配置，不打印、不写日志和提交、不写系统钥匙串，找不到记未测；人工验收不得删除或改写应用已保存的网关配置；"未配网关"的空状态用临时数据目录走。已写进 executor-spec 第 5 节（规划方修订 2026-12-01，主人决定）。
- 台账（U2、U3）：P1 删除台账断言之后，规划方把 4.3 到 4.5 的问题编号写进上面的正表。在那之前不要往正表里加行：`scripts/metrics.mjs`（DOC-E06 之前还有应用内的 `code_metrics.rs`）会把形如"一个大写字母-两位数字"开头的表格行算进台账统计。
- Card 2.5（card2-rust 观察）：`crates/core/src/guard/ask_gate.rs` 中的 `approved_for_run` 集合在运行结束后尚未释放对应 `run_id` 的条目（原 `clear_run_grants` 为零引用函数，已在 2.5 删除）；后续卡 3/4 应在运行终止守卫（`ActiveRunGuard::drop`）中释放单次运行授权，避免长驻进程内存缓慢累积。
- 台账（U2、U3）：P1 删除台账断言之后，规划方把 4.3 到 4.5 的问题编号写进上面的正表。在那之前不要往正表里加行：`scripts/metrics.mjs`（DOC-E06 之前还有应用内的 `code_metrics.rs`）会把形如"一个大写字母-两位数字"开头的表格行算进台账统计。（注：`3a8ba2d` 已解除 `ledger_closed == 86` 断言；不计入统计小节仍坚持使用无序列表，禁止放入 `[A-Z]-\d\d` 表格行，以免影响 `scripts/metrics.mjs` 统计。）

### 卡 1（2026-12-01，合并于 9f72cec）结论：通过并合入 main（残留项转入卡 2.5）

- 计划 P1 完成情况：`3a8ba2d` 已解除 `crates/server/tests/multitask_full_e2e.rs` 中 `ledger_closed == 86` / `ledger_total == 86` 断言（U3）；`03892ee` 已接入测试隔离配置 `NOEXP_TEST_MODE=1 NOEXP_SECRET_BACKEND=file`。
- 执行卡 1（1.1–1.8）全部合入 `main`（合并提交 `6eed2a7`、`55e8fd2`、`2c3c210`、`9f72cec`），覆盖 D8a/D8b、B8/B9（0 次重试）、B12/B13、S1 单账户钥匙串与测试隔离、P2 并发上限恢复、P5 空助手消息清理、R1 macOS `sandbox-exec` 沙箱与非 macOS 显式 `Unavailable`（`TRM-020`）拒绝（`R1a`/`R1b`）、R5 启动崩溃恢复（`A5`）及 M4 报错文案/未配网关引导（`K3`/`K4`）。
- 实测基准（存档 `client@bd7762a:bench/results/2026-12-01T07-19-17.json`）：**必过项 37/37 全部通过（0 FAIL / 0 SKIP）**；计分项 25 通过、1 不通过（`I5a`，逐步确认模式按设计每条都问，已于 U23 退出计分改为仅记录 `record`、由 `I5b` 唯一承担自动/YOLO 模式免询问计分）、2 未测（`J4` 真实 ego lite 契约测试排卡 4，`J5` OpenSSH 按 N1/N2 暂缓）；扩展项 9 通过、3 不通过。
- 残留问题统一转入卡 2.5 第 5 项，避免闭环遗漏：`P1`（跨对话 `fetch_ref` 归属校验）、`F4b`（受污运行中模型调用 `remember` 触发 Ask）、`X2`（回环无密钥网关 `sync_gateway_models` 放行），以及 `I5a` 测法同步与 `bench/lib/scorecard.mjs` 补齐 `K`/`R`/`S` 分组渲染。
- 事实纠偏：`docs/CHANGELOG.md` 第 17 行误称支持 `bwrap on Linux`，与 `crates/drivers/src/terminal/sandbox.rs` 按 M1/U7 仅支持 macOS `sandbox-exec`、非 macOS 返回 `Unavailable`（`TRM-020`）不符，已在 U16 同步更正。

### 规划方决议（2026-12-01 补充，U16 到 U23）

- **U16（卡 1 闭环、权威与超时纠偏、残留转卡 2.5）**：同步卡 0 / P1 / 卡 1（`9f72cec`）完成状态；统一 `P0`/`M0` 与 `X0`/`U0` 权威表述（代码是现状、文档是目标；按文档改代码，差异写入回报），派发与 6 段式回报格式以 `executor-spec.md`（`X0`）为准；修正 `M4` 与 `repair-plan.md` 超时重试为 **0 次重试**（终态并保留已收正文，匹配 B8/B9 与实现）；更正 `CHANGELOG.md:17` `bwrap` 事实错误；显式标注 `M11` 保留未用、理顺 `M16` 位置并将审核范围扩至 `M3 到 M21`；将卡 1 残留失败项 `P1`/`F4b`/`X2`、`I5a` 测法同步与 `bench/lib/scorecard.mjs` K/R/S 分组渲染统一路由至卡 2.5。
- **U17（`<untrusted_project_context>` S-08 边界修复与 M8 提示词前移）**：审计确认 `attach_project_context` 将 `<untrusted_project_context>` 拼入 `system_prompt` 且未进边界转义表（违背 S-08），排入卡 2.5 迁回 `role: user` 隔离块、补齐闭合标签转义与 `active_dir`/`branch`/`changed_files` 清洗并增设必过基准 `S2`；卡 3.5 经 `PromptCompileInput` 单次编译将其计入 `TokenBudget` 并纳入 `remember` 不可信重合检查（`R14a`），同时将 `M8` 提示词 v2 与 Agent 理解升级从卡 6 前移至新卡 3.5，使 R2/R3/R4/R10 均建立在 v2 协议之上。
- **U18（R13 / M19 本地代码检索与局部编辑核心工具及 LSP 决议）**：在卡 3.5 新增纯 Rust 零子进程的 `workspace_glob`、`workspace_grep`、`workspace_edit_file`（独立子模块 `workspace_search.rs` / `workspace_edit.rs`，过路径与敏感文件守卫并强制 `GRD-040` 先读后改）；针对个人 macOS 自用定位正式决定暂缓内置 LSP 守护进程，实时编译诊断由 R16 `post_edit` 钩子承接，高阶 IDE 语义按需通过卡 5 MCP 插件接入。
- **U19（历史模型路由/协议已被 GW-01 取代；R14 / M20 + 升级版 M8：T3 Code 启发式提示词理解、辅助模型路由与推理配置）**：落地 `l1_protocol_v2`（含 `{{MODE}}`、`<runtime_info>`、完整 `<untrusted_*>` 清单）、三阶段决策完备 `[PLAN MODE]`、`submit_plan`/`update_plan_step` ↔ `WorkflowState` 闭环及 `approve_workflow_plan` 存档点硬门禁；新增 `auxiliary_model`/`commit_model`/`default_reasoning_effort`/`commit_style` 与 `ReasoningEffort` 的 OpenAI/Claude 线协议映射；将 `enhancer`/`compactor` 收口至唯一入口 `ModelClient::stream_turn`，建立 `text_gen.rs` 结构化 JSON 管道（按卡分阶段接入增强/压缩、R10 提交/分支、异步标题，保证新增公开项同卡即有产品调用者）；全过程严守 `crates/kernel/src/*.rs <= 1500` 行与 `ts-rs` 零 `bigint`；卡 4 落地角色 v2 与 Verifier 严格 JSON（删 `PASS` 前缀兜底），卡 6 落地异步对话标题精炼。
- **U20（外部 CLI 探测 `cli_agents` 两步清理）**：卡 2（M12 第 5 项）删除 `crates/drivers/src/cli_agents/mod.rs` 3 个仅测试调用函数；卡 2.5 原子移除装饰性 `ProbeExternalClis` / `WorkspaceBar` 徽章并同步更新 `README.md` 与源码断言测试（回收 7 行 `kernel` 与 353 行 `drivers`）。
- **U21（历史多模型要求已被 GW-01 同模型多 Agent 取代；R15 / M21 上篇：Orca 式多模型并行对比 Prompt Fanout）**：放于卡 5.5，直接复用 R2 工作树、R3 基础存档点与 R4 改动审查面板实现 2–4 模型并行运行、并排对比与带前置安全存档点的显式合并/丢弃清理。
- **U22（R16 / M21 下篇：轻量生命周期钩子）**：支持 `pre_tool`/`post_edit`/`pre_commit`/`post_turn`；仓库 `.noexp/hooks.json` 必须经 `AskGate` SHA-256 哈希审批且改动即失效重问；强制在 R1 沙箱内执行并过 M3 固定底线与用户拒绝规则，带 `NOEXP_HOOK_ACTIVE=1` 防递归、≤60s 超时、≤3 条/事件与 <1s 取消；核心三项（`pre_tool`/`post_edit`/`post_turn`）落卡 3.5 以立即承接编译诊断替代 LSP，`pre_commit` 落卡 5.5 挂接 R10。
- **U23（`benchmark.md` 与 `glossary.md` 全量同步）**：将卡 1 的 `A5`/`B12`/`B13`/`K4`/`R1a`/`R1b`/`S1` 升入基准正表、补全第二轮检查编号与 `X1`/`X2`/`X5` 扩展项、将 `I5a` 改为仅记录不计分（`I5b` 唯一承担自动/YOLO 计分）并预登记 `S2`/`R10a`/`R13a`–`R13c`/`R14a`–`R14d`/`R15a`/`R16a`–`R16b` 与卡 2.5 收口项；`glossary.md` 在完整保留原 29 项概念与 15 个错误码前缀前提下追加 7 项核心概念与 10 个现存未登记 Rust 错误码前缀。


## 2026-12-02 历史集成记录（不计入 86 条）

各行“当前处理”“验证状态”和后续条目中的进行时均指它们写入的那一批。SSE 重连、窄布局、默认工作区、浏览器会话与编译结果的后续证据见[当前交付状态](integration-progress.md#current-status)。

| 编号 | 复现与当前处理 | 验证状态 |
| --- | --- | --- |
| INT-BASE-01 | 卡 2–6 与主树 WIP 发生 55 路径冲突；保留统一命令、布局、Run/Ask/StoredOutput，迁移新增行为 | 全量测试可编译；完整运行验收中 |
| GOV-008 | UI 重设计测试读产品源码；改为执行模块、SSR 输出与实际 HTTP 响应。旧 SSE fetch 替身正在迁到真实服务器 | 静态真实性门禁通过；SSE 迁移待完成 |
| UI-Audit-1 / UI-Audit-7 | 极限拖动把聊天区缩到约 285px；根据真实容器宽度约束360px并遵守面板比例边界 | 失败先行，布局/审计19条通过；真机待测 |
| UI-Audit-4 | Collaborate 审批理由未匹配旧 Supervised 翻译路径 | 失败先行，三语协作术语修复；真机待测 |
| P1-7 | HTTP 200 的业务错误在提示词增强被误归为连接故障 | 真实 TCP 测试失败已确认，分类修复中 |
| UI-Sidebar-1 | 用户要求移除左侧技能卡片区；真实 Sidebar 渲染用例先复现仍显示技能标题 | 卡片、专属属性与图标逻辑已移除；15 条相关测试与构建通过，1440px/390px 真实浏览器通过 |
| INT-M7-01 | HTTP 原来可请求电脑命令；隔离原生驱动、命令来源、模型能力与前端入口 | 真实 HTTP 先复现 200 放行后变 404，4 条后端/9 条界面回归通过，其余 M7 待验收 |

### 当批追加的工作区导航与文件问题

| 编号 | 问题 | 当前状态 |
|---|---|---|
| UI-Nav-1 | 顶栏与工作区重复显示同一组功能标签，挤占模型和内容空间 | 真实 React 渲染回归已复现；统一到工作区内切换栏，顶栏仅负责开关 |
| B-Files-1/2 | 本地目录开发缺少文件视图、目录浏览与安全保存 | 真实临时文件/SQLite/Git 的后端 6 条、HTTP 5MiB/CSRF 1 条通过；界面实际保存和引用已走通，双端完整验收中 |
| UI-State-1 | 全局工作区缓存把另一对话的目录、Diff、加载状态带入当前对话；失败绑定可导致永久加载 | 按对话迁移全部调用者，真实 HTTP 回归先复现后通过 |
| UI-Browser-1 | 浏览会话列表和执行结果跨对话共用；关闭旧标签错误清掉当前绑定 | 前端按对话/空间归属，关闭后 SQL 条件更新；真实 server/SQLite 关闭与并发回归通过 |
| B-Files-3 | 手动文件操作与模型工具文件安全实现不同，模型路径仍接受二进制和硬链接 | 已取得真实模型文件工具失败用例；公共文件访问边界迁移中 |

### 2026-12-02 当批集成跟进

- UI-Run-Usage: real gateway usage packets consumed a run sequence number but the UI and replay path ignored them. The shared cursor now consumes text, reasoning and usage; five regression checks and live Web/native replies complete normally.
- UI-Terminal-Approval: Stop previously could not reach a pending terminal Ask. One cancellation channel now covers approval and execution; the real process/file test passes.
- INT-M7-Profile: explicit native profiles no longer migrate user databases or access the system secret backend. Three temporary SQLite/file checks pass; a native gateway reply is verified.
- B-Workspace-Default: implement the authorized Documents/noexp/local-date workspace creation, durable conversation binding, lazy idempotence and explicit missing-directory error. UI and contract are integrated; backend and acceptance are in progress.
- UI-Web-Session: real isolated browser sessions on two local server ports overwrite the same cookie name. Independently reproduced; a per-listener correction is under review.

- B-Workspace-Notice：创建工作区打开分栏时组件重挂，保存位置提示丢失；通知归原 workspace store，订阅移至 App 稳定生命周期，实际创建 UI 与真实 HTTP 状态回归验证。
- UI-Workspace-Key：两个兄弟组件使用同一个聊天 key，造成旧栏残留；按 bar/picker 命名空间区分，浏览器实际栏数 2 → 1。
- CI-Platforms：复用既有三平台安装包 workflow；启动验证统一为真实临时 HTTP server 流程，Rust 测试环境通过 Node 跨平台传递。当前本机检查通过，外部平台 CI 未运行。

### RUN-RECOVERY-01（GATE-01）：订阅者异常后保留终态错误

缓冲增量发送时订阅者 panic，原 TerminalTrackingSink 提前记为已发送终态，导致恢复只通知失败阶段而遗漏 RUN-900。先 flush 再登记终态；真实 Responses 回归保留正文、单次错误与取消。循环/重试联合回归 5/5；诊断编号修复另由 RUN-TRACE-01 跟踪。最终应用四态与全量门禁待验。

### RUN-TRACE-01（GATE-01）：诊断序号由存储唯一分配

旧生产者分别用局部计数、时间戳、0 或查询末条后加一，导致同一运行重复/倒序。append_run_trace 在 SQLite 单次写入中分配序号，恢复和普通写入共用实现，删除调用方计数。v026 仅按原插入顺序校正旧 seq 并加唯一索引，保留所有记录及其余字段。真实 v025 红灯→迁移/并发/重开通过；v019 用户数据迁移及应用恢复亦通过。证据：旧库红灯（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-trace-order-root-red.log`）、迁移与并发（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-trace-order-root-green2.log`）、生命周期（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-trace-lifecycle-root.log`）、独立字段核对（存档 `client@bd7762a:bench/results/integration-2026-12-02/v026-independent.json`）。首次联合编译缺测试 import 的失败记录也保留。最终应用与全量门禁待验。

### GW-SCHEDULE-01（GW-01）：定时任务遵循唯一模型入口

新建技能的空 defaultModel 或导入技能的旧模型标记被当作新会话模型，真实 HTTP 返回 400。定时任务创建会话不再继承技能模型字段，显式任务模型仍由 Store 校验，省略时沿统一 Terra 默认值。根复现新建/导入/重启三个场景失败、已有绑定通过；修复后 5/5（含父测试）通过，技能元数据、主侧目录与会话绑定保留。红灯（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-scheduled-skill-root-red.log`） · 绿灯（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-scheduled-skill-root-green.log`）。真实 NOEXP 定时运行与桌面 UI 待验。

### GC-MERGE-01（GC-01）：合入 main 时截断续写须保持成员模型

main 新增的 OUT-CONT-01 在回复被输出上限截断时自动发起续写请求，该请求不带本分支新增的模型字段，合并后无法编译；若补为默认模型，成员的被截断回复会悄悄换成 Terra 续写。续写请求改为沿用原请求的模型。新测试让目录列出 `gpt-6-luna`，首个回复被截断，断言两次请求都发给 `gpt-6-luna`；把续写改回默认模型时该测试失败。另：main 已把 ADR-011 用于 AUTH-OPEN-01，本分支的群聊决定在合入时改号为 ADR-012；合入集成线时因 ADR-012..014 已被占用，再改号为 ADR-015，契约、验收与治理内容随 main 的五文档结构迁入 repair-plan.md 与 integration-progress.md。

### GC-DIR-01（GC-01）：模型目录只保留默认模型

目录发现只取 `gpt-6.1-terra` 一行，网关真实列出的其他模型被丢弃，群成员无从选择。改为保留每一行，默认模型排第一；缺默认模型仍报 NET-011，任一行缺 ID 或价格为负都明确报错，不静默跳过。只有默认模型标注已验证的推理档。界面改按 ID 取默认模型，不再取列表第一项。回环目录夹具在旧代码上 app 1/1、net 1/2 失败，修复后 app 1/1、net 2/2、前端 3/3 通过；app、server、net、store 全组与修改前同为 35 项既有失败，无新增。红灯（存档 `client@d906c1c9:bench/results/integration-2026-12-02/gc01-model-directory-red.log`） · 绿灯（存档 `client@d906c1c9:bench/results/integration-2026-12-02/gc01-model-directory-green.log`）。用已保存凭据对真实 NOEXP 目录的同步，以及桌面与 Web 的四态，均未测。

### GC-ROUTE-01（GC-01）：生成请求固定发送默认模型

`PreparedRun.model_id` 没有传进 `ModelStreamRequest`，Responses 请求体写死 `gpt-6.1-terra`，生成前只确认默认模型在目录里。改为请求携带模型 ID，HTTP 与 WebSocket 共用的请求体使用它；生成前确认该 ID 在当前密钥的目录里，不在则报 NET-011，不发生成请求。辅助任务仍用默认模型。新测试在旧代码上无法编译（缺少字段），修复后 net 17/17 通过；core、app、server、net、store 全组的失败均为既有的“只支持 NOEXP 网关”配置校验与浏览器/记忆夹具问题，无新增。kernel 因新增字段增加 2 行，现为 1,735 行，仍超出 1,500 预算（GATE-01 既有项）。绿灯（存档 `client@d906c1c9:bench/results/integration-2026-12-02/gc01-model-route-green.log`）。真实网关上以非默认模型生成未测。

### GC-ROUND-01（GC-01）：群成员、发言调度与停止

新增成员表与回复作者（迁移 v043，`conversation_bots` 与 `message_nodes.bot_id`；原分支内为 v027，按集成线迁移预留表改号），四条命令（列出成员、保存成员、发送群消息、停止本轮）经现有命令表、HTTP 与桌面接入，结束时发出 `group:round` 事件。每名成员的回复是一次普通根运行：使用成员的模型与推理强度，不带工具，提示词加入成员身份与角色提示；只有自己的回复是 assistant，其他发言者经现有不可信参考包装引用。并行成员的历史截到用户消息。`model_spec` 改为按模型 ID 返回目录条目，成员运行使用自己模型的上下文窗口。主持人决定经同一模型入口，必须是严格 JSON，否则本轮以“主持人输出无效”结束。验证：真实 SQLite 的成员与作者测试 1/1（实现前无法编译）；真实命令路径、SQLite 与回环 Responses 对端的端到端测试 1/1，覆盖空群拒绝、目录外模型拒绝、轮流、点名、并行同时在途、单成员失败后继续、主持人选人/总结/提问/三种无效输出/回合上限、停止、成员模型离开目录。为确认测试不是空转，临时去掉引用改写或恢复工具后测试分别失败。kernel 现为 1,752 行（GATE-01 既有超额项）。绿灯（存档 `client@d906c1c9:bench/results/integration-2026-12-02/gc01-group-round-green.log`）。真实 NOEXP 多模型群聊与桌面/Web 四态未测，界面尚未接入（第 4 阶段）。

### GC-UI-01（GC-01）：群聊界面、事件与 kernel 模块化

群聊类型移入 `kernel/src/group.rs`；维护者把 kernel 上限定为 2,500 行，AGENTS.md、指标脚本、监控页与服务器测试同步，kernel 现为 1,762 行（合入集成线时该合计读法由 [KERNEL-CAP-02](#kernel-cap-02) 的单文件 1,500 行规则取代，上述文件沿用集成线版本），原先因 1,500 上限失败的 `dual_shell_feedback_telemetry_tasks_and_code_metrics_e2e` 随之通过。每回合记录网关实报用量，主持人决定的用量不再丢失。界面：聊天标题栏“群聊”按钮、成员栏（成员、模型、各自终态、发言方式、主持人、本轮停止原因）、@ 菜单成员组、回复标题“名字 · 模型”、成员回复不提供单助手重试、三语文案。由后端启动、界面尚未载入节点的运行在首个阶段事件时补载一次对话树，`group:round` 结束时刷新。有成员的对话停用排队/插话与附件。首版成员栏在所有对话常驻，SIDE-01 真实 Chromium 回归因此找不到可点击的发送键而失败；改为有成员或编辑时才显示后该回归恢复通过。基准 M1 原先断言目录只含 Terra（已被 ADR-015 取代），改为断言全部条目且 Terra 在前。验证：前端 3 项与真实服务器 HTTP/SSE 1 项（两种模型、无工具、引用为不可信参考、`group:round` 送达）通过；TS 全量 237/237；Rust 全量 42 项失败均为既有，无新增；完整基准必过 51 通过/3 失败/2 跳过。未改动的 HEAD 上同组对照：T4（DNS 地址策略）与 S1（全量测试退出 101）同样失败，M14b/R10a 同样跳过；R13b 在 HEAD 通过、本分支完整运行失败一次、单独重跑 2/2 通过。其失败形态（wks021=false 且 disk=false）对应既有竞态：同一工具批次里对同一文件的“多处匹配”探针与正式编辑并发执行，正式编辑先落盘时探针只剩一处匹配而成功改写第二个函数。该问题不涉及群聊代码，已由 BATCH-ORDER-01 修复。M1 更新后通过。浏览器内手动验收（真实服务器二进制、构建后的界面、临时数据目录、只在测试中使用的回环协议对端）：空状态、成员编辑与保存、@ 菜单、轮流流式、单成员失败、停止、主持人无效输出均已目测。完整基准（存档 `client@d906c1c9:bench/results/2026-12-02T06-48-49.json`）。真实 NOEXP 网关的多模型群聊与桌面原生壳未测：需要应用已保存的网关凭据，且会在用户真实数据中写入对话，待用户确认。

### GC-02-MEM-01（GC-02）：群成员的独立记忆、工具与默认主持人路由

实现：成员带 `palace_id`（v043 增列）；保存成员时为缺宫殿的成员新建关键词宫殿（名为“成员名 · 模型”），校验给定宫殿存在，同群两名成员不能共用宫殿，保存失败时删除本次新建的宫殿。成员运行的宫殿列表以自己的宫殿为首（可写），对话挂载的宫殿作为共享资料，其他成员的宫殿即使被挂载也剔除；`remember` 与自动整理因此只写入成员自己的宫殿。成员回复完成后，把本轮用户消息里的明确偏好整理进该成员宫殿，失败以结构化提示返回。成员获得普通工具清单（不委派），并行成员只得到研究员只读白名单且不建检查点；工具批次在执行时再次拒绝未提供的工具（RUN-077）。没有点名时默认主持人决定。一个对话同时只跑一轮，有成员的对话拒绝排队消息。成员宫殿被删除后该成员显示不可用，不会悄悄重建。界面：成员编辑里的宫殿选择（隐藏其他成员已用的宫殿、已删除宫殿提示新建）、并行只读说明、三语记忆提示。

复审带出的缺陷：首版用“其他成员引用改写为用户消息”的视图做召回与整理，导致第二位及之后的成员以前一成员的回复作为召回查询，压缩后的自动整理也可能把成员回复当成用户偏好写入。改为只在编译提示词时使用该视图，召回、压缩与整理读取真实历史。另外采纳：共用宫殿、挂载泄漏、并发轮次与排队竞争、角色收窄去掉记忆、删除宫殿后的幽灵宫殿与重存失败、宫殿重名、并行只读未说明、提示未走 i18n、缺少经询问写文件的测试。

验证：先失败后通过的端到端测试覆盖成员宫殿分配与重存、共用宫殿拒绝、召回隔离（含第二位成员按用户问题召回、挂载不泄漏）、`remember` 写入、自动整理写入、并行只读与执行时拒绝、带角色成员保留记忆、经询问关口批准后写文件、并行可读工作区、单轮限制、拒绝排队、删除宫殿后不可用且不重建；对宫殿排序、执行时拒绝、挂载剔除三处做破坏性检查均被测试抓到。存储测试、前端测试与真实服务器 HTTP 测试通过。TS 237/237；Rust 全量 42 项失败与改动前相同；完整基准必过 52 通过/2 失败/2 跳过（均为既有）；计分项 L1 首字延迟在一次完整运行中超阈值，与 HEAD 交替各跑 3 次：HEAD 中位 110.7/191.3/113.5 ms，本分支 109.5/119.3/109.0 ms，属机器负载波动，非回归。红灯（存档 `client@d906c1c9:bench/results/integration-2026-12-02/gc02-red.log`） · 绿灯（存档 `client@d906c1c9:bench/results/integration-2026-12-02/gc02-green.log`）。真实 NOEXP 网关与桌面原生壳未测。

### BATCH-ORDER-02（GOV-01）：同一批次内“写后读”“读后写”不按模型顺序执行

BATCH-ORDER-01 之后，读工具（`workspace_read_file`、`workspace_glob`、`workspace_grep`）仍没有批次键：“先编辑再读取”可能读到旧内容，“先读取再编辑”可能读到新内容。修复：没有工作树根时，读工具得到只排序的读键（`order-read:workspace:conv:{对话}`），批次执行器按“读写队列”排序——写等待之前所有读和写，读只等待之前的写，两次写之间的读仍并行；全程不取资源锁，询问前持锁数仍为 0。前序任务崩溃时其完成信号随之丢弃，后续任务照常继续。验证：`batch_write_order` 4 项测试用真实读写执行器——写后读在旧代码上读到 `alpha`、读后写在旧代码上读到 `beta`，修复后均通过，并确认两次写之间的两个读同时在途、持锁数为 0；新增的崩溃释放测试在故意破坏释放逻辑时 5 秒超时失败，恢复后通过。R13 读键期望随之更新。Rust 全量 42 项失败与修复前相同；完整基准必过 52 通过/2 失败/2 跳过（R13b 恢复通过，T4、S1 为既有失败），计分项 W1、B7 在未改动的 HEAD 上同样失败，属既有问题。独立复审未发现缺陷，采纳一条测试缺口（崩溃释放）。红灯（存档 `client@d906c1c9:bench/results/integration-2026-12-02/batch-order-rw-red.log`） · 绿灯（存档 `client@d906c1c9:bench/results/integration-2026-12-02/batch-order-rw-green.log`）

### BATCH-ORDER-01（GOV-01）：同一批次内对同一工作区的写入不按模型顺序执行

主运行调度工具批次时不传工作树根，写类工具（`workspace_edit_file`、`workspace_write_file`、`workspace_terminal_exec`）因此没有批次键，彼此并发；单次执行内部的工作树锁只保证互斥，不保证先后。模型写出“先 A 再依赖 A 的 B”时，B 可能先执行并以 WKS-020 失败，或在多处匹配探针上误改其他行（基准 R13b 偶发失败的原因）。修复：没有工作树根时给写类工具一个“只排序”的批次键（`order:workspace:conv:{对话}`）。批次执行器沿用已有的同键先后链，但这类键不取资源锁，因此询问用户前持锁数仍为 0（Card 4.4）；有工作树根的子运行与单次执行内的工作树锁不变，平行子运行（R2）不受影响。验证：新测试用真实 `workspace_edit_file` 在临时目录执行两个前后依赖的编辑，旧代码上第二个编辑以 WKS-020 失败，修复后通过且执行中持锁数为 0；R13 原先断言主运行写入“无键”的期望随之更新。Rust 全量失败数 42 与修复前相同、无新增；基准 R 组连续 8 次 R13b 与 R2 全部通过。三视角独立复审（锁与询问、行为回归、测试有效性）未发现锁或回归问题；采纳一条测试改进（改为只凭行为失败）。另一条成立但属既有缺口：同一批次内“编辑后读取同一文件”仍不排序，已由 BATCH-ORDER-02 修复。红灯（存档 `client@d906c1c9:bench/results/integration-2026-12-02/batch-order-red.log`） · 绿灯（存档 `client@d906c1c9:bench/results/integration-2026-12-02/batch-order-green.log`）

### GATE-REAL-02（GATE-01）：执行与工作区测试迁移到真实统一入口

删除旧多模型/Chat Completions 的局部协议程序，复用 tests/support/responses.rs 及真实应用配置、HTTP 命令辅助。Git 提交钩子、并行工作树和定时任务 7/7；服务器真实工作区、5MiB 文件、终端取消、完整工作流、定时委派与多任务 5 通过/1 失败。失败为保留的 kernel 总量 1,733 > 1,500 硬门，无改阈值。core 全组本批 163 通过/7 失败/2 忽略；其中取消连接被 Darwin ECONNRESET 误判为夹具错误已修，委派组 5/5 再过，其他失败仍待收口。不得合并成全量通过。app（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-app23-28-root.log`） · server（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-server23-26-root.log`） · core（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-core-current-full.log`） · 取消（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-delegation-close-root.log`）。

### PROMPT-HISTORY-01（GW-01）：历史系统行只作参考

正规会话中的持久 System 行原先被降成裸 user 文本，未明确参考边界。编译器复用 wrap_untrusted_block 将其包为 untrusted_history；历史 Tool 回执继续包为 L7 引用，不重放缺失 call_id 的工具调用，当前用户输入原样保留。真实编译/Responses 增强回归 9过1败→10/10。仅编译当前输入，不改历史数据库。红灯（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-prompt08-root-red.log`） · 绿灯（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-prompt08-root-green.log`）。

### UX-APPROVED-01（UX-01 / SIDE-01）：批准布局与预览归属

统一上工具/下侧聊及窄屏三视图，删除旧并排区域切换的重复状态；文件选区引用复用同一聊天草稿入口。空侧聊不重复首页示例，新预览只提示，不抢用户所选版本。真实 iframe/SQLite 回归 20/20，布局/文件联合 17/17，检查与构建通过。真实 Web NOEXP 回复、目录引用和 pwd 已操作，最终双端验收未完成。定向回归（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-approved-side20-root.log`） · 部分 Web 记录（存档 `client@bd7762a:bench/results/integration-2026-12-02/approved-root-web-partial.json`）。

### SIDE-DRAFT-01（SIDE-01）：未发送正文跨刷新丢失

根真实同源整页刷新确认主/侧正文均变空，侧聊关系与已收回复仍保留。原 updateDraft 只更新内存，不能把同页切换保留称为重启恢复。沿既有聊天存储补正文与修订持久化，禁止恢复待发请求或自动发送；目前开发中。证据见 UX-APPROVED-01 的部分 Web 记录。

### PLAT-UPDATE-01（PLAT-01）：唯一设置保存与更新确认

复用原生更新入口与单一设置抽屉，加入更新源/坏源恢复/未保存状态，异步保存回执只影响原打开会话。Ctrl/Cmd+,、顶栏、遮罩和重复 Escape 全部经过同一关闭关口，只有显式放弃才丢草稿；长按 Enter 不跳过“稍后”焦点。状态 6/6，根全 Node 232/232，检查/构建通过。真实 Chrome/HTTP/SQLite 关闭红绿及独立 Linux AppImage 签名升级证据分别记录，不能当成同版原生验收。证据范围（存档 `client@bd7762a:bench/results/integration-2026-12-02/settings-r4-integration.json`）。

### UI-Browser-2（UX-01）：真实 ego stderr 回执引发 502

实际 ego lite 2.2.1 将带标记结果输出 stderr，原链路只解析 stdout，公开网页经批准仍报 BRW-001/502。统一脚本输出按标记选择流，全部现有浏览器调用者复用，保留 stderr notice 和私网策略。根驱动 12/12；真实 Chrome/Rust/ego 公开网页 200 且读取实际 DOM，BRW-021 拒绝未触及私网目标，双草稿保持。全新 QA profile 需 onboarding 的失败保留，复用已存在独立 QA profile 后通过。证据（存档 `client@bd7762a:bench/results/integration-2026-12-02/browser-framed-integration.json`） · 真实流程（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-browser-root-real-green.log`）。
| SEC-F4b-1 | 同一进程内，对话读过不可信工具输出后，下一次运行的 remember 只按文本重叠判断是否需确认；重启后同一对话却因 run_trace 回退被整轮标记为受污染。安全判定随进程寿命变化，改写措辞即可绕过记忆写入确认 | `has_prior_untrusted_tool_output` 把内存语料非空与 run_trace 命中视为同一证据，主运行与子运行共用。真实 HTTP/SQLite 的 F4b 服务端测试（GOV-009 迁移后）先红后绿 |

- DESK-URL：当前对话的终端输出中 HTTP(S) 地址成为显式按钮，点击后在该对话自己的浏览会话中打开：复用闲置会话或新分配，走与地址栏相同的导航，站点确认与私网限制不变（回环地址返回 BRW-021 并提示）。会话忙时不抢占，提示稍后再试。真实服务端测试先红后绿。

### PAR-02（GOV-01）：迁移执行器按最高版本跳过，合并进来的低号迁移被静默跳过

执行器原来只执行版本高于 `MAX(version)` 的迁移。各分支各自编号，例如治理分支到 v040、停放的 M9/M10 用 v034–v039；一个已经记到 v040 的库，之后合入的 v032 之类低号迁移不会执行，也不报错。改为按"已应用集合"执行：凡是 `schema_migrations` 里没有记录的版本都按升序执行，各自一个事务；同一份迁移表里出现重复版本号时，在执行任何迁移之前以 STO-043 拒绝。版本号只要求唯一并在[迁移版本预留表](integration-progress.md#migration-reservations)登记，不要求连续或递增；v040 保留原号。真实 SQLite 文件测试 `a_migration_merged_below_the_recorded_version_still_runs` 与 `a_migration_list_that_repeats_a_version_is_refused_before_anything_runs` 先红后绿。

### SCHED-FAIL-01：定时任务无法开始时不留运行记录

`execute_schedule_job_with_timeout` 在加载技能（`get_skill`）或新建对话（`create_scheduled_conversation`）失败时用 `?` 提前返回，此前没有写任何 `ScheduleRunRecord`：任务历史里什么都没有，`last_status`/`run_count` 不变，任务一直处于到期状态，每次轮询只记一条日志。移植停放分支 23788b85 的通用修复（不含远程控制代码）：这两步移入 `prepare_schedule_run`；失败时写一条失败记录（`run_id` 为空、错误码取自该错误），并经正常路径同一个 `finish_schedule_run` 推进到下一次触发，错误仍返回并记日志。真实 SQLite 文件测试 `a_scheduled_run_that_cannot_read_its_conversation_records_a_failed_run` 先红后绿。

<a id="adr-renum-01"></a>

### ADR-RENUM-01（DOC-01）：本分支 ADR 编号与主线冲突

主线已把 ADR-011 用于“Web 壳取消口令解锁（含局域网）”，本分支的 ADR-011（kernel 行数上限）、ADR-012（可选模型取自实时 NOEXP 目录）、ADR-013（第一波功能的四项默认）与之重号，合并后同一编号会指向两条决定。本分支三条顺延为 ADR-012、ADR-013、ADR-014，按 013→014、012→013、011→012 的顺序替换，文档、锚点、代码注释、测试与基准脚本中的引用一并改写。ADR-015 预留给多 bot 群聊分支（群聊成员可使用不同模型），此处不占用。主线 ADR-011 的正文随合并进入。

<a id="kernel-cap-01"></a>

### KERNEL-CAP-01（GOV-01）：kernel 上限改为合计 2,500 行，并由检查脚本强制

2026-12-02 用户决定（D3）把 kernel 行数上限从 1,500 改为 2,500。用户没有说明按单个文件还是按总量计，在用户另行说明前取较严格的总量读法：`crates/kernel/src` 下全部 `.rs`（含子目录）合计不超过 2,500 行。此前 AGENTS.md 称其为硬约束，`pnpm check` 却没有任何一项检查总量。新增规则 15（`scripts/check-kernel-total.mjs`），超过即阻断；`scripts/metrics.mjs`、应用内代码指标页与 `multitask_full_e2e` 的预算断言改用同一上限。`tests/check-script.test.mjs` 的 `[KERNEL-CAP-01]` 用临时目录中 2,500 行与 2,501 行的 kernel 先红后绿；在真实仓库把上限临时改为 1,400 时 `node scripts/check.mjs` 报 1,453 行并以 1 退出，恢复后 0 错误。[ADR-012](integration-progress.md#adr-012)

<a id="doc-02"></a>

### DOC-02（DOC-01）：治理分支文档收敛为五份

本分支仍有十一份文档，主线已由 DOC-01 收敛为 CHANGELOG、fix-ledger、glossary、integration-progress、repair-plan 五份；保留旧结构会让合并时每份被删文档都与主线冲突。按主线 d37bc06e、48c2b400、55cfedc9 的对应关系蒸馏：ADR-001..014 与 GOV 任务池（重复的 GOV-023、GOV-038 各留较新一条）进 integration-progress，本分支改写过的基准行（网关主线与辅助调用、T4、R10a、R15a）进其验收口径；现行网关契约按 ADR-013 改写后进 repair-plan；治理运行记录精简后进 CHANGELOG 的整合历史；integration-progress 中重复的 SIDE-01、UX-01 行各留较新一条；命令数据契约的拥有位置改为 `crates/app/src/command.rs`（GOV-040）。主线 DOC-01 一并带入的 ACCT-01 及其台账条目属于主线独有内容，未搬入，随合并进入。删除 architecture-governance、benchmark、execution-manual、execution-prompts、executor-spec 与 governance/run-2026-12-02，基准脚本与源码注释改指 `docs/<name>.md@34ff896`。仓库没有文档链接检查脚本，用临时脚本核对 README、AGENTS 与 docs 下全部相对链接和锚点：删除后共 270 个链接，失效的 48 个均指向被 `.gitignore` 忽略、未入库的 `bench/results/**/*.log` 证据，与改动前快照相同，没有新增失效。

<a id="git-union-01"></a>

### GIT-UNION-01（DOC-01）：CHANGELOG 并行追加在合并时必然冲突

各分支都在 `docs/CHANGELOG.md` 同一节顶部追加条目，合并时 Git 把两边的新增行报为冲突，而正确结果总是两边都保留。新增 `.gitattributes`：`docs/CHANGELOG.md merge=union`，合并时两边新增的行都保留、不再报冲突。union 只适用于纯追加；若两边改写了同一条，合并后需人工检查是否出现两个版本。

<a id="acct-plan-01"></a>

### ACCT-PLAN-01（ACCT-01）：NOEXP 账户接入方案登记

用户确认客户端为 ai.noexp.net 附属产品，要求登录后自动创建 Key 并发放内测额度。公开 `/api/v1/settings/public` 与前端路由确认网关为 sub2api 定制版，已有登录、TOTP、`/keys`、`/redeem`、Stripe 收银台和管理员 API Key。决定：管理员权限只留在网关；网关新增 `/api/v1/client/bootstrap` 与 `/client/account`，客户端经浏览器授权登录。契约、验收、状态分别见 [ACCT-01](repair-plan.md#acct-01)、[验收](integration-progress.md#acct-evidence)、[进度](integration-progress.md#current-status)。仅文档，无代码。

<a id="acct-live-01"></a>

### ACCT-LIVE-01（ACCT-01 / GW-01）：用现有 Key 跑通整套流程

在账户接口上线前，以应用已保存的 NOEXP Key 对真实网关跑通现有系统流程，作为 ACCT-01 接入前的基线。

- 自动化（仅文档改动，代码同 291798e）：`pnpm check` 12/12；`pnpm test` Node 232/232，Rust 在 `crates/app/tests/backend_regressions.rs` 4 项失败（`save_config` 回环网关被拒，属 GATE-01 旧测试契约），之后的 Rust 目标未执行；`node bench/run.mjs` 必过 52 过/2 失败（W1、S1）/2 跳过，计分 34/3/5（B7、T4、L1 p95 170.3ms）。沙箱内首跑因禁止回环监听与写 `.git/hooks` 失败，已在沙箱外重跑。check `bench/results/integration-2026-12-02/acct-live-check.log`（本地证据，未入库） · test `bench/results/integration-2026-12-02/acct-live-test.log`（本地证据，未入库） · bench `bench/results/integration-2026-12-02/acct-live-bench.log`（本地证据，未入库）
- Web 真实网关：空状态、WebSocket 回复、切换 HTTP 回复、`max` 档、打开目录后读文件工具续接、停止生成、无效 Key 的 NET-401 均通过。记录（存档 `client@bd7762a:bench/results/integration-2026-12-02/acct-live-web.json`）
- 未测：局域网第二台设备、图片输入、WebSocket 回落、逐档五档（本批仅 `max`）。
- 桌面原生：**未测**。调试应用包（`ai.noexp.workspace`）以隔离目录 `.claude/acct-live-desktop` 启动成功、界面为空库无 Key，但验收驱动无法把输入送进原生 WebView（后台按键部分丢失，后续按键与点击无效），全屏控制被另一会话占用；用户决定本批记为未测，未保存 Key、`run_trace` 0 行。复验步骤见记录（存档 `client@bd7762a:bench/results/integration-2026-12-02/acct-live-desktop.json`）。
- 本批发现：[SRV-ISO-01](#srv-iso-01)、ACCT-BAL-01、WS-CKPT-01；运行记录不含实际传输方式，无法从证据区分 HTTP 与 WebSocket；无效 Key 保存时不校验。

<a id="acct-bal-01"></a>

### ACCT-BAL-01（ACCT-01 / GW-01）：`balance_usd` 恒为 0 且无真实来源

`GlobalConfig.balance_usd` 为非可选 `f64`，默认 0.0，产品代码无任何网关余额来源写入，却随运行结束事件下发、并在设置保存时回写。界面当前未渲染，故无可见假值，但违反"每个数字都有真实来源"。处置随 ACCT-01：改为可选并只由 `/api/v1/client/account` 写入，或在接入前删除字段及其传递。

结论：删除字段（台账允许的选项之一；用户 2026-12-02 决定其余开放问题按设计默认，设计取删除）。迁移 v051（`drop_balance_usd`；账户分支原为 v044，NC-CL-10 合并时因 P1 已用 v044–v050 改为 v051，已登记[迁移版本预留](integration-progress.md#migration-reservations)）删除 `global_config.balance_usd` 列；`GlobalConfig`、`RunDonePayload`、`RunOutcome` 去掉该字段，存储层不再读写、不再校验它，运行结束与取消时不再为它读配置（取消路径因此少一次密钥读取）；前端删除 `run:done` 回写配置与设置保存、测试连接时带回的 `balanceUsd`，`useRunEvents` 不再需要 `setConfig`。绑定重新生成，无 `bigint`。降级到旧客户端的数据库读不回该列，版本仍为 0.1.0，按设计接受。界面在 ACCT-SUMMARY-01 接入账户接口之前不显示任何余额。

先失败的测试：`crates/store/tests/terra_migration.rs` 的 `real_v19_database_migrates_drops_the_stored_balance_and_preserves_historical_model_usage_and_shared_secrets`（真实 v19 SQLite 文件写入 `balance_usd=14.5`，打开后 `get_config` 的 JSON 仍含 `"balanceUsd":14.5`）；`crates/server/tests/dual_shell_parity.rs` 在桌面与 HTTP 两种外壳里各跑一次回环 Responses 对端对话，桌面外壳的 `save_config` 结果含 `balanceUsd` 而失败。改写的测试：`crates/store/src/tests.rs`（新库无该列、配置 JSON 无该键）、`crates/app/src/tests_dispatch.rs`、`crates/server/tests/http_shell.rs`（配置结果无该键）、`crates/core/src/tests/streaming.rs` 与手动验收 `agentic.rs`（`run:done` JSON 无该键）、`crates/kernel/tests/run_event_names.rs`、`crates/app/tests/backend_regressions.rs`、`crates/store/tests/gray_gateway.rs`、`tests/streaming-raf-coalescing.test.mjs`（样例去掉该字段）。

#### 2026-12-02 ACCT-BAL-01 结果

`pnpm check` 18 项 0 错误；`pnpm test` 通过（前端 337/337，Rust 工作区与灰度一轮全部通过）。两项先失败的测试实现后通过：v19 库打开后 `PRAGMA table_info(global_config)` 无 `balance_usd`、`global_user_rules` 保留、配置 JSON 无 `balanceUsd`；双外壳对话的 `save_config` 结果与 `run:done` 在两种外壳里都不含 `balanceUsd`，两外壳结果一致。`node bench/run.mjs`：必过 54 过/0 失败/1 跳过（M14b，缺浏览器隔离环境），计分 37/1/4；唯一计分失败 T5（钥匙串诊断在降级文件被换成目录后报 STO-012 而不是 STO-013）在 main `677aa0e3` 上通过，本项未改密钥代码，推测由本分支此前 NC-CL-01 评审修正二的分槽文档引起（写入前先读降级文件，读目录即报 STO-012；未单独复现），留给 NC-CL-01 处理。test `bench/results/integration-2026-12-02/acct-bal-01-test.log`（本地证据，未入库） · bench `bench/results/integration-2026-12-02/acct-bal-01-bench.log`（本地证据，未入库）。未测：桌面与 Web 真机四态（本批由子代理执行，未读取应用已保存的网关凭据，未在真实应用里走设置保存与真实网关对话）。

<a id="sto-doc-01"></a>

### STO-DOC-01（ACCT-01 / GW-01）：钥匙串单条目的结构化文档收尾

原因：[NC-CL-01](#nc-cl-01) 评审修正二已把唯一钥匙串条目 `ai.noexp.workspace` / `gateway_api_key` 改为按网关源分槽的 v1 文档（原始值迁入官方槽、写回失败不动原值、STO-025/026 不覆盖、字段级删除、降级文件按槽并入）。NC-CL-03 剩下的缺口：槽里不记录 Key 的来源，账户登录（ACCT-BOOT-01）之后无法区分手填 Key 与应用领取的 Key；0600 降级文件用截断后原地写入，写到一半崩溃会留下残缺文件，降级文件的位置若是一个符号链接，密钥文档会写进链接指向的任意文件；文件模式下原始值降级文件读出后不改写成文档；文件模式下每次写入前先重读文件，文件被换成目录时报的是读取失败 STO-012 而不是写入失败 STO-013（基准 T5 因此失败）；`MemorySecretStore` 另存一份裸字符串，与分槽规则是两套实现；缓存里的条目值是裸 `String`，`GatewayDocument` 的派生 `Debug` 会把 Key 打印出来。

修法：
- 槽内新增 `key_source` 字段：保存 Key 一律写 `"manual"`（目前只有设置里手填和分槽前原始值两种来源），清除 Key 时与 `api_key` 一起删除；解析时非字符串的 `key_source` 报 STO-026。`device_id` 与 `oauth` 按方案在 NC-CL-05/06 有调用者时再加。
- 降级文件改为原子替换：写入同目录的 `.noexp_secret.tmp`（`create_new` 独占创建、权限 0600，不跟随已有文件或链接）、`sync_all`、再 `rename` 覆盖；失败报 STO-013 并清理临时文件。宫殿密钥文件（ADR-017）走同一个写入函数，仍按原值存取。
- 降级文件里的分槽前原始值在首次读取时改写为 v1 文档（键为本构建的源，`key_source` 为 `manual`）；改写失败时文件保持原值、本次仍用读到的值，记 STO-013 告警。
- 文件模式的写入以本存储上次读写的文档为底，不再每次重读文件（已由下方 NC-CL-03 评审修正撤回：改回每次重读，目录按写入失败报告）。
- `MemorySecretStore` 改为持有同一个 `GatewayDocument`，走本构建的槽；`KeyringSecretStore` 缓存的条目值用 `kernel::Secret` 包装；`GatewayDocument` 的 `Debug` 只列出槽名。
- 与方案的差异：方案写的 `secrets/{mod.rs, entry.rs, document.rs}` 目录拆分未做。现有 `secrets.rs`（923 行）与 `secret_document.rs`（221 行）已按引擎与文档分开且都在 1000 行内，`pnpm check` 与 AGENTS.md 的 `for_file_backend` 白名单写的就是 `crates/store/src/secrets.rs` 这个路径。方案的 STO-019/STO-020 在 NC-CL-01 中已落为 STO-025/STO-026（019、020 已被占用），沿用。方案 §4 的 `gateway_slot`、`update_gateway_slot`、`ensure_device_id` 三个 trait 方法此时没有产品调用者，留给 NC-CL-05/06。

先失败的测试：`crates/store/src/secret_document_tests.rs` 新增 `a_saved_key_is_marked_manual_and_clearing_it_drops_the_mark_with_it`、`debug_output_never_shows_a_key`，`a_pre_slot_value_becomes_the_legacy_origins_slot_and_is_marked_for_rewrite` 与 `slots_are_independent_and_unknown_fields_survive_a_rewrite` 改为断言 `key_source`；`crates/store/src/secrets_tests.rs` 新增 `a_pre_slot_fallback_file_is_rewritten_as_a_document_on_first_read`、`the_fallback_file_is_replaced_whole_never_written_through_a_link`（旧实现把文档写进了链接指向的文件）、`a_fallback_file_that_cannot_be_replaced_is_reported_as_a_write_failure`（旧实现报 STO-012），三项既有分槽测试改为断言 `key_source`。改前 `cargo test -p store --lib secret` 9 项失败、10 项通过。随之更新期望文档的测试：`crates/store/tests/gray_gateway.rs`、`crates/app/tests/palace_key_file.rs`。

#### 2026-12-02 STO-DOC-01 结果

`pnpm check` 18 项 0 错误；`pnpm test` 通过（前端 337/337，Rust 工作区与灰度一轮全部通过）。`cargo test -p store` 与加 `--features kernel/gray-gateway` 一轮均通过（库内 48 项）；`cargo test -p app --test palace_key_file --test diagnose_keychain_truth` 两种构建通过。`node bench/run.mjs`：必过 54 过/0 失败/1 跳过（M14b，缺浏览器隔离环境），计分 37/1/4；ACCT-BAL-01 结果里记下的 T5 计分失败现已通过（降级文件被换成目录后诊断报 STO-013）；本次唯一计分失败为 L1 首字前延迟 warm p95 151.0 ms，目标 150 ms，本项未改运行或发送路径，判断为本机计时波动，未复跑确认。test `bench/results/integration-2026-12-02/sto-doc-01-test.log`（本地证据，未入库） · bench `bench/results/integration-2026-12-02/sto-doc-01-bench.log`（本地证据，未入库）。未测：桌面与 Web 真机四态，以及真实系统钥匙串里分槽前原始值的迁移（本批由子代理在隔离工作树执行，未读取应用已保存的网关凭据；自动化测试不碰真实钥匙串）。

#### 2026-12-02 NC-CL-03 评审修正

评审确认的问题：（1）钥匙串读取失败后，缓存只来自本构建的降级文件，之后的写入以它为底整条覆盖或删除共享条目，另一构建的槽丢失；（2）删除最后一个 Key 时钥匙串删除失败，只删降级文件就返回成功，下次启动旧 Key 从钥匙串回来；（3）钥匙串写入失败时降级文件存整份文档，另一构建的 Key 被复制进本构建的数据目录，之后还可能把对方已删除的 Key 并回条目；（4）文件模式以缓存为底写入，较新（STO-025）或无法解析（STO-026）的文件被旧文档覆盖；（5）原子写入的 `<文件>.tmp` 在崩溃后残留，删除与恢复路径都不清理（宫殿密钥文件同样）；（6）用户决定 a 之后官方版与灰度版可以同时运行，各自以启动时的缓存写回整条条目，互相覆盖对方的槽。

修法：
- 写入钥匙串前先重读条目（`KeyringProvider::get_password_before_write`），只改本构建的槽再写回，其他槽以条目当前内容为准；这次重读不计入每进程一次的加载读取（STO-017 只管加载）。重读失败时条目内容未知，不写也不删条目，改动只进本构建的降级文件，记 STO-010 并显示 `keychainDegraded`。
- 降级文件只存本构建的槽；没有本构建槽的空文档就是一次没能到达钥匙串的删除，下次钥匙串可用时据此清掉条目里的本构建槽，删除不会失效。`absorb_fallback` 只取本构建的槽，旧版本降级文件里别的槽一律忽略。
- 文件模式每次写入前重读文件，STO-025/026 照报且文件原样保留；读到这类错误后缓存记为不可读。降级文件的位置是目录时不当作文档，替换失败按写入失败 STO-013 报告（基准 T5）。
- 删除降级文件时一并删除 `.tmp`；钥匙串模式首次加载时清掉上次崩溃留下的 `.tmp`。宫殿密钥删除走同一路径。
- 降级文件读写搬到 `crates/store/src/secret_file.rs`（`secrets.rs` 的子模块），`secrets.rs` 保持在 1000 行内。

先失败的测试：`crates/store/src/secrets_tests.rs` 新增 `a_write_after_a_failed_keychain_read_keeps_the_other_builds_slot`、`a_failed_keychain_delete_of_the_last_key_stays_deleted_after_a_restart`、`a_running_build_never_overwrites_a_slot_the_other_build_saved_after_it_started`、`a_stale_other_slot_in_an_old_fallback_file_never_brings_back_a_deleted_key`、`the_file_backend_never_overwrites_a_newer_or_unreadable_document`、`a_temporary_copy_left_by_a_crash_is_removed_on_delete_and_on_keychain_load`，`a_keychain_write_failure_keeps_every_slot_in_the_0600_fallback_file` 改为 `a_keychain_write_failure_puts_only_this_builds_slot_in_the_0600_fallback_file`；`secret_document_tests.rs` 的并入测试改为只取本构建槽，新增 `only_slot_keeps_just_that_origins_slot`。改前（文档模块先补 `only_slot` 与只取本槽的并入）`cargo test -p store --lib secret` 7 项失败、19 项通过。`crates/store/tests/secret_configuration.rs` 与 `crates/app/tests/diagnose_keychain_truth.rs` 的计数钥匙串把写入前重读与加载读取分开计数。

<a id="ext-open-01"></a>

### EXT-OPEN-01（ACCT-01 / GW-01）：唯一的系统启动器

原因：账户功能要从桌面打开网关页面（充值，以及后续的 Key 页与 MCP 连接页），而打开目录的系统调用只在 `workspace_git/folder_picker.rs` 的 `reveal` 里，且接受任意参数。再写一个打开 URL 的函数就是同一件事的第二份实现；把界面传来的字符串直接交给 `open` 又可能打开 `file://`、外部主机或带用户信息的地址。界面上的设备名也需要一个真实来源。

修法：
- 新文件 `crates/drivers/src/open.rs`：唯一的启动器 `open_target(Target::Directory | Target::HttpsUrl)`（macOS `/usr/bin/open`、其他 Unix `xdg-open`、Windows `ShellExecuteW`，Unix 上 30 秒超时）。`folder_picker::reveal` 删除，`LocalWorkspaceHost::reveal_directory` 改调 `open_directory`，失败仍为 WKS-036。
- `drivers::open_https_url(url)`：用 `url` 解析器校验，scheme 必须是 https、不带用户信息、主机与端口等于 `kernel::GATEWAY_ORIGIN`，否则 ACC-117（Bug）；校验通过后若 `NOEXP_TEST_MODE` 开启也返回 ACC-117；所有拒绝都发生在启动进程之前。启动失败或启动器报错为 ACC-116（Transient）。
- `drivers::suggested_device_name()`：系统主机名（`gethostname`，Cargo.lock 中已有的 1.1.0）去首尾空白；为空或不是 UTF-8 时返回 `None`，不编造名称。
- app：新 `account` 域（`command_registry/account.rs`、`dispatch_account.rs`、`account/mod.rs`）。`noexp_account_status`（两种外壳，不发网络请求）返回 `{suggestedDeviceName, pages{purchase}}`，页面地址只在 Rust 里由 `GatewayPage::url()` 从 `GATEWAY_ORIGIN` 计算一次；`open_noexp_page{page}` 为 desktop_only，经 CRATE-01 的唯一入口 `invoke_command` 到达。
- 前端：`src/core/transport/accountCommands.ts`；设置抽屉里网关卡片与 Key 区块之间的 `AccountSection`，目前只有充值：桌面为按钮，调 `openNoexpPage`；Web 为 `<a target="_blank" rel="noopener noreferrer">`。读取中 `aria-busy`，读取失败用 `role=alert` 给出错误码；ACC-116 由 `src/core/errors` 译为三语说明，并显示链接与复制按钮。新命名空间 `catalog/account.ts`，三语；术语表增加 `ACC` 前缀。
- 与方案的差异：`GatewayPage` 目前只有 `Purchase`，`AccountStatus` 目前只有 `suggestedDeviceName` 与 `pages.purchase`；方案的 `keys`、`connections` 两页及其余状态字段随有界面调用者的组（ACCT-SIGNIN-01、ACCT-SUMMARY-01）加入（不为将来写代码）。`suggestedDeviceName` 方案列在 NC-CL-05，按本批任务在此组加入，调用者是 `noexp_account_status`；界面上预填它的设备名输入框随 ACCT-SIGNIN-01 加入。方案写的 Tauri 包装 `bridge_account.rs` 不再需要：CRATE-01 之后桌面只有 `invoke_command` 一个入口。

先失败的测试：`crates/drivers/tests/open_launcher.rs`（改前 `open_https_url` 不存在，编译失败；实现后 `file:///`、`http://`、`https://evil.example`、以网关主机为前缀的外部主机、`u@` 与 `u:p@` 用户信息、非默认端口、非 URL 都是 ACC-117 且各自给出原因，测试模式下合法的网关页面也是 ACC-117；全程开启测试模式，不启动任何进程，灰度构建一轮同样通过）；`crates/drivers/src/device_name.rs` 的两项单元测试（空白、空值、非 UTF-8 主机名不给建议）；`crates/app/src/command_registry.rs` 的 `open_noexp_page_is_desktop_only` 与 `noexp_account_status_lists_this_builds_gateway_pages_over_http`（改前命令未声明而失败）；`tests/account-purchase-link.test.mjs`（真实 server 进程的 `noexp_account_status` 给出 `https://ai.noexp.net/purchase`，HTTP 外壳调用 `open_noexp_page` 是未知命令，三种语言下 Web 渲染新标签页链接、桌面渲染按钮，读取中与读取失败不渲染链接；改前 `AccountSection` 不存在而失败）。`reveal_workspace` 的既有测试（`crates/server/tests/desktop_envelope_contract.rs`）不变并通过。

#### 2026-12-02 EXT-OPEN-01 结果

`pnpm check` 19 项 0 错误。`pnpm test`：typecheck 通过；前端 357 项中 356 过，唯一失败 `tests/ssh-environment-real.test.mjs` 的 `[SSH-01-UI] at 390px ...`（等待释放的主机显示为已停止超时，本项未改 SSH 代码），单独复跑该文件 12/12 通过；随后 `pnpm test:rust`（含灰度一轮）全部通过，并与 `tests/packaging-and-docs.test.mjs`、`tests/account-purchase-link.test.mjs`、`tests/i18n-catalog.test.mjs` 同批复跑 20/20 通过。`cargo test -p drivers --test open_launcher` 官方与加 `--features kernel/gray-gateway` 两种构建都通过。`node bench/run.mjs`：必过 54 过/0 失败/1 跳过（M14b，缺浏览器隔离环境），计分 38 过/0 失败/4 跳过；S1 全量测试前后钥匙串条目数 0 -> 0。test `bench/results/integration-2026-12-02/ext-open-01-test.log`、`ext-open-01-test-rust.log`（本地证据，未入库） · bench `bench/results/integration-2026-12-02/ext-open-01-bench.log`（本地证据，未入库）。未测：桌面与 Web 真机四态（本批由子代理在隔离工作树执行；桌面点击充值会在用户的真实浏览器打开 `https://ai.noexp.net/purchase`，ACC-116 需要让系统启动器失败，均留给人工验收）。

<a id="ws-ckpt-01"></a>

### WS-CKPT-01（WS-01）：回合检查点失败只进运行记录

工作区位于外层仓库被 `.gitignore` 忽略的子目录时（本批 `.claude/acct-live-profile/ws`），每回合 `turn_checkpoint_failed` GIT-008（`git add -A` 临时索引被忽略规则拒绝），界面无任何提示，回滚能力实际不可用。应向用户显示降级并记日志，并评估此类目录是否应作为独立仓库或明确关闭检查点。


<a id="srv-iso-01"></a>

### SRV-ISO-01（GATE-01 / PLAT-01）：服务端指定 `--db` 仍导入用户真实旧数据

2026-12-02 ACCT-LIVE-01 准备隔离验收时，以 `NOEXP_SECRET_BACKEND=file` 和 `--db <隔离目录>/noexp_workspace.db` 启动 HTTP 壳。日志出现 STO-015 与 STO-011：`~/Library/Application Support/ai.prism.workspace/prism_workspace.db` 被复制进隔离目录，旧库中的明文网关 Key 被迁入该目录的文件凭据。源数据保留未改。原因是 `crates/server/src/lib.rs` 只按文件名等于默认名判断，随后 `migrate_default_legacy_data_if_needed` 对非默认目录回落到用户真实的旧数据目录。应只在目标目录就是默认数据目录时迁移，与桌面端 `NOEXP_DATA_DIR` 跳过迁移的行为一致。被污染的拷贝已删除；验收改用非默认文件名 `acct-live.db`。待写失败测试后修复。

<a id="preview-cdn-01"></a>

### PREVIEW-CDN-01（UX-01）：预览静默拦截外部 https 脚本

`PREVIEW_SANDBOX_CSP` 的 `script-src` 只有 `'unsafe-inline'`，模型生成的网页或小游戏以 `<script src="https://…">` 引入 Three.js 等库时被浏览器拦截，作品空白；预览桥只监听冒泡的 `error`，资源加载失败与 CSP 违规都不会进入预览控制台。用户 2026-12-02 决定允许 https 脚本。修复：`script-src` 增加 `https:`（`connect-src 'none'` 与 `sandbox allow-scripts` 不变）；桥在捕获阶段报告脚本与样式加载失败，并报告 `securitypolicyviolation`。失败测试：真实服务端 `/__preview_sandbox` + 隔离 Chromium。

<a id="prompt-full-01"></a>

### PROMPT-FULL-01（GW-01）：系统提示词要求简短，未硬性要求代码完整

L1 v2 第 9 条为 "Lead with the result. Be brief."，只要求可预览作品放在一个完整代码块中，未禁止省略号、占位注释或分段省略。用户要求严格要求完整输出。修复：第 9 条改为说明文字可简短但代码与作品必须完整、禁止占位与省略，网页和小游戏输出为单个可直接运行的 HTML 文件。

<a id="out-cont-01"></a>

### OUT-CONT-01（GW-01）：达到输出上限时不续写

网关以 `status: incomplete` 结束且原因为 `max_output_tokens` 时，`crates/net/src/responses/events.rs` 直接返回错误，运行以失败结束，长网页或游戏停在半截。修复：仅对该原因自动续写有限次，拼入同一条回复并向用户显示续写次数；其他未完成原因仍报错。


<a id="ux-unlock-01"></a>

### UX-UNLOCK-01（UX-01）：解锁页不接受终端打印的完整链接

不带令牌打开 Web 壳（例如浏览器先于服务启动完成就打开）会进入解锁页。终端最显眼的是 `Open (single-use token): http://…/#token=…` 整条链接，但把它粘进解锁框会被当成口令原样提交，返回"口令无效"；用户只能找第三行的会话口令。用户 2026-12-02 决定保留解锁关口、只改体验。修复：解锁框接受整条链接，复用 `extractBootstrapTokenFromUrl` 取出令牌后交换；三语提示说明两种都可粘贴。会话、CSRF、Host/Origin 与限速不变（基准 D1–D5）。

#### 2026-12-02 PREVIEW-CDN-01 / PROMPT-FULL-01 / OUT-CONT-01 / UX-UNLOCK-01 结果

均先写失败测试再修：`tests/preview-external-script.test.mjs`（真实 `/__preview_sandbox` + 隔离 Chromium，修前预览控制台收不到任何报告）、`l1_protocol_v2_template_exact_byte_snapshot` 新增断言（修前含 "Be brief."）、`crates/net/src/responses/tests/continuation.rs` 三项（修前续写与上限两项失败，其他原因一项本就通过）、`tests/web-unlock-link.test.mjs`（修前粘贴整条链接提示口令无效）。续写使用新码 NET-017（NET-016 已用于 WebSocket 恢复）。真实网关：Terra 按新提示词生成 422 行完整单文件 Three.js 游戏，经真实沙箱在隔离 Chromium 中加载 jsdelivr 并可操作（分数 0→41）；Claude 内置浏览器面板以 `ERR_BLOCKED_BY_CLIENT` 拦截沙箱页，不能用于预览验收。OUT-CONT-01 真实网关未测（客户端无法得知网关默认输出上限）。记录（存档 `client@bd7762a:bench/results/integration-2026-12-02/full-output-live.json`）

<a id="auth-open-01"></a>

### AUTH-OPEN-01（UX-01 / M9-01）：Web 壳取消口令解锁，含局域网

用户 2026-12-02 明确要求删除解锁页，确认范围包括 `--lan`，已被告知局域网设备将可直接操作本机。决定见 [ADR-011](integration-progress.md#adr-011)，替代 UX-UNLOCK-01。修复：`GET /api/auth/session` 无有效 Cookie 时签发新会话；删除会话口令、一次性令牌、`/api/auth/exchange`、失败限速、口令 Bearer 与启动横幅中的令牌和口令；前端删除解锁页与 401 解锁流程，会话过期时自动重新签发。Cookie、CSRF、Host/Origin、回报令牌保留。失败测试：直接打开 Web 壳无需任何输入即可使用。


#### 2026-12-02 AUTH-OPEN-01 结果

失败测试 `tests/web-open-session.test.mjs`：修前直接打开出现解锁页，修后进入应用、签发会话可执行命令、缺 CSRF 仍 403。会话相关 Node 与 server Rust 测试通过（server 另有 2 项卡在旧网关契约：回环网关地址、`gpt-4.1` 建对话，未到会话步骤之外）。全量：check 12/12、Node 234/234；Rust 仍为 `backend_regressions` 4 项已知旧契约失败。基准必过 51/2/2（W1、S1，同基线），D1 改口径、D5 删除。真机：重启后带旧 Cookie 的标签页直接进入，32 个请求 200，真实网关回复 `OPEN_SESSION_OK`。记录（存档 `client@bd7762a:bench/results/integration-2026-12-02/auth-open-live.json`）。局域网第二台设备未测。

<a id="merge-main-01"></a>

### MERGE-MAIN-01（GW-01）：合并主线后自动续写请求不带会话模型

主线 OUT-CONT-01 按主线的 `ModelStreamRequest`（没有 `model` 字段）和 `StreamAttemptError`（没有 `retry_after`）构造续写请求与 NET-017 错误；本分支的请求带会话自己的目录模型（ADR-013），错误带网关 Retry-After（GOV-018）。合并后 `net` 不能编译；若续写请求照常写成默认模型，选了其他目录模型的会话在续写时会换成 `gpt-6.1-terra`。修复：续写请求沿用原请求的 `model`，NET-017 不带 Retry-After。`crates/net/src/responses/tests/continuation.rs` 的续写用例改为非默认模型 `gpt-6-luna`（本地对端提供含该模型的目录），断言两次请求都用它；以默认模型构造续写时该断言失败。

<a id="merge-main-02"></a>

### MERGE-MAIN-02（GOV-01）：主线新增的 Node 测试引用已删除的服务端构建辅助

主线 PREVIEW-CDN-01 与 AUTH-OPEN-01 新增的 `tests/preview-external-script.test.mjs`、`tests/web-open-session.test.mjs` 从 `tests/helpers/server.mjs` 取 `buildServer`；本分支 GOV-027 已把服务端构建与定位收为 `scripts/lib/server-binary.mjs` 一处并删除该文件。合并后两个测试在加载时即报 `ERR_MODULE_NOT_FOUND`，什么都没执行。修复：两者改用 `serverBinary().path`，不恢复第二份构建辅助。修后两项在真实服务端与隔离 Chromium 中通过。

<a id="int-main-01"></a>

### INT-MAIN-01（DOC-01 / GATE-01）：客户端 main 合入集成分支

用户 2026-12-02 经审计会话决定：本分支为集成线，main 合入后由 main 快进。合并只做冲突处理：文档引用钉在本分支的 `@34ff896`；Web 解锁以主线 AUTH-OPEN-01 为准；五份文档以本分支文本为底并补入主线独有内容（ACCT-01、ADR-011、主线台账条目）；union 合并造成的 CHANGELOG 整合历史重复一份已删。合并后暴露的不兼容见 [MERGE-MAIN-01](#merge-main-01)、[MERGE-MAIN-02](#merge-main-02) 与下条。

#### 2026-12-02 AUTH-OPEN-01 合并后收尾

主线删除了 `/api/auth/exchange`、一次性令牌与会话口令，本分支在分叉后新增或改写的测试仍走旧流程：13 个 Node 测试文件用 `exchange`、`exchangeAccessCode`、`bootstrapToken`、`accessCode` 或 `#token=` 链接进入，GOV-026 的解锁页 Dialog 用例引用已删除的 `WebUnlockScreen`，`dual_shell_parity.rs` 的草稿断言用到主线随解锁一起删掉的 `json!` 导入；主线自己的 `http_shell.rs` 第 5 步仍断言无 Cookie 的 `GET /api/auth/session` 返回 401，而该请求现在签发会话（200）。修前抽查 4 个文件 8 项中 6 项失败（GOV-026 用例整文件因导入失败）、server 测试不能编译、`http_shell` 1 项失败；修后全部改为直接签发会话（`GET /api/auth/session` 或 `ShellClient.openSession()`），删除解锁页用例与其文档描述，`tests/web-open-session.test.mjs` 通过。基准 A2 的文字不再写令牌交换。

<a id="kernel-cap-02"></a>

### KERNEL-CAP-02（GOV-01）：kernel 上限按单个文件 1,500 行，不设合计上限

2026-12-02 用户当面澄清 D3：kernel 上限按单个文件计，`crates/kernel/src` 下每个文件（含子目录）不超过 1,500 行，不设合计上限。[KERNEL-CAP-01](#kernel-cap-01) 的合计 2,500 行读法由本条取代。规则 15 改为 `scripts/check-kernel-files.mjs`，逐文件报告 `kernel-file-size`；全仓 1,000 行规则（规则 1）跳过 kernel 的 `.rs` 文件，每个文件只有一条体量规则。`scripts/metrics.mjs` 报告 kernel 合计（仅为测量）、最大 kernel 文件对 1,500 行，以及不含 kernel 的最大文件对 1,000 行。应用内代码指标原先显示“合计 / 2,500”和百分比，现只显示 kernel 合计行数；其最大文件与规则 10 得分也不再计入 kernel 文件（`crates/app/src/code_metrics.rs`）。`multitask_full_e2e` 去掉合计不超 2,500 的断言，保留合计大于 1,000 的测量断言。`tests/check-script.test.mjs` 的 `[KERNEL-CAP-02]` 在临时目录中用 1,500 + 1,200 + 子目录 900 行（合计 3,600）通过、子目录文件 1,501 行阻断、非 kernel 文件 1,001 行仍由规则 1 阻断，修前因没有该规则而失败；`code_metrics` 新增单测修前最大文件取到 1,200 行的 kernel 文件而失败。真实仓库把单文件上限临时改为 500 时 `node scripts/check.mjs` 报 `crates/kernel/src/types.rs` 534 行并以 1 退出，恢复后 0 错误。[ADR-012](integration-progress.md#adr-012)

<a id="gc-mdl-01"></a>

### GC-MDL-01（GC-01）：群成员的模型按最近一次同步的目录校验

合入集成线后，保存群成员仍各自实时请求一次 `/v1/models` 并以 `NET-011` 拒绝目录外的模型，与会话、定时任务共用的唯一校验 `store::model_directory::require_offered`（[ADR-013](integration-progress.md#adr-013)）并存，且从未同步时也能保存非默认模型；`NET-011` 因此在两个生产文件里各有一种含义，`pnpm check` 规则 13 报错。修复：保存成员只经 `require_offered_model`，从未同步报 `MDL-001`，已同步但目录未列出报 `MDL-002`，均不保存。失败测试 `member_models_must_be_offered_by_the_synced_directory`：未同步时保存 `gpt-6-luna` 原先成功（红灯），修复后得到 `MDL-001`；同步只含 Terra 与 Astra 的目录后保存 Luna 得 `MDL-002`、保存 Astra 成功。原有两项群聊端到端测试与 `tests/group-chat-real.test.mjs` 改为先同步目录再保存成员，与界面只从已同步列表选模型一致。本轮开始时的实时目录检查保留，用于把已离开目录的成员标为不可用。红灯 `bench/results/integration-2026-12-02/gc-mdl-01-red.log`（本地证据，未入库） · 绿灯 `bench/results/integration-2026-12-02/gc-mdl-01-green.log`（本地证据，未入库）。

### GC-CODES-01（GC-01）：群聊日志码与集成线已分配的码冲突

群聊分支新增的日志码与集成线在其分叉后分配的码重号，违反"一个码一个含义"（check 规则 13）。合并时改号：RUN-073..076 改为 RUN-080..083，工具拒绝 RUN-077 改为 RUN-084，成员记忆提炼 MEM-021 改为 MEM-024；改号在合并提交 d225e782 中完成，规则 13 通过。


<a id="lan-harden-01"></a>

### LAN-HARDEN-01（用户决定 D2）：局域网暴露只由命令行 `--lan` / `--bind` 打开，局域网模式常驻提示

2026-12-02 用户决定 D2："Yes, remove it"。修前 `ServerConfig::from_env` 读取 `NOEXP_ALLOW_LAN=1` 与非回环的 `NOEXP_BIND_ADDR`，环境里残留这两个变量就会让服务端绑定 `0.0.0.0` 并对局域网签发免登录会话（ADR-011），用户每次启动时并没有亲手输入。修复：删除这两条环境变量路径；回环的 `NOEXP_BIND_ADDR` 全仓没有任何调用者（脚本、基准、桌面启动器都不设置它），一并删除。`NOEXP_ALLOWED_HOSTS` 只增加允许的 Host 头、不改绑定地址，保留。GOV-011 的 `NOEXP_ALLOW_LAN` 严格解析测试随之删除。`GET /api/auth/session` 新增 `lanMode`（服务端实际是否局域网模式），Web 界面据此在顶栏上方常驻三语提示，没有关闭按钮；读取失败时提示"无法确认"，不当作回环。失败测试：`crates/server/tests/server_lan_and_auth.rs` 的 `lan_environment_variables_do_not_expose_the_server_beyond_loopback` 以 `NOEXP_ALLOW_LAN=1`、`NOEXP_BIND_ADDR=0.0.0.0` 启动真实 `server` 二进制，修前横幅打印 LAN URL（红灯），修后只有回环横幅、局域网地址连不上、会话报告 `lanMode: false`；`tests/web-open-session.test.mjs` 的 `[LAN-HARDEN-01]` 以 `--lan` 启动真实服务端与构建产物，在隔离 Chromium 中修前找不到提示（红灯），修后中文提示出现、无按钮、刷新后仍在。README 的环境变量说明与"仍执行会话鉴权"的旧描述已改。
<a id="b7-01"></a>

### B7-01（B7）：HTTP 200 且内容是错误时不再自动重发

基准 B7（网关以 HTTP 200 返回 `{"error":{"code":"overloaded","type":"server_error",...}}`）期望“以失败终止，请求 1 次”，main 与集成线上都发出 3 次请求、1.5 秒后失败。原因：`crates/net/src/protocol.rs` 的 `gateway_response_error` 按错误体里的代码（overloaded、server_error、rate_limit 等）把这类错误标为可重试，运行循环随即退避重发；SSE 里第一段文字之前出现的同类错误事件同样会重发。修复：网关已经以 200 作答、只在内容里报告错误时，该次尝试一律不自动重发；代码只决定错误类别（暂时性或需用户处理），网关原文照常交给用户。自动重试只留给 HTTP 状态码本身表示的失败（5xx、429 按原规则，401 不重试）。`events.rs` 里“已接收后才不重试”的分支并入同一规则。失败测试 `crates/app/tests/run_lifecycle.rs` 的 `http_200_json_error_body_fails_once_without_resending` 用真实回环 Responses 网关与真实运行器：修前请求 3 次（红灯），修后 1 次、恰好一个失败终态、错误原文保留。`responses/tests/transport.rs` 中两条 200 业务错误的期望由“暂时性、可重试”改为“暂时性、不重试”。`node bench/run.mjs --only=B --quick`：B7 通过（1 次请求，0.01 秒失败），B1–B6、B10–B13 通过，B8/B9 因 --quick 跳过。
<a id="picker-race-01"></a>

### PICKER-RACE-01：文件夹选择器的首次列表晚到时覆盖用户已输入的路径

文件夹选择器打开时按当前绑定目录（未绑定时为主目录）浏览一次。这次应答若在用户输入路径之后才到，就把路径框改回它自己的目录；"浏览"在加载期间又是禁用的，用户能点下去时浏览的已是被改回的目录。手快的用户和 `tests/ssh-environment-real.test.mjs` 的 `[SSH-01-UI]`（390px）都会碰到，后者以 "the picker browses the folder" 失败。修复（`src/features/files/FolderPicker.tsx`）：记录用户最后一次输入时所处的浏览代次，该代次的应答只更新列表、不再改写路径框；"浏览"在加载期间可用，新请求取代仍在路上的旧请求，旧应答按原有代次检查整体丢弃，最新的请求胜出。失败测试 `tests/folder-picker-race-real.test.mjs`：真实 Chromium 对真实服务器，在浏览器层扣住选择器的首次 `browse_local_directories`，先输入路径再放行；修前路径框被改成主目录（红灯），"加载中点浏览"一项因按钮禁用而点不到（红灯）；修后两项通过，`[SSH-01-UI]` 连跑 3 次通过。红灯 `target/picker-race-01-red.log`（本地证据，未入库）。

<a id="sched-err-02"></a>

### SCHED-ERR-02：定时任务读取会话失败不再当作会话已删除

`crates/app/src/scheduler.rs` 的 `prepare_schedule_run` 读取任务绑定的会话时用 `Err(_) =>` 吞掉全部错误并新建一个会话，真实的存储错误与会话已被删除无法区分，运行落到一个新会话里继续。修复：只有 `NotFound` 才新建会话，其他错误原样返回，经 SCHED-FAIL-01 的失败路径写入失败的运行记录（带错误码）、推进下一次触发并记日志。失败测试 `a_scheduled_run_whose_conversation_read_fails_does_not_create_a_new_conversation`：在真实 SQLite 文件里把会话的 title 列写成 blob，使读取报类型错误；修前运行另建会话并一直跑到超时（`SCH-011`，红灯），修后运行以存储错误失败、会话数仍为 1、存在一条失败记录且任务的下次触发已推进。
<a id="test-name-01"></a>

### TEST-NAME-01（GOV-01）：AUTH-OPEN-01 之后仍按解锁流程命名的测试

AUTH-OPEN-01 删除 Web 解锁后，几处测试名与变量仍写着一次性令牌、解锁或令牌交换，与测试体实际执行的内容不符（AGENTS.md：测试名说覆盖了什么，测试体就必须真的执行到它）。只改名，不改行为：`http_shell.rs` 的 `auth_one_time_token_replay_csrf_and_refresh_session_recovery` 改为 `auth_session_issued_without_code_rejects_bad_csrf_and_recovers_on_refresh`，步骤注释按实际顺序重编为 1–5，第 1 步不再声称检查 `/api/auth/session` 的 401；`monitor_e2e.rs` 的 `phase1c_full_chain_web_unlock_…` 改为 `phase1c_full_chain_web_session_…`，变量 `ex_resp`/`ex_json` 改为 `session_resp`/`session_json`；`web_monitor_routes.rs` 的 `unlock1`/`unlock2` 改为 `tab1_session`/`tab2_session`；基准 A2 在组中止时的记分卡标题由 "Bootstrap handshake" 改为与正常路径一致的 "Issued session cookie + CSRF handshake"，`bench/run.mjs` 头注释不再写 bootstrap-token。i18n 文案中没有残留的解锁用语。命名项不要求先红后绿；改名后上述三个测试文件全部 9 项通过。
<a id="stale-page-01"></a>

### STALE-PAGE-01（UI-001）：服务端升级后，仍开着的旧页面用旧包渲染新后端的响应

服务端升级后，之前打开的 Web 页面仍运行旧前端包，事件流重连到新后端后白屏，控制台报 `Cannot read properties of undefined (reading 'slice')`，记为 UI-001。出错处是旧包顶栏的 `activeModel.tags.slice(0, 2)`：GW-MODELS（b6cee7bc）从 `ModelSpec` 删除了 `tags`，新后端的模型不再带这个字段；当前源码已不再读取它，`src/core/bindings` 中也没有可选的列表字段被 `.slice` 读取，因此不加防御代码。旧包无法事后修复，修复针对当前及以后的前端：服务端此前没有任何构建标识（`CARGO_PKG_VERSION` 固定为 0.1.0，不能区分构建）。现在每次 `vite build` 生成一个构建标识，编译进前端包（`__NOEXP_BUILD__`）并写入 `dist/build-id.txt`；服务端在每次 `/api/events` 连接时读取它并放在 `x-noexp-build` 响应头里；页面在事件流每次（重新）连接时比较，不一致即停止事件流、不再重连，并显示不可关闭的"noexp 已更新，请重新加载后继续"横幅和重新加载按钮（三种语言）。开发服务器和不是 `vite build` 产出的 dist 没有标识，此时不比较并记一条警告。失败测试 `tests/stale-page-build.test.mjs`：真实服务端提供 `build-new`，构建相同的页面保持连接、无横幅；构建为 `build-old` 的页面出现横幅且事件流只连一次。修前因横幅组件与比较逻辑不存在而失败，修后通过；`tests/http-resync-real.test.mjs` 与 `cargo test -p server --test http_shell` 仍通过。真机双形态验收未做（本卡在隔离工作树中运行，无运行中的应用）。

<a id="merge-fix-01"></a>

### MERGE-FIX-01：`[SSH-01-UI]`（390px）在合并后的树上间歇失败

合并 LAN-HARDEN-01、B7-01、PICKER-RACE-01、SCHED-ERR-02、TEST-NAME-01、STALE-PAGE-01 后复查，`tests/ssh-environment-real.test.mjs` 的 390px 用例 12 次中失败 5 次，产品代码无误，是测试自身的两处等待不足。其一：PICKER-RACE-01 之后用户输入的路径不再被首次列表改写，旧的等待条件"路径框以文件夹名结尾"在"浏览"应答之前就已成立；测试随即删除该文件夹，浏览以 APP-502 失败，"打开此文件夹"一直禁用（插桩确认删除时选择器 5/5 仍在加载）。其二：测试在选择器的首次列表加载期间就全选并输入，列表应答落在全选与输入之间，路径框变成主目录接上所输入的路径。修复只改测试：输入前等待选择器结束首次加载，浏览后等待加载结束且"打开此文件夹"可用。修后该用例连跑 10 次通过。LAN-HARDEN-01 与 STALE-PAGE-01 在 `httpShell.ts` 与会话路由上的组合未发现问题（`lanMode` 只在 `ensureSession` 读取，构建号只在事件流连接时比对，互不依赖）。

<a id="flaky-fanout-01"></a>

### FLAKY-FANOUT-01（UX-01）：并行对比"运行中离开"用例在全量负载下超时

`tests/tool-panes-real.test.mjs` 中"a running comparison can be left, shows a failed agent, and Discard cancels it with focus on the outcome"在 `ea499ee5` 的全量 Node 运行中 15 秒超时失败，单独运行三次 14/14 通过。待查：等待条件是否依赖固定时长，或全量并发下服务器/浏览器资源争用。修复前不计为回归，也不放宽超时充数。


<a id="hotspot-cmd-01"></a>

### HOTSPOT-CMD-01：命令声明按领域拆分，注册表仍只有一份

`crates/app/src/command_registry.rs` 的 `command_table!` 在一个文件里声明全部 157 条命令，几乎每个功能分支都要改它，合并时反复冲突。修复：声明按领域拆到 `crates/app/src/command_registry/` 下 13 个文件（approvals、browser、chat、computer、config、group、memory、plugins、schedule、skills、ssh、tasks、workspace），每个文件一个 `command_domain!` 块，生成该领域的 `DOMAIN`（条目表与变体到线协议名的映射）；子模块因此可直接使用注册表的私有项，不新增公开项。注册表仍是唯一入口：一个条目类型、一张 `COMMAND_DOMAINS` 列表、一次查找、一个 `validate_command_registry`（启动时由 `AppContext` 调用，替代 `assert_command_table_unique`）。拆分前 `command_name` 是一个穷尽的 `match`，漏声明是编译错误；拆分后这项保证改由运行时校验承担：校验从 `Command` 的派生 `Deserialize` 读出全部线协议名（以自定义 serde 错误类型截获 `unknown_variant` 给出的变体表，不读源码），要求每个名称恰好在一个领域声明、每个声明名都是线协议名、名称非空且不重复（重复时报出两个领域名），任一不成立即以 `APP-010` 拒绝启动。157 行声明逐字未变（排序后与原表逐行比对一致），线协议名、`desktop_only`、`direct`/`blocking` 与处理器不变，`src/core/bindings` 无差异。新测试 `every_command_variant_is_declared_in_exactly_one_domain`、`a_domain_left_out_of_the_registry_fails_validation`、`registry_is_valid_and_indexes_every_command_variant`，重复检查改为跨领域；拆分前领域不存在，这些测试无法编译；临时删去 `export_skills` 的声明时三项失败（含启动校验），恢复后通过。行数：`command_registry.rs` 472 → 461（含新增校验与测试），领域文件 10–37 行，共 241 行。`cargo test -p app`（137 项）、`cargo test -p server`（23 项）、`node scripts/check.mjs`、`tsc --noEmit` 通过。纯重构，真机双形态验收未做（隔离工作树中运行，无运行中的应用）。
<a id="hotspot-i18n-01"></a>

### HOTSPOT-I18N-01：界面文案目录按命名空间拆分，三种语言并排

`src/core/i18n/en.ts`、`zh-CN.ts`、`zh-TW.ts` 与 `locales/enExt.ts`、`zhCNExt.ts`、`zhTWExt.ts`、`envEn.ts`、`envZhCN.ts`、`envZhTW.ts` 九个大文件被每次界面改动编辑，几乎每次合并都冲突；同一个键的三种语言分散在三个文件里，缺译只能靠测试发现。拆分后文案在 `src/core/i18n/catalog/<命名空间>.ts`（命名空间为键第一个点之前的部分，共 65 个文件，最大 334 行），每个键的 `en`、`zhCN`、`zhTW` 写在一起，文件以 `satisfies Catalog` 声明，缺任何一种语言即 tsc 报错。`catalog/index.ts` 合并全部命名空间并导出唯一的 `TranslationKey` 和 `localeColumn`；`en.ts`、`zh-CN.ts`、`zh-TW.ts` 只取各自一列，`createTranslator` 与查找逻辑不变，`locales/` 删除。仍是一个翻译函数、一个键类型、一处查找，目录留在 core，features/ 之间无新引用。`pnpm check` 新增规则 16（`scripts/check-i18n.mjs`）：载入每个目录文件，拒绝缺语言或空文本、键不在自己命名空间的文件里、三种语言的 `{占位符}` 不一致，以及未在 `catalog/index.ts` 合并的目录文件。测试 `tests/i18n-catalog.test.mjs`：`tests/data/i18n-catalog-snapshot.json` 是拆分前（00065ef0）用真实 `createTranslator` 对全部 1544 个键、三种语言生成的结果，测试经真实翻译函数逐键比对键集与文本，全部一致；规则 16 的测试用临时目录构造缺语言、错放键、占位符不一致、未合并四种情况，各报一条。原先直接载入 `locales/*Ext.ts` 的五个测试改为载入完整词典；其中三个的禁用词扫描因此扩大到全部键，`budget.layer.summary`、`budget.rollingSummary`、`toast.historyCompacted` 三个从未在扫描范围内、按产品用语写 "rolling summary" 的键被显式排除。文本无任何增删改，无界面行为变化，真机验收不适用。
**已修复（产品竞态，不是超时）。** `ea499ee5` 全量日志里失败的断言是 `typeInto` 的 "The input should be visible: [data-testid="fanout-prompt-input"]"：点击"Compare agent results"已经完成，比较窗口却始终没有打开。原因在产品：空任务的环境弹层（`src/app/EnvironmentSwitcher.tsx`）打开后才异步读取最近文件夹（`browse_local_directories`），而最近文件夹行排在文件夹工具（分支、工作树、审查、比较）之上。应答晚于点击定位时，工具整体下移（本用例 3 行，90px），鼠标落在一条最近文件夹上：比较窗口不开，任务反而被改绑到那个文件夹。测试的点击助手只在两帧内确认位置稳定，全量负载下 CDP 往返变慢，应答就可能落在定位与按下之间；手快的真实用户同样会误点改绑。修复：文件夹工具移到"打开文件夹"之后、最近文件夹之前，晚到的行只出现在工具下方。失败测试：同文件新增"the folder tools in the environment popover stay in place when its recent folders arrive"，在 Chromium 网络层扣住弹层的 `browse_local_directories`，记下"Compare agent results"的位置，放行并等到最近文件夹（含 `repo-second`）真实出现后再比较；修前从 372px 移到 462px（红灯，`target/flaky-fanout-01-red.log`，本地证据未入库），修后不动。原用例的等待条件不依赖固定时长，未改，也未放宽任何超时。修后该文件单独连跑 10 次全部通过（每次 15/15）；全量 `node --test tests` 连跑 3 次：318/318、316/318、318/318。第 2 次的失败是 `tests/side-chat-real.test.mjs` 的"an explicit side return enters its parent's queue before the original send acknowledgement arrives"及其所属套件，不涉及环境弹层，与本改动无关，该文件单独重跑 20/20 通过，另需登记观察。同样使用环境弹层的 `ssh-environment-real`、`folder-picker-race-real` 14/14 通过。真机双形态验收未测：本卡在隔离工作树中运行，没有运行中的应用。

<a id="flaky-side-01"></a>
### FLAKY-SIDE-01（SIDE-01）：侧聊回传排队用例在全量负载下偶发失败

FLAKY-FANOUT-01 验证时，全量 Node 三次中一次（316/318）失败于 `tests/side-chat-real.test.mjs` 的 "an explicit side return enters its parent's queue before the original send acknowledgement arrives"，单独运行 20/20 通过。待查是否为测试等待条件依赖时序，或回传排队与发送确认之间存在产品竞态；修复前不计为回归，不放宽超时。


<a id="fe-state-03"></a>
### FE-STATE-03：等待确认的请求读取失败被当成"没有请求"

审计（高）：`src/App.tsx` 启动时用 `listPendingAsks().catch(() => [])` 读取等待确认的请求，`listBrowserSpaces()` 同样如此。读取失败时后端的 `ask_and_wait` 仍在等，界面却显示没有要确认的事，应用看起来卡死；浏览会话读取失败则显示空标签栏，切到浏览器页签还会再开一个会话。全仓 `src/` 中这样的 `.catch` 只有这两处（`listSshProfiles` 已由 `src/features/ssh/store.ts` 记录 `loadError` 并在环境弹层显示，无需改）。修复：等待确认的请求改由唯一的 `src/features/ask/store.ts`（`usePendingAsks`）持有，`load()` 失败时经 `logWarn("ask", "list_pending_asks_failed")` 记日志并保留 `loadError`，`src/features/ask/AskLoadError.tsx` 在确认卡片的位置显示错误与"重试"；启动、事件流重连两处读取都走 `load()`，原 `App` 的 `useState` 与 `useWebSessionBridge` 中的另一份读取删除。浏览会话的读取合并为 `src/app/browserWorkspaceState.ts` 的 `loadSpaces()`（启动、重连、浏览器动作之后三处原先各写一份），失败时记日志、在浏览器面板显示错误与重试，读取失败期间不再自动新开会话。`InlineNotice` 增加可选的 `action`。新文案 `ask.loadFailed`、`browser.spacesLoadFailed`、`common.retry` 三种语言同时加入，`tests/data/i18n-catalog-snapshot.json` 相应增加三个键（1544→1547）。规则 7 中只认单行 `.catch(() => {}|undefined|null|void 0)` 的正则删除，换成 `scripts/check-catch-literal.mjs`：在去掉注释与字符串内容的代码上，拒绝 `src/` 中任何只产出字面量（`[]`、`{}`、`null`、`undefined`、`true`/`false`、`void 0`、数字、字符串，可带括号或 `as` 类型断言，箭头函数或 `function`，表达式体或只含 `return` 的块）的 `.catch` 回调，不设白名单。测试：新增 `tests/pending-asks-real.test.mjs`，真实服务器上用终端命令产生一个真实的确认请求，产品 HTTP 传输在读取时以外来 Origin 发出，真实服务器以 `forbidden`（403）拒绝；断言 store 记录错误、渲染出带"Retry"的 `role="alert"`、日志经客户端日志接口送到后端、后端仍在等待，放行后 `load()` 读到该请求且错误消失（修前该模块不存在，用例无法运行）。`tests/check-script.test.mjs` 新增红灯用例，构造六种字面量 `.catch` 与记日志的处理、注释、字符串，只报前六处并使 `pnpm check` 以 1 退出；用修前的 `src/App.tsx` 跑新规则报第 342、343 行。真机双形态验收未测：本卡在隔离工作树中运行，没有运行中的应用。
<a id="doc-e06"></a>

### DOC-E06：应用内代码指标不再读取修复台账，删除"进度完整度"

审计发现（高）：产品代码 `crates/app/src/code_metrics.rs` 解析 `docs/fix-ledger.md`，只认已废弃的"一个大写字母-两位数字"编号，按"已修"字样计数，文件不存在时静默返回 (0, 0)；结果与规则 17 的源码文件存在性检查、任务与待办完成率平均，成为监控页代码指标里的"进度完整度"百分比。这个数既不是用户数据，也不真实（现行编号如 DOC-E06 根本不计入）。修复：删除台账解析（`parse_fix_ledger_progress`、`is_ledger_id`）、规则 17 打分、`CompletenessBreakdown` 与快照字段 `completeness_pct`（同步重新生成 `src/core/bindings/CodeMetricsSnapshot.ts`）；代码指标不再需要 Store，`collect_workspace_metrics`/`collect_detailed_workspace_metrics` 去掉 Store 参数，`get_code_metrics` 与 `multitask_full_e2e` 随之迁移，后者删去依赖完整度的断言。界面删除完整度卡片、`evaluateRule10Health` 的 `completenessPct` 与三种语言的 `codeMetrics.completeness` 文案（及 i18n 快照中的三行，`tests/i18n-catalog.test.mjs` 的键数随之由 1544 改为 1543）。工程统计仍只在 `scripts/metrics.mjs`。失败测试：`code_metrics` 新增 `snapshot_carries_no_completion_figure_derived_from_the_docs`，在临时目录写入全部"已修"的台账后扫描并序列化快照，修前键中含 `completenessPct` 而失败；`tests/tasks-metrics.test.mjs` 断言健康结果只有 `maxFileOk`、`maxFilePct`，修前多出 `completenessPct`。真机双形态验收未测：本卡在隔离工作树中运行，没有运行中的应用。
<a id="infra-07-wt"></a>

### INFRA-07-WT：工作树清理步骤失败被丢弃，残留不报告

`crates/drivers/src/workspace_git/worktree_ops.rs` 的启动孤儿工作树清理 `cleanup_orphaned_worktrees_sync` 以 `let _rm`、`let _prune`、`let _del` 丢弃 `git worktree remove --force`、`git worktree prune`、`git branch -D` 的结果，目录删掉即计为"已清理"；同一文件的 `remove_worktree` 在 `remove` 失败、回退删目录后，`prune` 的失败只记 debug 日志且不看退出码。被锁定的工作树（`git worktree lock`）会让 `remove --force` 失败、`prune` 跳过其登记、分支因仍被检出而删不掉：目录没了，登记与分支都留下，而两处都报告成功（并行对比的丢弃/合并清理依赖 `remove_worktree` 声称零残留）。修复：`remove_worktree` 回退路径中 `prune` 非零退出返回 `GIT-026`，并在 `prune` 后检查工作树的管理目录（`.git` 文件 `gitdir:` 所指）是否仍在，仍在即返回 `GIT-026`，经现有的 `first_err` 路径报给并行对比的丢弃/合并；`.git` 文件解析提成 `worktree_admin_dir`，与 `parse_parent_repo_and_branch_from_worktree` 共用。启动清理改为返回 `OrphanWorktreeCleanup { cleaned, failures }`，每个失败步骤（扫描、`worktree remove`、`worktree prune`、分支查询、`branch -D`、删目录）带路径与 git 的退出状态和 stderr，有失败的孤儿不计入 `cleaned`；删分支前先用 `show-ref` 确认分支存在，不把"分支本不存在"算成失败。调用方 `AppContext` 启动时对每条失败以 `WKS-040` 记 warn。失败测试（`crates/drivers/tests/card4_r2_worktrees.rs`，真实 git 仓库与 `git worktree lock`）：`remove_worktree_reports_a_locked_worktree_that_stays_registered` 修前得到 `Ok(())`；`startup_orphan_cleanup_reports_steps_that_failed` 修前（旧签名下断言计数为 0）得到 1，修后报告 `worktree remove` 与 `branch delete` 两步并带 git 的 "locked" 错误。`cargo test -p drivers --test card4_r2_worktrees`、`cargo test -p app` 的并行工作树与并行对比测试通过。启动时的清理失败目前只进日志，界面无提示；真机双形态验收未做（隔离工作树中运行，无运行中的应用）。
**已修复（测试时序假设，不是产品竞态）。** 产品路径是确定的：主发送的应答被扣住时 `sending` 里一直有父对话，`handleSend` 必然走 `enqueue_message`（`src/app/useWorkspaceActions.ts`），服务端在同一个请求里写入 SQLite 后才应答（`crates/app/src/dispatch_queue.rs`），回传与发送确认之间没有可交错的步骤。失败来自用例本身：点击后用 2500ms 的墙钟期限轮询 `list_queued_messages`。这个期限与"先于发送确认"无关（顺序由扣住应答保证），只是假设点击→请求→写库→测试端查询能在 2.5 秒内完成，全量负载下这一串可以超过它。复现：在 Chromium 网络层把 `enqueue_message` 请求推迟 3 秒（模拟负载下的慢请求），原用例以同名断言失败（2560ms，`target/flaky-side-01-red.log`，本地证据未入库）。修复：用例在已经扣住主发送应答的同一个 Fetch 响应阶段监听里等页面自己的 `enqueue_message` 应答（必须为 200），再查一次持久队列必须含该条；没发出入队请求则以 "Send to main chat must enqueue…" 失败。不再依赖固定时长，也没有放宽任何超时；同样推迟 3 秒时新用例通过（3066ms）。产品代码未改。验证：该文件单独连跑 15 次，14 次 20/20，1 次 17/20，失败的是同文件另一用例 "a later artifact from the same side keeps its explicitly selected version"（预览版本未在 15 秒内显示 Side two，与本用例无关，另需登记）；全量 `node --test tests` 连跑 2 次：320/320、320/320。另见：父任务已结束而发送确认未到时回传的条目会留在队列里等下一次运行结束才派发（入队不触发派发），不影响本用例，未在本卡处理。真机双形态验收未测：本卡在隔离工作树中运行，没有运行中的应用；本次只改测试。

<a id="core-06"></a>

### CORE-06：删除只被测试调用的 `compile_prompt` 与 `compile_prompt_with_rag`

`crates/core` 的 `compile_prompt`（注释自称兼容包装）与 `compile_prompt_with_rag` 只是把位置参数填进 `PromptCompileInput` 再调用 `compile_prompt_with_segments`，产品代码中没有调用者（`grep` 全部 crates：仅 `prompt/tests_compiler.rs` 与 `crates/app/tests/run_lifecycle.rs` 使用，`lib.rs`、`prompt/mod.rs` 的 `pub use` 只是再导出）。同一件事因此有三个入口。两个函数及其再导出删除；`compile_prompt_with_segments`（产品调用者 `run/workspace_hooks.rs`）与 `compile_prompt_with_skills` 保留。原有四个测试改为经 `compile_prompt_with_segments` 走真实路径，输入与被删包装填入的值逐项相同（无分段、无项目上下文、无计划、`runtime_info` 为空、`mode` 取配置的默认权限模式、`calibration_factor` 1.0），断言一字未改；`compile_prompt_with_rag_packs_mmr_docs_and_tracks_budget` 改名为 `recalled_memories_are_packed_as_untrusted_l5_and_tracked_in_budget`，因为被测入口已不是该函数。纯删除，行为不变，无需先红后绿；`cargo test -p core --lib prompt::`（20 项）与 `cargo test -p app --test run_lifecycle`（4 项）通过。真机验收不适用（无行为变化）。
<a id="xc-11"></a>

### XC-11：删除只有一个调用方的 `LogSink` 端口，插件记录只走 `tracing`

审计结论属实：`kernel::LogSink`（`crates/kernel/src/ports.rs`）全仓只有一个调用方，即插件宿主的 `emit_plugin_log`（`crates/drivers/src/plugin_host/rpc.rs`）；唯一实现是 `crates/app/src/logging.rs` 的 `TracingLogSink`，由 `wiring.rs` 经 `McpStdioPluginHost::with_log_sink` 挂上，它做的只是再调一次 `tracing`。而 `emit_plugin_log` 调完接收端后本来就直接调用 `tracing`，所以应用里每条插件记录（stderr 行、通知、PLG-011 协议缺陷、取消通知发送失败与无响应）进日志两次：一次是 `[plugin:<id>] <message>`，一次带 `plugin_id` 字段。删除：`LogSink` trait 与 kernel 导出、`TracingLogSink` 与 app 导出、`with_log_sink`，以及宿主与进程结构里的 `log_sink` 字段和参数；`emit_plugin_log` 只保留直接的 `tracing` 调用（级别、`module = "PLG"`、`plugin_id`、消息不变），每条记录现在只出现一次。`crates/drivers/tests/plugin_host_m15.rs` 的两个用例原先注入测试用接收端来断言记录，现改为在测试线程上装一个 `tracing_subscriber` 层，捕获宿主真实发出的事件，断言同样的级别、模块、插件 id 和消息内容（drivers 新增开发依赖 `tracing-subscriber`，版本已在锁文件中）。纯删除，没有新增的先失败测试。运行：`cargo test -p drivers --test plugin_host_m15`（13/13）、`cargo test -p drivers --lib plugin_host`（2/2）、`cargo test -p app --lib logging`（3/3）、`cargo test -p app --test card5_plugins_e2e --test plugin_snapshot_freshness`（5/5）、`node scripts/check.mjs`、`tsc --noEmit` 通过。真机双形态验收未测：在隔离工作树中运行，没有运行中的应用。

<a id="core-07"></a>

### CORE-07：规则 10 把多行 `pub use` 的续行算作产品调用者

`scripts/check-exports.mjs` 统计 Rust 公开函数的产品调用者时，只跳过以 `pub use ` 开头的那一行；多行再导出（`pub use a::{` 换行 `x, y,` 换行 `};`）的续行被当成调用，只被测试调用的公开函数因此通过"新增公开项必须有产品调用者"。CORE-06 删除的 `compile_prompt`、`compile_prompt_with_rag` 就是这样漏过的。修复：扫描调用者时把 `pub use`/`pub(...) use` 语句整体跳过，直到它的 `;`。失败测试：`tests/check-script.test.mjs` 的规则 10 夹具新增 `reexported.rs` 与 `reexports.rs`，一个函数只出现在多行 `pub use` 块里（修前未被报告，断言 "a name listed only inside a multi-line pub use block has 0 production callers" 失败），另一个在块之后有真实调用（修前修后都不报告）；修后通过。**修复后规则 10 在当前仓库报告 13 个此前漏过的只被测试调用的公开函数**：`core` 的 `calculate_token_budget`、`validate_schedule_trigger`、`extract_resource_lock_key`、`run_indexed_batch`（两者唯一的"调用"在 `#[cfg(test)]` 的 `BatchToolScheduler` 里）、`audit_completion_claims`、`enforce_evidence_requirement`、`parse_plugin_tool_name`、`active_tool_specs_with_workspace`、`active_tool_specs`、`execute_workspace_write_file`、`execute_workspace_terminal_exec`，`drivers` 的 `build_compound_script`、`is_large_terminal_output`。逐个 grep 核对，均无产品调用者，不是误报。它们各自需要一个编号处理（删除并把测试迁到产品入口，或收窄为 `pub(crate)`）；在此之前 `pnpm check` 与 "pnpm check CLI enforces all 8 Stage 3 gates" 测试不通过，本提交不应先于这些处理合入。

**处理（同编号）：** 上述 13 个逐个读产品代码确认均无产品用途，按"删除，测试迁到产品路径"处理；没有误报，规则 10 不改，未加白名单。删除：`calculate_token_budget`（测试改调产品用的 `calculate_token_budget_with_extras`，额外项传 0）；`validate_schedule_trigger`（注释称"保存任务时调用"，实际无人调用，保存走 `compute_next_trigger_rfc3339`）；`extract_resource_lock_key`、`run_indexed_batch` 与只在 `#[cfg(test)]` 存在的 `BatchToolScheduler`（`run_indexed_batch` 还会丢弃失败的结果），`orchestrate/tests_delegation.rs` 两个调度用例改为用产品的 `batch_key_scoped` + `run_indexed_batch_resilient` 排批、每个结果必须成功，`tests/workspace_search_edit.rs` 改调 `extract_resource_lock_key_scoped`；`audit_completion_claims`（测试改调产品的 `audit_completion_claims_with_mode(.., false)`）；`enforce_evidence_requirement`（不查库的版本，产品只用 `enforce_evidence_requirement_with_store`；原用例的纯口头、散文证据与去重三段改在真实 SQLite 上走带库检查，去重用两条真实存储的输出）；`parse_plugin_tool_name`（产品按快照查名，断言删除，`LEGACY_PLUGIN_TOOL_PREFIX` 仍被记忆召回使用，保留）；`active_tool_specs_with_workspace`、`active_tool_specs`（测试改用 `active_tool_specs_with_flags`）；`execute_workspace_write_file`、`execute_workspace_terminal_exec`（产品在两步之间要激活工作区并跑钩子，从不调用这两个组合函数；产品实际调用的 `authorize_workspace_write`、`write_authorized_file`、`guard_and_build_terminal_policy`、`execute_authorized_terminal` 由 `pub(crate)` 改为 `pub` 并从 `tools` 导出，`permissions_terminal`、`security_hardening`、`workspace_search_edit` 与 app 的 `plan_mode_gate` 按产品顺序调用这些步骤）；drivers 的 `build_compound_script` 及随之无调用者的 `build_compound_script_with_profile`（单元测试改调产品用的 `build_compound_script_for_page`，`tests/card4_ego_persistent_space.rs` 的合并前导用例移入 `src/ego/tests`），`is_large_terminal_output` 与只被它使用的 `LARGE_OUTPUT_THRESHOLD_BYTES`（产品按 `DEFAULT_STORED_OUTPUT_INLINE_CHARS` 判断转存；宿主测试改为断言默认上限下 >16 KiB 的输出完整保留）。处理后 `node scripts/check.mjs` 0 错误，`tests/check-script.test.mjs` 9/9，`cargo build --workspace --all-targets`、`cargo test -p core`、`cargo test -p drivers`、`cargo test -p app` 通过。纯删除与测试迁移，产品行为不变，真机验收不适用。

<a id="core-07b"></a>

### CORE-07b：规则 10 把私有 `use` 导入算作调用者（仅登记）

`scripts/check-exports.mjs` 只跳过 `pub use`/`pub(...) use` 语句；私有导入 `use crate::x::{foo}` 那一行本身仍被计为 `foo` 的产品调用者，即使 `foo` 在该文件里从未被调用。一个只被测试调用、但在某个产品文件里被导入过的公开函数因此仍能通过规则 10。处理方向：跳过全部 `use` 语句（含私有与多行），只把导入之外的出现计为调用者，并在 `tests/check-script.test.mjs` 加一个"只被私有导入、未被调用"的红灯夹具。本条只登记，未修改。

<a id="fe-state-03b"></a>

### FE-STATE-03b（FE-STATE-03）：确认请求读取失败的提示与确认卡片不在一处（仅登记）

FE-STATE-03 新增的 `src/features/ask/AskLoadError.tsx` 固定在窗口左下角（`fixed bottom-5 left-5`），而等待确认的请求显示在右下角或对话内联位置：读取失败时，用户要找的确认卡片与告诉他读取失败的提示不在同一处。处理方向：把读取失败提示与"重试"放进确认卡片所在的容器，让错误出现在请求本应出现的位置。同一后续一并处理：`tests/pending-asks-real.test.mjs` 清理阶段以 `execution.then(() => undefined, () => undefined)` 收尾，测试里字面量吞掉了终端命令执行的结果与错误；应改为显式等待并断言它以预期方式结束（完成或被取消）。本条只登记，未修改。

<a id="infra-07b"></a>

### INFRA-07b（INFRA-07-WT）：启动清理失败用户看不到；目录已不在时跳过"仍登记"检查（仅登记）

1. INFRA-07-WT 之后，启动时的孤儿工作树清理失败（`OrphanWorktreeCleanup.failures`）只由 `AppContext` 以 `WKS-040` 记 warn 日志，界面没有任何提示，残留的工作树登记与分支用户无从得知，违背"不静默降级"。应在界面上告知并给出处理方式。
2. `crates/drivers/src/workspace_git/worktree_ops.rs` 的 `remove_worktree` 在 `worktree remove --force` 失败后，靠读取工作树目录里 `.git` 文件的 `gitdir:` 找到管理目录来判断"是否仍登记"（`worktree_admin_dir`）。工作树目录事先已不存在时读不到 `.git`，`admin_dir` 为 `None`，检查被跳过并返回成功，即使 Git 仍登记着它（例如被 `git worktree lock` 锁定）。应改为在 `prune` 之后查询 `git worktree list --porcelain`，按路径判断是否仍登记，不依赖工作树目录存在。

本条只登记，未修改。

<a id="flaky-side-02"></a>

### FLAKY-SIDE-02（SIDE-01）：侧聊初始树晚到时丢失完成产物（2026-12-03 修复，完整测试与双端真实预览验收通过）

历史现场：FLAKY-SIDE-01 验证时，同一侧聊显式选中的 v2 应在后续产物到来后保持不变，15 次中一次在 15 秒内未满足预览断言；单独重跑和两次全量通过没有解释它。2026-12-03 `9da660ca` 完整 bench 的 S1 再次失败于同一断言，Node 398/401（一个叶子断言及两层父测试失败），Rust 未执行。原断言同时检查选中 v2 和版本列表已含 v3，旧日志不能区分哪个条件未满足；不能据此断言一定是选中版本被改写。

确认了两个真实产品时序：后台开始的回复没有本视图的发送回执占位，首个 `get_conversation_tree` 已读出空 assistant、但响应还在途；此时到达的 delta 因目标节点不存在而未进入树。A：该旧响应在 `run:done` 之后返回，完成刷新复用同一个旧请求，最后只发布空节点。B：旧响应在 done 前返回，完成合并认为节点存在而不刷新，之前丢失的正文仍未写回树。两者都使第三个产物缺失；这些确定性反例不能反推每一次历史随机现场具体落在哪个窗口。

修复沿用唯一的 `refreshOpenChatTree`：有在途请求时，新刷新需求标记必须再读，所有调用者共享最后一次有效读取的 Promise；旧响应不发布，也不并发启动同一会话的树读取。`run:done` 对仍保留的会话统一读取后端已经持久化的最终树，即使本地节点存在也不省略。原来的即时预览入口、显式版本选择、树身份校验和已关闭会话不复活的边界保留；没有新增数据缓存、模型调用或后端接口。

真实回归扩展原 `tests/side-chat-real.test.mjs`：CDP 只延迟真实 HTTP 树响应，并先验证新 assistant 确实为空；本地 Responses 协议对端在输出首块后等信号。侧聊 delta / done 之后分别发起主聊纯文本请求，等真实 DOM 显示对应回复，以同一有序 SSE 连接证明此前侧聊事件已执行。再分别把旧树响应安排在 done 前、后释放；第二轮重试同一侧聊回复，两个窗口都保留 v2 选中、v1/v2/v3 完整列表、真实隔离 iframe 正文的原断言。没有替换产品 fetch、事件处理器、store 或模型调用入口，也没有放宽 15 秒超时。

定向验证阶段：未改产品的最终 DOM 门闩测试，两窗口各自稳定失败于原预览断言（`/tmp/nc-side-preview-dom-gated-red.log`，18/23，5 个失败含父层级）；修复后原 SIDE 文件与真实流式协调器测试合计 27/27、0 skip（`/tmp/nc-side-preview-green.log`），Chromium 正常清理。`pnpm check` 21 项零错误零警告、`pnpm build` 通过（对应 `/tmp/nc-side-preview-{check,build}.log`）。后续已在 `19263d93` 重建桌面/Web，完整 `pnpm test` 通过（Node 403/403，Rust 857 次通过、5 忽略），原生队列与 Web 双页的真实模型预览验收通过；完整 strict 基准必过 54/0/1，唯一必过未测仍是 M14b。[最终集成证据](integration-progress.md#nc-cl-parallel)。

保留失败证据：较早的门闩开发轮次错用了 SSE 字段 `text`（真实字段是 `delta`），该测试错误不计产品红灯；同一轮退出还观察到 Chrome 主进程与 7 个执行子进程处于 S 状态并被 5 秒 watchdog 真正强杀（`/tmp/nc-side-preview-gated-red.log`）。当时试验使用 `Network.streamResourceContent`，没有线程/ACK 证据证明它是原因；最终回归改用真实主聊 DOM 屏障，删除该观察机制。后续正常清理不解释这次强杀，也不把 NC-CL-10-BROWSER-03 的历史 AUTH 原因改写为已确认。

<a id="side-ret-01"></a>

### SIDE-RET-01（SIDE-01）：父任务结束后、发送确认到达前回传的侧聊条目不立即派发（仅登记）

FLAKY-SIDE-01 分析中发现的可能产品缺口：侧聊条目回传主对话时，若父对话仍在 `sending` 中（主发送的确认尚未到达），前端 `handleSend`（`src/app/useWorkspaceActions.ts`）走 `enqueue_message`，服务端（`crates/app/src/dispatch_queue.rs`）只写入持久队列；入队本身不触发派发，队列只在父对话下一次运行结束时派发。若父任务此时已经结束、只是发送确认还没回到前端，就不会再有"下一次运行结束"，回传的条目会一直留在队列里，直到用户在父对话里再发起一次运行。待确认：用真实服务器复现"父运行已结束、确认被扣住时回传"，断言条目被派发；若复现，入队时父对话没有进行中的运行就应立即派发。本条只登记，未修改。

<a id="hotspot-i18n-02"></a>

### HOTSPOT-I18N-02（HOTSPOT-I18N-01 / DOC-E06）：i18n 目录测试不再断言键总数（记录）

DOC-E06 合入时，`tests/i18n-catalog.test.mjs` 里写死的键总数断言被删除：每个增删文案的界面分支都要改这个数字，合并时全部在这一行冲突（FE-STATE-03 改为 1547，DOC-E06 改为 1543），而它只是重复了快照的内容。保护不变：测试仍逐语言断言词典的键集与 `tests/data/i18n-catalog-snapshot.json` 的键集完全相等，并经真实 `createTranslator` 比对每个键在 en、zhCN、zhTW 三种语言下的文本；任何键的增删都必须同时更新快照，缺失或多出的键都会失败。仅文档，无代码改动。
<a id="legacy-del-01a"></a>

### LEGACY-DEL-01a（D4）：删除 Prism 旧应用数据目录的迁移

用户决定 D4（2026-12-02）：不存在早于本仓库的安装数据，旧数据已全部删除，所有为仓库之前的数据保留的迁移与兼容层一律删除。本条删除 A-12 改名时加入的 Prism 数据目录迁移：`crates/store/src/instance_lock.rs` 的 `LEGACY_APP_IDENTIFIER`（`ai.prism.workspace`）、`LEGACY_DB_FILE_NAME`（`prism_workspace.db`）、`legacy_data_dir`、`migrate_legacy_data_if_needed`、`migrate_default_legacy_data_if_needed`（含日志码 STO-015）及其测试；桌面端 `DesktopProfile::open` 与服务端 `start_server` 的调用；终端沙箱对 `ai.prism.workspace` 的读取屏蔽项；`crates/app/tests/isolated_desktop_profile.rs` 中只验证这条迁移的用例；`app` 对 `DEFAULT_DB_FILE_NAME` 的再导出（唯一使用者是服务端的迁移判断）。启动时不再查找或复制 `prism_workspace.db`。这同时消除了 [SRV-ISO-01](#srv-iso-01) 的成因：服务端以 `--db <目录>/noexp_workspace.db` 启动时不再回落到用户真实的旧目录导入数据；迁移代码已不存在，无法写出会失败的测试，不另加测试。纯删除，`cargo test -p store --lib instance_lock`、`cargo test -p app --test isolated_desktop_profile`、`cargo test -p drivers --lib sandbox` 余下用例全部通过。真机验收未做（隔离工作树，无运行中的应用）。

<a id="legacy-del-01b"></a>

### LEGACY-DEL-01b（D4）：删除 `prism-*` 本地存储键的读取与双写

D4：不存在早于本仓库的安装数据。删除前端为 Prism 时期本地存储保留的兼容：`src/core/theme.ts` 的 `prism-theme` 读取迁移与每次切换主题时对 `prism-theme` 的双写，`src/core/i18n/index.ts` 的 `prism-locale` 读取迁移，`index.html` 首屏脚本对 `prism-theme` 的回退读取。首屏脚本变化后，`crates/desktop/tauri.conf.json` 与 `crates/server/src/routes.rs` 中 `script-src` 的 sha256 同步更新为新脚本的哈希（`tests/ui-redesign.test.mjs` 与 `tests/security-hardening.test.mjs` 按实际脚本计算并比对）。测试：`tests/shell-ux.test.mjs` 删去只验证旧键迁移的运行段及其专用的内存存储工具，用例名去掉"迁移"；`tests/ui-redesign.test.mjs` 的种子改为 `noexp-theme`，原先断言 `prism-theme` 双写之处改为断言 `noexp-theme` 与 `noexp-theme-preset` 的持久化。纯删除，上述三个测试文件全部通过。真机验收未做（隔离工作树，无运行中的应用）。

<a id="legacy-del-01c"></a>

### LEGACY-DEL-01c（D4）：删除钥匙串按路径哈希账户名的迁移

D4：不存在早于本仓库的安装数据。删除 `crates/store/src/secrets.rs` 中把旧的按数据目录 FNV-1a 哈希命名的钥匙串账户（`gateway_api_key:<hash>`）一次性搬到固定账户 `gateway_api_key` 的逻辑：`KeyringSecretStore` 的 `legacy_account` 字段、`with_provider_and_legacy` 构造函数（系统钥匙串两种模式改走唯一的 `with_provider`）、首次读取未命中时探测旧账户并写入、删除的约 60 行分支（日志码 STO-018）、`legacy_hashed_account_for_dir`、`fnv1a_64`、只为旧账户哈希服务的 `normalize_path_for_account_hash`，以及只验证这些的两个单元测试。STO-018 同时从 `crates/app/src/diagnose.rs` 的密钥错误码映射与健康检查告警列表、`scripts/check-error-codes.mjs` 的共享码表中删除。钥匙串只读写固定账户这一个条目，与 AGENTS.md 的资源复用规则一致。`secrets.rs` 903 → 783 行。纯删除，`cargo test -p store` 全部通过。真机验收未做（隔离工作树，无运行中的应用；自动化测试不触碰真实钥匙串）。

<a id="legacy-del-01d"></a>

### LEGACY-DEL-01d（D4）：删除把明文 `api_key` 列迁出 SQLite 的启动步骤

D4：不存在早于本仓库的安装数据。`SqliteStore` 打开已有数据库时不再读取 `global_config.api_key`、把非空值写入密钥后端再清空该列（S-04 的一次性迁移，日志码 STO-011）。本仓库新建配置行时该列写入空串，`save_config` 每次也写入空串，密钥只经密钥后端保存，这一步只对仓库之前的明文库有用。列本身属于编号的 SQL 架构历史（v001），不动。删除只验证该迁移的单元测试 `s04_migrates_legacy_plaintext_key_out_of_sqlite_and_never_writes_plaintext_back`；保存不写明文、密钥提示与清除另有 `crates/store/tests/secret_configuration.rs` 与 `crates/store/src/tests.rs` 开头的用例覆盖。`crates/store/tests/terra_migration.rs` 的 v19 历史库夹具原先在该列放入一个明文值并断言启动后被清空，夹具改为空串、删去该断言，其余对 v020 网关迁移的断言不变。纯删除，`cargo test -p store` 全部通过。真机验收未做（隔离工作树，无运行中的应用）。

<a id="legacy-del-01e"></a>

### LEGACY-DEL-01e（D4）：删除旧检查点引用 `refs/noexp-checkpoints/*` 的迁移

D4：用户的旧数据已全部删除，旧格式读取器一并删除。U13 把检查点引用改为 `refs/noexp/checkpoints/<会话>/<回合>/<id>` 时，留下了把旧的扁平引用 `refs/noexp-checkpoints/<id>` 搬到新位置的一次性迁移，每次读取工作区状态、结构化差异、回滚与单文件还原前都要先跑一遍（有检查点的会话每次多跑两个 `git` 进程）。本条删除：`crates/drivers/src/workspace_git/checkpoint.rs` 的 `LEGACY_CHECKPOINT_REF_PREFIX` 与 `migrate_legacy_checkpoints`（约 90 行，日志码 GIT-015）及其再导出，`LocalWorkspaceHost` 的实现与 `kernel::WorkspaceHost` 端口上的 `migrate_legacy_checkpoints`，`crates/app/src/dispatch_review.rs` 的 `maybe_migrate_legacy_checkpoints_for_conv` 及其在工作区状态、结构化差异、回滚、单文件还原中的四处调用。`get_structured_diff`、`rollback_checkpoint_with_options`、`revert_checkpoint_file` 的 `sink` 参数只用于报告这次迁移的失败，随之删除，命令注册表三条声明改为不取事件接收端，线协议与绑定不变。GIT-015 从 `scripts/check-error-codes.mjs` 的共享码表删除。测试：`crates/app/tests/card55_r3_r4_r10.rs` 中种入旧引用并验证迁移的一段改为用 `CreateCheckpoint` 建立真实检查点，后续单文件还原与截断步骤照旧运行在它之上，用例名去掉 "u13_migration"；"不得创建旧引用"的断言删除；`bench/scenarios/r3-r10.mjs` 同样删去对旧引用为空的检查。纯删除，`cargo test -p app --test card55_r3_r4_r10` 5/5 通过。真机验收未做（隔离工作树，无运行中的应用）。

<a id="legacy-del-01f"></a>

### LEGACY-DEL-01f（D4）：删除旧记忆宫殿文件的迁移

D4：用户的旧数据已全部删除，旧格式读取器一并删除。记忆宫殿改为随机存储 ID（`.palace-files.sqlite3` 索引 + `<uuid>.db`）时，`crates/store/src/memory/palace_files.rs` 的 `PalaceFiles::open` 每次启动都扫描宫殿目录，把索引中没有的每个 `.db` 文件当作旧的按名字命名的宫殿文件，逐个按 `palace_id` 拆分复制进新文件、重建全文索引后删除原文件。本条删除这次扫描与 `migrate_legacy_file`（共约 65 行），`PalaceFiles::open` 只打开索引；`embedded.rs` 的 `init_palace_schema` 不再被其他模块使用，可见性收回到本文件。删除只验证该迁移的两个测试 `legacy_colliding_palace_file_migrates_each_owners_rows_and_search_index` 与 `failed_palace_migration_preserves_the_original_file`。行为上的附带变化：宫殿目录里不在索引中的 `.db` 文件不再被读取、改写或删除，也不再因其损坏而使记忆库打开失败。纯删除，`cargo test -p store` 全部通过（含随机文件 ID 跨重启与宫殿物理隔离用例）。真机验收未做（隔离工作树，无运行中的应用）。
<a id="palace-key-01"></a>

### PALACE-KEY-01：记忆宫殿密钥按宫殿存 0600 文件，记为 AGENTS 唯一例外（ADR-017）

AGENTS.md 要求整个应用在系统钥匙串里只占一个条目、存全部密钥，而 `PalaceSecretStore`（`crates/store/src/memory/embedded.rs`）把每个宫殿的外部（Qdrant）密钥写成数据目录下的 `.noexp_palace_<宫殿 ID>.secret`（`0600`，复用 `KeyringSecretStore::for_file_backend`），从不进钥匙串。2026-12-02 用户决定（D5 选 B）保持现状并作为例外记录。改动：AGENTS.md 钥匙串条目下加一句例外（存什么、存在哪、为何接受、`0600`、其他密钥不得用文件）；`docs/integration-progress.md` 新增 ADR-017（ADR-016 留给发布/灰度网关会话，未写）；更正声称宫殿密钥在钥匙串里的注释与文档：`crates/app/src/memory_router.rs` 模块注释（原为“keychain / 0600 fallback”）、`crates/net/src/qdrant.rs` 的 `QdrantPalaceEndpoint` 注释、README 的外部 Qdrant 一行，`PalaceSecretStore` 注释注明例外。`pnpm check` 的 `crate-deps`（钥匙串能力检查所在处）扩展：产品代码中只有 `crates/store/src/secrets.rs`（唯一条目自身的 `0600` 降级文件）与 `crates/store/src/memory/embedded.rs` 可以调用 `for_file_backend`，其余位置报错；为不超过 1,000 行，进程派生规则与新规则共用同一遍源码扫描，进程派生的判定不变。测试：`tests/check-script.test.mjs` 新增“[PALACE-KEY-01] crate-deps lets only the single secret store and the palace key store build secret files (ADR-017)”，在临时目录构造两个获准文件、注释与 `#[cfg(test)]` 模块中的调用（不报）以及 store 与 app 中的两处越界调用（各报一条，CLI 退出码 1）；用改动前的 `scripts/check.mjs` 运行时该测试失败（越界调用零报告），改动后通过。`crates/app/tests/palace_key_file.rs` 按组合根的接线（`RoutedMemoryStore::open(store, 数据目录/palaces, 数据目录)`）创建 Qdrant 宫殿，断言密钥文件存在、内容为密钥、权限 `0600`，唯一条目（以计数的钥匙串提供者代替真实钥匙串，测试不得触碰用户钥匙串）未被读写且只含网关密钥，数据目录中其他文件（SQLite、WAL、`.noexp_secret`、宫殿库）都不含该密钥，删除宫殿后文件消失；该测试改动前即通过，记录的是现有行为，保留为回归防护。产品行为无变化，真机验收不适用。

后续修正（审查意见）：界面文案 `memory.externalApiKey` 与 `memory.externalApiKeySaved` 原称密钥存入系统钥匙串，与事实不符，三种语言改为说明存在应用数据文件夹里仅用户可读的受保护文件中，`tests/data/i18n-catalog-snapshot.json` 同步更新（该字段没有现成的界面渲染测试，未新增源码文本断言）；README 与 `docs/repair-plan.md` 的 `store` 行补上该例外并链接 ADR-017，`docs/CHANGELOG.md` 的历史条目追加更正说明而不改写；ADR-017 与 AGENTS.md 把“密钥随宫殿同生同灭”标明为随用户决定 D5=B 记录的工程理由。已知局限：`crate-deps` 新规则只匹配字面的 `for_file_backend(`，绕开该函数直接写文件存密钥的代码查不出来，记为后续项 PALACE-KEY-02（更宽的密钥文件扫描），本次不实现。

<a id="alias-del-01"></a>

### ALIAS-DEL-01（CRATE-10）：删除 `presetId` 兼容别名，命令只接受规范字段名

用户决定 D9（2026-12-02）：没有外部 HTTP 客户端，HTTP/IPC 兼容别名一律删除。`skillId` 的旧名 `presetId` 以 `#[serde(alias = "presetId")]` 挂在 `create_conversation`、`update_conversation_skill`、`enhance_prompt` 三条命令、`SendMessageRequest` 与 `Conversation` 上，当前前端从不发送（审计 CRATE-10：无调用者的别名）。只删别名还不够：命令参数默认忽略未知字段，旧名会被静默丢弃、请求照常成功（技能被当作未选）。修复：删除五处别名；`Command` 与 `SendMessageRequest` 加 `#[serde(deny_unknown_fields)]`（单独一条属性，ts-rs 生成的绑定无差异），旧名与任何未知字段都以正常的无效输入错误 `APP-400` 拒绝，消息里指出字段名。失败测试：`crates/server/tests/audit_protocol_and_api_fixes.rs` 新增 `alias_del_01_preset_id_is_rejected_as_invalid_input`，经真实 HTTP 外壳先用 `skillId` 建会话（200），再对上述四条请求分别发送 `presetId`，断言 400、`APP-400` 且错误中含 `presetId`；修前第一条即返回 200（红灯），修后通过。仍发送 `presetId: null` 的现有服务端测试改为 `skillId`。`crates/app/tests/local_folder_dev.rs` 的测试夹具给每条命令都塞入顶层 `conversationId`，`execute_terminal_command` 与 `browse_local_directories` 并不接受该字段，严格解析后这两处失败；夹具新增 `call_global` 供不带会话的命令使用。`cargo test --workspace`、`node --test tests/*.test.mjs`（320/320）、`node scripts/check.mjs`、`tsc --noEmit` 通过。真机双形态验收未测：隔离工作树中运行，没有运行中的应用。

<a id="alias-del-01-desktop-model"></a>

### ALIAS-DEL-01（CRATE-01）：桌面 `create_conversation` 的 `model` 参数改为 `activeModel`

同一决定 D9 的第二类：桌面外壳的 `create_conversation` 把 `activeModel` 叫作 `model`，`src/core/transport/index.ts` 因此在 Tauri 下单独调用 `invoke("create_conversation", { title, model, ... })`，是唯一一条桌面参数与 `command.args` 不同的命令（审计 CRATE-01）。修复：`crates/desktop/src/bridge.rs` 的参数改名为 `active_model`（Tauri 按 `activeModel` 取值，与绑定一致），删除前端的特例分支，两种外壳都走 `callCommand` 发送同一组参数。HTTP 线协议不变；前端 `createConversation({ model })` 的内部调用形式不变。没有可在自动化中运行 Tauri IPC 的夹具，本改动没有先失败的测试；`tsc --noEmit`、`cargo build --workspace --all-targets`、`node scripts/check.mjs` 与使用 `createConversation` 的 7 个 Node 测试文件（18/18）通过。桌面真机验收未测：隔离工作树中运行，没有运行中的桌面应用；需在桌面版新建一个对话并确认所选模型生效。
<a id="embed-del-01"></a>

### EMBED-DEL-01（D10，审计 INFRA-03）：删除向量嵌入死链，记忆只走关键词检索

用户决定 D10（2026-12-02）第一部分。审计 INFRA-03 指出：产品代码对 `MemoryStore::save` 一律传 `None` 作为嵌入，检索也一律传 `None` 作为查询向量；SQLite 的向量检索只读 `embedding IS NOT NULL` 的行，而这样的行从不产生。编码/解码、余弦打分、向量与关键词的 RRF 融合、`PalaceConfig` 的 `embedding_model`/`embedding_dim`/`keyword_only`、Qdrant 的向量检索分支都只服务这条走不到的路径。删除内容：`kernel` 的 `MemoryStore::save` 去掉嵌入参数、`search` 去掉查询向量参数，`MemorySearchHit.vec` 与 `PalaceConfig` 的上述三个字段删除（绑定重新生成）；`store` 删除 `encode_embedding_le`、`decode_embedding_le`、`cosine_similarity`、`vector_search_sync`、`fuse_rrf_local`，新建宫殿文件的 `memories` 表不再有 `embedding` 列，旧宫殿文件迁移不再复制该列，`save_palace` 不再要求也不再写入 `keyword_only`；`net` 的 Qdrant 删除向量检索分支与 `embedding_dim`，新集合以空向量配置 `{"vectors": {}}` 创建，点一律以无向量方式写入，检索只走负载滚动加关键词打分；`core` 的 MMR 只用词汇 Jaccard 相似度（RRF 跨宫殿融合保留，它融合的是多个宫殿的关键词结果）；界面删除"仅关键词检索"徽标与草稿里的 `embeddingDim`/`keywordOnly`，i18n 删除 `memory.embeddingModel`、`memory.embeddingDim`、`memory.keywordOnly` 三个键（快照同步删除，键数 1544 → 1541），"在所选记忆宫殿中按关键词检索"提示保留。关键词检索（FTS5 BM25 加 CJK 子串回退）未改。

数据库：带编号的迁移未改。`palaces` 表的 `embedding_model`、`embedding_dim`、`keyword_only` 列（v006，v021 曾把 `keyword_only` 全部置 1）仍在，不再读写，新行取列默认值；本次之前创建的宫殿文件里 `memories.embedding` 列仍在、不再读取。由后续迁移删除这些列，登记为 EMBED-DEL-02，本次不加迁移。

测试：新增 `memory::tests::new_palaces_store_no_embeddings_and_old_palace_files_still_recall_by_keyword`，用真实 SQLite 文件检查新宫殿 `memories` 表没有 `embedding` 列、写入后按关键词检索命中，并构造一个带 `embedding` 列和向量数据的旧格式宫殿文件，确认写入新条目后关键词检索同时找回新旧两条。修前该测试失败（列表含 `embedding`），修后通过。原 `keyword_only_hybrid_export_import_and_rebuild_work_end_to_end` 改为 `keyword_search_export_import_and_rebuild_work_end_to_end`，混合检索断言改为英文关键词检索断言；Qdrant 协议对端测试去掉向量存储和 `/points/search`，按关键词检索；需要真实 Qdrant 容器的 `real_qdrant_stores_vectorless_points_and_recalls_them_by_keyword`（`#[ignore]`）改为验证无向量点的更新与关键词召回，本次未运行（本机没有 Qdrant 镜像，未下载）。端到端"记住 → 召回"由现有的 `group_chat`（成员记忆只被本人召回）、`tests_browser_and_memory` 与 bench F1（10/10 题中 8 题前三命中）覆盖，均通过。`cargo test -p store -p net -p core -p kernel -p app -p server` 全部通过，`cargo build --workspace --all-targets`、`node scripts/check.mjs`、`tsc --noEmit`、`node --test tests/memory.test.mjs tests/i18n-catalog.test.mjs tests/artifact-sandbox.test.mjs tests/http-resync-real.test.mjs` 通过；`node bench/run.mjs --only=F,R --quick`：必过 15 过 / 0 失败 / 1 未观察（F5 需要发生压缩才产生自动沉淀条目，本次未发生）。真机双形态验收未测：隔离工作树中运行，没有运行中的应用。
<a id="ctx-design-01"></a>

### CTX-DESIGN-01：上下文管理调研与设计提案（D10；2026-12-02 已接受，见 [ADR-018-ACCEPT](#adr-018-accept)）

用户决定 D10 第二部分要求参照 pi agent 或 opencode 解决上下文管理。本项只做调研和设计，未改产品代码；提案写在 [ADR-018](integration-progress.md#adr-018)，状态为待用户批准。读代码确认的问题：一次运行内部的工具循环从不检查上下文用量；二级“工具输出裁剪”在真实会话中永远不会生效（工具结果不保存为消息节点，下一回合也看不到）；`rolling_summary` 没有写入方；有效上下文计算有三份重复；校准系数拿整次运行累加的 `prompt_tokens` 对比单次请求的估算，工具调用多的运行会把系数推高；易变块插在历史之前，破坏前缀缓存；基准 G1/G3/F5 因为 1,050,000 的窗口下填充只占约 10%，从未触发压缩而一直跳过。提案的分阶段编号为 CTX-DEAD-01、CTX-DUP-01、CTX-ACCT-01、CTX-TRIG-01、CTX-OVF-01、CTX-ITEMS-01、CTX-PRUNE-01、CTX-SUM-01、CTX-CACHE-01、CTX-UX-01、CTX-BENCH-01，批准后再登记。纯文档，没有行为变化，不需要失败测试；真机验收不适用。

### FLAKY-SIDE-03（SIDE-01）：草稿超过保活上限的刷新用例偶发失败

`tests/side-draft-reload-real.test.mjs` 的 "[SIDE-01] a draft longer than the keepalive limit is not lost silently on reload" 在 `92b2a2da` 全量运行中失败，单独运行 5 次 1 次失败。待查等待条件或产品竞态；修复前不计为回归，不放宽超时。

### BENCH-J1-01（GATE-01）：J1 插件场景因基准脚本 `ps` 输出缓冲不足中止

`7c05ca2d` 的严格基准中 J1（Demo MCP plugin）报 `spawnSync ps ENOBUFS` 未观测。原因在基准脚本调用 `ps` 时未设足够的 `maxBuffer`（机器进程多时输出超限），不是产品缺陷。修复：基准脚本改为只查询需要的进程或提高缓冲上限，并让该错误显示为脚本错误而非"未观测"。

<a id="nc-cl-01"></a>

### NC-CL-01（GW-01）：编译期网关源，官方版与灰度版（ADR-016）

原因：用户决定做灰度环境（网关 `pro.noexp.net`），并要求灰度版与正式版本地数据分开、正式发布永远是官方网关。原先网关地址写死在 kernel 常量，存储层把数据库列当作网关地址并与常量比对，前端另有一份 `NOEXP_GATEWAY_URL` 副本，应用标识 `ai.noexp.workspace` 写死在 store 与终端沙箱里。

修法：kernel 的 `gateway_origin!()` 由 cargo 特性 `gray-gateway` 选择，派生 `DEFAULT_GATEWAY_URL`、`GATEWAY_IS_GRAY` 和 `APP_IDENTIFIER`（裸源常量 `GATEWAY_ORIGIN` 随评审修正二的钥匙串分槽加入；授权主机表此时还没有产品调用方，按“不为将来写代码”留给 EXT-OPEN-01/ACCT-SIGNIN-01）；app/desktop/server 用 `gray` 特性透传。`load_config_row` 返回本构建的网关和只读的 `gatewayGray`，不再读数据库列；删除前端的网关常量，顶栏与设置显示配置返回的地址，灰度构建显示三语“灰度版”标识。默认数据目录和实例锁随 `APP_IDENTIFIER` 变化，终端沙箱拒读两种构建的数据目录；灰度桌面包覆盖配置 `tauri.gray.conf.json` 用 `ai.noexp.workspace.gray` 标识并关闭更新，桌面启动核对包标识与编译标识。钥匙串仍只用 `ai.noexp.workspace` 一个条目，按网关源分槽（见下方评审修正二）。正式发布的保证：`pnpm check` 规则 19（`scripts/check-gray.mjs`）、release.yml 不带特性、`scripts/smoke-server.mjs` 对 release 二进制断言官方网关。

先失败的测试：`crates/store/tests/gray_gateway.rs`（`cargo test -p store --features kernel/gray-gateway`）在只改 kernel 时失败：官方构建写入的行读出 `https://ai.noexp.net/v1` 而不是 `https://pro.noexp.net/v1`，默认数据目录仍为 `ai.noexp.workspace`；`tests/gray-badge.test.mjs` 在改顶栏前失败（灰度 server 的配置下没有标识）。另加 `crates/net/tests/gray_origin.rs`（模型客户端只接受本构建网关）、`tests/check-gray.test.mjs`（三种灰度泄漏夹具都被规则 19 拒绝，真实仓库通过）；`scripts/test-rust.mjs` 增加一轮 `cargo test -p store -p net --features kernel/gray-gateway`。SRV-ISO-01 已在 main 由 LEGACY-DEL-01a 解决，本项不涉及。灰度网关真机验收未测：pro.noexp.net 尚未部署，且没有网关测试账户。

#### 2026-12-02 结果

`pnpm check` 17 项 0 错误；`pnpm test` 通过（前端 331 项，Rust 工作区加灰度一轮 `-p store -p net --features kernel/gray-gateway` 全部通过）。`node scripts/smoke-server.mjs` 对本地 release server 通过；对 `pnpm server:build:gray` 产出的灰度 release 二进制失败于“the release binary must not be a gray build”，证明冒烟能拦下灰度包。灰度桌面以 `--features gray --config tauri.gray.conf.json --debug --no-bundle` 构建成功，二进制内含标识 `ai.noexp.workspace.gray`、产品名 `noexp-gray`、钥匙串服务名仍为 `ai.noexp.workspace`。未测：灰度桌面与 Web 的真机四态（pro.noexp.net 未部署、缺网关测试账户），桌面启动时包标识核对未在真实窗口中触发，`pnpm tauri:build:gray` 的完整安装包未构建。

#### 2026-12-02 评审修正

评审确认五处问题，均已修正：
- 终端沙箱只拒读本构建的数据目录，灰度版与正式版同机时能互读数据库和记忆宫殿密钥。改为拒读 `kernel::BUILD_APP_IDENTIFIERS` 列出的两个目录。先失败：`denied_read_dirs_cover_the_given_home` 改为断言两个目录后，官方与灰度构建下都失败。
- 分槽（STO-DOC-01）前两种构建共用钥匙串里同一个 Key：灰度版会把官方 Key 发给 pro.noexp.net，灰度版保存 Key 又会覆盖官方 Key。`KeyringSecretStore::for_db_path_with_mode` 在灰度构建中不走钥匙串，改用本构建数据目录里的 0600 文件，`keychainDegraded` 告知用户并记 STO-010。先失败：`gray_gateway.rs` 的 `gray_build_never_uses_the_shared_keychain_entry_for_its_gateway_key` 在灰度构建下撞上 TestBlockedOsKeychain 的 STO-016。
- 配置了签名环境时 `pnpm tauri:build:gray` 仍产出用官方更新密钥签名的更新包。`clientArgs` 移到 `clients/build-args.mjs`，识别灰度构建时不加签名覆盖并以关闭更新包的覆盖收尾；`stage-release.mjs` 拒绝灰度产品名的安装包。先失败：`tests/update-release.test.mjs` 两项（旧 `stage-release.mjs` 会暂存灰度包）。
- 发布保证只覆盖 server。`scripts/smoke-client.mjs` 读取打包桌面新建配置里的网关并断言官方；规则 19 另查 release.yml 运行的 package.json 脚本、`--all-features` 和 `.cargo/config.toml`。先失败：`tests/check-gray.test.mjs` 新增三项在旧规则下失败；smoke-client 对灰度桌面二进制失败于 `https://pro.noexp.net/v1`，对官方桌面二进制通过。

#### 2026-12-02 评审修正（二）：钥匙串条目按网关源分槽

评审确认：上面第二项的做法让灰度构建在钥匙串可用时也把 Key 写进 0600 文件，违反 AGENTS 的密钥文件规则和用户决定 (a)，并把非钥匙串故障报成 `keychainDegraded`/STO-010；分槽后该文件还会被整条提升进钥匙串，覆盖官方 Key。修法：删除灰度构建绕开钥匙串的分支，单一条目改存按网关源分槽的文档（`crates/store/src/secret_document.rs`，键为 kernel 新增的 `GATEWAY_ORIGIN`；`OFFICIAL_GATEWAY_ORIGIN` 标明分槽前原始值的归属，两者都由 `gateway_origin!()` 这一处派生）。`KeyringSecretStore` 只读写本构建的槽：钥匙串里的原始值放进官方槽并写回；降级文件（含灰度构建此前写在自己数据目录里的原始 Key）在钥匙串可用时按槽并入、再删除，本构建的槽以文件为准，其他槽只补缺；钥匙串写失败时把整份文档写进 0600 降级文件；删除只清本构建的槽，文档为空才删条目。STO-025（新版本文档）与 STO-026（无法解析）不覆盖原值，接入自检映射与 `check-error-codes.mjs` 共享码表。宫殿密钥文件（ADR-017）仍按原值存取，不做格式识别。

先失败：`gray_gateway.rs` 的 `both_builds_keep_their_key_in_their_own_slot_of_the_single_keychain_entry` 在旧实现下官方、灰度两种构建都失败（另一构建槽里的文档被当成本构建的 Key）。`secrets_tests.rs` 新增 7 项、`secret_document_tests.rs` 5 项，覆盖分槽、原始值迁移与写回失败、降级文件并入、钥匙串写失败、STO-025/026 不覆盖、文件模式与宫殿原值。`secret_configuration.rs` 恢复为两种构建在测试配置下都撞上 STO-016；`palace_key_file.rs` 断言条目里是分槽文档。`cargo test -p store` 与加 `--features kernel/gray-gateway` 一轮全部通过，`cargo test -p app --test palace_key_file --test diagnose_keychain_truth` 两种构建通过。未测：真机钥匙串上灰度与官方构建并存（pro.noexp.net 未部署、缺网关测试账户）。已知限制：本次之前的官方构建会把分槽文档当作原始 Key 读出，两种构建并存时须都用本次之后的版本。

<a id="lint-fmt-01"></a>

### LINT-FMT-01（审计 TOOL-02 / CRATE-02）：Rust 工作区接入 rustfmt，`pnpm check` 规则 17 强制格式

审计指出 Rust 工作区没有格式化工具，`cargo fmt --check` 约 3,000 处差异；kernel 和部分 app 文件一行塞多条语句，行数规则量到的不是真实体量。改动分三次提交：`chore: add rustfmt config` 在仓库根新增 `rustfmt.toml`，只用稳定选项（`edition = "2021"` 与 `Cargo.toml` 一致，`newline_style = "Unix"`），其余全部默认，`max_width` 不调大，避免用加宽行来躲行数规则；`style: format the Rust workspace with rustfmt`（`155297b4c3705d1b2cb7315ca12a568dcaaa76cd`）只含 `cargo fmt --all` 的机械结果（325 个文件，含 `tests/support/*.rs` 这类经 `#[path]`/`include!` 进入 crate 的共享夹具），`cargo build --workspace --all-targets` 通过，无逻辑改动；该提交写入 `.git-blame-ignore-revs`，README 开发说明给出 `git config blame.ignoreRevsFile .git-blame-ignore-revs`。格式化后 12 个文件超过 1,000 行，按职责拆分见 [LINT-FMT-02](#lint-fmt-02)；`crates/kernel/src/types.rs` 由 534 行变为 1,438 行，仍在规则 15 的 1,500 行以内。

规则 17：`scripts/check-rustfmt.mjs` 在仓库根运行 `cargo fmt --all -- --check`，rustfmt 要改写的每个文件记一条错误并给出首个差异行号；根目录没有 `Cargo.toml` 时没有 Rust 工作区，不报；有工作区但 cargo 不在 PATH、rustfmt 组件缺失或命令因其他原因失败时报一条错误并附命令输出，不跳过。`scripts/check.mjs` 由 991 行变为 995 行。测试：`tests/check-script.test.mjs` 新增 "[LINT-FMT-01] check rule 17 runs cargo fmt --check on a real cargo project, names unformatted files, and fails when cargo cannot run"，在临时目录建一个真实的最小 cargo 包：格式正确时无发现、CLI 退出 0；一行多语句时报 `src/lib.rs`、CLI 退出 1；PATH 中没有 cargo 时 CLI 退出 1 并说明 cargo 找不到。未接入规则时该测试失败（`checks.rustfmt` 不存在），接入后通过。纯工具与格式改动，产品行为无变化，真机验收不适用。

<a id="lint-fmt-02"></a>

### LINT-FMT-02（LINT-FMT-01 后续）：格式化后超出 1,000 行的 12 个文件按职责拆分

格式化后规则 1（按物理行计数）报 12 个文件超限，规则 15 无超限。每个文件一次提交 `refactor: split <file> by concern after formatting`，搬移的代码原样不改（只有 rustfmt 的缩进变化），实现只有一份，公开路径不变，不加只做转发的层，也不按行数切成"第二部分"：

| 文件（格式化后行数） | 拆分 |
| --- | --- |
| `crates/core/src/run/runner.rs`（1,327） | 回合循环 `execute_run_inner` 移到 `run/turn_loop.rs`（另一个 `impl RunEngine`，与 prepare/group_turn/sub_run 同一模式），引擎、活动运行守卫与 panic 恢复留在 `runner.rs`（444 / 905 行） |
| `crates/app/tests/group_chat.rs`（1,240） | 回环 Responses 对端与回合夹具移到 `tests/group_chat_peer/mod.rs`；轮次路由、四种结束状态与模型目录校验留在 `group_chat.rs`；成员记忆与按模式用工具移到新测试 `group_chat_memory.rs`（465 / 511 / 297 行） |
| `crates/core/src/guard/mode_policy.rs`（1,227） | M5 决策表逐行测试移到 `guard/mode_policy_tests.rs`（`#[path]`，与 `rules_tests.rs` 同一约定）（664 / 562 行） |
| `crates/store/src/migrations/mod.rs`（1,173） | 升级测试移到 `migrations/tests.rs`，多行 SQL 字面量逐字节不变（299 / 875 行） |
| `crates/core/src/tools/computer_tools_tests.rs`（1,148） | 窗口遮挡、焦点转移与位置不可证明的落点测试移到子模块 `computer_tools_occlusion_tests.rs`，共用父模块的 `Desk` 夹具（897 / 258 行） |
| `crates/core/src/tools/ssh_manager.rs`（1,115） | 内联测试（探测缓存、配置写入后重探、断连重连与端口转发恢复）移到 `tools/tests/ssh_manager_probe_reconnect.rs`（689 / 426 行） |
| `crates/app/src/background_tracker.rs`（1,056） | `AppContext` 一侧（工作流同步、按会话取消、列表/取消命令、事件转发、运行与 SSH 跟踪、`AgentRunTrackingSink`）移到私有子模块 `background_tracker/app_tasks.rs`；追踪器本身及其测试留下（466 / 600 行）。即 GOV-010 所说的"追踪状态 vs. 应用侧路由"拆分 |
| `crates/app/src/dispatch_workspace.rs`（1,039） | 先计划工作流命令（读取/保存、批准、推进阶段）移到私有模块 `dispatch_workflows.rs`（703 / 353 行）；PRM-020（YOLO 前置条件不满足）因此出现在两个文件，以同一含义登记进 `scripts/check-error-codes.mjs` 的共享码表 |
| `crates/desktop/src/bridge.rs`（1,026） | 11 条记忆宫殿 IPC 命令移到私有模块 `bridge_memory.rs`，`generate_handler!` 从新模块取，与其他 `bridge_*` 一致；前端调用的命令名不变（875 / 160 行） |
| `crates/core/src/run/sub_run.rs`（1,019） | 子运行回合循环 `execute_sub_run_inner` 移到 `run/sub_run_loop.rs`；`SubRunOutcome::finished`/`with_usage` 改为 `pub(super)`（345 / 692 行） |
| `crates/core/src/guard/computer_guard.rs`（1,014） | 测试移到 `guard/computer_guard_tests.rs`（643 / 368 行） |
| `crates/core/src/tools/workspace_search.rs`（1,005） | 沙箱内、遵守 `.gitignore` 的文件遍历（含嵌套 `.gitignore` 解析与 `MAX_WALK_FILES`）移到私有子模块 `workspace_search/walk.rs`（689 / 336 行） |

每次拆分后运行 `cargo build` 与所在 crate 的全部测试，均通过；测试数与拆分前相同（core 库 202 过 2 忽略；app 全部 45 个测试目标通过，`group_chat` 2 个、`group_chat_memory` 1 个）。拆分后全部 `.rs` 文件中最大的非 kernel 文件为 `crates/core/src/run/events.rs` 997 行。没有新增失败测试：行为不变，判据是规则 1 由 12 条降为 0 条。真机验收不适用（无产品行为变化）。

<a id="crate-01"></a>

### CRATE-01（审计 CRATE-01 / FE-STATE-01）：桌面壳收敛为单个 `invoke_command`，删除逐命令转发

审计指出桌面壳是三层浅转发：`crates/desktop/src/bridge*.rs` 里每个 `Command` 变体各有一个 `#[tauri::command]` 函数，把参数原样拼回 `Command` 再调 `AppContext::dispatch`；`generate_handler!` 再列一遍；前端 `callCommand` 在桌面上把 `{cmd, args}` 拆开调 `invoke(cmd, args)`。复核当前代码（rustfmt 之后）：转发函数 154 个（`bridge.rs` 72、`bridge_workspace.rs` 29、`bridge_memory.rs` 11、`bridge_schedules.rs` 11、`bridge_files.rs` 7、`bridge_monitor.rs` 6、`bridge_queue.rs` 6、`bridge_tasks.rs` 6、`bridge_computer.rs` 5、`bridge_computer_stop.rs` 1），全部只做转发；其中 `remember_entry` 和 `submit_feedback` 额外把缺省的 `source`/`tags` 补成默认值，`Command` 上已有 `#[serde(default)]`、前端也总是传值，行为不变。另有 `set_ssh_remote_dir`、`list_ssh_remote_dir`、`read_ssh_remote_file` 三条命令在注册表和 HTTP 壳里有、`generate_handler!` 里漏列，桌面窗口调用时 Tauri 报命令不存在；改为单入口后这三条在桌面上也可用。

改动：`app::command_registry::dispatch_raw_command` 增加 `CommandSource` 参数（仍为 crate 私有）；`AppContext::dispatch_raw` 以 `Http` 调用（`desktop_only` 命令按未知命令拒绝，行为不变），新增 `AppContext::dispatch_desktop` 以 `Native` 调用同一函数。桌面壳只剩一个命令转发入口 `invoke_command(payload)`，函数体就是 `dispatch_desktop(payload, tauri 事件 sink)`，参数解析、未知命令、参数错误与结果和 HTTP 壳走同一段代码。删除 154 个转发函数、`dispatch_tauri` 辅助函数与 8 个 `bridge_*.rs` 文件；`bridge_computer_stop.rs` 去掉其转发命令后只剩全局停止快捷键插件，改名 `computer_stop.rs`。`generate_handler!` 由 158 项变为 5 项：逐个核对后只保留真正属于桌面壳的 4 个更新器命令（`desktop_update_info`、`desktop_set_update_source`、`desktop_check_update`、`desktop_install_update`，依赖 `WebviewWindow` 与更新器插件状态，HTTP 壳没有对应物）和 `invoke_command`；`pick_native_folder`、`reveal_workspace` 与电脑操作命令是注册表里的 `desktop_only` 应用命令，经 `invoke_command` 以桌面来源到达。desktop crate 由 2,669 行变为 513 行。前端 `src/core/transport/index.ts` 的 `callCommand` 在桌面上改为 `invoke("invoke_command", { payload: command })`，两壳发送同一个 `{cmd, args}` 信封，不再有按命令的特例（旧的 `create_conversation` 参数改名特例已在 ALIAS-DEL-01 删除，复核无残留）。删除 6 个没有任何调用者的一行包装：`listModels`、`listConversationCapabilities`、`revokeConversationCapability`、`executeComputerAction`、`exportSkills`、`generateBranchName`（后端命令保留，HTTP 与桌面仍可调用）。代码与测试合计删除 2,239 行、新增 230 行（含契约测试 170 行，不计本台账与 CHANGELOG）。

测试：新增 `crates/server/tests/desktop_envelope_contract.rs` 的 "desktop_entry_and_http_shell_answer_the_same_envelope_alike"：同一个应用上下文，一边调用 `invoke_command` 的函数体 `AppContext::dispatch_desktop`，一边经真实回环 HTTP 壳（签发会话 + CSRF）`POST /api/command` 发送同一 JSON 信封，比较 `create_conversation`（形状一致）、`list_conversations`（结果完全相同）、未知命令（同为 `STO-404`）、缺 `cmd` 的信封与缺字段、多余字段 `presetId` 的参数错误（同为 `APP-400`，错误体完全相同），以及 `desktop_only` 的 `reveal_workspace`：HTTP 报未知命令，桌面入口到达命令本身。改动前该测试编译失败（`dispatch_desktop` 不存在），改动后通过。`dual_shell_parity`、`http_shell`、`app` 注册表单元测试与 desktop crate 测试通过。前端桌面分支没有自动化测试：要测只能用替身顶替 Tauri 运行时，按 AGENTS.md 不做，由真机验收覆盖。

真机验收：未测。本环境无法启动桌面窗口。需在 `pnpm tauri:dev` 中依次点过：新建对话并发送一条消息（流式事件到达）；重命名、删除对话；设置抽屉保存网关配置并测试连接；记忆宫殿新建、记住一条、列出；文件面板浏览并保存一个文件；选择本地文件夹（原生对话框，`pick_native_folder`）与在访达中显示（`reveal_workspace`）；SSH 面板列出远端目录（此前桌面不可用的 `list_ssh_remote_dir`）；电脑操作面板查看状态并点击停止；设置中检查更新。每一步看成功、失败（如断网时测试连接）、取消（运行中点停止）与空状态（无对话、无记忆）四种情况。
<a id="crate-05"></a>

### CRATE-05（审计 CRATE-05）：crate 依赖规则改读 `cargo metadata`，按真实包名和依赖类型检查

审计指出 `pnpm check` 规则 3 的依赖检查只逐行解析精确的 `[dependencies]` 段：`[target.<cfg>.dependencies]`、`[dev-dependencies]`、`[build-dependencies]` 里的依赖完全看不见；`updater-http = { package = "reqwest" }` 这类重命名按别名比对，真实包名漏过；能力表也没有 `tokio-tungstenite` 和 `tauri-plugin-updater`。复核当前代码属实（`scripts/check.mjs` 的 `parseCargoDependencies`，`[` 开头的行只认 `[dependencies]`）。

改动：清单部分移到新模块 `scripts/check-crate-deps.mjs`，由 `checkCrateDependencies` 接入；旧的 `parseCargoDependencies` 和 `check.mjs` 里的两张表删除，`scripts/check.mjs` 由 995 行变为 930 行。新规则在仓库根运行 `cargo metadata --format-version 1 --no-deps --offline`，对每个工作区成员的每条依赖按真实包名、依赖类型（normal/dev/build）和 target 检查：成员必须登记在 `CRATE_INTERNAL_ALLOWLIST`（未登记的新 crate 报错）；内部依赖只能指向允许表中的 crate（领域 crate 只到 `kernel`，`app`、`desktop`、`server` 为 ADR-007 记录的装配 crate）；能力表按包名或前缀匹配，网络新增 `tokio-tungstenite`、`tungstenite`，Tauri 外壳新增 `tauri-build` 与 `tauri-plugin-*` 前缀。dev-dependencies 同样受这些规则约束，只放行 `CRATE_DEV_DEPENDENCY_EXCEPTIONS` 里列出的现有测试边：`core` 测试用真实的 `drivers`/`net`/`store`，`server` 测试用真实的 `core`/`drivers`/`net`/`store`，`app` 测试直接打开 SQLite 文件核对写入（`rusqlite`）；这些边只进测试构建，不进产品构建，列表之外的 dev 依赖照常报错。发现项给出清单文件、依赖所在行、段名和别名。有 crate 清单但仓库根没有工作区 `Cargo.toml`、cargo 不在 PATH 或 `cargo metadata` 失败时，报一条错误并附原因，不跳过。进程派生只在 `drivers` 的源码扫描、密钥文件写入者检查和终端单一派生点检查不变。当前仓库 0 发现。

测试：`tests/check-script.test.mjs` 新增 "[CRATE-05] crate-deps reads the real cargo metadata: …"，在临时目录建真实 cargo 工作区（不连网，`--no-deps --offline`）：与本仓库同形的工作区无发现；八个红样例各报出预期的文件、行号和消息——`[target.'cfg(unix)'.dependencies]` 里的内部依赖、`[dev-dependencies]` 里的内部依赖和数据库能力、`[build-dependencies]` 里的 `reqwest`、`http = { package = "reqwest" }` 与 `local_store = { package = "store" }` 两个重命名、`tokio-tungstenite`、`tauri-plugin-updater`、未登记的工作区成员；没有根工作区时报错；PATH 中没有 cargo 时 CLI 退出 1 并说明原因。换回旧的 `check.mjs` 时该测试失败（target 段样例 0 条发现），改后通过。原有两个依赖规则夹具（"synthetic violations" 与 PALACE-KEY-01）改为真实 cargo 工作区，断言不变。纯检查工具改动，产品行为无变化，真机验收不适用。
<a id="flaky-side-03-fix"></a>

### FLAKY-SIDE-03 修复：长草稿刷新用例不再假定常规保存一定到达网络层

查明为测试时序假设，不是产品竞态。在用例里临时记录每个被 `Fetch.requestPaused` 截下的请求后单独连跑 8 次：通过的运行里 70 KiB 草稿的 `save_conversation_draft` 先到网络层并被闸门扣住；失败的运行里这条请求根本没有出现，页面在把它交给网络层之前就因刷新而取消了它。两种情况下服务器都没有收到草稿，刷新后的页面都显示"上次的修改在页面关闭前没有保存"，存储的草稿仍是 `{ text: "", revision: 0 }`——这正是 `useDraftPersistence.ts` 注释写明的行为（超过保活上限的保存走常规请求，关闭中的页面可能把它切断，标签页记住文本指纹，刷新后提示）。失败的是用例的 `assert.ok(gate.held(), ...)`：它要求常规保存一定先到达网络层，而这取决于浏览器卸载时机。

修复只改测试：删去该断言，保留闸门（请求若到达网络层仍被扣住，保证服务器收不到）、"已提示"结局与存储为空两条断言，并在注释里说明两种卸载时机都合法；若产品误把长草稿作为保活请求发出，会清掉提示指纹，"已提示"断言失败，因此原断言要排除的错误仍被覆盖。没有放宽超时。验证：修改前单独运行 15 次 7 次失败（均为该断言，结局为"已提示"）；修改后单独运行 15 次 15 次通过，整个文件 3/3 通过。产品行为无变化，真机验收不适用。

<a id="bench-j1-01-fix"></a>

### BENCH-J1-01 修复：基准只读取需要的进程命令行，读不到进程表时显示为基准脚本错误

原因复现：本机另有三个命令行各 400 KB 的进程时，`ps -axo pid=,ppid=,command=` 输出约 1.5 MB，超过 `execFileSync` 默认 1 MiB 缓冲，抛 `spawnSync ps ENOBUFS`；J1 的 `catch` 把它记成 `SKIP`、实测列为"not observed"，看起来像产品没被观测到。`bench/scenarios/external.mjs` 与 `bench/scenarios/card5-plugins.mjs` 各有一份同样的进程表读取代码。

修复：新增 `bench/lib/processes.mjs` 的 `descendantProcesses(rootPid)` 作为基准唯一的进程表读取处，两份旧实现删除，J1、J2、M15a 的调用方全部迁入。它先只读全表的 pid 与父 pid（约 14 KB），算出服务器的后代后，只对这些 pid 用 `ps -o pid=,ppid=,command= -p <pids>` 读命令行，缓冲上限显式设为 16 MiB；`ps` 无法运行或以 0/1 以外的状态退出时抛 `HarnessError`（`ps -p` 在列出的进程中途退出时返回 1，按已读到的行处理）。`bench/lib/scorecard.mjs` 新增 `HarnessError` 与 `Scorecard.aborted()`：场景抛出 `HarnessError` 时该行实测列为 "harness error"，说明写 "benchmark harness error, not a product result: …"；其他异常仍记为"scenario aborted: …"、实测"not observed"。J 组两处 `catch` 改用它。

测试：新增 `tests/benchmark-processes.test.mjs`。"[BENCH-J1-01] descendantProcesses finds a server's child while other processes' command lines exceed 1 MiB" 起三个 400 KB 命令行的真实 node 进程作干扰，再起一个带子进程的根进程，断言只找到该子进程且读到其命令行；换回旧实现时以 `spawnSync ps ENOBUFS` 失败。"[BENCH-J1-01] a process table that cannot be read is a harness error on the scorecard, not 'not observed'" 在 PATH 为空时调用真实 `ps`，断言抛 `HarnessError`，并经 `renderMarkdown` 断言记分卡行为 "harness error"、普通异常仍为 "not observed"；旧实现抛普通 `ENOENT` 错误，测试失败。基准：`node bench/run.mjs --only=J --label=bench-j1-01` 中 J1/J2/J3 均 PASS（J1：可调用、杀进程后服务存活、入口文件改动后状态 tampered 且调用被拒、残留插件进程 0）；在 1.5 MB 进程表（同样三个干扰进程）下重跑 `--only=J`，J1–J3 仍 PASS；迁移后的 M15a–c 在 `--only=M` 中 PASS。仅基准脚本改动，产品行为无变化，真机验收不适用。

<a id="bench-l1-retry-01"></a>

### BENCH-L1-RETRY-01（FOLLOWUPS-01 c）：L1 延迟场景的重试种子从未运行

`bench/scenarios/latency.mjs` 为了让历史树有分支，在测量前对种子回合发一次 `retry_message_with_model`，但把字段放在参数顶层而不是 `req` 内。命令参数拒绝未知字段（ALIAS-DEL-01）后，服务器回 `APP-400`："unknown field `conversationId`, expected `req`"；场景只在 200 时等待，于是静默跳过，L1 一直在没有重试分支的历史上测量。种子回合没启动时也同样静默跳过。

修复：请求改为 `{ req: { conversationId, targetAssistantId, model, enableThinking, enableBrowser } }`，与 `RetryMessageRequest` 及前端 `ipc` 一致；种子回合未启动、未在 30 秒内结束、重试被拒或未结束时场景抛错，L1 记为 "group L aborted"，不再在缺分支的历史上继续测。原始结果 `raw.L.L1.seedRetry` 记录重试的 runId、助手消息 id 与终止阶段。验证：在真实服务器上同一会话中，旧写法得到 HTTP 400（上述 APP-400），`req` 写法得到 200 与 runId；`node bench/run.mjs --only=L --skip-build --label=latency-retry` 中 `seedRetry` 为 `{"terminal":"run:phase","phase":"completed"}`，L1 PASS（warm p95 99.3 ms）。仅基准脚本改动，无产品行为变化；基准场景不是自动化测试，没有对应的失败测试，证据为上面两次运行。真机验收不适用。

<a id="gov-010"></a>

### GOV-010：`background_tracker.rs` 按职责拆分（已由 LINT-FMT-02 完成）

任务池 GOV-010 要求把 `crates/app/src/background_tracker.rs` 按真实职责拆为追踪器状态与 `AppContext` 一侧的按类取消路由。这已由 LINT-FMT-02 的提交 `d62cf9b0`（`refactor: split background_tracker.rs by concern after formatting`）完成：工作流同步、按会话取消、列表/取消命令、事件转发、运行与 SSH 跟踪和 `AgentRunTrackingSink` 移到私有子模块 `background_tracker/app_tasks.rs`，追踪器本身及其测试留在 `background_tracker.rs`（当前 466 / 600 行），代码原样搬移、公开路径不变。本条只把 `docs/integration-progress.md` 任务池中的 GOV-010 行由"待实施"改为已完成并注明该提交。纯文档，无代码与行为变化。
<a id="core-05"></a>

### CORE-05（审计 CORE-05）：辅助模型调用只剩一份 `context::aux_turn`

审计指出辅助模型调用写了三份：`prompt/text_gen.rs` 的 `run_aux_json_turn`（提交说明、分支名）、`prompt/compiler.rs` 中 `enhance_prompt_via_gateway` 内联的一份（NET-030/031/032 与前者逐行重复）、`run/title_refinement.rs` 的第三份（RUN-047）。复核当前代码：三份都用 `ModelStreamRequest::auxiliary`（Terra、默认 effort、不等目录）与 20 秒超时，都不记用量；差别在错误分类——提示词增强保留网关回答自带的类别（额度、鉴权拒绝为 UserFixable，记 NET-032），传输失败记 NET-031；提交说明与分支名把所有失败都记成 NET-032 Transient，于是网关明确拒绝（如 `insufficient_quota`）被当作可重试；标题细化直接透传底层错误，超时记 RUN-047。

改动：`text_gen.rs` 中唯一的 `pub(crate) async fn aux_turn(model_client, config, system_prompt, user_prompt, op_label)` 承担密钥检查（NET-030 UserFixable）、请求构造、20 秒超时（NET-031 Transient）与错误分类（网关回答保留其类别记 NET-032，无网关回答记 NET-031 Transient），取的是三份中最完整的提示词增强那份。提示词增强、提交说明、分支名、标题细化四个调用方都改为调用它；`compiler.rs` 的内联实现与 `ENHANCE_PROMPT_TIMEOUT`、`title_refinement.rs` 的内联实现与 `TITLE_REFINEMENT_TIMEOUT` 删除，`run_aux_json_turn` 改名为 `aux_turn`。各调用方原有的前置判断不变：空草稿直接返回空结果，空 diff/空请求报 InvalidInput，标题细化在未配置密钥或无历史时不发请求（后台任务，失败只记日志）。可见变化：提交说明与分支名遇到网关拒绝时报 UserFixable 而非 Transient；提交说明与分支名在网关根本没有回答时（连接被拒、被重置等传输失败）的错误码由 NET-032 Transient 改为 NET-031 Transient，类别不变、只是码变了，与提示词增强一致（超时本来就是 NET-031）；标题细化的失败码改为 NET-030/031/032（只出现在 RUN-047 的 warn 日志里）。NET-030/031/032 现在只出现在一个产品文件中（第二轮起为 `context/aux_turn.rs`），`scripts/check-error-codes.mjs` 中这三个跨文件共享码的登记随之删除（规则 13 要求）。

测试：`crates/core/src/tests/aux_turn.rs` 的 "every_auxiliary_caller_reports_a_gateway_quota_denial_as_user_fixable" 用回环 Responses 对端（`tests/support/responses.rs`）对四个调用方各回一次 200 + `insufficient_quota` 错误信封，断言四者都得到 NET-032、UserFixable、包含网关原文，请求模型都是 Terra，指令依次是四个任务，且标题未被改动。改动前该测试在提交说明处失败（`left: Transient, right: UserFixable`），改动后通过。另跑 core 的 prompt 测试、`tests_browser_and_memory`、`e2e_scenarios`（含标题细化成功路径）与 app 的 `r14b_routing_and_effort`、`card6_modes_roles_r14d`，均通过。真机验收（提交说明、分支名在真实网关下的拒绝提示）：未测，本工作树无应用已保存的网关凭据。

复核第二轮：`context/compactor.rs` 的 `summarize_slice_with_model` 还有第五份辅助调用（`ModelStreamRequest::auxiliary` + `stream_turn`，用调用方的取消信号，不设时限，错误直接透传为 NET-001）。它与另外四个是同一件事——一次辅助单轮模型调用——差别只在取消与时限，于是合并：`aux_turn` 移到 Layer 0 的 `crates/core/src/context/aux_turn.rs`（compactor 在 Layer 0，不能向上引用 `prompt`；规则 3），新增两个参数 `timeout: Option<Duration>` 与 `cancel_rx: Option<&mut watch::Receiver<bool>>`。四个短任务传 `Some(AUX_TURN_TIMEOUT)`（20 秒，不变）与 `None`；上下文压缩传 `None`（不设时限，与原来相同）与调用方的取消信号，取消时 `aux_turn` 返回 `AppError::Cancelled`，压缩把它还原成原来的 `ModelSummaryOutcome::Cancelled`（自动压缩记 `report.cancelled`，手动压缩报 RUN-499）。`compact_conversation_with_model` 自己的密钥检查（AppError::Gateway）删除，由 `aux_turn` 的 NET-030 承担；顺序上的差别：未配置密钥且没有可压缩的旧消息时，现在先报"没有可压缩的消息"（InvalidInput）。可见变化：压缩摘要失败的错误码由 NET-001 改为 NET-030/031/032（网关拒绝保留其类别）；自动压缩失败时的告警文字与超窗报错的外层文字不变，只是内含的错误文本带上了这些码。

测试：同文件新增 "context_compaction_summary_reports_a_gateway_quota_denial_like_every_auxiliary_call"——回环 Responses 对端对手动压缩的摘要请求回 200 + `insufficient_quota`，断言 NET-032、UserFixable、请求模型是 Terra、指令是摘要任务、没有写入压缩段；改动前失败（`left: "NET-001", right: "NET-032"`），改动后通过。新增 "context_compaction_summary_call_stops_when_the_caller_cancels"——对端读到摘要请求后挂住连接不回答，测试随即发取消，断言 10 秒内以 `AppError::Cancelled` 结束、没有写入压缩段；它守的是合并后取消仍然生效，改动前后都通过。core 库全部测试 205 过 2 忽略（含 `tests_compactor` 的 C-03 失败告警与超窗报错）。真机验收（真实网关下的压缩与取消）：未测，本工作树无应用已保存的网关凭据。
<a id="ui-04-reg"></a>

### UI-04-REG（审计 UI-04，用户决定 D7 / ADR-010）：工具注册表成为应用壳唯一的工具入口来源，删除重复入口

审计指出应用壳靠深层 prop drilling 接线：`AppDrawersProps` 41 个字段（审计时 66），`TopNav` 44 个属性、17 个 `onToggleX` 回调（不传就静默隐藏菜单项），`App.tsx` 268 个 JSX 属性赋值（按 `\w+={` 计 230，审计时 225），新增一个抽屉要改 4 个以上文件；同一能力有多个入口。本次为第 1 步：

- `src/app/toolRegistry.tsx` 是唯一的工具表：`id → {component, labelKey, icon, shortcut, opens（drawer / tool-area）, entry（tools-menu / system-menu / topnav-button / tool-area）}`。TopNav 的 Tools/System 菜单（`ToolMenuItems`）、TopNav 的工具按钮、右侧工具区的标签（`SplitWorkspace`）、抽屉层（`AppDrawers`）和快捷键（`useGlobalShortcuts`，Settings 的 ⌘,/Ctrl+, 从注册表取，不再写死在 `nav.settingsTooltip` 文案里）都由它生成；`openTool` / `toggleDrawerTool` / `closeTool` / `requestCloseTool` 是打开关闭工具的唯一路径，取代 `useLayoutOverlays` 的 `openDrawerExclusive`、`toggleDrawerExclusive`、`handleCloseDrawer`、`toggleDiagnosticsDrawer`、`openDiagnosticsForRun`。
- 抽屉从自己的 store 取数：新增 `src/app/shellStore.ts`（当前主任务、配置、提示条、Skills 归属任务、API Key 聚焦），`App` 的对应 `useState` 移入；`useShowToast` 是唯一的提示入口。诊断的跳转与上报（原 `useWebSessionBridge` 中五个回调）移到 `src/app/diagnosticsRouting.ts`，诊断与任务抽屉直接调用。只有 App 自己的 hook 能完成的动作（模型目录、主题、保存配置、技能应用、上下文压缩、工作流刷新）经 `ToolServicesContext` 注入一次。
- 计数（之后）：`AppDrawersProps` 删除，`AppDrawers` 无属性；`TopNav` 17 个属性、4 个 `on*` 回调，不再有任何按工具的属性；`App.tsx` JSX 属性赋值 210（按 `\w+={` 计 172），796 行（原 876）。

入口前后（ADR-010：左项目、中主任务、单一右工具区）：

| 能力 | 之前的入口 | 之后的唯一入口 |
| --- | --- | --- |
| Skills / Memory / Plugins | Tools 菜单 + 侧栏底部快捷按钮 | Tools 菜单（侧栏底部按钮删除） |
| Rules / Roles | System 菜单 + 设置抽屉"治理"按钮 | System 菜单（设置内按钮删除；Plugins 同样删除） |
| 任务（待办/工作流/定时） | Tools 菜单 Tasks + TopNav 任务按钮；Workflows、Schedules 菜单项从未接线 | TopNav 后台任务按钮（含运行数）；工作流、定时在抽屉标签内 |
| 上下文预算 | System 菜单 + TopNav 用量按钮（空任务时隐藏） | TopNav 用量按钮，空任务时也显示（不带数字，U-03） |
| 诊断（追踪/监控/反馈） | System 菜单；Monitor、Feedback 菜单项从未接线 | System 菜单，监控与反馈在抽屉标签内 |
| 设置 | TopNav 齿轮 + ⌘, | 同左，快捷键来自注册表 |
| Diff/检查点 | 右侧工具区 Diff 标签 + `DiffCheckpointDrawer` 抽屉（只经 WorkspaceBar 的死分支可达） | 右侧工具区 Diff 标签；抽屉与 `"workspace"` 抽屉 id 删除，`DiffCheckpointDrawer.tsx` 改名 `WorkspaceDiffPanel.tsx` |
| 文件/预览/浏览器/终端/审查/桌面 | 右侧工具区标签 | 同左，标签由注册表生成（桌面仅原生） |
| 后台任务运行提示 | Tools 菜单触发按钮上的提示圆点（有后台任务运行时亮） + TopNav 任务按钮上的运行数 | TopNav 任务按钮上的运行数（圆点删除：任务入口已不在 Tools 菜单里，运行数在唯一入口上直接显示） |
| 上下文用量数字 | System 菜单"上下文"项上的用量徽标 + TopNav 用量按钮上的数字 | TopNav 用量按钮上的数字（徽标随 System 菜单项一起删除，数字留在唯一入口上） |

保留的上下文动作（不是导航入口）：错误提示条与模型面板里的"打开设置"、网关状态胶囊、欢迎页的"工作区文件/规划工作流"、WorkspaceBar 的 Diff 按钮（打开右侧 Review 标签）、Composer 技能选择器的"浏览全部"。删除的文案键：`sidebar.quickSkills/quickMemory/quickPlugins`、`settings.governanceTitle/openRules/openRoles/openPlugins`、`workspace.drawerTitle/drawerSubtitle`、`nav.monitorTooltip/feedbackTooltip/schedulesTooltip/workflowsItem`；新增 `browser.tabName`。

窄屏焦点：Composer 的 `autoFocus` 原先在抽屉关闭的同一提交里把焦点抢到输入框，390px 下关闭抽屉后焦点不回触发按钮；现在推迟一帧，只在没有可见控件持有焦点时才聚焦输入框。

测试：`tests/tool-registry-topnav.test.mjs` 渲染真实 `TopNav`、`ToolMenuItems` 与 `SplitWorkspace`，断言菜单项、TopNav 工具按钮和工具区标签逐一来自注册表、每个工具恰有一个入口、打开的抽屉从布局 store 读取；`tests/tool-registry-real.test.mjs` 用生产构建、真实 server、SQLite、Git 与真实 Chromium，在 1440px 和 390px 下逐个从唯一入口打开每个注册工具（含任务与诊断抽屉的全部标签、工具区每个标签），Escape 关闭后焦点回到入口，并确认侧栏与设置里不再有重复入口、WorkspaceBar 的 Diff 打开右侧 Review 而不是抽屉。修改前两者都失败（注册表不存在；390px 关闭后焦点落在输入框）。随改动迁移的既有测试：`ui-audit-fixes`、`shell-ux`、`ui-redesign`、`ui-truthfulness`、`motion-smoothness`、`permissions-terminal`、`web-shell-monitor`、`side-chat-real`（任务抽屉改从任务按钮打开）、`i18n-catalog`（快照）。

真机：用生产构建与真实 server（本地网关替身、临时数据目录）在内置浏览器里看过 1440px 的 Tools/System 菜单、Memory 抽屉、发送后预算按钮显示 1%、WorkspaceBar Diff 打开右侧 Review、⌘, 开关设置；390px 下顶栏放得下，任务抽屉打开、Escape 后焦点回到任务按钮。未看到：Tauri 桌面版（含 Desktop 标签）、局域网模式、真实网关 `ai.noexp.net`（本会话没有读取已保存的网关凭据）、远端 SSH（与本改动无关，未设 `NOEXP_ACCEPT_SSH_HOST`）；内置浏览器的 ⌘, 按键被宿主拦截，快捷键改用页面内键盘事件验证。

第 2 轮评审修正：

- Composer 的延迟聚焦原先调用 `Element.checkVisibility()`，它在 Safari/WKWebView 17.4 之前不存在（vite 目标含 `safari15`，Tauri 桌面版用系统 WebView），旧版 macOS 上 390px 关闭抽屉会在动画帧里抛 TypeError；改为用 `getClientRects()` 与计算后的 `visibility` 判断。`tests/tool-registry-real.test.mjs` 在关闭每个抽屉与工具区时从真实页面里删掉 `Element.checkVisibility`，断言不抛错且焦点回到入口；修改前 390px 抽屉用例失败。
- TopNav 的工具按钮此前仍是手写，与"由注册表生成"的说法不符：现在每个 `entry: "topnav-button"` 的注册项带自己的按钮组件（`src/app/toolButtons.tsx`），TopNav 按注册表顺序生成；用量数字与后台任务运行数是各自按钮的一部分，从 store 读取（TopNav 去掉 `budget` 属性）。三个按钮（用量、任务、设置）排在顶栏最右，设置仍在最右端。
- 390px 下关闭右侧工具区的用例改为断言焦点回到"切换右侧工作区"按钮，与抽屉用例一致。
- 注册表的 `group` 字段没有任何产品代码读取，已删除。
- 上表补记了两处删除的提示：Tools 菜单的后台任务提示圆点与 System 菜单的用量徽标。
<a id="infra-01"></a>

### INFRA-01（审计 INFRA-01 / GOV-038）：kernel 端口删除编造结果的默认方法体，`pnpm check` 规则 18 禁止复发

审计指出 `crates/kernel/src/ports.rs` 的 `BrowserDriver`、`SshDriver`、`PluginHost`、`MemoryStore` 仍带固定结果的默认实现（`allocate_page → Ok("p1")`、`is_available → true`、`health_check → Ok("browser driver ready")`、`list_profiles`/`list_config_aliases`/`health_check_plugins → Ok(Vec::new())`、`hand_off_space` 编一个空 URL 的交接信息、`import_entries`/`rebuild_index`/`delete_auto_for_conversation → Ok(0)`、`take_over_space` 固定报"找不到"等）。按 rustfmt 后的代码复核：19 个默认方法体从不使用 `self`，另有 4 个虽委托给其他方法却静默丢弃参数（`allocate_space_with_profile` 丢 `profile_id`、`execute_compound_actions_on_page` 丢页面与截图、`call_tool_with_options` 丢超时与取消、`export_entries` 静默截到 10,000 条）。四个 trait 的生产实现（`EgoLiteDriver`、`SystemSshExecutor`、`McpStdioPluginHost`、`EmbeddedSqliteMemoryStore`、`QdrantMemoryStore`、`RoutedMemoryStore`）已全部自行实现这些方法，没有生产驱动走到编造值；默认体的唯一作用是让漏写方法的实现者在编译期不报错、运行期返回假成功。

修复：上述 23 个默认体全部删除，改为必须实现的方法；唯一保留的默认体是 `BrowserDriver::finish_space`（委托 `release_space`，不丢参数），`EgoLiteDriver` 里与之逐字相同的覆盖实现随之删除。Qdrant 的 `rebuild_index` 本来就返回明确错误，不变。测试里的 12 个驱动替身补齐缺失的方法：用不到的写 `unreachable!("<方法> is outside this test")`，测试确实走到的（`is_available`、`allocate_space_with_profile`、`execute_compound_actions_on_page`、`set_space_status`、`cancel_active`）显式写出替身的脚本行为，不再靠 trait 默认值。`context_gather.rs` 与 `tools/browser_ssh.rs` 因此超过 1,000 行，其内联测试模块原样移到 `run/tests/context_gather.rs`、`tools/tests/browser_ssh.rs`（`#[path]`，与 `tools/tests/ssh_manager_probe_reconnect.rs` 同一约定）。

规则 18：`scripts/check-port-defaults.mjs`（接入 `scripts/check.mjs`）先把注释与字符串内容置空，再找出 `ports.rs` 中每个 trait 里带方法体的方法，方法体不出现 `self` 即报错（固定 `Ok(..)`、字面量、空 `Vec`、构造的结构体或固定错误都属此类）。测试 `tests/check-port-defaults.test.mjs`："[INFRA-01] the kernel ports carry no default body that fabricates a result" 对仓库真实的 `ports.rs` 运行规则，修复前报 19 条（失败），修复后 0 条；"[INFRA-01] check rule 18 rejects a port default body that returns a fixed value and fails pnpm check" 用红色夹具验证 `Ok("p1".to_string())`、`true`、`Ok(Vec::new())`、`vec![]`、注释与字符串里含 `self` 的固定错误均被报出，委托 `self` 的 `finish_space` 与无方法体的必需方法不报，CLI 退出 1。没有生产驱动行为变化（生产实现原本已覆盖全部方法），因此不存在"之前返回假成功、现在返回真实结果"的产品路径；真机验收不适用。

第二轮复审（规则 18 覆盖面）：规则原先只读 `crates/kernel/src/ports.rs`，文件不存在时返回零条发现，等于静默通过；而规则 15 的单文件 1,500 行上限会促使 `ports.rs` 被拆分。现改为扫描 `crates/kernel/src` 下（含子目录）的每个 `.rs` 文件（文件列表与规则 15 共用 `scripts/check-kernel-files.mjs` 的 `kernelRustFiles`），并且一个 trait 都找不到时报错，而不是什么都没查就通过。测试："[INFRA-01] check rule 18 scans every .rs file under crates/kernel/src, subdirectories included"（`ports/browser.rs` 与 `computer.rs` 夹具，修复前 0 条、失败）；"[INFRA-01] check rule 18 fails loudly when no port trait is found under crates/kernel/src"（目录缺失、只有注释里的 trait 两种情况，修复前 0 条、失败；修复后各 1 条，CLI 退出 1）。`tests/check-script.test.mjs` 中 4 个在临时目录里期望整套检查通过的夹具（GOV-023、MOTION-01、KERNEL-CAP-02、LINT-FMT-01）随之各写入一个最小的 kernel trait 文件，否则规则 18 会按设计报"找不到 trait"。扩大扫描后规则立即报出 `computer.rs` 的 `ComputerDriver::cancel_active → Ok(false)`，见下一段。

`ComputerDriver::cancel_active` 的默认体 `Ok(false)` 删除，改为必须实现。唯一实现 `AgentDesktopDriver`（`crates/drivers/src/computer/driver.rs`）本来就有真实实现（向在途动作发取消信号，无在途动作才返回 `false`），工作区内没有其他实现者，因此没有产品行为变化；调用方 `run/runner.rs` 与 `tools/computer_tools.rs` 对错误的处理不变。失败测试即 "[INFRA-01] the kernel ports carry no default body that fabricates a result"：扩大扫描后报 `crates/kernel/src/computer.rs:484`（失败），删除后 0 条。真机验收不适用（无产品行为变化）。

规则 18 收紧（第二轮复审）：原判据只看方法体是否出现 `self`，`{ let _ = self; Ok("p1".into()) }` 这样提一下 `self` 却仍返回固定值的默认体能通过。现在另查方法体返回的值：尾表达式或顶层 `return` 若是字面量，或由构造与转换包起来的字面量（`Ok(lit)`、`Some(lit)`、`Err(AppError::X("..".into()))`、`vec![]`、`Vec::new()`、`String::new()`、`String::from("..")`、`0`、`true`/`false`、`None`、`Status::Unknown` 这类单元变体），无论前面有什么语句都报错，消息写明"returns a fixed value"。从 `self` 推导的返回值（`self.release_space(id).await`、`Ok(st.available)`、`Ok(if .. { format!(..) } else { .. })`）不报。测试 "[INFRA-01] check rule 18 flags a default body that mentions self but still returns a literal" 用 9 个红色夹具（`Ok("p1".into())`、`Some(3)`、`Ok(vec![])`、`Vec::new()`、`String::new()`、`0`、`true`、`return false;`、`Ok(String::from(..))`，各自先写 `let _ = self` 一类语句）与 3 个从 `self` 推导的夹具，修复前 0 条（失败），修复后恰好报出 9 条。仓库现有 kernel 文件在新判据下仍为 0 条。

规则 18 再收紧（第三轮复审）：复审探针表明上一版只看尾表达式与顶层 `return`，以下写法仍能通过：(a) 嵌套的 `return`（`if .. { return Ok("p1".into()); }`）；(b) `if`/`else` 某一分支或 `match` 某一分支的尾值是字面量；(d) `Ok(format!("p1"))`、`Ok(("p1").into())`。现在方法体的任一返回位置都要检查：尾表达式、每个 `return` 表达式（含嵌套）、以及这些位置上的 `if`/`else` 分支尾值、`match` 分支值与块的尾值（递归展开，也包括包在单参数调用里的情形，如 `Ok(if .. { .. } else { .. })`）；只要有一个位置是固定值就报错。固定值新增两类：只有字面量、没有 `{..}` 占位符的 `format!`（字符串内容置空时保留 `{` 标记，因此 `format!("ready {v}")` 不算），以及括号包起来再 `.into()`/`.to_string()` 的字面量。测试 "[INFRA-01] check rule 18 flags a literal in any return position: nested return, if/else and match tails, format! and parenthesised literals" 用 6 个红色夹具（嵌套 `return`、`else` 分支、`match` 分支、`format!("p1")`、`("p1").into()`、`Ok(match .. { .. => { false } })`）与 2 个每个返回位置都从 `self` 推导的夹具，修复前 0 条（失败），修复后恰好报出 6 条。

收紧后规则立即报出仓库里的 `ComputerDriver::health_check`（`crates/kernel/src/computer.rs`）：不可用时固定返回 `"agent-desktop not installed"`。这是真问题：`AgentDesktopDriver::status` 在已安装但 `status` 调用失败（例如权限被拒）时同样给出 `available: false`，并把原因放在 `detail` 里，默认体却一律说"未安装"。现在不可用分支报 `agent-desktop unavailable: <status.detail>`（`detail` 为空时写明 "no reason reported"）。测试 `crates/drivers/tests/computer_driver_tests.rs` 的 `health_check_reports_the_status_detail_when_agent_desktop_is_installed_but_unavailable` 用真实子进程扮演已安装但报 `PERM_DENIED` 的 agent-desktop，修复前得到 "agent-desktop not installed"（失败），修复后结果含真实原因。工作区内没有生产代码调用 `ComputerDriver::health_check`，因此没有界面行为变化，真机验收不适用。


<a id="infra-01c"></a>

INFRA-01c（后续，只登记：静态规则的已知盲区，审查者必须逐个手工核对 kernel 端口的默认体）：规则 18 是静态启发式，下面两类它识别不了，本次不为此写脆弱的规则。(1) 先绑定到变量再返回的字面量，例如 `let v = "p1"; Ok(v.into())` 或 `let n = 0; Ok(n)`：要可靠识别得做数据流分析。(2) 通过 `self` 委托给另一个方法、却静默丢弃部分参数（例如本次已删除的 `allocate_space_with_profile` 丢 `profile_id`、`call_tool_with_options` 丢超时与取消）：参数可能被合法地忽略或改名后使用。另外，方法体里闭包内的 `return` 会被当作方法本身的返回值检查（偏严，不会漏报）。这些限制同时写在 `scripts/check-port-defaults.mjs` 的头注释里。处理方向：审查 kernel trait 的新默认体时逐个核对返回值来源与参数是否全部传下去。目前 kernel 里剩下的带体默认方法只有 `BrowserDriver::finish_space`（参数全部传给 `release_space`）与 `ComputerDriver::health_check`（无参数，结果由 `self.status()` 推导）。本条未修改代码。

<a id="infra-01d"></a>

### INFRA-01d（INFRA-01 第二轮复审）：Qdrant 记忆宫殿导出不再静默截到 10,000 条

`QdrantMemoryStore::export_entries`（`crates/net/src/qdrant.rs`）只发一次 `points/scroll`，`limit` 固定为 10,000，也不读响应里的 `next_page_offset`：超过 10,000 条记忆的宫殿导出时只得到前 10,000 条，没有任何报错或提示，按导出再导入的用户会静默丢数据。修复：拆出 `scroll_page`，按 Qdrant 滚动接口的 `offset` / `next_page_offset` 每页 1,000 条翻到最后一页；翻页途中集合消失（HTTP 404）或服务器返回的下一页偏移不前进时报 `AppError::Gateway` 错误并写明已导出的条数，而不是返回部分结果。其他调用 `scroll_entries` 的路径（`list`、关键词 `search`）行为不变。测试用本地 Qdrant 协议对端（真实 HTTP 套接字，按点 id 排序、支持 `offset` 并返回 `next_page_offset`，与真实 Qdrant 一致；被测代码不改）：`qdrant::tests::export_entries_pages_through_every_point_beyond_ten_thousand` 在对端预置 10,001 条，修复前导出 10,000 条（失败），修复后 10,001 条且无重复。真实 Qdrant 实例本机没有，未做真机验收（缺：可连的 Qdrant 服务与配置了它的宫殿）。

同处观察到、本次未改：关键词 `search` 与 `list` 只读第一页，见 [INFRA-01e](#infra-01e)。

<a id="infra-01e"></a>

### INFRA-01e（INFRA-01 第三轮复审，只登记，未修改代码）：Qdrant 关键词搜索与列表只看第一页，静默漏掉其余记忆

位置：`crates/net/src/qdrant.rs`，`QdrantMemoryStore` 的 `MemoryStore::search` 与 `MemoryStore::list`，二者都经 `scroll_entries` 调用 `scroll_page(palace_id, room, limit, None)`：只发一次 `points/scroll`，不带 `offset`，也不读响应里的 `next_page_offset`。

- `search(palace_id, query, room, limit)`：固定 `scroll_entries(palace_id, room, 500)`，只对返回的至多 500 个点做 `keyword_overlap_score` 打分，再排序截到 `limit`。宫殿（或 `room` 过滤后的范围）超过 500 条时，其余记忆永远不参与打分，结果里没有任何"只搜了部分"的提示或日志。
- 这 500 条不是"最近的 500 条"：Qdrant 滚动按点 id 排序，而新记忆的点 id 是 `Uuid::new_v4()`（`save`，约第 379 行；已有 UUID 形式的条目 id 原样沿用，其他 id 经 `entry_id_to_qdrant_point_id` 散列成 UUID），因此被搜到的子集与时间无关、近似随机，最相关或最新的记忆同样可能被漏掉。
- `list(palace_id, room, query, limit)` 同理：`scroll_entries(palace_id, room, limit.max(200))` 取第一页后才在本地做 `query` 子串过滤、按 `created_at` 倒序、截到 `limit`。超过 `max(limit, 200)` 条时，`query` 过滤只在这一页里找，"按时间倒序的前 `limit` 条"也只是这一页内的倒序，不是整个宫殿最新的 `limit` 条，同样没有提示。

影响：使用 Qdrant 后端、单个宫殿（或房间）超过 500 条（搜索）或 `max(limit, 200)` 条（列表）的用户，搜索与列表静默返回不完整、与时间无关的结果，违反"不静默降级"。处理方向：复用 INFRA-01d 已有的按 `next_page_offset` 翻页逻辑遍历全部点（或改用 Qdrant 的服务端过滤与 `order_by` 按 `created_at` 排序），翻页失败时报错而不是返回部分结果；若出于成本保留上限，必须向调用方与用户说明只搜了多少条。测试方向：沿用 INFRA-01d 的本地 Qdrant 协议对端（真实 HTTP 套接字），预置超过 500 条、把唯一命中项放在 id 排序的第 501 条之后，断言 `search` 能找到；列表同理断言最新条目出现在结果中。

### INFRA-01f（GOV-01）：规则 18 仍未覆盖的返回位置（接受的静态规则限制）

第三轮复审验证规则 18 仍漏掉两类写法：作为尾表达式的 `loop { break Ok(固定值); }`（break 的值不扫描，loop/for/while 不产生叶子），以及包在一层括号里的 if/else 再取 `.into()`。连同 INFRA-01c 的 let 绑定间接与丢参数的委托，这些都是静态规则的已知限制，审查端口默认实现时须人工核对。另：INFRA-01e 中"Qdrant scroll 按点 id 顺序返回"只在仓库内的测试对端验证过，真实 Qdrant 的顺序未在仓库中核实。

<a id="xc-07"></a>

### XC-07（审计 XC-07）：唯一的 `kernel::redact()`，在写日志文件时脱敏

审计指出脱敏有多份词表，且只在读取时做：`crates/app/src/logging.rs` 的 `sanitize_log_line`（`sk-`/`Bearer` 前缀加 18 个 `name=`/`name:` 标记，不认 `ghp_`）在反馈报告读取日志、反馈入库（桌面 `dispatch_monitor.rs` 与 HTTP `routes_monitor.rs` 两处调用）时才调用；`crates/core/src/run/hooks.rs` 的 `redact_hook_command` 另有一份（`sk-`/`ghp_`/`bearer_` 与名字含 key/token/secret/pass 的赋值）。`DailyFileWriter` 把 tracing 的 JSON 原样写盘，磁盘上的 `noexp-YYYY-MM-DD.log` 含明文密钥。

改动：新增 `crates/kernel/src/redact.rs`，唯一公开项 `kernel::redact(&str) -> String`，合并两份词表：`sk-`（含 `sk-ant-`/`sk-proj-`）、`ghp_`、`gho_`、`github_pat_` 令牌（词首、主体至少 6 个字符，`task-…`、`desk-` 这类不误伤）；`Bearer <凭据>`（保留 `Bearer`）与 `bearer_…`；AWS 访问密钥 ID（`AKIA`/`ASIA` + 16 位大写字母数字）；PEM `-----BEGIN … PRIVATE KEY-----` 整块（无结束行时脱敏到末尾）；名字以 key/token/secret/password/passwd/pass/pwd/authorization/credential 结尾的 `name=value`、`name: value`、`"name":"value"` 赋值（`true`/`false`/`null` 与 `Bearer` 开头的值不动，`input_tokens`、`token_count` 这类名字不匹配）。`DailyFileWriter::write_bytes_at` 在写文件前对每条记录调用 `redact()`，返回原长度，保留期字节计数按写入后的长度；`sanitize_log_line` 及其两个辅助函数删除，反馈的三处调用改为 `kernel::redact`（读取时的脱敏保留，覆盖本改动之前写下的旧日志）；`redact_hook_command` 只剩"压成一行、`kernel::redact`、截断 160 字符"。与旧钩子词表相比，名字匹配由"包含"改为"以…结尾"（`KEY_FILE=` 不再整段脱敏，`sk-` 区分大小写），以免 JSON 日志里的 `token_count` 一类计数被抹掉。`guard/rules.rs` 对浏览器 fill 值的脱敏按选择器判断而不是按密钥形态，不属于词表，未动。

测试：`crates/app/tests/log_redaction_on_disk.rs` "host_log_file_on_disk_never_contains_secrets_but_keeps_surrounding_text" 在临时数据目录调用真实的 `app::init_logging`（独立测试进程，全局订阅者就是产品的），经 `tracing` 发出含假 `sk-`、假 `ghp_`、`api_key` 字段与 `Authorization: Bearer` 的事件，再按字节读取日志文件：改动前失败（文件里是原文），改动后四个假密钥都不在文件里，周围文字与 `[REDACTED]` 都在。`crates/kernel/tests/redact.rs` 4 个用例覆盖每种形态、JSON/环境变量/URL 查询/转义引号中的赋值、私钥块，以及不应被改动的普通文本。全部测试值为明显的假串。真机验收：未在运行中的桌面/浏览器应用里手动走查（本步为自动化修复任务，未启动应用），记为"未测"。

第二轮（安全复审）一：换行、制表符之后的密钥仍会写盘。JSON 日志把换行存成 `\n` 两个字符，紧跟其后的 `sk-…` 前一个字节是 `n`，词首判断跳过它。改动：词首判断把 `\n`/`\t`/`\r`/`\b`/`\f`/`\uXXXX` 转义序列之后也算词首；`DailyFileWriter` 改调新的 `kernel::redact_log_record`，对每行 JSON 逐个字符串值解码、脱敏（键名是密钥名时整值替换）、再编码，键顺序与非字符串字节不变，转义不再能藏住密钥；不是 JSON 的行按文本脱敏。测试：`crates/app/tests/log_redaction_after_escapes.rs` 经真实 `app::init_logging` 发出 `line1\n<假 sk->`、`col\t<假 ghp_>` 与 `row\r<假 sk->` 字段，按字节读日志文件：改动前失败，改动后通过；`crates/kernel/tests/redact.rs` 增加转义后令牌与 JSON 记录逐值脱敏两个用例。

第二轮（安全复审）二：钩子命令摘要比旧 `redact_hook_command` 脱敏得少。旧规则对名字"包含" key/token/secret/pass 的 `NAME=value` 一律脱敏，第一轮改成"以…结尾"后 `PASSPHRASE=`、`API_KEY_ID=`、`OPENAI_CREDENTIALS=` 原样留在摘要与日志里。改动：`kernel::redact` 的名字规则改回"包含"，词表为 key/token/secret/pass/pwd/credential/auth（比旧钩子词表多 pwd、credential、auth）；为不抹掉 JSON 日志里 `"input_tokens":120` 这类计数，`:` 之后的纯数字值不动，`=` 之后的纯数字（`DB_PASS=123456`）照样脱敏。上段"名字匹配由包含改为以…结尾"的取舍作废。测试：`crates/kernel/tests/redact.rs` "hook_command_style_assignments_whose_name_contains_a_secret_word_are_redacted" 用上述三例及 `DB_PASS=123456` 等：改动前失败，改动后通过。

第二轮（安全复审）三：带空格的值与 `Authorization: <方案> <凭据>`。引号里的值只脱敏到第一个空格（`{"api_key":"FAKE value with spaces"}` 留下 `value with spaces`），`Authorization: Basic FAKEb64` 只把 `Basic` 换掉、凭据原样留下。改动：密钥名之后若是带引号的值（`"…"`、`'…'`、转义的 `\"…\"`），整段脱敏到配对的结束引号（单字符引号内的反斜杠转义跳过，找不到结束引号就到行尾）；名字含 `authoriz` 时，值以 Basic/Bearer/Token/Digest/Negotiate/NTLM/ApiKey/DPoP/HOBA/Mutual 开头则保留方案词、脱敏其后的凭据，其他方案连同凭据一起脱敏（引号内同理）。测试：`crates/kernel/tests/redact.rs` "quoted_secret_values_with_spaces_are_redacted_whole" 与 "authorization_credentials_are_redacted_for_any_scheme"：改动前失败，改动后通过。真机验收仍记为"未测"（自动化修复任务，未启动应用）。

第三轮（安全复审）一：密钥名下的非字符串值原样写盘。`redact_log_record` 只处理 JSON 字符串，`{"password":123456}`、`{"api_key":["…"]}`、`{"auth":{"x":"…"}}` 原样进日志文件；文本里 `password: 123456` 也因"`:` 之后纯数字不动"的豁免留下。改动：`redact_log_record` 对键名是密钥名的字段，不论值是字符串、数字、布尔、数组还是对象，整个值替换为字符串 `"[REDACTED]"`（`null` 与 `""` 不含信息，保留）；文本中 `:` 之后纯数字的豁免删除。密钥名判断由"包含子串"改为"按名字片段整词匹配"：名字按 `_`、`-`、`.`、空格与驼峰切分并小写，任一片段是 key/keys/apikey/token/secret/secrets/pass/passwd/password/passphrase/pwd/credential/credentials/creds/auth/authorization 即为密钥名；最后一个片段是 count/counts/len/length/size/limit/total 的名字是计量（`token_count`）不算。于是 `api_token`、`access_token`、`refresh_token`、`auth_token`、`accessToken`、`APIKey` 仍脱敏，`input_tokens`、`output_tokens`、`total_tokens`、`max_tokens`、`cached_tokens`、`token_count`、`author`、`keyboard`、`bypass`、`passed`、`passive` 保持可读。第二轮二"包含"规则的取舍由此替代：`MYTOKEN=` 这类不分段的拼写不再按名字匹配（值若是 `sk-`/`ghp_` 等形态仍被脱敏）。测试：`crates/app/tests/log_redaction_non_string_values.rs` 经真实 `app::init_logging` 发出数字型 `password` 字段，数组与对象值经产品的 `DailyFileWriter` 写入，按字节读日志文件：改动前失败（文件里是 `"password":918273645` 等原值），改动后三个值均为 `"[REDACTED]"`，`"input_tokens":120`、`"author":"Ann"`、`"keyboard":"US"` 原样；`crates/kernel/tests/redact.rs` 增加 "log_record_values_of_any_type_under_a_secret_name_are_redacted_whole" 与 "secret_words_match_whole_name_segments_not_substrings"，改动前失败，改动后通过。

第三轮（安全复审）二：未知 `Authorization` 方案只脱敏方案词后的第一个词。`Authorization: Custom FAKE part2` 写成 `Authorization: [REDACTED] part2`，凭据的后半段留下。改动：名字含 `authoriz` 且值不以已知方案词开头时，从值开头到行尾（遇到换行、回车、引号或反斜杠转义即止，去掉末尾空白）整段替换为一个 `[REDACTED]`，方案词一并去掉；已知方案保持"保留方案词、脱敏其后凭据"。上一轮用例 `Authorization: Custom-Scheme FAKEcustomCred next` 的期望相应改为 `Authorization: [REDACTED]`。测试：`crates/kernel/tests/redact.rs` "an_unknown_authorization_scheme_loses_the_whole_rest_of_the_header_value"（文本、多行、制表符、JSON 内与 `redact_log_record` 记录）：改动前失败，改动后通过。

第三轮（安全复审）三，只登记，不改代码：

- **XC-07b（已接受的局限）：自由文本里不带引号的多词值。** `api_key: FAKE value with spaces` 只脱敏到第一个空格，`value with spaces` 留下。在自由文本里，值在哪里结束本身无法判定（`token=abc next step` 中 `next step` 可能是后续文字），猜测会要么漏要么抹掉正常文字，因此不猜：不带引号的值仍按"到空白或分隔符为止"处理。覆盖范围分两层：经 `redact_log_record` 写盘的 JSON 记录里，键名是密钥名的字段整值替换（字符串含空格、数字、布尔、数组、对象均如此），这一层完全覆盖；但自由文本的消息字符串（如 `message` 字段）解码后按文本脱敏，仍有本条的局限，`"message":"api_key: FAKE value with spaces"` 里的 `value with spaces` 照样留下。带引号的文本值（`"…"`、`'…'`、`\"…\"`）整段到结束引号。`Authorization` 未知方案的脱敏到行尾，遇换行、回车、引号或反斜杠提前停止：在原始（非 JSON）文本里，值中的字面反斜杠（如 `Authorization: Custom FAKE\part2`）会让脱敏停在反斜杠前，反斜杠及其后的 `part2` 留下；JSON 记录里的 `\n` 等转义先解码再脱敏，不受此影响，但解码后若字符串里本身有字面反斜杠，同样在那里停止。
- **XC-07c（后续）：控制台日志层不脱敏。** `crates/app/src/logging.rs` 的 `init_logging` 在调试构建或 `NOEXP_LOG_CONSOLE=1` 时另加一个 `tracing_subscriber::fmt::layer().compact()` 控制台层，它直接写 stderr，不经过 `DailyFileWriter`，因此不调用 `kernel::redact_log_record`，密钥会以原文出现在终端输出中。磁盘日志不受影响。处理方向：给控制台层也套一个先脱敏再写 stderr 的写入器（复用 `kernel::redact`，不另立词表）。本条只登记，未修改。

第四轮（安全复审）：第三轮按片段整词匹配后，三类密钥名又漏掉。一，自由文本里的点分名：`redact_secret_assignments` 往回找名字时遇 `.` 即停，`client.secret.id=…`、`db.password.value: …` 只看到 `id`/`value`。二，复数片段：`access_tokens`、`tokens` 不在词表里。三，连写名：`DBPASSWORD`、`MYSECRET`、`OPENAIAPIKEY`、`GITHUBTOKEN`、`MYTOKEN` 是一个片段，整词匹配不到。改动：往回找名字时把 `.` 也算进名字，按与 JSON 键相同的片段规则判断；片段含 password/passwd/passphrase/secret/apikey/credential/privatekey/accesskey/authtoken/accesstoken/refreshtoken/apitoken/bearertoken 之一（不分大小写）即为密钥名；片段是 `token`/`tokens` 或以它们结尾时是密钥名，除非是用量：分开写时前一个片段是 input/output/total/max/min/cached/prompt/completion/reasoning/used/remaining/limit/budget，连写时去掉 `token(s)` 后正好是这些词之一（`MAXTOKENS`），或后一个片段是 count/counts/len/length/size/limit/total。最后一个片段是计量词的名字仍不算密钥名。`input_tokens`、`output_tokens`、`total_tokens`、`max_tokens`、`cached_tokens`、`token_count`、`author`、`keyboard`、`bypass`、`passed`、`passive` 保持可读；其他 `*_tokens` 计数名（如 `saved_tokens`、`history_tokens`）不在用量词里，若写进日志会被脱敏，目前没有 tracing 字段用这些名字。测试：`crates/kernel/tests/redact.rs` "dotted_secret_names_in_text_are_redacted"、"plural_secret_names_are_redacted"、"run_together_secret_names_are_redacted" 改动前失败、改动后通过，"usage_and_ordinary_names_stay_readable" 前后都通过（守住第三轮的可读性）；`crates/app/tests/log_redaction_secret_name_shapes.rs` 经真实 `app::init_logging` 发出 `access_tokens`、`DBPASSWORD`、`GITHUBTOKEN` 字段与含 `client.secret.id=…` 的消息，按字节读日志文件：改动前失败，改动后四个假值都不在文件里，`"input_tokens":120`、`"max_tokens":4096`、`"token_count":5`、`"author":"Ann"` 原样。真机验收仍记为"未测"（自动化修复任务，未启动应用）。

### UI-04-REG-b（UX-01）：旧 Goal-2B 测试仍要求已删除的 `nav.schedulesTooltip`

UI-04-REG 删除了无调用的 `nav.schedulesTooltip`（计划任务改由工具注册表唯一入口打开），但 `tests/skills-schedules.test.mjs` 的 Goal-2B 必需键清单仍列着它，`b937a9e6` 全量 Node 因此失败。从必需键清单删去该键；三语一致性仍由同一测试与 i18n 目录快照保证。

### FLAKY-SIDE-04（SIDE-01）：窄屏关闭设置后输入回到主草稿用例在全量负载下失败

`tests/side-chat-real.test.mjs` 的 "closing Settings on the narrow main pane restores input to the main draft" 在 `b937a9e6` 全量运行中 7.9 ms 即断言失败，单独运行 20/20 通过。失败极快，疑为焦点回归与抽屉关闭之间的时序竞态（可能与 UI-04-REG 的焦点回归改动相关），待查；修复前不计为回归。



<a id="nc-cl-05-callback"></a>
### NC-CL-05-CALLBACK：回环回调的 HTTP 边界

2026-12-02，从原账户工作树的未提交 NC-CL-05 候选建立隔离快照 `afef498a`，原树未修改。独立复核发现：请求头最后一块同时带终止符且超过 8 KiB 时会被接受；HTTP 版本只检查前缀；片段和无冒号请求头被忽略。回调现在严格执行 8 KiB（含终止符）、HTTP/1.0 或 1.1、无片段、合法头字段规则；无效请求不消耗登录，之后合法回调仍能完成。

真实 TCP 回归 `malformed_and_oversized_headers_do_not_consume_the_sign_in` 修改前失败（超长头返回 200，期望 400），修改后通过；`cargo test -p net --test account_callback --test account_oauth --features test-gateway --locked` 8/8 通过。只证明本地协议行为；桌面/Web 与真实网关验收随 NC-CL-10 统一记录。
<a id="xc-10"></a>

### XC-10（审计 XC-10）：唯一的 `NOEXP_*` 环境变量登记表，严格解析，`pnpm check` 规则 19 禁止散落

复核（2026-12-02，基于 `69b8d324`）：Rust 产品代码在 9 个文件里直接读 16 个 `NOEXP_*` 变量（审计时约 28 个，此后 `NOEXP_ALLOW_LAN`、`NOEXP_BIND_ADDR` 等已删除）。布尔变量已经走 `kernel::env_flag`（GOV-011），其余各写一套：`NOEXP_LOG_RETENTION_DAYS`、`NOEXP_LOG_MAX_BYTES` 取值非法（`lots`、`-1`、`0`）时静默回到 14 天 / 200 MiB；`NOEXP_LOG` 过滤语法错误时静默变成 `RUST_LOG` 或 `info`；`NOEXP_ALLOWED_HOSTS` 非 UTF-8 时静默忽略；`NOEXP_SECRET_BACKEND` 非法报 `STO-016`（与"测试触达钥匙串"共用一个码），测试网关两个变量报 `InvalidInput`。变量名与默认值散在 app、net、store、server、drivers、core、desktop 七个 crate，没有清单。

改动：`crates/kernel/src/env_flag.rs` 并入新的 `crates/kernel/src/env.rs`（同一含义，不并存），每个变量只声明一次：名字、类型、默认值、解析规则与一行说明。类型各有一个结构：`FlagVar`（`1`/`true`、`0`/`false`）、`CountVar`（只接受 ASCII 数字，含上下界）、`ChoiceVar`（固定词表）、`TextVar`（UTF-8 文本，读取方用 `invalid()` 报同一个码）、`ListVar`（逗号分隔）、`PathVar`（原样读取，路径规则由读取方检查）、`BuildVar`（`option_env!` 编译期值）。不符合规则一律 `CFG-001`（UserFixable）并写出变量名，绝不回落默认值。迁移全部调用方：`kernel::env_flag`/`kernel::test_mode` 删除，`HOOK_ACTIVE_ENV`、`ENV_SANDBOX_EXEC_BIN`、`ENV_NOEXP_DIST_DIR`、`ENV_NOEXP_ALLOWED_HOSTS` 常量删除；`ServerConfig::from_env`（只有 `from_entrypoint_env` 一个调用方）并入后者。行为变化：日志保留天数、总字节数非法或越界（含 `0` 字节、带空格）与 `NOEXP_LOG` 过滤语法错误现在让 `init_logging` 以 `CFG-001` 失败、阻止启动；`NOEXP_SECRET_BACKEND` 非法改报 `CFG-001`，`STO-016` 只剩"测试触达钥匙串"一个含义；`NOEXP_ALLOWED_HOSTS` 非 UTF-8 报 `CFG-001`；测试网关地址解析失败与首字节毫秒数非法改报 `CFG-001`。`NOEXP_LOG` 未设置时仍按 `RUST_LOG`、再 `info`（`RUST_LOG` 不属于本登记表，其非法值仍回落 `info`，未改）。`NOEXP_DIST_DIR` 为空仍视为未设置（已写入说明）。

新增 `pnpm check` 规则 19（`scripts/check-env-registry.mjs`）：`crates/*/src` 的产品 Rust（排除 `tests/`、`tests.rs` 与 `#[cfg(test)]` 模块）出现字面量 `"NOEXP_` 即失败，须经登记表条目取名（`kernel::env::X.name`）；登记表条目读不出或一个也没有即失败；README "Environment variables" 表格由登记表生成（`node scripts/check-env-registry.mjs --write`），不一致即失败。树里没有登记表文件时（检查夹具）报 reserved，但其中的 `"NOEXP_` 字面量照样失败。

Node 脚本、测试与 bench 仍直接读环境变量，名字与登记表一致；只在它们里出现的变量：`NOEXP_TEST_CHROMIUM_BIN`、`NOEXP_GATEWAY_URL`、`NOEXP_UPDATE_BASE_URL`、`NOEXP_SERVER_BIN`、`NOEXP_PAGES`、`NOEXP_EGO_CONTRACT_PROFILE`、`NOEXP_CI_SIGNING`、`NOEXP_TEST_DATA_DIR`、`NOEXP_UPDATER_QA_{VERSION,URL,SLOW,FROM_VERSION,DIR}`；Rust 测试另用 `NOEXP_TEST_QDRANT_ADDR`、`NOEXP_ACCEPT_*` 与若干子进程标记。

测试：`crates/app/tests/env_strict_log_settings.rs` "invalid_log_settings_are_reported_instead_of_replaced_by_defaults" 依次设 `NOEXP_LOG_MAX_BYTES=lots`/`0`/` 1024`、`NOEXP_LOG_RETENTION_DAYS=-1`/`two weeks`、`NOEXP_LOG=app=loudest` 调真实的 `app::init_logging`：改动前失败（`lots` 被静默换成 200 MiB，`init_logging` 返回成功），改动后每个都以 `CFG-001` 失败且错误里有变量名。`crates/kernel/tests/env_registry.rs`（由 `env_flag.rs` 改名）覆盖五种运行期类型的接受与拒绝，`NOEXP_TEST_MODE=on` 在子进程里报 `CFG-001`。`tests/check-env-registry.test.mjs`：真实仓库零发现；红夹具里 `crates/app/src/logging.rs` 的 `std::env::var("NOEXP_…")` 与过期 README 表各报一条、`pnpm check` 非零退出，`tests/`、`tests.rs`、`#[cfg(test)]` 里的同样字面量不报；`--write` 生成表后规则通过；读不出的条目失败。真机验收：未在运行中的桌面/浏览器应用里手动走查（本步为自动化修复任务，未启动应用），记为"未测"。
<a id="core-02"></a>

### CORE-02（审计 CORE-02，最小版本）：唯一的工具注册表，主运行与子运行共用一个分发入口

复核（`69b8d324`）：`ToolSpec` 只有 name/description/parameters 三个字段，没有注册表；主运行 `run/tool_batch.rs` 用 if/else 链按名字分到 delegate、load_skill、计划工具、桌面工具、工作区工具，其余落到 `ToolExecContext::execute_agent_tool` 里的第三条按名字的 match；子运行 `run/sub_run_loop.rs` 另写一条链（工作区工具或 `execute_agent_tool`），权限是内联比较 `tc.name == "delegate" || tc.name == "request_capability"`（同一判断在该文件的闭包里还有一份，`prompt/custom_roles.rs`、`run/role_resolution.rs` 各一份）；`run/group_turn.rs` 按 `tool == "delegate"` 拒绝群成员；"会改工作区的三个工具"名单在 `run/hooks_config.rs`、`run/sub_run_worktree.rs`、`run/concurrency.rs` 各写一遍；不可信输出名单在 `run/memory_recall.rs`，`is_untrusted_tool(..) || name == "delegate"` 在 `tool_batch.rs` 与 `memory_recall.rs` 各一份。

改动：新增 `crates/core/src/tools/registry.rs`，19 个内置工具各一个 `ToolDescriptor { name, spec, permission, output, exec }`：`spec` 生成给模型的声明（各 spec 构造函数 `active_tool_specs_with_flags`、`workspace_tool_specs`、`plan_tool_specs`、`computer_tool_specs`、load_skill 与 delegate 都从描述符取），`permission` 为权限类（Read/Browse/RemoteExec/MemoryWrite/FileWrite/LocalExec/PlanState/Desktop/Escalation），`output` 为输出可信度（Trusted/Untrusted/ChildRun），`exec` 为执行器（Context(Browser/Ssh/FetchRef/Retrieve/Remember/RequestCapability)、Delegate、LoadSkill、Plan、Computer、Workspace(Read/Glob/Grep/Edit/Write/Terminal)）。全部 `*_TOOL_NAME` 常量移入注册表，原模块里的定义删除。新增 `crates/core/src/run/tool_dispatch.rs`：`RunEngine::dispatch_tool_call` 按描述符的执行器分发，主运行与子运行的差别由 `RunScope::{Main, Sub}` 表达（子运行带自己的浏览页与 worktree、不带桌面驱动；主运行带 delegate 参数与会话权限模式）；主运行对上下文类工具的输出照旧在此卸载，子运行照旧先存证据再卸载。删除：`tool_batch.rs` 的 if/else 链、`sub_run_loop.rs` 的第二条链与两处内联权限比较（改为 `sub_run_may_call`：注册表 `child_runs_may_call()` 加角色/自定义名单）、`ToolExecContext::execute_agent_tool` 的名字 match（其 `maybe_offload_tool_output` 改为自由函数 `offload_tool_output`）、`workspace_execution.rs` 按名字的 match（改按 `WorkspaceOp`，去掉"Unknown workspace tool"分支）、`is_workspace_tool_name`、`is_workspace_tool_allowed_for_role`、`is_computer_tool_name`、`is_plan_tool_name`、公开的 `delegate_tool_spec`/`load_skill_tool_spec`。改读描述符的地方：`custom_roles.rs` 的 PRM-026（调用方传入 `role_resolution::is_escalation_tool`，prompt 层不引用 tools）、`role_resolution.rs` 可分配工具名单、`group_turn.rs` 的 delegate 拒绝（按执行器）、Plan 模式隐藏 FileWrite 工具、`hook_matches_pre_tool` 与 `role_needs_write_worktree`（`mutates_workspace()`，三份名单合一）、`extract_resource_lock_key_scoped`（按执行器）、`is_untrusted_tool` 与新的 `output_taints_run`（按 `output`，插件前缀照旧）。角色允许名单（`delegate.rs`、`specialist_roles.rs`）改用注册表常量，未改成描述符字段。RUN-027 现由批次记录日志、由桌面分支返回错误，含义相同，登记到 `check-error-codes.mjs` 的共享码表。新增 `pnpm check` 规则 20（`scripts/check-tool-names.mjs`；与 XC-10 同批合入，XC-10 占用 19）：从注册表读出 `*_TOOL_NAME` 名字，`crates/` 下生产 Rust（测试文件、`#[cfg(test)]` 模块与注释除外）出现这些名字的完整字符串字面量即失败；存在 `crates/core/src` 而注册表缺失或没有名字也失败（没有 `crates/core/src` 的树记为 reserved，与规则 4 一致）；`crates/store/src/builtin_skills.rs` 的种子技能数据因 store 只能依赖 kernel 而列为豁免并在报告里逐条显示。`isRustTestFile` 从 `check-exports.mjs` 导出复用。

行为基线：改动前在 `69b8d324` 的副本上跑 `cargo test -p core`（库 205 通过/2 忽略，集成测试全部通过），改动后同一组测试全部通过、名单一致，另加 4 个新测试。新测试：`tools/tests/registry.rs` "every_tool_offered_to_the_main_run_resolves_in_the_registry"（128 种开关组合下主运行提供的每个工具都在注册表里、描述符生成的声明与提供的一致，且注册表每项都有构造入口）、"every_tool_offered_to_a_sub_run_resolves_and_may_be_called_by_child_runs"（每种开关组合与每个内置角色）、"escalation_and_main_run_tools_are_kept_from_child_runs"——改动前无法编译（无注册表）、改动后通过；`tests/tool_registry.rs` "a_sub_run_gets_the_same_fetch_ref_result_as_the_main_run" 经本地回环 Responses 对端让主运行与 Researcher 子运行各调一次 `fetch_ref`，断言两者提供的工具都在注册表里、拿到的工具输出逐字相同——去掉注册表断言的同一测试在改动前的副本上也通过（行为基线）。`tests/check-tool-names.test.mjs`：当前仓库零违规且只有 store 种子技能豁免；红夹具（注释、更长的字符串、注册表未拥有的名字、测试代码不算，代码里的 `"delegate"` 与 `"ssh_exec"` 各算一次）使 `node scripts/check.mjs` 以 1 退出；注册表缺失时失败。`tools/tests/browser_ssh.rs` 四个用例改为直接调用对应执行器方法。

行为差异（仅边缘情况）：自定义角色的已存名单里若有 `load_skill`、计划工具或桌面工具（校验从未接受过这些名字，只可能是校验之前存下的数据），子运行调用时原来得到"Unknown tool …"，现在得到"not permitted for sub-agent role"；工具声明、主运行与子运行的工具结果、锁键、污染判断均不变。真机验收记为"未测"（自动化修复任务，未启动应用）。
<a id="fe-state-05"></a>

### FE-STATE-05（XC-09、FE-STATE-07）：命令错误只有一种形状、统一经 describeAppError 呈现；命令结果类型由后端生成

问题（审计 FE-STATE-05 / XC-09，复核当前代码属实）：错误以两种形状到达界面。桌面壳的 Tauri `invoke` 以后端序列化的 `AppErrorPayload` 普通对象拒绝，Web 壳抛 `HttpShellAppError`；界面一边用 `extractErrorMessage`（142 处）取原文，一边用 `describeAppError`（9 处）给编码、本地化的说明；`err instanceof Error ? err.message : String(err)` 一类写法在桌面上对普通对象显示 `[object Object]`（ComputerPane、ChatStream、DelegateCard、权限切换、网关连接测试等约 10 处）。FE-STATE-07：约 140 处 `callCommand<T>` 由调用方手写返回类型，后端改了结果结构 tsc 发现不了。

改动（错误）：`src/core/errors` 新增 `CommandError`（`Error` 子类，实现 `AppErrorPayload`，另带 Web 壳的 `httpStatus`，桌面为 null）与 `toCommandError`；`callCommand` 在唯一出口把任何拒绝（桌面普通对象、IPC 字符串、fetch 失败）转换成它，Web 壳的 HTTP 客户端直接构造它，`HttpShellAppError` 删除，两个壳拒绝的是同一个类。`extractErrorMessage` 删除（含 `ui/utils` 的转出）。各 store（ask、diagnostics、fanout、feedback、files、monitor、roles、rules、schedules、skills、ssh、tasks、terminal、workflows、桌面更新）与模型目录、浏览器会话列表的错误字段改为保存原始错误（`unknown`），视图经 `describeAppError` / 新增的 `describeErrorSummary`（空错误回 null 的单行摘要）呈现；只在组件内显示的局部文字同样取 `describeAppError(err, t).summary`。`ShowToast` 类型移到 `core/errors`，改为重载：信息提示传文字，错误提示传原始错误（`showToast(err, "error")`），由 `describeAppError` 生成三段式说明；原来随错误提示传入、但从未显示的文字参数删除，因此只被它使用的 `chat.draftSaveFailed` 文案三语一并删除（目录快照同步）。前端自己用当前语言写好的失败说明（"先创建对话"、"复制路径失败"、"导入文件无效"等）用新增的 `LocalizedError` 抛出/保存，`describeAppError` 以其文字为摘要，而非把它当作意外异常给通用文案。终端条目新增 `failure` 保存运行/停止请求的原始错误，`errorMessage` 只保留后台任务自己的日志摘要。非界面文字（布局 JSON 解析告警、预览编译错误、技能 JSON 校验）改用 `parseAppError(err).message`。新增 `scripts/check-error-stringify.mjs` 并接入 `pnpm check` 第 7 项：`src/` 中对捕获的错误（`catch (x)`、`.catch((x) =>` 绑定的名字，及 err/error/e/ex/exception/rejection）做 `String(x)`、`` `${x}` ``、`x.toString()` 即报错。

改动（结果类型）：命令注册表的 `command_entry!` 在测试构建中为每条命令生成一个从未调用的探针闭包，重复处理函数体，由编译器推断其结果类型 `R: TS`；`command_registry/result_types.rs`（仅 `#[cfg(test)]`）据此导出结果所用的绑定并写出 `src/core/bindings/CommandResultMap.ts`（`scripts/gen-bindings.mjs` 设 `TS_RS_EXPORT_DIR` 运行该测试；不设时同一测试比对已提交文件，处理函数改了结果类型而未重新生成即失败）。`callCommand` 改为 `<C>(command: CommandOf<C>) => Promise<CommandResult<C>>`，结果类型由命令名推出，参数仍按 `Command` 绑定做多余属性检查；142 处 `callCommand<T>` 的手写类型参数全部删除，tsc 通过即说明各包装函数声明的返回类型与后端一致。两条命令的 Rust 结果是未声明结构的 `serde_json::Value`，以新增的 `UntypedJson`（TS 名为 `unknown`，线上 JSON 不变）明确标为 `unknown`，不猜：`pick_browser_element`（浏览器驱动产生的 JSON；`pickBrowserElement` 改为逐字段检查后只取界面用到的 cancelled/tag/screenshotBase64/untrustedQuote，形状不符即报错）与 `inject_run_message`（`json!` 构造；无调用方读取结果，包装函数改为 `Promise<void>`，手写的 `InjectRunMessageResult` 删除）。

行为变化：后端带编码的错误在行内与提示中显示本地化说明而不是后端原文（如 APP-400 显示"缺少必填内容或内容无效"），完整原文仍在错误提示的诊断信息里。

测试：`tests/command-error.test.mjs` "a desktop-shaped rejection becomes a CommandError that renders its localized coded message" 把桌面形状的普通对象（`{code:"STO-404", class, message, detail, …}`，其 `String()` 为 `[object Object]`）交给 `callCommand` 出口所用的真实 `toCommandError`，断言得到 `CommandError`（`Error` 子类）、`String(err)` 为可读文字、字段完整保留，`describeAppError` 给出 `error.stoNotFound` 的英文文案；另含仅有 detail 的载荷与 IPC 字符串。"check rejects turning a caught error into text by hand" 用红色样例（`String(err)`、`${failure}`、`.catch((problem) => String(problem))`、`error.toString()`、`e instanceof Error ? e.message : String(e)`）跑真实的 `checkErrorSwallowingAndPlaceholders` 与 `scripts/check.mjs`（退出码 1），保存原始错误、`describeAppError`、读字段、注释与字符串不报。三个用例在 69b8d324 上失败（`toCommandError`/`LocalizedError` 不存在，规则找不到任何一处），改动后通过。Rust：`command_registry::result_types` 两个用例（结果映射与已提交文件一致；`unknown` 恰为上述两条命令，`get_config` 为 `GlobalConfig` 等），手动把已提交映射里 `get_config` 改成 `boolean` 后比对用例失败。现有测试随形状调整：models-catalog、pending-asks-real、ssh-environment-real、terminal-address、tool-panes-real、desktop-updates、web-shell-monitor。真机验收：未在运行中的桌面/浏览器应用里手动走查（自动化修复任务，未启动应用），记为"未测"。

复审修正（FE-STATE-05 复审第 3 项）：上面的"行为变化"让行内错误只剩代码对应的通用文案，后端给出的具体原因（如 APP-400 的"Missing workspace parent"）在行内消失。决定：`describeAppError` 的结果新增 `detail`——错误带后端编码、且摘要是本应用为该编码写的通用文案时，为后端自己的原因（去掉源码位置）；摘要本身就是后端原文、前端异常或 `LocalizedError` 时为 null。行内呈现的唯一入口 `describeErrorSummary` 在 `detail` 存在时用新增的三语文案 `error.withDetail`（"{summary} Reason: {detail}"）把两者连起来，所有行内位置因此一致；错误提示仍是三段式。测试：`tests/command-error.test.mjs` "an inline coded error keeps the backend's own reason next to the app's copy for its code"（三种语言下 APP-400 的行内文字含通用文案与原因；无专门文案的 GIT-007、前端异常、`LocalizedError` 不重复），在 22d056c1 上失败（`detail` 不存在），改动后通过。

复审修正（FE-STATE-05 复审第 1 项）：停止 SSH 终端命令后，终端条目只显示 RUN-499 的通用文案"已停止本次生成"，后端说明的远端结果（"远端命令已停止"或"远端命令可能仍在运行"）丢失，且文案描述的是模型回复而非命令。`TerminalPane` 对已取消的条目（已有"已取消"标记）改为显示后端对这次停止的说明（`describeAppError` 的 `detail`，无则摘要）；其他失败仍走 `describeErrorSummary`。测试：`tests/ssh-environment-real.test.mjs` 对本机 sshd 上真实停止的远端命令渲染真实 `TerminalPane`，断言显示远端结果且不出现"Generation was stopped"，并断言审批中撤回的命令显示"did not run"；在 506e0d8e 上失败，改动后通过。

复审修正（FE-STATE-05 复审第 2 项）：桌面更新的 `desktop_*` 命令在 Rust 侧返回 `Result<_, String>`，前端直接 `invoke` 得到字符串（如"signature verification failed"、"Invalid update URL: …"），FE-STATE-05 之后经 `describeAppError` 只剩通用的"操作未能完成"，原因丢失。改为一种错误形状：`crates/desktop/src/desktop_update.rs` 的四个命令返回 `AppResult`，每种失败一个编码——UPD-001 更新地址无法解析、UPD-002 地址不是不带凭据与片段的 HTTPS、UPD-003 不是本地主窗口、UPD-004 读不到窗口地址（bug）、UPD-005 已保存的更新源不可用、UPD-006 保存/清除更新源失败、UPD-007 已有更新操作在进行、UPD-008 安装包不支持签名更新、UPD-009 不支持的平台、UPD-010 检查更新失败、UPD-011 更新包地址不安全、UPD-012 更新信息已过期需重新检查、UPD-013 下载或安装失败（含签名校验失败）。前端 `desktopUpdateFlow` 把拒绝转换为 `CommandError`；`describeAppError` 新增三语文案：UPD-012（`error.updateStale.*`）、UPD-013（`error.updateInstall.*`）与其余 UPD 编码共用的 `error.update.*`，行内由第 3 项的 `error.withDetail` 附上后端原因。设置页"修复更新源"提示里的 `sourceError` 仍是说明文字（数据，不是命令失败）。测试：Rust `desktop_update::tests` 断言各失败的编码与保留的原因（含序列化给窗口的载荷），改动前编译失败；`tests/command-error.test.mjs` "a desktop update failure shows the update copy for its code and keeps its reason" 三种语言下断言 UPD-013/UPD-012/UPD-001 的文案与原因，在 bd553020 上失败，改动后通过。

复审修正（FE-STATE-05 复审第 4 项）：`pnpm check` 第 7 项的 TypeScript 扫描（空 catch、console、只回字面量的 `.catch`、把捕获的错误转成文字）经 `walkFiles` 遍历 `src/`，目录不存在时返回空数组，规则在什么都没检查的情况下通过。现在 `src/` 不存在即报一条阻断性发现（`file: "src"`），与第 18 项"一个 trait 都没找到即失败"同一做法；两个需要整树通过的既有夹具（GOV-023、KERNEL-CAP-02）补建空的 `src/`。测试：`tests/command-error.test.mjs` "check rule 7 fails loudly when src/ is missing instead of passing with nothing scanned"（红色夹具只有 Rust 代码、没有 `src/`，断言恰好一条该发现；补建空 `src/` 后无发现），在 fb3922f6 上失败，改动后通过。
<a id="infra-06"></a>
### INFRA-06（审计 INFRA-06）：唯一的子进程模块 `crates/drivers/src/process.rs`，超时与取消终止整棵进程树

审计指出 `crates/drivers` 约 33 处 `Command::new` 分布在 11 个文件，只有终端用了进程组。复核当前代码（`69b8d324`）：产品代码 27 处，分布在 10 个文件——`ssh/client.rs` 9、`ssh/host_key.rs` 4、`workspace_git/folder_picker.rs` 4、`ego/ego_lite.rs` 3、`terminal/mod.rs` 2（`kill`/`taskkill` 杀进程组）、`workspace_git/worktree_ops.rs` 2、`workspace_git/mod.rs` 1、`terminal/sandbox.rs` 1、`plugin_host/host.rs` 1、`computer/driver.rs` 1；另有测试代码中的若干处。除终端外都只靠 `kill_on_drop`，超时或取消时只杀直接子进程，它启动的孙进程继续运行；输出全部读入内存，没有上限。

改动：新增 `crates/drivers/src/process.rs`（crate 内部可见），是 drivers 里唯一启动子进程的地方。`ProcessSpec` 描述程序、参数、环境、工作目录或已打开的目录句柄、stdin（空、给定字节或交给调用方）；`spawn` 返回 `ManagedChild`，Unix 下 `process_group(0)`，Windows 下 `CREATE_NEW_PROCESS_GROUP` 并放进一个 job object，同时 `kill_on_drop`。`ManagedChild::collect` 与 `run`/`output` 在 `RunLimits`（超时、取消、每个输出流的上限、逐块回调）下运行，超时或取消时先杀整个进程组（经 rustix 发 `kill(-pgid, SIGKILL)`，不再另起 `kill` 进程）或终止 job，再回收子进程；句柄在子进程仍运行时被丢弃，同样杀整棵树。子进程自己正常退出后不杀进程组，保留它有意留下的后台进程（如 OpenSSH ControlPersist 主连接）。输出超过上限时只保留上限内的字节并记 `truncated` 与总字节数，`into_output` 遇截断返回 `PRC-005`，需要解析完整输出的调用方不会拿到截短的内容；终端保留原有的截断提示文字。`run_blocking` 是给没有运行时的调用方（退出清理、启动时清理孤儿工作树、`ssh-keygen -F/-R`）的同步版本，同样按进程组终止。错误统一为 `ProcessError`（`PRC-001` 启动失败、`PRC-002` 超时、`PRC-003` 取消、`PRC-004` 等待或管道失败、`PRC-005` 截断），各调用方在此之上保留自己的错误码与文案（`GIT-001/002/003`、`TRM-002/003/004`、`CMP-053/056/057`、`SSH-021/023`、`WKS-025/036`、`PLG-002`、浏览器错误）。全部 27 处产品调用迁移；旧的 `terminate_child_tree`、终端自己的流读取与截断、计算机驱动的 stdin 并发写入、ssh 退出清理里的轮询等待同时删除。终端仍只经 `terminal/sandbox.rs::spawn_sandboxed` 启动 shell。`windows-sys` 增加 `Win32_Security`、`Win32_System_JobObjects`、`Win32_System_Threading` 三个特性。`pnpm check` 规则 3 新增：`drivers` 非测试代码里的 `Command::new`（含 `StdCommand`/`TokioCommand` 别名）与 `std::process::Command`/`tokio::process::Command` 导入只允许出现在 `process.rs`；终端目录里的 `process::spawn/run/output/run_blocking` 调用只允许在 `sandbox.rs`，且恰好一处（替换原先只检查终端目录 `Command::new` 的规则）。错误码前缀表增加 `PRC`。

行为变化：子进程成功退出时，stdin 写入失败作为 `PRC-004` 返回，但子进程不再读 stdin 留下的断管（`BrokenPipe`）只记警告（见复审修正 3；子进程失败时仍返回它自己的输出并记警告）；ssh 启动失败时不再尝试停止从未启动的远端任务；`ssh -O exit`、`ssh -O check` 等的输出不再丢给 `/dev/null`，而是读入（受上限约束）。

测试：`crates/drivers/tests/process_tree_tests.rs` 以真实可执行脚本作 agent-desktop 对端，脚本启动 `sleep 60` 孙进程并记下其 pid：`timed_out_driver_child_leaves_no_grandchild`（`snapshot` 超时 500 ms，`CMP-057`）与 `cancelled_driver_child_leaves_no_grandchild`（`cancel_active`）按 pid 检查孙进程已不存在——改动前两例均失败（孙进程存活），改动后通过。`crates/drivers/src/process/tests.rs` 用 `/bin/sh` 真实子进程覆盖：异步超时、取消、运行中丢弃句柄、同步超时四种情况都不留孙进程；20 万字节输出在 1024 字节上限下被截断且 `truncated`/`total_bytes` 正确、`into_output` 返回 `PRC-005`；stdin 字节送达，正常退出时有意留下的后台进程不被杀；不存在的程序返回 `PRC-001`。`tests/check-process-boundary.test.mjs` 的红色夹具：drivers 里 `git.rs` 的 `tokio::process::Command::new`、别名 `StdCommand` 的导入与调用、终端 `mod.rs` 的 `process::run` 都被报告，`process.rs`、测试代码、注释与 `sandbox.rs` 的唯一一处不报告，CLI 以退出码 1 失败。`cargo check -p drivers --lib --profile=test` 在 `x86_64-pc-windows-gnu` 与 `x86_64-unknown-linux-gnu` 目标上通过（Windows job object 路径只编译，未在 Windows 上运行）。真机验收：未在运行中的桌面/浏览器应用里手动走查（本步为自动化修复任务，未启动应用），记为"未测"。

复审修正 1（Windows 目录句柄）：`ProcessSpec::current_dir_handle` 在非 Unix 平台上立即丢弃了已打开的目录句柄，回退了迁移前 `run_git_output` 的保证——cap-std 打开的 Windows 目录句柄不带 `FILE_SHARE_DELETE`，在 git 启动前一直占住，被检查过的目录不能被改名或替换。现在句柄在所有平台都存进 `ProcessSpec`；Unix 仍移入 `pre_exec` 的 `fchdir` 闭包，其他平台经 `PreparedCommand::cwd_guard` 保留到 `spawn` 调用返回之后才释放（`spawn` 与 `run_blocking` 两条路径）。测试 `process/tests_cwd.rs`：跨平台用例在构建 spec 后把目录改名并在原路径放一个诱饵目录，子进程打印的工作目录必须是打开的那个目录、不是诱饵（Windows 上改名必须失败）；仅 Windows 的用例断言 spawn 前改名失败、子进程在该目录运行、结束后句柄已释放可改名。Windows 用例在本机只经 `cargo check --target x86_64-pc-windows-gnu` 编译，由 CI 的 windows-latest 运行。

复审修正 2（git 输出上限）：git 输出超过 64 MiB 默认上限时，`PRC-005` 落进 `run_git_output` 的兜底分支，报成 `GIT-003` "wait failed"，误导用户。现在 git 单独设上限 `GIT_MAX_OUTPUT_BYTES` = 256 MiB（大仓库的 `git diff`/`git show`/`git cat-file` 合法输出可超过 64 MiB，调用方之后再裁剪，如 diff 裁到 512 KiB；256 MiB 限住单次调用的内存），超限映射为新码 `GIT-029`（UserFixable），文案写明超过了多少字节的 git 输出上限并提示缩小范围。测试（`workspace_git/mod.rs`，真实 git 仓库）：65 MiB 的 blob 经 `run_git_output` 完整读出（改前 `GIT-003` 失败）；4096 字节 blob 在 1024 字节上限下返回 `GIT-029` 且文案含上限、不含 "wait failed"（改前为 `GIT-003`）。

复审修正 3（stdin 断管）：迁移后 agent-desktop 成功退出但没读完 stdin 时，写入端的 `EPIPE` 被当成 `PRC-004`，再报成 `CMP-056` 让整次调用失败；迁移前这只是一条警告。现在 `process.rs` 的 `stdin_write_outcome`（`collect` 与 `run_blocking` 共用）判定：子进程以 0 退出且错误是 `BrokenPipe` 时记 `PRC-004` 警告、不算失败；成功退出时其他写入错误仍返回 `PRC-004`；子进程失败时记警告并返回它自己的状态与输出。测试：`process/tests.rs` 中真实 `/bin/sh` 子进程立即 `exit 0`、不读 1 MiB stdin，异步 `output` 与 `run_blocking` 都成功并拿到输出；`crates/drivers/tests/process_tree_tests.rs` 中真实 agent-desktop 对端脚本回成功信封后不读 stdin 就退出，`type` 1 MiB 文本成功。三例改前均失败（`PRC-004` / `CMP-056` Broken pipe）。

复审修正 4（同步 stdin 写入线程）：`run_blocking` 等待 500 ms 后，仍阻塞的 stdin 写入线程被直接分离，结果无人过问——后台进程握着 stdin 读端不读时，没读完的输入被静默吞掉。现在与异步 `collect` 一致：仍阻塞时按 "stdin still blocked after exit" 交给 `stdin_write_outcome`，子进程成功退出时返回 `PRC-004`（失败时记警告）；该线程无法在不挂起的情况下 join，留到握住读端的进程关闭管道后自行结束。测试 `process/tests.rs::a_stdin_writer_still_blocked_after_exit_is_reported_not_dropped`：真实子进程让后台 `sleep 5 <&0` 握住 stdin 后 `exit 0`，1 MiB 写入阻塞，`run_blocking` 返回 `PRC-004` "writing stdin"（改前返回 `Ok`）。

### INFRA-06b（INFRA-06 复审）：Windows 子进程不是挂起创建的，job object 之前派生的孙进程不受管

未修，记录为后续项。`process.rs` 在 Windows 上先 `spawn`（只带 `CREATE_NEW_PROCESS_GROUP`），子进程已经开始运行，之后才 `CreateJobObjectW` + `AssignProcessToJobObject`。两步之间子进程若已启动孙进程，孙进程不在 job 里：超时、取消或丢弃句柄时 `TerminateJobObject` 够不到它，它会继续运行。Unix 不受影响（`process_group(0)` 在 exec 前生效）。正确做法是以 `CREATE_SUSPENDED` 创建、先放进 job 再 `ResumeThread` 主线程；`std::process::Command` 不提供主线程句柄，需要自行调用 `CreateProcessW` 或改用能返回线程句柄的方式，并要在 Windows 上真实运行的测试（子进程启动即派生孙进程，超时后按 pid 确认孙进程已不存在）。本轮不在无法运行 Windows 的环境里写一份未经测试的实现。

复审修正 6（规则 3 扫描）：规则 3 逐行匹配，`use std::process::{` 换行后再写 `Command as X,` 的多行导入与随后的 `X::new(` 都漏报；`crates/drivers/src/process.rs` 不存在时扫描也照样通过。现在 `scripts/check-process-imports.mjs` 的 `scanProcessCommandImports` 把整条 `use std/tokio ...;`（可跨多行）合起来判断是否导入了 `process` 的 `Command`，报告其中写着 `Command` 的行，并收集导入名（含 `as` 别名）；drivers 边界检查同时报告 `别名::new(`，规则 2（drivers 以外的 crate）共用同一扫描；`process.rs` 缺失时报告一条 crate-deps 错误。红色夹具 `tests/check-process-boundary.test.mjs`：drivers 的多行 `Command as Launcher` 导入行与 `Launcher::new` 调用行、core 的多行 `tokio::{process::{Child, Command}, ...}` 导入行被报告（改前三处都不报），只含 `ExitStatus`/`Stdio`/`CommandExt` 的导入不报，删去 `process.rs` 后报告缺失且 CLI 以退出码 1 失败。`tests/check-script.test.mjs` 的 CRATE-05 工作区夹具按本仓库补上 drivers 的 `process.rs`。
<a id="flaky-side-04-fix"></a>

### FLAKY-SIDE-04 处理（SIDE-01）：输入框获得焦点的那一帧不再折叠用户已有的选区

原因（产品）：`src/features/chat/Composer.tsx` 在 `autoFocus` 变为真时（窄屏切到主任务、关闭盖住对话的抽屉）在下一帧聚焦输入框，并把光标放到末尾。那一帧里若输入框已经有焦点（用户已在其中点击或选中文字），它仍调用 `setSelectionRange(末尾)`，把用户的选区折叠掉。用例 "closing Settings on the narrow main pane restores input to the main draft" 开头的 `fill` 在切到主任务后立即聚焦并全选主草稿、再 `Input.insertText`：全量负载下帧被推迟，这一帧落在全选之后，选区被折叠，插入的文字接在原文后面（"Parent draftParent draft"），`fill` 的断言随即失败。失败只需 3 次 CDP 往返，与登记的 7.9 ms 吻合；而走到 Escape 之后的断言至少要经过抽屉打开与关闭两帧（> 30 ms），因此失败点只能在 `fill`，与焦点回归（UI-04 `useReturnFocus`）和抽屉关闭的先后无关。

修复：焦点帧里若输入框已经是 `document.activeElement` 就直接返回，光标与选区留给用户；原条件里多余的 `held !== input` 一并删去。其余行为不变：焦点在页面空白处或不可见控件上时照旧聚焦并把光标放到末尾，可见控件持有焦点时照旧不抢。

测试：`tests/side-chat-real.test.mjs` 新增 "switching the narrow pane to Main keeps a selection already made in the main draft"：在同一个脚本任务里点击窄屏切换器的"Main task"、聚焦主草稿并选中 0–6，再等两帧读选区。同一任务内不会插入帧，组件的焦点帧必然晚于选区，因此是确定性的：修复前失败（选区变为 12–12），修复后通过。验证：`node --test tests/side-chat-real.test.mjs` 单独连跑 15 次，新用例与 "closing Settings on the narrow main pane restores input to the main draft" 均 15/15 通过；同时有 3 次运行出现本条以外的已知时序失败：两次在预览版本组（"a later artifact from the same side keeps its explicitly selected version" 版本列表里同一版本出现两次，即 [FLAKY-SIDE-02](#flaky-side-02)；"retrying a branch removes its previously selected artifact…" 同样是版本重复），一次是 FLAKY-SIDE-01 修过的排队用例在确认被扣住时队列里还没有条目。这些与输入框焦点无关，本条未改，留待各自编号。真机验收：未在运行中的桌面/浏览器应用里手动走查（自动化修复任务，未启动应用），记为"未测"。

<a id="xc-07c-fix"></a>

### XC-07c 处理（XC-07）：控制台日志层经 `kernel::redact` 脱敏后再输出

`crates/app/src/logging.rs` 的 `init_logging` 在调试构建或 `NOEXP_LOG_CONSOLE=1` 时加的控制台层直接输出 tracing 的原文，密钥以明文出现在终端。核对时更正登记的一处细节：`tracing_subscriber::fmt::layer()` 的默认写入目标是 stdout，不是 stderr。改动：控制台层改用新的 `RedactingConsole` 写入器，每条记录先经 `kernel::redact`（与文件写入器同一份词表，不另立）再写 stdout，返回原长度；同时关闭控制台层的 ANSI 颜色，因为颜色控制码夹在字段名与 `=` 之间（`\x1b[3mapi_key\x1b[0m\x1b[2m=`），名字规则就认不出密钥名。代价：调试构建的控制台输出不再着色。

测试：`crates/app/tests/log_redaction_console.rs` "console_log_output_never_contains_secrets" 以子进程重新运行本测试二进制，子进程里真实的 `app::init_logging` 是全局订阅者（`NOEXP_LOG_CONSOLE=1`），经 `tracing` 发出含假 `sk-`、假 `ghp_`、`api_key` 字段与 `Authorization: Bearer` 的事件；父进程读取子进程真实的 stdout 与 stderr 字节。修改前失败（四个假值原样出现在控制台输出里，带颜色码），修改后四个假值都不在，周围文字、`Authorization: Bearer` 与 `[REDACTED]` 都在。全部测试值为明显的假串。真机验收：未在运行中的应用里手动查看终端（自动化修复任务），记为"未测"。

<a id="infra-01e-fix"></a>

### INFRA-01e 处理（INFRA-01）：Qdrant 关键词搜索与列表遍历整个宫殿

`crates/net/src/qdrant.rs` 的 `search` 只对第一页 500 个点打分，`list` 只在第一页 `max(limit, 200)` 个点里过滤、排序，超出部分静默漏掉。改动：INFRA-01d 导出用的翻页循环提成 `scroll_all(palace_id, room, purpose)`，按 `offset` / `next_page_offset` 每页 1,000 条（`SCROLL_PAGE_SIZE`，原 `EXPORT_PAGE_SIZE` 改名）翻到最后一页；`export_entries`、`search`、`list` 都改用它，只读第一页的 `scroll_entries` 删除。`search` 对整个宫殿（或指定房间）打分，`list` 对整个范围做 `query` 过滤并按 `created_at` 倒序截取。翻页途中集合消失或偏移不前进时报 `AppError::Gateway`，错误里写明是导出、搜索还是列表以及已读条数，不返回部分结果；第一页就 404 仍视为空宫殿。没有保留上限，因此不需要"只搜了部分"的提示。代价：大宫殿的关键词搜索与列表要读完整个集合，耗时随条数线性增长。另为让 `qdrant.rs` 留在 1,000 行以内，其测试模块移到 `crates/net/src/qdrant/tests.rs`（内容不变，播种代码提成 `seed_points` 共用）。

测试（仓库内的本地 Qdrant 协议对端，真实 HTTP 套接字，按点 id 排序并支持 `offset`/`next_page_offset`；被测代码不改）：`qdrant::tests::keyword_search_and_list_reach_entries_scrolled_after_the_first_page` 预置 1,200 条，把唯一含 "zebra" 且最新的条目放在滚动顺序的最后一位，断言 `search("zebra")` 只命中它、`list(None, None, 3)` 第一条是它、`list(Some("notes"), Some("zebra"), 10)` 只返回它。修改前失败（搜索结果为空），修改后通过；INFRA-01d 的导出用例照旧通过。真实 Qdrant 实例本机没有，未做真机验收（缺：可连的 Qdrant 服务与配置了它的宫殿），记为"未测"。

<a id="core-07b-fix"></a>

### CORE-07b 处理（CORE-07）：规则 10 不再把私有 `use` 导入算作调用者

`scripts/check-exports.mjs` 统计 Rust 公开函数的产品调用者时，原来只跳过 `pub use`/`pub(...) use` 语句，私有导入 `use crate::x::{foo}` 那一行仍算 `foo` 的调用者。改动：跳过所有 `use` 语句（私有、`pub`、`pub(...)`，单行或多行，直到语句的 `;`），只有导入之外的出现才计为调用者。失败测试：`tests/check-script.test.mjs` 的规则 10 夹具新增 `imported.rs` 与 `importer.rs`：一个函数只出现在单行私有导入里，一个只出现在多行私有导入块里（修改前均未被报告，断言失败），另一个导入后有真实调用（修改前后都不报告）；修改后通过。修改后在当前仓库运行 `node scripts/check.mjs`，规则 10 没有新报告的函数（0 错误），因此没有需要删除或收窄的公开项。

<a id="infra-07b-fix"></a>

### INFRA-07b 处理（INFRA-07-WT）：启动清理失败显示给用户；"仍登记"按 `git worktree list --porcelain` 判断

1. 启动时孤儿工作树清理失败原来只记 `WKS-040` 日志。改动：`AppContext` 保存本进程启动清理的失败步骤（新文件 `crates/app/src/startup_cleanup.rs`，类型 `StartupCleanupFailure { path, step, detail }`，ts-rs 导出），新命令 `list_startup_cleanup_failures` 经命令注册表（桌面 `invoke_command` 与 Web `/api/command` 同一入口）返回它们；前端 `src/app/WorktreeCleanupNotice.tsx` 在应用顶部与局域网提示、过期构建提示同一位置显示一条提示：残留的工作树个数、逐条"路径 — 步骤: Git 的错误"、以及处理方式（`git worktree unlock`、`git worktree remove --force`、`git worktree prune`、`git branch -D`），可用"关闭"收起；读不到清理结果时显示"无法读取"并记客户端日志，不假定成功。文案在新命名空间 `src/core/i18n/catalog/worktreeCleanup.ts`，三种语言，`tests/data/i18n-catalog-snapshot.json` 同步加入三个键。日志照旧。
2. `crates/drivers/src/workspace_git/worktree_ops.rs` 的 `remove_worktree` 在 `worktree remove --force` 失败、`prune` 之后，原来读工作树目录里 `.git` 的 `gitdir:` 找管理目录判断是否仍登记，目录事先不在时跳过检查并返回成功。改动：改为运行 `git worktree list --porcelain`，按路径（两边都解析符号链接到仍存在的那一级，`/var` 与 `/private/var` 视为同一处）判断是否仍列出；仍列出则报 `GIT-026`，列出命令本身失败也报 `GIT-026`（无法确认已删除）。

测试：`crates/drivers/tests/card4_r2_worktrees.rs` "remove_worktree_reports_a_registration_left_after_the_directory_was_already_gone"（真实仓库，锁定的工作树，先删除其目录再调用 `remove_worktree`）：修改前返回成功（失败），修改后 `GIT-026`；"remove_worktree_succeeds_when_the_directory_was_gone_and_prune_drops_it"（未锁定、目录已删）修改前后都成功，守住正常路径。`tests/startup-worktree-cleanup-real.test.mjs` "[INFRA-07b] …"：真实 Git 仓库里在数据目录 `worktrees/` 下建一个锁定的工作树，启动真实服务器（清理的 `worktree remove` 与 `branch delete` 两步失败），在测试 Chromium 中打开应用：修改前没有提示（失败）；修改后提示出现，含 "1 temporary Git worktree"、该路径、两个失败步骤与 `git worktree unlock`，点"Close"后消失；同一数据目录再启动一次（目录已被第一次删除，没有可清理的），`list_startup_cleanup_failures` 返回 `[]`，页面没有提示。真机验收：未在运行中的桌面应用里手动走查（自动化修复任务，未启动桌面应用），记为"未测"；Web 形态由上述测试在真实服务器与 Chromium 中走过。

<a id="infra-07c-fix"></a>

### INFRA-07c 处理（INFRA-07b 复查第二轮）：清理提示的步骤名、分支与仓库、重启后仍提示

1. `WorktreeCleanupNotice` 原来直接显示清理的内部步骤标识（`worktree remove`、`branch delete`、`directory remove` 等），不翻译。改动：步骤改为 kernel 中的枚举 `WorktreeCleanupStep`（`crates/kernel/src/workspace_files.rs`，drivers 的 `OrphanCleanupFailure` 与 app 的 `StartupCleanupFailure` 共用，ts-rs 导出），前端按枚举值取 `worktreeCleanup.step.*` 六个文案键，三种语言，快照同步加入。测试：`tests/startup-worktree-cleanup-real.test.mjs` 断言提示中出现 "Git could not remove the worktree:" 与 "Git could not delete the worktree's branch:"，且不出现 "worktree remove:"、"branch delete:"、"directory remove:"：修改前失败（提示显示内部标识），修改后通过。
2. 提示让用户运行 `git branch -D <分支>`，却不显示分支名，也不显示该在哪个仓库里运行。改动：drivers 的 `OrphanCleanupFailure` 与 app 的 `StartupCleanupFailure` 新增 `repository`、`branch`（从残留目录 `.git` 文件解析出所属仓库；分支为清理尝试删除的那个，仅在仓库存在时给出），`WKS-040` 日志同时记录；提示按残留路径分组，每个残留显示路径、"所属仓库：…"、"分支：…"（新键 `worktreeCleanup.repository`、`worktreeCleanup.branch`，三种语言）和逐条失败步骤。测试：`tests/startup-worktree-cleanup-real.test.mjs` 断言提示含 "Branch: noexp/locked-leftover" 与 "Repository: " 加测试仓库路径：修改前失败，修改后通过；`crates/drivers/tests/card4_r2_worktrees.rs` "startup_orphan_cleanup_reports_steps_that_failed" 断言每条失败都带该仓库（解析符号链接后相等）与分支 `noexp/locked-orphan`。
3. 一次重启后提示就消失，而锁定的登记与分支仍在用户仓库里：第一次启动不管 Git 是否删掉了工作树都删除目录，之后的启动只扫描 `<data_dir>/worktrees`，找不到它。改动（`cleanup_orphaned_worktrees_sync`）：`git worktree remove --force` 失败并 `prune` 之后，用 `git worktree list --porcelain` 判断该目录是否仍登记（与 `remove_worktree` 共用同一个解析函数 `porcelain_lists`）；仍登记（或列表命令失败、无法确认）时保留目录，下次启动再次找到并报告，直到用户真正删除；Git 已不列出的目录（`.git` 文件指向的登记已不存在）不再报告 `worktree remove` 失败，直接删除目录并计为已清理。Git 已删除工作树（目录随之消失）但分支删除失败时，数据目录下不再有指向它的东西：失败项新增 `checkedAgainAtNextStart = false`，提示对该残留加一句"Git 已删除该工作树的文件夹，重启后应用不会再列出这项残留"（新键 `worktreeCleanup.notCheckedAgain`，三种语言）。这是剩下的限制：只有分支残留的情况只在这一次启动报告。测试：`crates/drivers/tests/card4_r2_worktrees.rs` "startup_orphan_cleanup_reports_steps_that_failed" 追加：清理后目录仍在、再次清理报告相同步骤、`git worktree unlock` 后再清理计为已清理且登记与分支都不在（修改前目录已被删除，失败）；"startup_orphan_cleanup_deletes_a_directory_git_no_longer_lists"（修改前报告 `worktree remove` 失败，修改后删除并计为已清理）；"startup_orphan_cleanup_marks_a_branch_left_after_the_worktree_was_removed"（主工作树检出了 `noexp/<目录名>`，分支删除失败，`checked_again_at_next_start` 为 false）。`tests/startup-worktree-cleanup-real.test.mjs` 扩展为三次启动：第二次启动（登记与分支仍在）提示再次出现、`list_startup_cleanup_failures` 返回两步且 `checkedAgainAtNextStart` 为 true（修改前提示不再出现，失败）；测试中 `git worktree unlock` 后第三次启动返回 `[]`、没有提示，仓库里登记与分支都已删除。真机验收：未在运行中的桌面应用里手动走查，记为"未测"；Web 形态由上述测试在真实服务器与 Chromium 中走过。
### CREAO-UI-01（UX-01，用户指令 / ADR-019）：左侧栏、中间栏与字体按用户选定的 CREAO 设计复刻

用户指令（2026-12-02）："复制 CREAO 的 UI 左侧和中间以及字体"，左侧和中间的设计与字体是用户需要的；右侧工具区保持 noexp 自己的设计（ADR-010 单一右侧工具区）。设计来源与逐项映射见 [ADR-019](integration-progress.md#adr-019)。每个 CREAO 元素只映射到 noexp 真实存在的能力，没有的（团队、套餐、奖励、升级、通知、语音、用户名）不显示。

#### CREAO-UI-01a：字体与默认主题（纸 / 墨）

改动：新增主题预设 `paper`（纸 / 墨）作为默认，浅色与深色两套令牌取自 CREAO 自身样式表的设计变量（背景 `#F8F6F3`、卡片 `#FEFDFB`、墨色 `#16181A`、主按钮墨底米色字，深色 `#1B1B19`/`#222220`/`#F3ECD8`）；`warm`、`codex`、`orchid` 三套保留可选，已存过预设的用户不受影响，未存或存了无效值的回到 `paper`。新增所有预设共用的令牌：`--primary-rgb`/`--primary-ink-rgb`（主按钮）、侧栏的 `--bg-sidebar-active`/`--bg-sidebar-hover`/`--text-sidebar`/`--text-sidebar-active`、`--shadow-card-hover`，其他预设由各自已有颜色推出，`paper` 显式给值；Tailwind 增加 `primary`、`sidebar-active`、`sidebar-hover`、`ink-sidebar*` 颜色，`font-title`/`font-display`，`text-hero`，`rounded-composer`（24px），`max-w-thread`（680px），`w-sidebar`（232px）。字体改为打包 npm `@fontsource-variable/instrument-sans`（正文）、`dm-sans`（小号大写标签）、`eb-garamond`（标题衬线）、`jetbrains-mono`（等宽），均为 SIL OFL，在 `src/main.tsx` 导入一次，不复制 CREAO 的字体文件；中文正文回退系统黑体（PingFang SC / 微软雅黑 / Noto Sans CJK），标题回退系统宋体（Songti SC / Noto Serif SC / 思源宋体）。构建产物里字体是同源文件（小于 4 KB 的几个子集被内联为 `data:`），桌面 CSP 与 HTTP 壳 CSP 的 `font-src 'self' … data:` 均已允许，无需放宽；预绘制脚本的默认预设改为 `paper`，两处 CSP 的脚本哈希同步更新。

测试：`tests/ui-redesign.test.mjs` 的主题用例改为无效预设回到 `paper`、预绘制脚本在 vm 中运行时 `warm` 仍被保留，且脚本哈希与 Tauri CSP 一致；i18n 快照加入 `settings.preset.paper`/`paperDesc`，`settings.themePresetDesc` 改为"4 套"，`warmDesc` 去掉"（默认）"。

#### CREAO-UI-01b：左侧栏

改动：侧栏改为 CREAO 的结构，全高贴左（翻到右边时贴右），宽 232px，背景与页面同色，只有一条细分隔线。顶部一行是 noexp 字标与两个 16px 图标按钮（搜索对话、收起侧栏；窄屏抽屉里是关闭）。下面是 32px 高的导航行：「新对话」（加号放在小的填充圆角方块里，快捷键在悬停时显示），然后是由工具注册表生成的工具行（技能库、记忆宫殿、MCP 插件，即原 TopNav「工具」菜单），然后「更多 ›」，在行下展开原「系统」菜单的诊断、安全规则、智能体角色，以及界面语言、侧栏换边、恢复默认布局（后两项只在停靠的侧栏里出现）。再下面是「对话」分组标题（可折叠，右侧是条数），搜索框在点了搜索后出现，标签筛选与对话列表保留原有全部功能（工作区分组、改名、导出、标签、两步删除、撤销），对话行改为侧栏墨色、悬停与选中用侧栏令牌，并能用 Tab 聚焦、Enter/空格打开。底部一行：noexp 还没有账户（ACCT 第二期），所以不显示名字或套餐，只写真实信息「本地」与运行位置（桌面应用 · 无需登录，或 浏览器 · 当前主机），右侧是注册表里的设置按钮（原在 TopNav）。CREAO 的通知、团队动态、视频工作室、房间、奖励卡片 noexp 没有，不显示（逐项见 ADR-019）。工具注册表的入口类型由 `tools-menu`/`system-menu` 改为 `sidebar`/`sidebar-more`，设置由 `topnav-button` 改为 `sidebar-footer`，每个工具仍只有一个入口；`ToolMenuItems.tsx` 删除，新增 `src/app/SidebarNav.tsx`（行、更多菜单、底部行）与 `src/ui/sidebarRow.ts`（行样式唯一来源），`features/sidebar` 只接收 app 传入的插槽，不引用其他 feature。窄屏上侧栏是盖住整页的抽屉，打开工具前先把焦点交给顶栏的侧栏按钮，工具关闭后焦点回到那里。TopNav 去掉工具/系统菜单与设置，抽屉与最大化工具区改为从 48px 顶栏下方开始。

测试：`tests/tool-registry-topnav.test.mjs` 改为断言侧栏行与更多菜单正好是注册表的 `sidebar`/`sidebar-more` 工具、打开的抽屉点亮对应行、每个抽屉工具只有一个入口（侧栏行、更多菜单、TopNav 按钮、侧栏底部行之一）；`tests/tool-registry-real.test.mjs` 在真实服务端与隔离 Chromium 中于 1440px 与 390px 从侧栏入口打开每个工具，关闭后焦点回到入口（窄屏回到侧栏按钮），侧栏每个工具行只出现一次；`motion-app-real`、`tool-panes-real`、`shell-ux`、`ui-audit-fixes`、`ui-redesign` 中引用旧菜单与设置位置的断言改到新位置。i18n：新增 `sidebar.searchAria`、`sidebar.navAria`、`nav.more`、`nav.localProfile`、`nav.runsInDesktop`、`nav.runsInBrowser`、`nav.modelCount`，删除无调用的 `nav.systemMenu`，`sidebar.threads`/`newChat`/`noThreadsYet` 等文案按 CREAO 改短。

#### CREAO-UI-01c：中间栏首页、输入框与对话视图

改动：首页按 CREAO 的中间栏排布：顶部保留 noexp 自己的模型与推理档位选择；中间是 noexp 的环境切换器，做成头像加名称的药丸（对应 CREAO 的团队切换，noexp 没有团队）；下面是标题衬线字体（EB Garamond，回退系统宋体）的问候「有什么可以帮你的？」，noexp 还没有账户，不加用户名；输入框改为 680px 宽、24px 圆角、卡片色底、细边的卡片，底部一行是 + 附件、@ 提及与 noexp 已有的开关和发送按钮（CREAO 的麦克风不做，语音输入此前已按用户要求删除）；输入框下面一张信息卡（工作区文件：绑定或打开本地文件夹，深色主按钮），再下面是小号大写字距标签「noexp 能做什么」与三张起点卡片（规划工作流、技能库、ego lite 浏览器），每张都打开真实能力，卡片图是该能力的步骤线条图标，不放示例媒体。对话视图沿用同宽同字号，输入框在底部同一样式。

修复（比对参考图时发现的真实缺陷）：输入框按内容自动增高（上限 192px），但只在输入变化时测量。首屏挂载时中间栏还窄，占位文字折成多行，高度被定在 192px，变宽后不再重新测量，首页输入框因此有 248px 高（参考约 130px）。现在用 ResizeObserver 在宽度变化时重新测量，首页输入框 132px。

测试：`tests/motion-app-real.test.mjs` 的 `[CREAO-UI-01c] in the real app the empty draft area fits its text again after the window widens`：真实服务端与隔离 Chromium，280px 打开首页后扩到 1440px，断言输入框高度回到内容所需；修复前失败（高度停在窄屏值），修复后通过。i18n：首页新增 `home.canDo`、`home.canDoHint`、`home.filesHint`、`home.filesBound` 与三张卡的说明和按钮文案，删除无调用的 `home.workflowSteps`，快照同步。真机桌面（Tauri）未测；浏览器 1440 浅色、1440 深色、375 窄屏已在预览中目测与参考图一致。

#### CREAO-UI-01d：侧栏「新对话」按钮的可访问名称

侧栏「新对话」按钮把快捷键提示（⌘⇧O）写在按钮文字里，读屏与按名称定位都读到「新对话⌘⇧O」，`tests/side-chat-real.test.mjs` 按名称「New Chat」找不到按钮而失败。按钮改为 `aria-label` 只写名称，快捷键用 `aria-keyshortcuts` 声明。测试：上述侧聊套件在改动前失败、改动后 20/20 通过。

<a id="creao-04"></a>
### CREAO-04（来源 codex/creao-home-visual fbfda472）：对话请求转为可重复运行的定时任务

来源分支的做法按今天的结构重做：不改后端，调度器本来就按任务的 `conversationId`、`model`、`skillId` 回到原对话运行并记录运行历史。`scheduleLogic.ts` 新增 `listReusableRequests`（当前对话活动分支上的非空用户请求，最新在前；树不属于当前对话时为空）与 `createScheduleFromRequest`（名称取对话标题，提示词取请求文字，模型与技能取对话的 `activeModel`/`skillId`，默认暂停；来源用的 `presetId` 字段今天已改名为 `skillId`）。`TasksHubDrawer`（app 层）从聊天 store 取当前对话的树传给 `SchedulesDrawer`，features 之间不互相引用。定时任务页在未编辑时显示「从当前对话创建任务」下拉，选中后在既有编辑器里打开；编辑器新增「按此计划自动运行」开关（新建空白任务仍默认启用，转来的任务默认暂停）。源附件不克隆。i18n 三语新增 `schedules.reuseRequest`、`schedules.chooseRequest`、`schedules.enableAutomatic`。

测试：`tests/skills-schedules.test.mjs` 两条 `[CREAO-04]`：真实构建的 `scheduleLogic` 断言请求筛选顺序、跨对话为空、生成任务的字段与暂停状态、可直接通过校验，以及助手消息、空白、别的对话的消息被拒绝；真实构建的 `SchedulesDrawer` 服务端渲染断言当前对话的请求出现在下拉里、助手消息不出现、别的对话不出现。改动前两条都失败（函数不存在）。`tests/scheduled-skill-real.test.mjs` 新增子测试 `[CREAO-04]`：真实服务端进程、临时 SQLite、本机 Responses 协议测试网关，发一条消息后从真实对话树取请求生成任务，保存后仍为暂停，「立即运行」把回答追加到同一对话，任务仍暂停、运行次数 1。

验收：浏览器形态（真实 `server` 进程、临时数据目录、本机协议测试网关，1440px）走过：定时页出现下拉，选中请求后编辑器带对话标题、请求文字与关闭的自动运行开关；保存后列表显示「已暂停」；立即运行完成，回答出现在原对话；从下拉打开后取消回到列表。桌面（Tauri）形态、真实 `ai.noexp.net` 网关与远端 SSH 未测：本次没有启动桌面应用，也没有读取已保存的网关凭据。


<a id="creao-05"></a>
### CREAO-05（来源 codex/creao-home-visual bdfd6769）：本地幻灯片的编辑与导出

来源分支的做法按今天的结构重做，只改前端。`src/features/preview/slides.ts`：大纲以独占一行的 `---` 分页、每页首行为标题；预览与 PDF 共用同一个画布绘制函数（文字放不下时逐级缩小，缩到下限仍放不下就报告该页超出，PDF 拒绝导出而不是截断）；独立 HTML 转义全部用户文字；PowerPoint 每页标题与正文都是可编辑文本框。字体取应用的字体令牌（`--font-title`、`--font-sans`、`--font-mono`，ADR-019），不在代码里写字体；导出文件的「纸 / 墨」两种配色固定为 Paper & Ink 预设浅色与深色的取值，使导出的文件在任何主题下打开都一样。新依赖：`jspdf`（PDF）与 `pptxgenjs`（PPTX），两者都是按需加载；`pnpm-workspace.yaml` 明确不运行 `core-js` 的安装脚本（只打印信息，不跑会让 `pnpm install` 报 `ERR_PNPM_IGNORED_BUILDS`）。`SlideEditor.tsx` 在预览区里显示：画布、翻页、主题、大纲文本框、追加大纲（≤256 KiB 文本文件，追加而不覆盖）、「在对话中起草」以及 PPTX/PDF/HTML/MD 导出；草稿按文档 ID 存在当前设备（桌面应用或浏览器的本地存储），读写失败时提示并记日志。日志走 `logWarn/logError`，错误经 `describeAppError` 显示。

接入：`markdown.ts` 把 `slides` 围栏识别为可预览作品（标题取首行），代码块下载为 `.md`；`LiveStudioPane` 对 `slides` 作品显示编辑器而不进沙箱，并隐藏只适用于网页作品的工具栏；助手回复的操作栏新增「将这条回复做成幻灯片」，作品带 `wholeReply` 标记，`usePreviewSelection` 把它像卸载作品一样固定在选择里，并排在其回复的位置，后面的作品仍显示「有较新版本」。「在对话中起草」由 app 层追加到作品所属对话的草稿（`handleAppendToDraft`，与「让 AI 修复」共用同一段「回到所属对话」逻辑），不自动发送。来源 U-20 侧聊相关的接线不移植。i18n 新增 `slides` 命名空间 18 个键，三语齐全。

测试：`tests/creao-slides.test.mjs` 三条 `[CREAO-05]`，改动前全部失败（模块不存在）。真实构建的 `slides.ts` 断言中文、CRLF、空页与 HTML 转义，`markdown.ts` 识别 `slides` 围栏；`slidesPptx` 在 Node 里生成真实 PPTX，测试按 ZIP 中央目录解包，断言两页、标题与正文为可编辑文本、墨色背景写入；隔离的无头 Chromium 加载真实 `SlideEditor` 与真实样式表，断言画布真的画出标题、翻页、四种导出由浏览器真实下载到临时目录（PDF 两页、PPTX 含第二页标题、HTML、MD），编辑后重新载入草稿仍在，「在对话中起草」交出说明与大纲，超长页提示且 PDF 拒绝导出，空大纲没有预览且导出不可用。`tests/helpers/chromium.mjs` 新增 `downloadedFile` 等待并读取下载文件。

验收：浏览器形态（真实 `server` 进程、临时数据目录、本机 Responses 协议测试网关，1440px）走过：在普通回复上点「将这条回复做成幻灯片」，预览区打开编辑器并用 EB Garamond 画出标题；追加两页后翻到第 3 页，切到「墨」配色；「在对话中起草」把说明和大纲放进输入框而未发送；发送后网关回复的 `slides` 围栏显示为作品卡片，预览区显示「有较新版本 / 查看 v2」；重新载入页面后再次打开该回复的幻灯片，三页与墨色草稿仍在；切到 v2 后导出 PDF 无错误。超长页与空大纲在浏览器形态里没有手动走通（输入框的全选快捷键没有送达），由上面的 Chromium 测试覆盖。桌面（Tauri）形态、真实 `ai.noexp.net` 网关与远端 SSH 未测：本次没有启动桌面应用，也没有读取已保存的网关凭据。

**CREAO-05 后续（审查发现的两个问题）。** 一、幻灯片草稿从不清理：草稿按作品 ID 写进本地存储，「将这条回复做成幻灯片」的大纲就是整条回复；删除对话、检查点回退丢掉的回合都不会删它，删除对话后回复正文仍留在设备上，草稿还会一直累积到本地存储配额用尽。现在草稿的读写与清理集中在公共层 `src/core/slideDrafts.ts`，键为 `noexp-slides:<对话 ID>/<消息 ID>/<作品 ID>`：删除对话提交后（`handleDeleteConversation` 的 `onCommit`）删除该对话的全部草稿，失败时提示并记日志；启动时按完整对话列表删除已不存在的对话的草稿以及不带对话的旧格式键（`App.tsx`）；每次从后端读取完整对话树（`ipc.getConversationTree`，所有完整树都经过这里）时删除该对话中消息已不在树上的草稿（检查点回退截断回合），失败时记日志，不让读树失败。重新生成不删除旧回复（旧回复仍是一个分支），所以它的草稿保留。来源不带消息与对话的作品不保存草稿，编辑器明说「修改不会保存在本设备上」并记日志（新增 `slides.notKept`，三语）；为此委派卡片打开的卸载作品也带上所属对话 ID。二、「将这条回复做成幻灯片」用的是原始 `msg.content`：回复中含委派结果 JSON（可能包在 `<untrusted_tool_output>` 里）时，界面只显示卡片，幻灯片与全部导出却带着原始 JSON 和包装标记；只有委派结果的回复也显示按钮。现在按钮与大纲都用界面实际显示的文本（`extractedDelegates.remainingText`），没有可见文本时不显示按钮；回复作品同时带上所属对话 ID，侧聊回复的作品固定到正确的对话。

测试：`tests/creao-slides.test.mjs` 的 Chromium 用例扩展，先失败后通过：草稿键为对话/消息/作品（修复前得到旧键 `noexp-slides:deck-1`）；`keepSlideDraftsOf` 删除不存在对话的草稿与旧格式键，`keepSlideDraftsOfMessages` 保留仍在树上的消息、删除已丢弃消息的草稿，`forgetConversationSlideDrafts` 删除对话的草稿后重新载入，编辑器回到回复原文；真实 `ChatMessageItem` 渲染「委派结果 + 正文」与「只有委派结果」两条回复，前者点按钮得到的作品正文只有可见正文且带对话与消息 ID，后者没有按钮（只撤回 `ChatMessageItem` 的修复时该断言失败）。

验收（后续）：本次只跑了自动化测试、`tsc` 与 `pnpm check`；没有启动桌面或浏览器形态手动走删除对话、检查点回退与委派回复的流程，记为未测。

**CREAO-05 后续二（审查发现的两个问题）。** 一、上一条后续的测试从未运行应用里真正删草稿的三处代码：`handleDeleteConversation` 的 `onCommit`、`App.tsx` 启动时的 `keepSlideDraftsOf`、`ipc.getConversationTree` 里的 `keepSlideDraftsOfMessages`；`tests/creao-slides.test.mjs` 只从 `window.slideDrafts` 直接调用导出的函数，删掉任何一处测试仍全绿，测试名却写着「直到对话或消息不在」。现在新增 `tests/creao-slide-drafts-real.test.mjs`：构建真实应用，在隔离的无头 Chromium 里对真实 `server` 进程（临时数据目录、真实 SQLite、真实 Git 检查点）与本机 Responses 协议测试网关运行；草稿全部由真实编辑器从真实回复打开并编辑写入；重新载入页面后启动清理删除不存在对话的草稿与旧格式键；在 Review 里选「Turn 2」检查点、勾选「Also truncate chat」并确认退回，服务端截掉第二轮，界面重读对话树后只删第二轮回复的草稿；在侧栏删除对话并确认，撤销窗口过后只删该对话的草稿、保留另一对话的；同一用例里网关回复「委派结果 + 正文」，界面显示委派卡片，从该回复打开的幻灯片大纲只有可见正文。逐一把三处调用改成空操作各跑一次，测试分别在「Startup removes…」「The dropped turn's draft is removed」「Deleting the chat removes its drafts…」处失败，恢复后通过。原 `tests/creao-slides.test.mjs` 去掉直接调用清理函数的部分，测试名改为只声明草稿按对话与消息为键。产品代码未改。

验收（后续二）：浏览器形态（真实 `server` 进程、临时数据目录、本机 Responses 协议测试网关，界面中文）手动走过：在绑定临时 Git 仓库的对话里从输入框发两轮，分别在两条回复上点「将这条回复做成幻灯片」并修改大纲，本地存储出现两条草稿；「变更 → 检查点」里对 Turn 2 先取消、再确认「回退」（只回退文件、不截断对话），两条消息与两条草稿都保留；「Diff 与检查点」的 Review 里选「Turn 2」、勾选「同时截断对话」并确认退回，提示截掉 2 条消息，第二轮从界面消失，它的草稿被删除，第一轮草稿保留；在未绑定的对话里发出网关回复「委派结果 + 正文」，界面显示委派卡片，点按钮后预览区大纲为「# Release plan / Ship on Friday」（无 JSON 与包装标记），修改后保存；写入一条旧格式键与一条不存在对话的键后重新载入，两条被删除，两条真实草稿保留；侧栏删除绑定对话时先取消（草稿不变），再确认删除，撤销窗口内草稿仍在，窗口过后该对话的草稿被删除、另一对话的保留；控制台无错误。空状态：未发消息的对话没有幻灯片按钮。观察到但不属于本项：Review 退回成功的提示由服务端返回英文原文，中文界面下未本地化。桌面（Tauri）形态、真实 `ai.noexp.net` 网关与远端 SSH 未测：本次没有启动桌面应用，也没有读取已保存的网关凭据。

<a id="creao-01"></a>
### CREAO-01（来源 codex/creao-home-visual 58a35375）：全局搜索对话与工作区

来源分支的做法按今天的结构重做，不照搬：来源的顶栏按钮与 `globalSearch.*` 文案落在已不存在的 `en.ts` 等文件上，侧聊排除依赖的 `side_chat_parent_id` 属于已被 SIDE-01 取代的 U-20，均不移植。今天侧栏头部已有搜索按钮（CREAO-UI-01），按 CREAO 的样子把它从「展开侧栏内联筛选框」改为打开居中搜索对话框：输入框、第一行「新对话」，其下是匹配的工作区（同一文件夹只出现一次，打开该文件夹最近的匹配对话）与匹配的对话；方向键、回车、点击选择，Esc 关闭并把焦点还给打开它的按钮；⌘⇧F / Ctrl+Shift+F 也能打开。侧栏的内联搜索框与 `sidebar.clearSearchAria` 删除，同一能力只留这一个入口。

复用：对话框编辑的就是侧栏列表唯一的所有者 `src/app/conversationList.ts` 的查询，结果、过期响应丢弃、侧聊（带 `parentConversationId` 的对话）排除都沿用 GOV-030 的同一条路径；该 store 新增 `listedQuery`（当前列表回答的查询，用于显示「正在搜索…」）与 `failure`（当前查询的失败，对话框内显示错误摘要与「重试」，同时照旧弹出错误提示）。关闭对话框清空查询并立即刷新整表。后端 `list_conversations`（`crates/store/src/conversations.rs`）改为按字面、不区分大小写的子串（`instr`）匹配标题、标签、消息正文、用户可见的工作区文件夹（创建中的文件夹不参与）、工作树路径与分支；原来的 `LIKE` 把路径里的 `%`、`_` 当通配符，`LEFT JOIN` 每条匹配消息各回一行再 `DISTINCT`，现在改为 `EXISTS`。i18n 三语新增 `sidebar.searchDialogTitle`、`searchWorkspaces`、`searchEmpty`、`searchClose`、`searching`，`sidebar.searchPlaceholder` 改为提及文件夹与分支。

测试：`crates/store/tests/global_search.rs`（真实 SQLite 文件，关闭后重开）断言 `map_100%` 只命中 `MAP_100%` 而不命中 `MAPx1000`、工作树路径、标题、消息正文（两条匹配消息只回一次）、标签、分支命中两个对话、无匹配为空；改动前在路径断言处失败。`tests/creao-global-search-real.test.mjs` 构建真实应用，在隔离的无头 Chromium（1440px）里对真实 `server` 进程（临时数据目录、真实 SQLite、真实 Git 仓库与 `create_git_worktree` 建的工作树）与本机协议测试网关运行：侧栏按钮打开对话框，焦点进入输入框，空查询列出「新对话」与全部主对话、不含侧聊；文件夹名按字面匹配并归组，方向键加回车打开该工作区的对话，关闭后侧栏恢复整表；快捷键打开，分支与标题命中，点击打开对话；无结果显示空状态，Esc 关闭且焦点回到搜索按钮；浏览器网络层让一次搜索请求真实失败，对话框显示错误且不显示旧结果，「重试」重新搜索出结果并把焦点交回输入框；选「新对话」真实新建对话。改动前七项全部失败。

验收：浏览器形态（真实 `server` 进程、临时数据目录、本机协议测试网关，界面中文）手动走过：1440px 下点侧栏搜索按钮，输入 `topic` 出现工作区行（路径 · topic/launch）与对话行；输入中文「笔记」、无匹配的 `zzz`、Esc 关闭后侧栏恢复两条对话；390px 下 Ctrl+Shift+F 打开，对话框宽 358px、页面无横向溢出，方向键加回车打开工作区对话。手动走查时发现关闭后侧栏会先显示约 150ms 的筛选结果（等防抖刷新），已改为关闭时立即刷新。失败状态只在自动化测试里由浏览器网络层制造，未手动走。桌面（Tauri）形态、真实 `ai.noexp.net` 网关与远端 SSH 未测：本次没有启动桌面应用，也没有读取已保存的网关凭据；本功能不涉及 SSH。


<a id="creao-03"></a>
### CREAO-03（来源 codex/creao-home-visual 97258dd0，接线 7d707b37）：在输入框用 `/` 找到已保存的技能与本地命令

来源分支的做法按今天的结构重做，不照搬：来源新建的 `ComposerChoiceList` 与今天已有的 `@` 菜单（`AtMentionMenu`，分组：群成员、角色、技能、工具）重复，不移植，改为给 `AtMentionMenu` 加标题、空状态与列表框语义（`role="listbox"`/`option`、输入框的 `aria-controls`/`aria-activedescendant`），`@` 与 `/` 共用这一个菜单；来源文案写在已不存在的 `en.ts` 等文件里，改进 `src/core/i18n/catalog/composer.ts`。来源的 `availableSkillModel`（选技能时切到技能的模型）不移植：今天选技能不改会话模型，GW-SCHEDULE-01 已定技能的模型字段不作为会话模型，来源「空模型保留会话模型」在今天已成立。来源 `/slide` 打开一份不属于任何消息的空白幻灯片；今天的幻灯片草稿按「对话/消息/作品」为键并随对话与消息清理（CREAO-05 后续），不属于消息的作品不保存修改，所以 `/slide` 改为把当前分支上最新一条已完成、有可见文字的回复打开为幻灯片，与回复下的「将这条回复做成幻灯片」按钮用同一个 `replyDeckArtifact`（`src/features/chat/delegateEvidence.ts`）；`/workflow` 打开「任务 › 工作流」，与首页「规划工作流」卡片是同一个 `onOpenWorkflows`。

改动：`src/core/skillHelpers.ts` 新增 `findComposerTrigger`（行首、缩进之后的 `/` 加字母数字或 `_-` 才触发，路径 `/tmp/x`、网址、行内斜杠、`1 / 2` 都只是文字；`@` 的规则不变）与 `matchesSkillQuery`（ID、标题、翻译后的标题与副标题、副标题、分类、推荐角色、系统提示、标签、清单，不区分大小写）；输入框的 `/` 菜单、快捷技能选择器与技能库的 `filterSkills` 都改用它，技能库也能按 ID 找到技能。新文件 `src/features/chat/composerCommands.ts`：`/slide`、`/workflow` 两条命令与 `findDraftCommand`（光标所在行行首的命令及去掉它与一个空格后的草稿）。输入框：`/` 菜单先列本对话可用的命令，再列匹配的已保存技能；选技能只删掉输入的 `/词` 并应用技能（`@` 选技能照旧插入 `@技能ID`）；选命令删掉命令词并打开对应界面，从不发给模型；回车、Tab、点击都可选择，Shift+回车不选择；Esc 关闭菜单；`/` 菜单没有匹配时显示「没有匹配的技能或命令。按 Esc 继续输入文字。」，此时回车不发送，Esc 后回车照常发送原文；粘贴或输入的 `/workflow 文字` 用发送按钮或回车也走同一条命令路径；命令在当前对话不可用（如新对话还没有回复时的 `/slide`）时不发送，在输入框下方显示「/slide 在这里不可用，未发送任何内容。」。`ChatWorkspace` 计算最新回复并传入 `onOpenSlides`，`App.tsx` 把 `onOpenWorkflows` 放进主对话与侧聊共用的 `commonChat`。i18n：新增 `composer.mentionGroup.commands`、`composer.slashHeader`、`composer.slashEmpty`、`composer.commandSlides`、`composer.commandWorkflow`、`composer.commandUnavailable`，`chat.placeholder` 写明 `/`，三语，快照同步。没有迁移，没有新命令。

测试：`tests/creao-composer-commands.test.mjs` 三条 `[CREAO-03]`。真实构建的 `skillHelpers` 断言行首 `/` 的位置与只删除该词、路径/网址/行内斜杠/邮箱不触发、`@` 照旧，按 ID、标签、标题与系统提示匹配（原有的翻译名一项随种子技能译名在 [CREAO-INT-01](#creao-int-01) 删除），`filterSkills` 按 ID 找到技能；真实构建的 `composerCommands` 断言行首命令（含缩进、大小写）被找到并得到剩余草稿，`/workflow/notes`、行内 `/slide`、`/slides` 不算命令，缺少界面的命令能找到但不能运行。隔离的无头 Chromium 加载真实 `Composer` 与真实样式表，用真实按键与文字输入：`/` 列出两条命令与全部技能；按标签找到技能，回车后只删掉输入的词并应用技能；按 ID 找到并用 Tab 选择；`/sli` 回车打开幻灯片、草稿保留前一行、未发送；`/workflow 文字` 点发送打开工作流、草稿留下文字；无匹配时显示空状态、回车不发送，Esc 后回车发送原文；`/tmp/project` 不弹菜单、回车发送；没有这两个界面的输入框只列技能，输入 `/slide` 回车不发送并显示不可用说明；`@Release` 回车照旧插入 `@local-123 `。改动前前两条与 Chromium 条失败（函数不存在、菜单不出现）。

验收：浏览器形态（真实 `server` 进程、临时数据目录与 SQLite、本机协议测试网关，界面中文，1440px）手动走过：经 `save_skill` 保存一个自定义技能「Release brief」（标签 handoff）；新对话输入 `/` 出现「技能与命令」菜单，只有 `/workflow`（还没有回复，没有 `/slide`）与全部技能；`/hand` 找到该技能，方向键加回车后输入框清空、技能徽标显示「Release brief」；发送后收到网关回复，输入「Notes first」换行 `/sl` 回车，右侧打开幻灯片编辑器，大纲是该回复，输入框保留「Notes first」；再输入 `/workflow ship it` 点发送，打开「任务」抽屉的「工作流」标签，草稿变为「Notes first\nship it」，没有新消息；新对话输入 `/zzz` 显示空状态、回车不发送，Esc 后改成 `/slide` 回车，显示「/slide 在这里不可用，未发送任何内容。」且没有消息；控制台无错误。成功、失败（不可用）、取消（Esc）、空状态都看过。桌面（Tauri）形态未测；真实网关 `ai.noexp.net` 未测（本改动不涉及网关请求）；远端 SSH 不涉及。首页时 `@` 与 `/` 菜单在输入框上方、顶部有一段超出视口（菜单可滚动），这是首页布局下 `@` 菜单已有的表现，本次未改。

**后续（评审）：** 上一版把 Esc 的拦截条件放宽成「有触发词」，`@` 没有匹配时菜单并不显示，Esc 却被吞掉并 `stopPropagation`，`src/app/useGlobalShortcuts.ts` 的窗口快捷键收不到，第一次 Esc 关不掉抽屉、紧凑分栏或紧凑侧栏；输入框的 `aria-controls` 也指向不在页面里的列表框。改为 `Composer` 里一个 `menuShown`（`/` 触发，或有匹配项），菜单渲染、Esc 拦截与 `aria-controls` 共用它。测试：Chromium 条加一个窗口 `keydown` 监听，输入 `ask @bob`（无匹配）时断言没有列表框、没有 `aria-controls`、Esc 到达窗口；`/` 菜单显示时 Esc 关闭菜单且不到达窗口。改动前该条在 `aria-controls` 断言处失败。

**后续（评审，文档）：** README 与 CHANGELOG 写的是「命令从不发给模型」，代码里 `submitDraft` 只用 `findDraftCommand` 查光标所在行：输入 `/workflow`、Shift+回车、`ship it`，光标停在第二行时回车或点发送，会把「/workflow\nship it」当普通消息发出。选择收窄文档而不改行为（在任意行找命令会把多行草稿里另一行的 `/word` 也当命令执行，且与菜单只看光标所在行的规则不一致）：README、CHANGELOG 与 `composerCommands.ts` 的注释改为「光标所在行行首的命令不发给模型，其他行的 `/词` 按普通文字发送」。只改文档与注释，没有代码行为变化，没有新测试。

<a id="creao-02"></a>
### CREAO-02（来源 codex/creao-home-visual 75733543）：从输入框的「+」添加本机文件与工作区文本文件

来源分支的做法按今天的结构重做，不照搬：来源新增的 `list_workspace_directory`、`read_workspace_text_file` 两条命令与今天「文件」工具已有的 `list_workspace_entries`、`read_workspace_file` 重复（同一个 `WorkspaceDirectory`，同样隐藏 `.env` 等受保护路径、拒绝越出文件夹的路径），不移植，工作区选择器直接用这两条命令；没有新命令，没有迁移。来源「+」菜单里的「浏览器」「终端」「幻灯片」「工作流」入口不移植：工具区每个工具只有一个入口（UI-04 / ADR-010 / D7），幻灯片与工作流已由 `/slide`、`/workflow`（CREAO-03）提供。来源的 Claude 协议路径今天已不存在，只有 Responses 一条。

问题：普通文件附件只把文件名与大小发给模型（`format_attachment_index` 只列「- file: 名称 (类型, 大小)」），模型读不到用户附上的内容；输入框也不能从对话绑定的文件夹选文件。

改动：
- 公共层 `crates/kernel/src/text.rs`：`Attachment::text_content` 只从已存储的 `data:` URL 解码（从不打开文件系统路径），不超过 32 KiB、合法 UTF-8、除制表与换行外没有控制字符才算文本；`validate_message_attachments` 限制每条消息最多 10 个附件，且每个文件附件必须是这样的文本；`estimate_message_tokens` 计入附件正文。
- `crates/core/src/prompt/compiler.rs` 的 `format_attachment_index` 把文本附件的标签与正文包在 `<untrusted_attachment>` 里，主对话历史、侧聊引用与排队消息三处共用它；旧的路径型文件附件仍只列名称。`crates/core/src/run/memory_recall.rs` 把附件正文计入 `remember` 的不可信来源。
- 发送（`prepare_send_message_with_run_id`）与排队（`store` 的 `enqueue_message`）都调用 `validate_message_attachments`，不合格的附件被拒绝并说明原因。
- 前端 `src/features/chat/attachments.ts`：`readFileAsAttachment` 改为读字节自行生成 data URL，非图片文件先做同样的文本检查，失败时给出翻译后的原因；新增 `workspaceFileAttachment`（二进制或被截断的文件拒绝，附件名为文件夹内的相对路径）。`Composer` 只保留一条添加路径 `attachItems`（数量、单文件与总大小限制都在 `processAttachmentFiles`），本机文件、拖放、粘贴与工作区文件都经过它。
- 新文件 `src/features/chat/ComposerActions.tsx`：「+」打开菜单「本机文件 / 工作区文件」；工作区选择器浏览文件夹、勾选多个文件（超过 32 KiB 的不可选）或输入相对路径，读取失败与非文本的文件留在已选列表里并显示原因，其余添加到输入框；没有绑定文件夹时说明原因；Esc 在焦点任何位置都关闭。`ChatWorkspace` 把对话的工作树或文件夹传入。
- i18n 三语新增 `composer.files.*` 13 个键，`composer.attachTooltip`、`composer.dropFiles` 改为「文本文件」，快照同步；原先写死的英文 `aria-label`（关闭附件错误、移除附件）改用已有键。

测试：`crates/kernel/src/text.rs` 三条 `creao_02_*`（文本解码与拒绝二进制、超长、路径、非 base64；数量与文件附件校验；估算计入正文）。`creao_02_attached_text_files_reach_the_model_as_untrusted_user_content`（`crates/core/src/run/protocol_helpers.rs`）经 `response_input` 断言正文进入 `<untrusted_attachment>`、路径型附件只列名称，修复前失败。`memory_recall.rs` 的 `creao_02_attached_text_counts_as_an_untrusted_source_for_remember` 修复前失败。`tests/creao-composer-files-real.test.mjs` 两条 `[CREAO-02]`，对真实 `server` 进程（临时数据目录、真实 SQLite、真实 Git 文件夹）与本机 Responses 协议测试网关运行：一条在 Node 里用真实 `attachments.ts` 把服务端读到的工作区文件与本机文件转为附件，网关收到两段 `<untrusted_attachment>` 与文件正文，`.env` 读不到，二进制与超长文件被拒，路径型附件发送与排队都被拒，11 个附件被拒；另一条构建真实应用，在隔离的无头 Chromium 里经「+」走完：未绑定对话的说明、Esc 关闭、进入 `src` 勾选、输入一个不存在和一个存在的路径、不存在的路径报错并留下、删掉后按 Esc 关闭（焦点已不在选择器里）、本机文件输入里一个二进制文件被拒一个文本文件添加，回车发送后网关收到三个文件的正文。撤回后端三处改动时两条都在网关正文断言处失败；撤回窗口级 Esc 时 Chromium 条在「Escape closes the picker」处失败。

验收：浏览器形态（真实 `server` 进程、临时数据目录、本机 Responses 协议测试网关，界面中文，800×600 视口）手动走过：绑定 Git 文件夹的对话里「+ → 工作区文件」列出 `src`、`data.bin`、`large.txt`（标「超过 32 KiB」不可选）、`notes.md`，不列 `.env`；勾选 `data.bin`、`notes.md`，进入 `src` 勾选 `input.rs`，添加后 `data.bin` 留下并提示只能添加图片和 UTF-8 文本，另外两个出现在输入框；发送后网关收到两段 `<untrusted_attachment>` 与正文；输入不存在的 `missing.txt` 添加，显示读取失败，删掉后 Esc 关闭并把焦点还给「+」（手动走查时发现删掉最后一项后 Esc 不起作用，已改为窗口级监听并加入上面的测试）；未绑定对话显示「这个对话还没有工作区」。本机文件选择需要系统文件对话框，浏览器面板里没有手动走，由上面的 Chromium 测试经真实文件输入覆盖。读取失败的原因显示服务端的英文摘要。桌面（Tauri）形态、真实 `ai.noexp.net` 网关与远端 SSH 未测：本次没有启动桌面应用，也没有读取已保存的网关凭据；本功能不涉及 SSH。

**复审修复（CREAO-02 后续）：附件正文让整次运行变为不可信。** 问题：`init_run_untrusted_state` 只按当前用户节点的 `content` 判断 `current_turn_is_untrusted`，而 `<untrusted_attachment>` 是编译时由 `format_attachment_index` 加上的，不在 `content` 里，所以直接发送带文本附件的消息时运行不被标记，`remember` 只在要保存的文字与附件正文重叠时才询问，转述附件里注入的指令可以不经确认被保存；同一附件经排队发送时（`queue_dispatcher.rs` 对已含 `<untrusted_attachment>` 的文字判断）却会标记，两条路径不一致；侧聊引用节点只把 `content` 计入来源，没有计入 `compile_side_reference` 已内联的附件正文。改动（`crates/core/src/run/memory_recall.rs`）：新增 `is_untrusted_user_message`（内容是系统注入或含 `<untrusted_*>`，或附件带文本），当前轮判断与 F4a 自动提炼都用它；历史中（未静音）或侧聊引用中任何节点带附件文本即标记本次运行，因为这些附件都会编译进本次上下文；侧聊引用按 `compile_side_reference` 同样的过滤把附件正文计入来源。测试：`creao_02_a_turn_carrying_attached_text_taints_the_run`（普通轮不标记；带附件的当前轮标记且来源为附件正文；附件在更早一轮时仍标记）、`creao_02_side_reference_attachment_text_is_a_source_and_taints_the_run`、`creao_02_attached_text_keeps_a_turn_out_of_auto_distillation`，三条修复前均失败，都用真实 SQLite 存储调用 `init_run_untrusted_state`。验收：本次只改运行时的不可信判定，没有界面变化；真实应用、`ai.noexp.net` 网关与远端 SSH 未测：本次没有启动应用，也没有读取已保存的网关凭据。

<a id="creao-09"></a>
### CREAO-09（来源 codex/creao-home-visual c3d8c712）：用本机语音引擎为回复配音

来源分支的做法按今天的结构重做，不照搬：来源在 `dispatch_workspace.rs` 加命令分支、在桌面壳加两个 Tauri 命令，今天改为命令注册表的新领域文件 `crates/app/src/command_registry/studio.rs`（`check_narration_engine`、`render_narration`），桌面与 HTTP 两壳都经唯一入口分发，`CommandResultMap.ts` 重新生成。来源在「+」菜单加「本地配音」入口并打开一个不属于任何消息的空白配音页；今天 Preview 只列出消息里的内容（CREAO-05 的回复幻灯片同理），工具区每个工具只有一个入口（UI-04 / ADR-010 / D7），所以改为与幻灯片一致：回复上的「为这条回复配音」与输入框命令 `/narrate`（CREAO-03 命令表）打开同一个由回复生成的配音页。来源的引擎路径写死、直接用 `tokio::process` 启动，今天改为经 `binary_lookup`（新环境变量 `NOEXP_SPEECH_BIN` 登记在 `kernel::env`）解析、经 `drivers::process` 启动。来源的 Windows PowerShell System.Speech 路径没有移植：本机无法运行或验证，Windows 明确报告不支持（`SPK-003`）。没有迁移。

问题：来源只检查 WAV 文件头。实测在受限环境（如沙箱）里 `say` 退出码为 0、写出的 WAV 只有文件头而 `data` 块长度为 0，按来源的检查会把一段无声文件当作成功交给用户。

改动：
- `crates/drivers/src/narration.rs`：`speech_engine` 解析引擎（macOS `/usr/bin/say`；Linux `espeak-ng`、`espeak`；`NOEXP_SPEECH_BIN` 覆盖；其他平台 `SPK-003`）；`render_wav` 先校验文稿（去首尾空白后非空、不超过 1200 个字符、无 NUL、无 `[[`/`]]`，`SPK-004`），同一时间只允许一次生成（第二次 `SPK-005`，不排队），文稿经 stdin 交给引擎，WAV 写进用后即删的私有临时目录，60 秒超时由 `drivers::process` 连同进程树终止；引擎失败退出带上它的 stderr（`SPK-006`），没有 WAV、不是 16 位 PCM、`data` 块为空或全无可听样本时报 `SPK-007`，超过 12 MiB 报 `SPK-008`。`tempfile` 从 drivers 的测试依赖移到正式依赖。
- `crates/app/src/dispatch_narration.rs`：`check_narration_engine` 返回 `NarrationEngine { name, maxChars }`，`render_narration` 返回 base64 的 WAV；两者失败都记 `warn` 日志并把错误原样返回。
- 两壳的 CSP 加 `media-src 'self' blob:`，否则 `<audio>` 不能播放生成的 blob。
- 前端：`src/core/transport/studioCommands.ts`；`src/features/preview/narration.ts`（`narrationScript` 去掉代码块、图片、表格分隔线、HTML 标签与 Markdown 符号，链接只留文字，`[[`/`]]` 变成单括号；`narrationLength` 与后端一样按码位计数；`wavFromBase64`）；`src/features/preview/NarrationPane.tsx`（文稿、引擎名与字数、空/超长说明、生成、播放、下载 WAV；找不到引擎时显示原因并禁用生成；开始新的生成时清掉旧音频，免得失败后旧音频像是新文稿的）；`LiveStudioPane` 对 `narration` 显示配音页并隐藏网页专用的工具栏；`delegateEvidence.ts` 新增 `replyNarrationArtifact`（`wholeReply`，与回复幻灯片一样由 `usePreviewSelection` 固定）；`ChatMessageItem` 的回复操作加「为这条回复配音」；`composerCommands.ts` 加 `/narrate`，`ChatWorkspace` 用最新回复构造它。`SPK-*` 错误的界面摘要为 `error.spk.*`。
- i18n 三语新增 `narration` 命名空间 13 个键、`composer.commandNarrate`、`error.spk.summary/next`，快照与目录测试注释同步。

测试：`crates/drivers/tests/creao_09_narration.rs` 三条（文稿拒绝规则；macOS 上真实 `say` 生成可听的 PCM，并发的第二次生成被拒、之后可再生成；`NOEXP_SPEECH_BIN` 指向不存在的文件时解析与生成都报 `SPK-001`），模块不存在时编译失败。`tests/creao-narration-real.test.mjs` 三条 `[CREAO-09]`：Node 里运行真实 `narration.ts`；对真实 `server` 进程（临时数据目录）调用两条命令，真实引擎生成可听的 WAV，空、空白、1201 字与 `[[` 文稿被拒（`SPK-004`），另起一个 `NOEXP_SPEECH_BIN` 指向不存在路径的 `server`，两条命令都报 `SPK-001`；构建真实应用，在隔离的无头 Chromium 里从本机 Responses 协议测试网关的真实回复点「Narrate this reply」，文稿为去掉代码块与符号的文本，空文稿与超长文稿被拒并说明，生成后播放器载入时长大于 0.5 秒的音频，下载的 WAV 有可听样本，含 `[[` 的文稿报错且旧音频被清掉。没有本机引擎的平台上，命令测试改为断言报告的原因，界面测试跳过并说明缺少引擎。

验收：浏览器形态（真实 `server` 进程、临时数据目录、本机 Responses 协议测试网关，界面中文，800×600 视口）手动走过：回复上点「为这条回复配音」，Preview 打开配音页，文稿为「发布说明 / 这次发布定在周五，详见计划。/ 先检查 build / 再通知团队」，代码块未进入文稿，显示「本机的语音引擎（say）」与「37 / 1200 字」；「生成音频」后出现 7.2 秒的播放器与「下载 WAV」；输入框输入 `/narr` 菜单列出 `/narrate`，回车打开同一配音页，输入框清空、没有发送；空文稿显示「文稿为空」并禁用生成；1201 字显示「1201 / 1200 字」与「请把文稿缩短到 1200 字以内」并禁用；含 `[[rate 500]]` 的文稿显示「无法在本机生成配音。原因：…」（控制台唯一的错误是这次预期的 400）；生成长文稿途中关闭右侧工作区，再从回复打开配音页重新生成，正常得到音频（上一次生成结束后槽位已释放）；用 `NOEXP_SPEECH_BIN=/nonexistent/say` 启动的服务端上，配音页显示「本机没有可用于生成配音的语音引擎」与原因，生成按钮禁用。失败原因显示服务端的英文说明（与 CREAO-02 相同）。桌面（Tauri）形态、Linux eSpeak 与 Windows 未测：本次没有启动桌面应用，本机是 macOS；真实 `ai.noexp.net` 网关与远端 SSH 未测：本次没有读取已保存的网关凭据，本功能不经过网关也不涉及 SSH。

<a id="creao-07"></a>
### CREAO-07（来源 codex/creao-home-visual b884daea）：在「文件」工具里把文件加入对话，并从本机复制文本文件

来源分支的做法按今天的结构重做，不照搬：来源在右侧工作区另做了一个「文件」标签（`WorkspaceFiles.tsx`、`WorkspaceFileEditor.tsx`，复用加号菜单的目录选择器），并新增 `create_workspace_entry` 命令（新建文件夹、带初始内容的文本文件，不覆盖已有名称，屏蔽 `.git`）。今天工具区已经有唯一的「文件」工具（`src/features/files/FilesPane.tsx`，UI-04 / ADR-010 / D7 每个工具一个入口），它已能浏览、预览与编辑、新建文件与文件夹（`mutate_workspace_entry` 的 `create_file`/`create_dir` 用 `create_new`，已有名称报错）、重命名、删除，`protected` 已屏蔽 `.git`、`.worktrees` 与敏感文件；`write_workspace_file` 不带 `expected_revision` 时只在名称空闲时发布完整文件（否则 `WKS-032`），并持有与代理文件工具相同的写锁、受权限模式约束。所以来源的第二个文件标签和新命令都不移植，后端不改、没有迁移、绑定不变。来源里今天缺的只有两件：把文件作为附件加入主草稿，和把本机文本文件复制进显示的文件夹。

改动：
- `src/features/chat/attachments.ts` 新增 `readWorkspaceAttachment`：附加时重新读取文件并经 `workspaceFileAttachment` 做文本检查；加号菜单的工作区选择器（`ComposerActions.tsx`）改用它，两处读的都是磁盘上的当前内容。
- `src/app/useWorkspaceActions.ts` 新增 `handleAttachWorkspaceFile`：经输入框同一个 `processAttachmentFiles`（数量、大小、文本检查）把文件加入该对话草稿的附件，返回未加入的原因；`App.tsx` → `SplitWorkspace` → `FilesPane.onAttach` 接线，功能模块之间不互相引用。
- `FilesPane`：打开的文件旁新增「作为附件加入对话」（只在当前文件视图、非远端、文件已保存且不是二进制或截断时可用），成功提示文件名，失败逐条说明（例如超过 32 KiB）；工具栏新增「从本机复制文本文件到这里」，目标是选中的文件夹或选中文件所在的文件夹（没有选中时为顶层），完成后刷新并展开目标文件夹。
- 新文件 `src/features/files/copyLocalFiles.ts`：`copyLocalTextFiles` 逐个读取本机文件，超过 5 MiB、含 NUL 或不是 UTF-8 的不读或拒绝，其余经 `write_workspace_file`（不带版本）创建；名称冲突、`.git` 与受保护文件由后端拒绝，逐个文件说明原因并记日志，原文件不变。
- i18n 三语新增 `files.attach/attachHint/attached/copyHere/copyDoneOne/copyDoneOther/copyNotText/copyFailed`，快照与目录测试注释同步。

测试：`tests/creao-workspace-files-real.test.mjs` 两条 `[CREAO-07]`，改动前失败（模块不存在）。第一条对真实 `server` 进程（临时数据目录、真实 SQLite、真实 Git 文件夹）运行真实模块：复制到 `src` 只写入 UTF-8 文件，非 UTF-8 与含 NUL 的被拒且不落盘；复制到已有的 `notes.md` 报冲突、原内容不变；写入 `.git` 与 `.env` 被拒；`readWorkspaceAttachment` 读到磁盘上改过的内容，超过 32 KiB 与不存在的文件被拒。第二条构建真实应用，在隔离的无头 Chromium 里对真实服务端与本机 Responses 协议测试网关：在「文件」工具打开 `notes.md` 点「Attach to chat」，输入框出现附件且文字不变；`large.txt` 被拒并说明；选中 `src` 后经真实文件输入复制文本与二进制文件，文本文件出现在树里与磁盘上，二进制被拒；在顶层复制同名 `notes.md` 报冲突、原文件不变；发送后网关收到 `notes.md` 的正文。

验收：浏览器形态（真实 `server` 进程、临时数据目录、真实 Git 文件夹、本机 Responses 协议测试网关，界面中文，1440×900）手动走过：「文件」工具打开 `notes.md`，点「作为附件加入对话」，输入框出现 notes.md 附件，工具里显示「已把 notes.md 作为附件加入对话草稿。」；`large.txt`（40000 字节）显示「large.txt 未添加：只能添加图片和不超过 32 KiB 的 UTF-8 文本文件。」；选中 `large.txt` 时复制 `plan.txt` 与 `blob.bin`，显示「已复制 1 个文件到 repo。」与「blob.bin 未复制：只能复制不超过 5 MiB 的 UTF-8 文本文件。」，工作区栏变为「1 处变更」；再复制同名 `notes.md` 与 `plan.txt` 均显示「…未复制：文件已被修改，或目标名称已存在。」，磁盘内容未变；选中 `src` 后复制中文内容的 `plan.txt`，显示「已复制 1 个文件到 src。」并展开 src；发送「总结附件」后网关收到 `<untrusted_attachment>` 包着的 `notes.md` 正文；切到「最近提交」后加入按钮消失、复制按钮禁用。控制台只有两次预期的冲突 400。本机文件选择框无法在浏览器面板里操作，手动验收用页面内构造的文件触发同一个文件输入，真实系统文件框由 Chromium 测试的 `DOM.setFileInputFiles` 覆盖。桌面（Tauri）形态未测：本次没有启动桌面应用；真实 `ai.noexp.net` 网关与远端 SSH 未测：本次没有读取已保存的网关凭据，远端文件夹在「文件」工具里只读、两个新按钮不显示。

<a id="creao-06"></a>
### CREAO-06（来源 codex/creao-home-visual 8496149b）：在输入框的 @ 菜单里提及已启用的本地 MCP 工具

来源的做法按今天的结构重做，不照搬：来源把 `ListedPlugin` 放进 kernel 的 `types.rs`，改了桌面壳的 `bridge.rs` 和 `ipc.listPlugins`，并在已删除的 `ComposerChoiceList` 上加 MCP 项。今天命令只有一张注册表、桌面只有一个 `invoke_command` 入口，`@` 与 `/` 共用 `AtMentionMenu`（CREAO-03），kernel 的 `types.rs` 已接近 1,500 行上限，所以新类型放在 app 层（与 `NarrationEngine` 同样做法），绑定重新生成，没有新命令、没有迁移。工具名不在前端拼：来源和今天一样从 `PluginToolSnapshot` 取，即下一次运行发给模型的同一个名字（`format_plugin_tool_name`）。

改动：
- `crates/app/src/dispatch_plugins.rs`：`list_plugins` 返回 `ListedPlugin`（扁平化的 `PluginRecord` 加 `enabledTools: EnabledPluginTool[]`，每项是清单里的 `toolName` 与模型调用的 `modelName`）。`enabledTools` 由 `PluginToolSnapshot::from_records` 计算，只有「已启用」的插件有；完整性校验判为被篡改或因故障停用的插件在同一次列表里已改状态，因此不会列出。存储格式与审批记录不变。`list_plugins` 的注册表行不变，`CommandResultMap.ts`、`ListedPlugin.ts`、`EnabledPluginTool.ts` 重新生成；`ipc.listPlugins` 返回 `ListedPlugin[]`，「MCP 插件」抽屉照常使用其中的记录字段。
- 新文件 `src/features/chat/mcpMentions.ts`：`mcpMentionTools` 把列表转成可提及的工具（模型名、工具名、插件名、插件自带的描述，只作文本显示）；`useMcpMentionTools` 在 @ 菜单每次打开时读一次插件列表（期间启用或停用的插件下次打开即反映），菜单关闭时丢弃仍在路上的应答，失败用 `logWarn` 记日志并保留原始错误。
- `Composer.tsx`：@ 菜单的「工具」组在 ego lite 之后列出已启用的 MCP 工具（图标为插头，徽标「MCP 工具」，副标题为插件名与描述），查询按名称、插件名与描述过滤；选择后把 `@查询` 换成模型名并补一个空格（后面已有空白时不再加），光标停在其后，不改变技能、角色或浏览器状态。菜单底部显示状态：读取中「正在读取 MCP 工具…」，失败「无法读取 MCP 工具：<原因>」与「重试」，没有已启用的工具时「没有已启用的 MCP 工具。可在 MCP 插件中启用。」。读取中或失败时，即使 @ 查询没有匹配项菜单也保持显示，回车不发送，Esc 关闭；列表已读到后，没有匹配的 @ 仍不显示菜单（CREAO-03 的约定）。输入框失去焦点时关闭菜单（来源同样加了 `onBlur`）：手动验收发现菜单会停在「MCP 插件」抽屉上方并显示打开时的旧状态。
- `AtMentionMenu.tsx`：新增 `mcp` 种类与 `insertText`；列表框外包一层定位容器，状态行（`role="status"`）放在列表框之外，重试按钮不打断输入框焦点。
- i18n 三语新增 `composer.mentionKind.mcp`、`composer.mcpLoading/mcpEmpty/mcpError`，重试沿用 `common.retry`；快照与目录测试注释同步。
- 未移植：来源改 `composer.mentionHeader` 文案与 `composer.mentionEmpty`（今天 @ 无匹配时不显示菜单）；来源在 `kernel` 里放类型。

测试：`crates/server/tests/dual_shell_parity.rs` 在两种壳里对真实的 Node MCP 演示插件（`examples/mcp-demo-plugin/server.mjs`）断言：启动后等待第二步审批时 `enabledTools` 为空，启用后为 `echo_text`/`sum_numbers` 及其 `plugin__parity-demo-mcp__…` 模型名，停用后为空；改动前因缺少 `enabledTools` 失败。`crates/app/tests/card5_plugins_e2e.rs` 随返回类型改为读取 `record`。`tests/creao-mcp-mentions-real.test.mjs` 两条 `[CREAO-06]`，改动前失败（模块不存在）：第一条对真实 `server` 进程（临时数据目录、真实 SQLite）与真实插件进程运行真实 `mcpMentions.ts`，只有启用后的工具以模型名列出并带描述；第二条构建真实应用，在隔离的无头 Chromium 里对真实服务端与本机 Responses 协议测试网关：插件列表请求在 Chromium 网络层被暂停时菜单显示「Loading MCP tools…」，放行后 `@echo` 只列出 echo 工具，回车写入 `plugin__creao06-demo__echo_text `，发送后网关收到的工具列表含同名工具、用户文本以它开头；列表请求被网络层拒绝时显示失败与原因，点「Retry」后从真实服务端列出；停用插件后显示没有已启用的工具、其他 @ 项仍在；输入框失焦关闭菜单、回到 @ 再打开；读到列表后无匹配的 @ 不显示菜单。`tests/creao-composer-commands.test.mjs` 的无服务端页面现在显示 MCP 列表读取失败，相应断言改为：失败可见，Esc 在输入框内关闭它。

验收：浏览器形态（真实 `server` 进程、临时数据目录、真实 MCP 演示插件进程、本机 Responses 协议测试网关，界面中文，1440×900）手动走过：插件只登记未启用时输入 `@`，菜单底部显示「没有已启用的 MCP 工具。可在 MCP 插件中启用。」；在「MCP 插件」抽屉里两步启用（抽屉列出 `plugin__demo-mcp__echo_text` 与 `plugin__demo-mcp__sum_numbers`）；此时发现旧菜单停在抽屉上方并显示旧状态，加入失焦关闭后修复。重启后输入 `@sum`，菜单只列出 `plugin__demo-mcp__sum_numbers`（「Demo MCP · Adds two finite numbers…」，徽标「MCP 工具」），鼠标选择后草稿为 `plugin__demo-mcp__sum_numbers `、光标在末尾；补写 `add 2 and 3` 发送，网关回复列出本次提供的 `plugin__demo-mcp__echo_text, plugin__demo-mcp__sum_numbers` 与收到的文本；输入 `@ec` 后 Esc，菜单关闭、草稿保留；停掉服务端后点回输入框，菜单底部显示「无法读取 MCP 工具：本次操作未能完成。」与「重试」，控制台有 `mcp_mention_tools_failed` 警告（其余错误是服务端停止后的连接拒绝）。桌面（Tauri）形态未测：本次没有启动桌面应用，两种壳的命令结果由 `dual_shell_parity` 覆盖；真实 `ai.noexp.net` 网关与远端 SSH 未测：本次没有读取已保存的网关凭据，本功能只改草稿文字与本机插件列表，不涉及 SSH。

<a id="creao-08"></a>
### CREAO-08（来源 codex/creao-home-visual 0ae21146，接线 2aa2cb1c）：Preview 里的本地视频工作室

来源的做法按今天的结构重做，不照搬：来源把工作室挂在输入框「+」菜单里（今天 D7/UI-04 每个工具只有一个入口），用 `openLocalStudio` 打开一个不属于任何消息的 `video-draft-<会话>` 预览项（今天 Preview 只列消息里的内容），文案写在已拆掉的 `en.ts`/`zh-CN.ts`/`zh-TW.ts`，画布背景与缩略图写死 `#151618`。今天的入口是 CREAO-03 的斜杠命令 `/video`；预览项带新的 `localTool` 标记，由 `usePreviewSelection` 像外置产物一样按会话固定；颜色与文字走 ADR-019 的令牌。没有 Rust 改动、没有新命令、没有迁移，编码由浏览器（桌面为系统 WebView）的 MediaRecorder 完成，不调用 FFmpeg。

改动：
- 新文件 `src/features/preview/localVideo.ts`：`createTimeline`（每张图按时长排在时间线上，时长必须为正数，空序列拒绝）；`videoMimeType`（按 MP4 H.264、WebM VP9、VP8 顺序选本窗口能录的格式，都不能录时为 null）；`drawVideoFrame`（按比例放进 1280 × 720 画布，留边用 `slides.ts` 新导出的 `inkBackground`，即 Paper & Ink 深色背景，保证导出的视频在哪里打开都一样）；`playFrames`（预览与录制共用同一条时间线；停止时以 AbortError 结束且不产出文件；页面隐藏，或录制中画布超过 250 ms 没有新帧时以 `PageHiddenError` 拒绝，而不是交出时长不对的视频）；`videoStudioArtifact`（会话的工作室预览项，不带 `messageId`）。
- 新文件 `src/features/preview/LocalVideoStudio.tsx`：添加本机 PNG/JPEG/WebP/AVIF/BMP 图片（类型不符或解码失败的逐个列出并 `logWarn`），选择、前移、后移、移除，按图设时长（至少 0.1 秒，不合格时提示并禁用播放与导出），显示总时长与尺寸，播放预览，导出与停止，导出完成后「下载 <文件名>」（`triggerBlobDownload`，文件名取第一张图）。任何编辑都会丢弃旧的导出。窗口不能录制视频时说明原因并禁用导出，预览仍可用。
- `LiveStudioPane.tsx`：`video` 预览项显示工作室，隐藏只适用于网页的工具栏按钮；工作室打开过一次后保持挂载（切到其他预览项时隐藏），回来时序列还在。序列只在本窗口内存里，刷新或关闭后不保留。
- `src/core/artifacts.ts` 新增 `localTool`；`usePreviewSelection.ts` 把它固定在会话的预览选择里。
- `composerCommands.ts`/`Composer.tsx`/`ChatWorkspace.tsx`：`/video` 打开当前会话的工作室；还没有会话（新对话尚未发送）时命令列为不可用，按 CREAO-03 的约定提示而不发送。
- i18n 新增 `video` 命名空间 22 个键与 `composer.commandVideo`，三种语言；快照与目录测试注释同步。
- 未移植：来源的「+」菜单入口与 `onOpenMedia`、不属于任何消息的草稿预览项、写死的颜色；U-20 的内容一律不移植。

测试：`tests/creao-video.test.mjs` 两条 `[CREAO-08]`，改动前失败（模块不存在）。第一条在 Node 里运行真实的 `localVideo.ts` 与 `composerCommands.ts`：时间线边界、非法时长、工作室预览项的形状、`/video` 的查找与执行、无会话时不可用。第二条在隔离的无头 Chromium 里运行真实的 Preview 面板与工作室：FFmpeg 生成的两张真实 PNG 加一个坏图和一个文本文件经 `DOM.setFileInputFiles` 进入真实文件输入，坏文件被点名拒绝，画布中心为红图、两侧为 Ink 背景；时长 0 时提示并禁用导出；改时长、前移后总时长为 1.6 秒；切到幻灯片再切回序列仍在；导出中「停止」不产出文件；导出中主线程停顿 600 ms 时录制被拒绝；正常导出由浏览器下载到临时目录，ffprobe 读到 1280 × 720、末帧约 1.6 秒，FFmpeg 解码得到先蓝后红；移除图片后旧的下载按钮消失。没有 Chromium 或 FFmpeg 时该条跳过并写明原因。

验收：浏览器形态（真实 `server` 进程、临时数据目录、本机 Responses 协议测试网关，界面中文，1440×900）手动走过：在有回复的会话里输入 `/vid` 回车，Preview 打开「视频工作室」空状态，输入框清空、没有发送；浏览器面板无法打开系统文件选择器，因此在页面里用脚本把两张画布生成的 PNG 和一个坏 PNG 放进同一个文件输入，列表出现 red.png、blue.png，提示「无法读取这些图片：broken.png」，画布按比例留边；前移 blue、把 red 设为 0 时提示至少 0.1 秒并隐藏总时长，改为 1 后显示「3 秒 · 1280 × 720」；播放预览后「停止」显示已停止。首轮导出得到 `blue.mp4`（`video/mp4;codecs=avc1`，1280 × 720），但在页面里解码发现只有 2.16 秒且全是蓝色：浏览器面板处于隐藏状态时 `requestAnimationFrame` 约每秒一次而 `document.visibilityState` 仍为 visible，录制丢了红图。据此加入 250 ms 断帧检测与测试，重启后同一环境里导出改为提示「此窗口被隐藏或停止绘制……没有生成文件」，控制台无错误。正常可见窗口下的成片内容由上面的 Chromium 测试与 FFmpeg 解码验证。桌面（Tauri / WKWebView）形态未测：本次没有启动桌面应用，系统 WebView 的 MediaRecorder 支持未实测，不支持时界面会说明并禁用导出；真实 `ai.noexp.net` 网关与远端 SSH 未测：本功能不调用模型、不涉及 SSH。

**CREAO-08 复审修正（同一编号的后续提交）：** 复审发现上文「`/video` 打开当前会话的工作室」「按会话固定」与实现不符：工作室预览项的 id 是常量 `local-video-studio`，`LiveStudioPane` 不按会话区分、只挂一个 `<LocalVideoStudio />`，于是会话 A 的图片、时长、导出结果和正在进行的录制都会出现在会话 B 的 `/video` 里；在 A 开始的导出切到 B 后仍在隐藏处录制，「停止」够不着。修正：`LiveStudioPane` 记下打开过工作室的会话，每个会话挂一个以会话 ID 为 key 的 `LocalVideoStudio`，只显示当前预览项所属会话的那一个；`LocalVideoStudio` 新增 `active`（本会话的工作室正显示且 Preview 标签可见），变为 false 时中止正在进行的预览或导出，等同按「停止」，不留看不见、停不了的录制。`localVideo.ts` 的注释改为每个会话一个工作室。测试：`tests/creao-video.test.mjs` 第二条的测试页加入会话 conv-2 的工作室，查询只读可见的工作室；新增步骤：conv-1 载入序列后切到 conv-2 为空状态且没有 conv-1 的图片，切回序列仍在；conv-1 导出中切到 conv-2，conv-2 不在录制，切回 conv-1 显示「已停止」且没有下载；conv-1 导出完成后 conv-2 没有下载按钮，切回 conv-1 下载仍在。改动前该条在「另一会话的工作室为空」处失败，改动后通过。验收：这次修正只跑了上述无头 Chromium 测试，没有在真实运行的应用（浏览器或桌面形态）里手动走切换会话的流程，记为未测。

**CREAO-08 第二次复审修正（同一编号的后续提交）：** 复审发现三处问题。(1) 上一条修正与 768fb20e 的验收只跑了无头 Chromium 测试或只走了浏览器形态，真实应用里切换会话的流程与桌面形态都记为未测，而 AGENTS.md 只允许在缺网关凭据或 `NOEXP_ACCEPT_SSH_HOST` 时记未测。(2) 已删除会话的工作室永不释放：`SplitWorkspace` 只挂一个 `LiveStudioPane`，其内部的 `videoConversations` 只增不减，删除会话后 `usePreviewSelection` 的 `forget`/`reconcile` 去掉了固定选择，但该会话的 `LocalVideoStudio` 连同解码后的图片、object URL 与导出的 Blob 留到窗口关闭，且无法再到达。(3) 工作室被当作「版本」：工作室预览项没有 `messageId`，被追加在所有回复产物之后，版本选择器列出「vN · 视频工作室」；它总在最后，所以选中工作室时「有较新版本」永远不会提示后来回复的产物。
修正：`usePreviewSelection` 记下打开过工作室的会话（`studios`），`choose` 收到 `localTool` 时加入，`forget` 删除该会话、`reconcile` 只保留仍在列表里的会话；`App` → `SplitWorkspace` → `LiveStudioPane` 以 `videoConversations` 传下，`LiveStudioPane` 不再自建这份状态，被移出的会话其 `LocalVideoStudio` 卸载并按既有清理撤销 object URL、中止进行中的录制。`versions` 不再包含 `localTool` 预览项，选中的工作室由固定选择直接给出；`LiveStudioPane` 在显示工作室时只显示其标题，不显示版本选择器与「有较新版本」，若会话有回复产物则在工具栏给出「查看 vN」（复用 `studio.viewVersion`，N 为最新回复产物的序号），点击后回到该产物。无新增文案键、无 Rust 改动、无迁移。
测试：`tests/creao-video.test.mjs` 第二条的测试页改为由真实的 `usePreviewSelection` 与真实的 `useChatStore` 驱动 `LiveStudioPane`（conv-1 两条带 HTML 产物的回复，conv-2 无产物），以 `choose`/`forget`/`reconcile` 操作；新增步骤：选 v1 时版本选择器只有「v1 · First page」「v2 · Second page」并提示较新版本；工作室中没有版本选择器、没有「有较新版本」、有「View v2」；工作室打开时到达的新回复给出「View v3」，点击显示第三页；末尾 `forget('conv-2')` 后挂载的工作室从 2 个变为 1 个、conv-1 的序列仍在且其图片的 blob URL 仍可读取，`reconcile(['conv-2'])` 后为 0 个且该 blob URL 无法再读取。改动前该条在「工作室中不显示版本选择器」处失败，改动后通过。
验收（浏览器形态，已走）：真实 `server` 二进制（`test-gateway` 构建，临时数据目录），`bench/lib/gateway.mjs` 的本机 Responses 协议测试网关，每条回复带一个 HTML 产物。在 Claude 浏览器面板（1440×900，中文）里：会话甲发两条消息后 `/video` 打开工作室，标题栏为「视频工作室」+「查看 v2」、无版本选择器；用页面脚本把两张画布生成的 PNG 放进「添加图片」（浏览器面板打不开系统文件选择器）；点「查看 v2」回到 Page 3，选择器只有「v1 · Page 1」「v2 · Page 3」；再 `/video` 序列仍在；新建会话乙发消息后 `/video` 为空的工作室，此时挂着 2 个工作室；回到甲序列仍在。该面板当时处于隐藏状态，导出被 250 ms 断帧检测拒绝（提示「此窗口被隐藏或停止绘制……没有生成文件」），无法在这里观察「离开时停止录制」。因此用同一个运行中的服务器，在隔离的无头 Chromium 里以真实鼠标与键盘事件操作同一个应用界面（脚本只负责点击、输入和读取页面）：会话乙、会话甲经输入框真实发送并收到回复；甲 `/video`、经真实文件输入加入 red.png、blue.png；「查看 v2」后选择器为「v1 · Page 3」「v2 · Page 5」，选 v1 时出现「有较新版本」，回到工作室时不出现；导出开始（「正在本机实时编码」）后点侧栏的会话乙，乙 `/video` 为空、无状态，回到甲显示「已停止。没有生成文件，序列可以继续编辑。」且无下载；再次导出得到「下载 red.mp4」；在侧栏对乙点删除并确认，撤销窗口 5 秒后挂载的工作室从 2 个变为 1 个，甲的序列与图片仍可解码；再删除甲，工作室为 0 个，甲的图片 blob URL 无法再解码，页面无异常。
验收（桌面形态，未完成）：已用 `node clients/desktop.mjs build --debug --bundles app` 构建本工作树的 `noexp.app` 并以 `NOEXP_DATA_DIR`（临时目录）与 `NOEXP_SECRET_BACKEND=file` 启动，界面正常显示（未配置网关）；在开始操作时这一步被用户中断，桌面（Tauri / WKWebView）形态的 `/video`、MediaRecorder 支持与切换会话流程没有走完。这不是 AGENTS.md 允许的「缺凭据」情形，仍需补走：桌面形态的会话需要真实网关回复，网关凭据应来自应用已保存的配置。真实 `ai.noexp.net` 网关与远端 SSH：本功能不调用模型、不涉及 SSH。

<a id="creao-13"></a>
### CREAO-13（来源 codex/creao-home-visual 4f119b7b，整理 432f12b6）：SVG 作品导出 PNG，`/image` 请求 SVG 作品

来源的做法按今天的结构重做，不照搬：来源在输入框「+」菜单加「在对话里创建图片」入口（今天 D7/UI-04 每个工具只有一个入口，`+` 菜单只放附件），并把右栏打开作品、回填草稿收进 `useWorkspaceDock`（改名自 U-20 的 `useSideChatWorkspace`）。今天回填草稿已经只有一处（CREAO-05 的 `handleAppendToDraft`，经 `draftForPreviewOwner` 回到作品所属会话），打开预览项也只经 `ChatWorkspace` 与 `actions.handlePreviewArtifact`，所以 432f12b6 的整理在今天的结构里已经成立，不再搬；U-20 的内容一律不移植。

改动：
- 新文件 `src/features/preview/svgPng.ts`：`renderSvgPng` 用 `DOMParser` 解析 SVG（根元素必须是 SVG 命名空间的 `svg` 且没有解析错误，否则拒绝），尺寸取 `width`/`height`（纯数字或 px），缺一边按 viewBox 比例补，都没有时用 viewBox，再没有时用浏览器对无尺寸 SVG 的默认 300 × 150；长边超过 4096 像素时等比缩小。SVG 作为图片解码（脚本不运行，也不加载外部资源），画到透明画布上由浏览器编码 PNG。三种失败（无效 SVG、无法绘制、无法编码）各有译文，抛 `LocalizedError`。
- `LiveStudioPane.tsx`：`svg` 预览项的工具栏多一个「导出 PNG」按钮，文件名经 `buildExportFilename`，下载经 `triggerBlobDownload`；失败时 `logError("preview", "export_svg_png_failed")` 并在工具栏下方以 `role=alert` 显示「PNG 导出失败：原因」，换到别的预览项时清除，过期的失败不显示到别的作品上。原来手写的 HTML 下载改用 `triggerTextDownload` 与 `buildExportFilename`（同一件事只留一份；中文等 Unicode 标题不再被删成 `noexp-artifact`）。
- `composerCommands.ts`/`Composer.tsx`/`ChatWorkspace.tsx`：`/image` 命令，经 `actions.handleAppendToDraft` 把请求 SVG 插图的说明追加到本会话草稿末尾（已写的描述留在前面），不发送；用户自己改完再发给当前模型。回复里的 `svg` 代码块本来就是可预览的作品。
- i18n 新增 `studio.exportPng`/`exportPngFailed`/`pngInvalidSvg`/`pngDecodeFailed`/`pngEncodeFailed` 与 `composer.commandImage`/`imageDraftPrompt`，三种语言；快照与目录测试注释同步。
- 未移植：来源的「+」菜单入口与 `onOpenMedia("image")`、`openLocalStudio` 打开的不属于任何消息的草稿预览项、`useWorkspaceDock` 改名（属于 U-20 的侧聊）。

测试：`tests/creao-svg-png.test.mjs` 两条 `[CREAO-13]`，改动前都失败（`/image` 找不到；Preview 没有「Export PNG」）。第一条在 Node 里运行真实的 `composerCommands.ts`：`/image` 在光标行被找到、去掉命令后保留上一行、执行一次、没有接线时不可用。第二条在隔离的无头 Chromium 里运行真实的 `LiveStudioPane` 与真实样式表，用真实鼠标事件点「Export PNG」，浏览器把 PNG 下载到临时目录后读回再解码：320 × 180 的 SVG 得到 320 × 180、左半不透明红、右半透明；只有 viewBox 0 0 16000 8000 的 SVG 得到 4096 × 2048 的蓝图；无效 SVG 显示「PNG export failed … not a valid SVG document」，换到别的作品后错误清除；HTML 作品没有该按钮；页面无未捕获异常。

验收（浏览器形态，已走）：真实 `server` 二进制（`test-gateway` 构建，临时数据目录），`bench/lib/gateway.mjs` 的本机 Responses 协议测试网关，界面中文，1440×900。输入「一只黄昏下的狐狸」换行后输入 `/ima`，菜单列出「/image 请求一张 SVG 图片」，回车后草稿为描述加一段空行加说明，网关没有收到请求；发送后网关回复带 `svg` 代码块，Preview 打开「Fox at dusk」，点「导出 PNG」得到 `Fox-at-dusk.png`（为了不写进用户的下载目录，在页面里截下了下载用的 Blob 再解码：400 × 200，左边橙色、右边圆为深蓝，角落透明）；第二条回复是无效 SVG，点导出显示「PNG 导出失败：这个作品不是有效的 SVG 文档。」，没有下载，控制台有 `export_svg_png_failed` 日志；换回 v1 错误消失。空草稿里 `/image` 回车只得到说明。取消：导出没有取消控件。`renderSvgPng` 是异步的，先等 SVG 作为图片加载完，再等 `canvas.toBlob` 编码，这段时间里界面不提供取消；导出期间换到别的作品，失败提示不会显示到新作品上，但已开始的导出完成后仍会下载。
验收（桌面形态，未完成）：已用 `node clients/desktop.mjs build --debug --bundles app` 构建本工作树的 `noexp.app`。先以默认数据目录启动，要读应用已保存的网关配置：界面报「本地存储读写失败」（STO-001），没有进入对话。原因是该数据库已被另一条分支执行过 v044 `drop_balance_usd`（P1 预留号，`schema_migrations` 记录 2026-12-02T18:42），本分支（基于 95b214c1）的代码仍读 `balance_usd` 列；本分支没有待执行的迁移，没有改动该数据库。随后加 `--features app/test-gateway` 重建，以临时 `NOEXP_DATA_DIR`、`NOEXP_SECRET_BACKEND=file`、`NOEXP_TEST_MODE=1` 与 `bench/lib/gateway.mjs` 的本机测试网关启动，界面正常显示新对话；在输入框开始输入 `/image` 流程时，操作被用户中断，没有继续操作桌面应用。因此桌面（Tauri / WKWebView）形态的 `/image`、svg 回复、「导出 PNG」都没有走过；WKWebView 对含 `foreignObject` 的 SVG 会污染画布，这种情况下应走「无法编码」的失败路径，这一点也没有在桌面形态验证。仍需补走。桌面 CSP 的 `img-src` 已含 `blob:`（解码所需）。真实 ai.noexp.net 网关（未测）：缺的输入是一份本分支能打开的已保存网关配置。应用已保存的配置在上述 v044 数据库里，本分支打不开；不把密钥搬进别的数据目录。合入 v044 之后的 main 再跑，或者用户在本分支可读的数据目录里保存一次网关配置，才能补测。远端 SSH 与本功能无关。

<a id="creao-10"></a>
### CREAO-10（来源 codex/creao-home-visual 08681311）：定时任务的任务文件导入导出，立即运行时附加一次性内容

来源的做法按今天的结构重做，不照搬：来源改的是 kernel `events.rs` 的 `Command`、kernel `Store` trait 上新加的 `finish_schedule_job`（带一个没有默认实现的 trait 方法）、桌面 `bridge_goal.rs` 的单独 Tauri 命令和 `goalCommands.ts`；今天命令在 `crates/app/src/command.rs` 与 `command_registry/schedule.rs` 里声明一次，两种形态共用 `invoke_command`，`AppContext.store` 直接是 `SqliteStore`，所以新方法只放在 store crate 的 `schedules.rs`，不进 kernel。来源编辑器里的模型是自由输入框；今天模型目录由 App 持有（`ToolServices.catalog`），所以改为由 `TasksHubDrawer` 把已同步的模型传进来做下拉选择，feature 之间不互相引用。U-20 的内容一律不移植。

改动：
- 后端：`run_schedule_job_now` 多一个可选参数 `input`（`#[serde(default)]`，绑定经 `pnpm gen:bindings` 重新生成）。`execute_schedule_job` 把去掉首尾空白后非空的 `input` 接在本次运行的提示词后面（空一行），只进这一次发给模型的消息，不写回任务；定时触发传 `None`。
- 后端：运行结束时原来把开始时读到的整条任务写回（`save_schedule_job` 的 upsert），运行期间用户保存的改动（名称、提示词、周期、开关）会被覆盖。改为 `SqliteStore::finish_schedule_job`：只写运行状态（`last_run_at`、`last_status`、`run_count + 1`）；对话 ID 只在任务仍指向运行开始时的对话时更新；下次运行时间、一次性任务的自动停用只在开关与触发器都没变时才写；运行期间被删除的任务不会被写回来。启动失败的记录路径（SCHED-FAIL-01）用同一个函数。
- 前端 `scheduleLogic.ts`：`exportScheduleDefinition` 输出 `{format:"noexp.schedule", version:1, job}`，`job` 只有名称、提示词、技能、角色、模型、超时、触发器、标签（白名单），不含 ID、对话、开关、运行次数与历史。`importScheduleDefinition` 校验格式、版本、触发器、标签、超时，再走 `validateScheduleJob`，返回新 ID、暂停、不绑定对话、没有历史的草稿；不合法时抛出带原因的错误。`createBlankScheduleJob` 的 ID 改用 `crypto.randomUUID()`，同一毫秒内两次导入不会撞 ID（撞了会覆盖已有任务）。
- 前端 `SchedulesDrawer.tsx`：「导入任务文件」按钮与隐藏的文件输入；导入先在编辑器里预览（显示说明，预览期间开关不可打开），保存才创建，取消什么都不建；坏文件显示「这个文件不是可导入的任务文件：原因」并记 `logWarn("schedules","import_task_file_failed")`。每个任务的下载按钮导出任务文件（`triggerTextDownload` + `buildExportFilename`）。每个任务有「仅用于本次运行的补充内容」，点「立即运行」时随本次运行发送，运行完成后清空（失败时保留，便于重试）。编辑器新增「模型」下拉（对话当前的模型，或网关提供的模型）；技能、角色、模型不在本机时以「（此处不可用）」显示原值。技能或角色不在本机时不允许保存（否则每次运行都会悄悄不带它），模型不在目录时由后端 MDL-001 拒绝保存。编辑已有任务不再把它悄悄绑定到当前打开的对话，只有「新建定时任务」才带上当前对话。
- 传输 `tasksCommands.ts` 与 `store.ts` 的 `runNow` 带上 `input`；`TasksHubDrawer.tsx` 传入 `catalog.models`。
- i18n 新增 `schedules.importFile`/`importPreview`/`invalidFile`/`exportFile`/`onceInput`/`onceHint`/`fieldModel`/`fieldModelConversation`/`missingReference`/`missingReferenceSave`，三种语言；快照与目录测试注释同步。
- 未移植：来源 kernel `Store` trait 上的方法与桌面 bridge 命令（今天的结构没有这两层）；自由输入的模型框（改为目录下拉）；配置版本历史与原地回滚（来源也未实现）。

测试（改动前都失败）：
- `crates/app/tests/schedule_run_input.rs`：真实 SQLite 文件、真实 `RunEngine`、真实套接字上的本机 Responses 网关。第一条用前端发送的 JSON 形状派发两次 `run_schedule_job_now`，网关收到的第一条用户消息含提示词与补充内容，第二条不含补充内容，存储的提示词不变、`run_count` 为 2。第二条让网关收到请求后挂住，期间保存对任务的修改（名称、提示词、周期、开关），再放行；运行结束后修改都在，下次运行时间是保存时算出的值，`run_count` 为 1。把结束逻辑临时换回整条写回时这一条失败（名称回到 "Notes"）。
- `tests/skills-schedules.test.mjs` `[CREAO-10]`：导出只含白名单字段；带了 ID、对话、开关、历史的文件导入后仍是新 ID、暂停、不绑定对话；两次导入 ID 不同；坏 JSON、非对象、格式或版本不对、触发器不合法、cron 不合法、标签不是文本、提示词为空、超时为 0 都被拒绝。
- `tests/scheduled-skill-real.test.mjs` `[CREAO-10]`：真实 `server` 进程与测试网关；导出再导入的任务保存后为新 ID、暂停、不绑定对话；带补充内容与不带补充内容各运行一次，网关收到的消息与存储的提示词如上；导入的任务在自己的新对话里运行，源任务的运行次数不变。
- `tests/creao-schedule-portable-real.test.mjs`：隔离的无头 Chromium 运行构建好的应用，真实鼠标、键盘、文件输入与下载事件。下载按钮把 `Nightly-notes.json` 下载到临时目录后读回（只含定义）；版本不对的文件显示原因且不建任务；导入后预览、开关不可用，取消不建任务；技能不在本机的文件显示「retired-skill (not available here)」，保存被拒绝；再次导入并保存得到暂停、不绑定对话的新任务；在补充内容框输入 `Cobalt-042 only` 后点「Run now」，网关收到提示词与补充内容，运行完成后框清空；再运行一次网关不再收到它；页面无未捕获异常。

验收（浏览器形态，已走）：真实 `server` 二进制（`test-gateway` 构建，临时数据目录），`bench/lib/gateway.mjs` 的本机 Responses 协议测试网关，界面中文，800×600 视口。「定时」页签里已有任务的下载按钮导出 `Nightly-notes.json`（为了不写进用户的下载目录，在页面里截下下载用的 Blob 读出：只有定义，没有 ID、对话、开关）。浏览器面板打不开系统文件选择器，导入时在页面脚本里把文件放进真实的文件输入：坏 JSON 显示「这个文件不是可导入的任务文件：Expected property name …」；导出的文件打开为预览，说明文字、开关关闭且不可用，模型为 gpt-6.1-terra；点「取消」回到列表、任务数不变；再导入并保存，新任务显示「已暂停」。展开「仅用于本次运行的补充内容」输入「只看 Cobalt-042 分支」后点「立即运行」，网关收到 `[[accept10]] Review the release checklist.\n\n只看 Cobalt-042 分支`，显示「手动执行完成（completed）」，框清空，侧栏出现新的 `[Scheduled] Nightly notes` 对话（导入的任务不进源对话）。失败：补充内容写成让测试网关回 400 的标记，运行显示 NET-001 提示与「failed」，补充内容保留。空状态：删除唯一的任务后显示「暂未配置定时任务。」，导入按钮可用。导入技能为 `retired-skill`、模型为 `retired-model` 的文件：两个下拉都显示「（此处不可用）」；保存时先被 MDL-001 拒绝（模型），改选 gpt-6.1-terra 后被「retired-skill 在此处不可用。保存前请改选其他项或不选。」拒绝。手动验收中发现两处并已修正：工具栏里导入按钮被挤到中间（改为与新建按钮同组）；导入缺失技能的任务能保存并在运行时悄悄不带技能（改为保存前拒绝）。控制台无错误。取消：运行中的取消沿用已有的后台任务取消，本项没有改它。
验收（桌面形态，未测）：没有启动桌面应用。命令经同一个 `invoke_command` 与注册表，结果形状由 `dual_shell_parity` 覆盖；桌面里的文件选择与下载没有走过。真实 ai.noexp.net 网关（未测）：没有读取应用已保存的网关配置。远端 SSH 与本功能无关。

复审后修正（同一编号，后续提交）：
- 局域网形态的页面经纯 http 提供（`crates/server/src/lib.rs` 拼的是 `http://{ip}:{port}`），不是安全上下文，浏览器里没有 `crypto.randomUUID`。上面把 `createBlankScheduleJob` 的 ID 改成 `crypto.randomUUID()` 后，局域网里「新建定时任务」、「导入任务文件」（报成误导的「不是任务文件」）与 CREAO-04 的「从当前对话创建任务」都抛 TypeError。另外 `GroupMembersBar.tsx` 的 `newBot` 在 `useMemo` 里直接调 `crypto.randomUUID()`，局域网里整个应用启动即崩，写局域网测试时发现，同一原因一并修。改为公共层 `src/core/randomId.ts` 的 `randomUuid()`：有 `crypto.randomUUID` 就用它，否则用所有上下文都有的 `crypto.getRandomValues` 生成同样的 v4 UUID（随机性不降级）。原来 `terminal/store.ts` 与 `workflows/store.ts` 各自写了一份判断与较弱的 `Date.now()` 退路，合并到这一处。
- `finish_schedule_job` 原来用 `trigger_json = serde_json::to_string(&original.trigger)` 逐字节比较判断触发器是否没变。存储的文本键顺序不同、有多余空白或未知键、或解析失败按 STO-021 读成 `Interval{3600}` 时，比较永远不成立：下次运行时间停在过去，`tick_due_jobs` 每个周期都再跑一次，一次性任务也不会被停用。改为在同一个事务里读出该行的开关与 `trigger_json`，按 `row_to_schedule_job` 同样的方式解码后与运行读到的触发器比较；没变时推进下次运行时间、一次性任务停用，并把 `trigger_json` 改写成规范形式（与旧的整行写回一样修复这类行）。

复审后测试（改动前都失败）：
- `crates/store/tests/schedule_finish.rs`：真实 SQLite 文件。用另一个连接把 `trigger_json` 改成键顺序不同带空白的间隔触发器、带未知键的一次性触发器、无法解析的文本，再按运行读到的任务调用 `finish_schedule_job`：下次运行时间都推进，一次性任务被停用，无法解析的那行被改写为 `{"kind":"interval","secs":3600}`。第四条确认运行期间改过的触发器保留自己的下次运行时间（这一条改动前也通过）。
- `tests/creao-schedule-lan-real.test.mjs`：隔离的无头 Chromium 以 `--host-resolver-rules` 把 `noexp-lan.test` 解析到本机，真实 `server` 进程以 `NOEXP_ALLOWED_HOSTS` 接受该主机名，页面从 `http://noexp-lan.test:<port>` 加载，断言 `isSecureContext` 为 false、`crypto.randomUUID` 不存在；点「New Schedule」打开编辑器，导入任务文件打开预览，页面无未捕获异常。只把 `scheduleLogic.ts` 换回 `crypto.randomUUID()` 时这条失败在「New Schedule opens the editor」；不修 `GroupMembersBar` 时应用启动即抛 `crypto.randomUUID is not a function`。`tests/helpers/chromium.mjs` 的 `startTestChromium` 为此多一个可选的额外启动参数。
复审后验收：上面的局域网测试就是真实浏览器对真实后端进程在非安全上下文里走的流程；桌面形态与真实 ai.noexp.net 网关未测（原因同上）。

第二次复审后修正（同一编号，后续提交）：
- 导入失败的原因原来是 `importScheduleDefinition` 里写死的英文（如 `not a noexp.schedule version 1 file`、`tags must be a list of text`）或 `JSON.parse` 的原始报错，`SchedulesDrawer` 把它原样填进 `schedules.invalidFile` 的 `{reason}`，中文界面里出现「这个文件不是可导入的任务文件：Expected property name …」。改为 `scheduleLogic.ts` 抛 `ScheduleFileError`，带一个原因代码（`notJson`、`notTaskFile`、`unsupportedVersion`、`noJob`、`badTags`、`badTimeout`、`badTrigger`、`badField` 带字段名、`invalidJob`），`SCHEDULE_FILE_REASON_KEYS` 把每个代码对应到 i18n 键 `schedules.fileReason.*`（三种语言），界面只显示翻译后的原因；解析器的原始信息与英文细节只进 `logWarn` 的日志。`JSON.parse` 之外的异常不再被当成「不是 JSON」，原样抛出。格式不对与版本不对分成两个原因；`validateScheduleJob` 拒绝的草稿统一为 `invalidJob`。
- `finish_schedule_job` 与 `row_to_schedule_job` 各写了一份 STO-021 的退路 `ScheduleTrigger::Interval { secs: 3600 }`。「触发器没变」的判断依赖两处退路相同，只改其中一处时无法解析的触发器永远不算没变，下次运行时间停在过去，又回到每个周期重跑。合并为 `schedules.rs` 里的 `decode_stored_trigger`，两处都调用它。

第二次复审后测试（改动前都失败）：
- `tests/skills-schedules.test.mjs` `[CREAO-10]`：每种坏文件抛 `ScheduleFileError` 且原因代码、字段名如预期；原因代码集合与 `SCHEDULE_FILE_REASON_KEYS` 一致；每个键经 `createTranslator` 在三种语言里都有文本，中文两种含汉字。
- `tests/creao-schedule-portable-real.test.mjs`：英文界面里版本不对的文件显示完整的翻译原因；切到简体中文重新加载后，版本不对与坏 JSON 两个文件分别显示「这个文件不是可导入的任务文件：它由当前版本无法读取的 noexp 版本导出」与「……：文件不是有效的 JSON」，任务数不变，页面无未捕获异常。把两个源文件换回上一提交时这一条失败在「The broken file is refused with its reason」。
- `crates/store/tests/schedule_finish.rs` 的「无法解析的触发器推进并改写」继续覆盖合并后的退路（纯结构合并，没有新的行为可让测试先失败）。
第二次复审后验收：上面的浏览器测试就是隔离的真实 Chromium 对真实 `server` 进程、真实 SQLite 与本机测试网关走的成功（英文原因）与失败（中文两种原因）路径；桌面形态与真实 ai.noexp.net 网关未测（原因同上）。

<a id="creao-15"></a>
### CREAO-15（来源 codex/creao-home-visual 3be11179）：用本机 whisper.cpp 离线转写本机音频

来源分支的做法按今天的结构重做，不照搬：来源在 `kernel::events::Command` 加两个变体、在 `dispatch_workspace.rs` 加分支、在桌面壳加两个 Tauri 命令，今天改为命令注册表的 studio 领域（`crates/app/src/command_registry/studio.rs` 新增 `check_transcription_engine`、`transcribe_audio`），桌面与 HTTP 两壳都经唯一入口分发，`Command.ts`、`CommandResultMap.ts` 与新类型 `TranscriptionEngine.ts` 由 `pnpm gen:bindings` 重新生成。来源直接用 `tokio::process` 启动、自己沿 PATH 查找程序、读未登记的 `NOEXP_WHISPER_BIN`/`NOEXP_WHISPER_MODEL`，今天程序经 `binary_lookup` 解析、经 `drivers::process` 启动（180 秒超时连同进程树终止），两个变量登记在 `kernel::env`（README 变量表重新生成）。来源在「+」菜单加「离线转写」并打开一个不属于任何消息的空白页；今天工具区每个工具只有一个入口（UI-04 / ADR-010 / D7），改为与 CREAO-08 视频工作室一致：输入框命令 `/transcribe`（CREAO-03 命令表）打开本对话的本地工具（`localTool`），由 `usePreviewSelection` 固定。来源用侧聊的「采纳」把结果交给草稿（U-20，不移植），今天走已有的唯一追加草稿路径：`LiveStudioPane` 的回调（原名 `onSlideDraft`，现两种工具共用，改名为 `onAppendToDraft`）经 App 的 `draftForPreviewOwner` 调 `handleAppendToDraft`，只追加、不发送。来源 macOS 包内 `Contents/Resources/speech` 的程序与模型没有移植：今天的打包不附带 whisper.cpp 或模型，写了查找却没有东西可找就是假功能。来源的错误全是 `InvalidInput`，今天给出 `STT-001`–`STT-007`（见术语表）和翻译后的界面摘要 `error.stt.*`。没有迁移。

改动：
- `crates/drivers/src/transcription.rs`：`recognizer` 解析程序（`NOEXP_WHISPER_BIN`，否则 `/opt/homebrew/bin`、`/usr/local/bin`、`/usr/bin` 下的 `whisper-cli`；配置的路径不存在 `STT-001`，找不到 `STT-002`）与模型（`NOEXP_WHISPER_MODEL` 必须是存在的绝对路径文件，否则 `STT-003`）；`transcribe_base64` 先在启动任何程序前检查输入（合法 base64，RIFF/WAVE，唯一的 `fmt ` 块为 PCM、单声道、16 kHz、16 位，`data` 块非空、偶数长度、不超过 40 秒，块不越界，否则 `STT-004`），同一时间只允许一次转写（`STT-005`，不排队），WAV 写进用后即删的私有临时目录，`whisper-cli -m <模型> -f <音频> -l auto -nt -np -otxt -of <输出>`，失败退出带上 stderr 末尾（`STT-006`），没写出 `.txt` 报 `STT-007`，结果去掉首尾空白；空字符串表示没有识别到语音。
- `crates/app/src/dispatch_transcription.rs`：`check_transcription_engine` 返回 `TranscriptionEngine { name, model, maxSeconds }`（只给文件名，不给完整路径），`transcribe_audio` 返回文字；失败都记 `warn` 日志并原样返回。
- 前端：`src/features/preview/transcription.ts`（`decodeSpeech` 用浏览器自己的解码器读文件，超过 24 MiB、无法解码、没有音频、超过时长各自拒绝并保留解码器原错误供日志，再用 `OfflineAudioContext` 混成 16 kHz 单声道；`speechWavBase64` 写 16 位 PCM WAV；`transcriptionStudioArtifact`）；`src/features/preview/TranscriptionPane.tsx`（程序与模型名、选择文件、开始转写、可编辑的结果、「加入对话草稿」与「已加到草稿末尾，没有发送」，没有语音时说明；找不到程序或模型时显示原因并禁用全部按钮；开始新转写时清掉旧结果）；`LiveStudioPane` 对 `transcription` 显示它并隐藏网页专用工具栏；`usePreviewSelection` 只为视频工具保留常驻工作室（原先任何 `localTool` 都会被加进视频工作室列表）；`composerCommands.ts`、`Composer.tsx`、`ChatWorkspace.tsx` 加 `/transcribe`；`studioCommands.ts` 两个传输函数；`STT-*` 错误摘要。
- i18n 三语新增 `transcription` 命名空间 16 个键、`composer.commandTranscribe`、`error.stt.summary/next`，快照与目录测试注释同步。

测试（模块与命令不存在时都失败）：
- `crates/drivers/tests/creao_15_transcription.rs`：空、非 RIFF、44.1 kHz、立体声、无样本、截断、41 秒与非 base64 输入在任何程序启动前报 `STT-004`；配置的程序不存在时解析与转写都报 `STT-001`；没配置模型或模型不是文件报 `STT-003`；配置为真实的 `/usr/bin/false` 时报 `STT-006` 并带程序路径，`/usr/bin/true` 退出 0 但没有结果报 `STT-007`，失败后可再次运行。`creao_15_installed_whisper_transcribes_spoken_audio` 用 macOS `say` 生成 16 kHz 语音交给已安装的 whisper.cpp，断言识别出原句的词；它需要已安装的 whisper.cpp 与模型，标为 `#[ignore]`，本机未安装，未运行。
- `tests/creao-transcription-real.test.mjs` 三条 `[CREAO-15]`：Node 里运行真实 `transcription.ts`（WAV 头字段、样本缩放与截断）和 `composerCommands.ts`（`/transcribe` 找到、去掉命令、没有对话时不能运行）；对真实 `server` 进程（临时数据目录）调用两条命令，覆盖 `STT-001`、`STT-003`、`STT-004`（四种输入）、`STT-006`、`STT-007` 与引擎信息；构建真实应用，在隔离的无头 Chromium 里经输入框 `/transcribe` + 回车打开工具、草稿清空，程序不存在时显示原因且按钮禁用；配置 `/usr/bin/false` 时，浏览器自己解码一个 2 秒 44.1 kHz 立体声 WAV 并转成服务端接受的 WAV（服务端报的是程序失败而不是 `STT-004`），41 秒的文件与不是音频的 `.mp3` 在窗口里被拒并说明，对话里没有任何消息，页面没有异常。

验收（浏览器形态，已走）：真实 `server` 进程、临时数据目录，界面中文，1440×900 视口。输入框输入 `/transc` 菜单列出「/transcribe 离线转写音频文件」，回车后 Preview 打开「离线转写」，显示「由本机的 false 使用模型 ggml-accept.bin 转写……每段最长 40 秒」，输入框清空、没有发送。浏览器窗格不能打开系统文件选择器，用页面脚本把文件放进真实的文件输入：2 秒立体声 WAV 转写后显示「无法在本机转写这段音频。原因：/usr/bin/false exited with exit status: 1」，控制台只有这次预期的 502 与 `transcription transcribe_failed` 警告；41 秒文件显示「音频超过 40 秒，请剪短后重试。」；文本冒充的 mp3 显示「此窗口无法解码这个音频文件……」。另起 `NOEXP_WHISPER_BIN` 指向不存在路径的服务端，工具显示「本机无法使用离线转写」与原因，选择文件与开始转写都禁用。
未测：成功转写、可编辑结果与「加入对话草稿」——本机没有安装 whisper.cpp（`whisper-cli`）也没有 GGML 模型，下载需要用户同意，本次没有安装；装好后设置 `NOEXP_WHISPER_MODEL` 运行上面被忽略的 Rust 测试并手动走一遍。取消：转写没有取消按钮（与来源相同），运行受 180 秒超时约束，关闭工具后迟到的结果不会显示。桌面（Tauri）形态未启动，命令经同一个 `invoke_command` 与注册表；WKWebView 的 `AudioContext` 解码未验。真实 `ai.noexp.net` 网关与远端 SSH 不涉及：本功能不经过网关也不涉及 SSH。

<a id="creao-11"></a>
### CREAO-11（来源 codex/creao-home-visual b8bd234d）：同一标签页刷新后恢复对话、预览选择与需重新附加的文件数

来源分支的做法按今天的结构重做，不照搬：来源新建了一份按标签页存放草稿正文的 `mainDraft` 存储（sessionStorage），今天未发送正文已由 SIDE-DRAFT-01 存进数据库并带修订号，跨刷新、跨窗口都能恢复，再存一份会成为第二个草稿存储，所以不移植；来源的 `studioSelection.ts`（另起一套预览选择存储）、`restoreFrom` 字段与 `useWorkspaceDock` 属于已被 SIDE-01/CREAO-05 取代的结构，也不移植。今天的做法：
- `src/core/tabStorage.ts`：标签页记忆的唯一读写口（sessionStorage，只属于当前标签页，关闭即消失；读写失败记 `warn` 日志，写入失败返回 false 让调用方告诉用户）。原 `unsavedAtClose.ts` 自己的读写改用它。
- 三处（当前对话、预览、附件计数）任一写入失败，都用同一句 `app.tabMemoryFailed` 提示一次。
- 当前对话：`App.tsx` 在主对话就绪时记下其 ID；启动时优先打开该 ID（仍存在于主对话列表时），否则照旧打开最新对话。
- 预览：`usePreviewSelection` 把已有的每个对话的显式选择（pins，含答复幻灯片、配音、本机工具与委派证据产物）和预览是否打开一起存进标签页；刷新后恢复选择，预览打开时经工具注册表 `openTool("preview")` 重新打开（唯一入口）。已删除对话的选择由既有 `reconcile` 清掉。视频工作室恢复后没有图片（图片只在页面内存里）。
- 附件：附件只在页面内存里，不存储。`src/features/chat/attachmentsAtReload.ts` 只记每个对话的附件个数（不记文件名、大小与内容）；对话打开时没有附件而标签页记得有，就提示「刷新前附加的文件已不在草稿中：N 个」，只提示一次；启动时清掉已删除对话的计数。
- i18n 三语新增 `chat.attachmentsLostAtReload`、`app.tabMemoryFailed`，快照与目录测试注释同步。

测试（改动前前三个子项失败，第四项作为对照通过）：`tests/creao-tab-restore-real.test.mjs` 一条 `[CREAO-11]`，构建真实应用，在隔离的无头 Chromium 里对真实 `server` 进程（临时数据目录）与本机协议对端操作：打开较旧的对话、发送得到两个 HTML 产物、从第一张卡片显式打开 v1、经真实文件输入附加一个文件；刷新后同一对话、预览与 v1 都回来，提示 1 个文件需重新附加且草稿里没有该文件；再刷新不再提示；新标签页打开最新对话且预览关闭。相关回归 `side-chat-real`（21）、`side-draft-reload-real`（3）、`chat-draft-real`、`side-chat-ui`、`creao-video`、`creao-slides`、`creao-transcription-real` 均通过。

验收（浏览器形态，已走）：真实 `server` 进程、临时数据目录、本机协议对端，界面中文，800×600 视口。在「恢复目标」发送得到两个版本并打开 v1；在「另一个对话」把回复做成幻灯片、输入未发送正文、附加 notes.md 与 plan.txt（面板无法打开系统文件选择器，用页面脚本设置真实文件输入）。刷新：仍是「另一个对话」，预览打开在幻灯片，正文还在，提示「刷新前附加的文件已不在草稿中：2 个。发送前请重新附加。」；切到「恢复目标」预览为「v1 · 版本一」并提示有较新版本 v2。关闭预览后刷新，预览保持关闭（取消）。新源地址的标签页打开最新对话、预览关闭（空状态）。把 `Storage.prototype.setItem` 改为抛 `QuotaExceededError` 后打开预览，显示失败提示；三处提示合并为同一句 `app.tabMemoryFailed` 后，在新起的服务器上让 `setItem` 抛错再切换对话，复验显示「当前标签页无法记住打开的对话、预览或附件，刷新后可能无法恢复。」，控制台有 `tab_value_unwritable` 警告（失败）。走查中误点工作区菜单里的一个 SSH 主机（来自本机 SSH 配置），弹出信任主机指纹的确认，已点「拒绝并中止」，未信任、未连接。
未测：记住的对话已被删除时的回退（代码只在列表里找得到时才用，否则打开最新对话）；桌面（Tauri）形态未启动；真实 ai.noexp.net 网关与远端 SSH 与本功能无关，未测。

<a id="creao-12"></a>
### CREAO-12（来源 codex/creao-home-visual b3ae7675，补充 8d67a1c1）：已批准的计划交给对话里的代理执行，`/workflow run` 启动它

来源分支的做法按今天的结构重做，不照搬：来源在 `kernel::events::Command` 加变体、在 `dispatch_workspace.rs` 加分支、在桌面壳加 Tauri 命令、在 kernel `Store` 端口加两个方法；今天改为命令注册表的 workspace 领域（新增 `run_approved_workflow`，`approve_workflow_plan` 增加可选 `expectedUpdatedAt`），两个壳都经同一个 `invoke_command`。`transition_reviewed_workflow` 只是 store crate 的方法（app 直接用 store），kernel `Store` 端口只加 `save_workflow_evidence`，因为 core 的取证同步要用它。来源把 `/workflow run` 当作 `/workflow` 的别名（只打开工作流）；今天它真的执行已批准的计划，没有已批准的计划时说明并打开工作流，避免同一个入口出现两次。来源把「执行」阶段改成排队状态，今天不改，只新增 `Dispatched`（已开始执行）。没有移植 U-20 的任何内容，没有迁移。

改动：
- kernel：`WorkflowStage` 新增 `Dispatched`（`types.rs` 1 行）；`Store` 端口新增 `save_workflow_evidence`。
- store `workflows.rs`：阶段 `dispatched` 的读写；`transition_reviewed_workflow` 先比较「阶段 + 修订号 `updated_at`」再改，同一修订的两次请求只有一次成功；`save_workflow_evidence` 只写已读文件、验证命令与警告三列，不改阶段、摘要、步骤与修订号。
- core：`workspace_hooks.rs` 的取证同步改用 `save_workflow_evidence`，运行结束时不会用运行前读到的旧计划覆盖用户之后的审核；`compiler.rs` 的「已批准计划」段与 `plan_tools.rs` 的 `update_plan_step` 在 `Dispatched` 阶段同样生效，执行中的代理看得到计划并能勾选步骤。
- app `dispatch_workflows.rs`：
  - `approve_workflow_plan` 带修订号时只批准这一修订；空计划（无摘要无步骤）拒绝批准；批准改用先比较再改。
  - `save_workflow_plan`：已批准、已开始或验证中的计划，摘要或步骤（标题、验证命令；已批准未开始时还包括勾选）有改动，或编辑器里的阶段已过时，就回到待审。
  - `advance_workflow_stage`：不能从别的阶段直接跳回「执行」，也不能手动进入 `Dispatched`。
  - 新增 `run_approved_workflow`：只接受仍处于「执行」且修订号一致的计划；本对话有回复在进行（运行引擎里有活动运行，或后台任务里有排队、运行中、等待确认的主运行）时拒绝；把摘要和未完成步骤（编号，不含验证命令）作为一条用户消息经 `send_message` 发给本对话的代理（对话自己的模型与技能），运行像普通回复一样进入后台任务、可停止；发出前把计划改为 `Dispatched`，运行没能开始时改回「执行」并记 `WFL-012` 警告，原错误返回给用户。
  - 后台任务里 `Dispatched` 显示为运行中的 `dispatched`。
- 前端：
  - `workspaceCommands.ts` 新增 `runApprovedWorkflow`，`approveWorkflowPlan` 带修订号；工作流 store 的 `approveWorkflowPlan`、`runApprovedWorkflow` 都按传入的那一修订操作，失败后重新读取计划并显示原因。
  - `WorkflowDrawer.tsx`：计划摘要改为多行，规划阶段可「采用对话草稿」；「执行」阶段显示「执行已批准的计划」（没配置网关、本对话有回复在进行、或计划有未保存改动时禁用，并说明原因）；开始后进度条显示「已开始执行」，回复结束后可「再次执行前重新审核」；回复进行时验证按钮禁用。草稿与网关状态由 app 层 `TasksHubDrawer` 传入，features 之间不互相引用。
  - `/workflow run`：`composerCommands.ts` 支持两个词的命令（取最长匹配，`/workflow runner` 仍是 `/workflow`）；`useCodeWorkspaceActions.handleRunApprovedPlan` 没配置网关时打开设置，没有已批准计划时提示并打开工作流，否则直接执行；只在主对话提供。
  - 内联计划卡片批准时带上卡片显示的修订号。
- 运行流修复（手动验收发现）：从输入框以外启动的运行（已批准的计划，也包括排队消息与群成员）在打开的对话里还没有回复节点，`useRunEvents` 在第一个事件时从服务端加载。加载前收到的文字原先被丢掉（回复开头缺一句）；加载结果已含、但本窗口仍在缓冲的文字又会被重复追加。`runStreamBuffer.ts` 新增 `adoptLoadedReply`：加载后，回复取「已加载文字」与「本窗口收到的文字」中包含另一方的那份，缓冲的正文不再追加。另外启动计划后不再整棵重载对话（原先调用 `workflowChanged`，流式中途重载会导致重复）。
- i18n 三语新增 `wf.stage.dispatched`、`wf.useMainDraft`、`wf.runApproved`、`wf.runStarted`、`wf.configureGateway`、`wf.runBusy`、`wf.runUnsaved`、`wf.reviewAgain`、`wf.runNeedsApproval`、`composer.commandWorkflowRun`，`wf.planApprovedNotice` 改为说明如何执行；快照经真实翻译器重写，目录测试注释同步。术语表 `WFL` 行扩到 `WFL-012`。

测试（改动前都失败：Rust 测试不能编译，`/workflow run` 不存在，运行流修复的两项在修复前分别报 `actual 1`（缺开头）与 `actual 2`（重复））：
- `crates/app/tests/approved_workflow_run.rs` 两条，真实 SQLite 文件、真实运行引擎、经真实套接字的本机 Responses 协议对端：未批准、批准前的旧修订、批准后改过的计划都不能执行，旧修订也不能批准；同一修订同时点两次只启动一次；网关收到摘要与未完成步骤，不含已完成步骤与验证命令，系统提示里有「已批准计划」段；运行进入后台任务；运行进行中重新批准后执行被拒（「active reply」）且计划仍为「执行」；停止运行后轨迹为 cancelled；用旧副本写取证不改阶段、步骤与修订号；已开始的计划不能手动跳到「执行」或 `Dispatched`；模型已退役时运行没能开始，计划回到「执行」、对话里没有消息、旧修订不能再用；空计划不能批准。
- `tests/creao-workflow-run-real.test.mjs` 三条 `[CREAO-12]`：Node 里运行真实 `composerCommands.ts`（大小写、缩进、`/workflow runner`、句中不算、没有对话时找到但不能运行）；真实 `runStreamBuffer.ts` 协调器：加载前收到的文字保留，加载结果已含的缓冲文字不重复；构建真实应用，在隔离的无头 Chromium 里对真实 `server` 进程（临时数据目录）与本机协议对端操作：`/workflow run` 在没有计划时提示并打开工作流、什么也不发；采用草稿、加带验证命令的步骤、保存、批准、执行，网关只收到一次且内容正确，回复进行中不能重新审核，同修订再次执行被拒；回复完整且只出现一次；重新审核、批准后用 `/workflow run` 再执行一次，草稿保留其余文字；批准后编辑摘要时执行按钮禁用并说明，保存后回到待审，没有多余运行。连续运行三次都通过。
- 相关回归：`cargo test -p kernel -p store -p core -p app` 与 `server` 的 `workflows_background_e2e` 全部通过；`grounding-workflows`、`web-session-csp-grounding`、`creao-composer-commands`、`i18n-catalog`、`motion-app-real`、`side-context-real`、`streaming-raf-coalescing` 通过。

验收（浏览器形态，已走）：真实 `server` 进程（test-gateway 构建）、临时数据目录、本机协议对端，界面中文。空状态：输入草稿后另起一行 `/workflow run` + 回车，提示「这个对话没有可执行的已批准计划。请先在工作流里审核并批准。」，工作流打开，草稿只剩原文，没有发送。成功：「采用对话草稿」填入摘要，添加步骤（含 `echo verify-marker` 验证命令）、提交审核、批准，点「执行已批准的计划」，网关收到「摘要 + 1. 2. 步骤」且没有验证命令，进度条显示「已开始执行」，后台任务里主运行可停止，「进入验证阶段」禁用，「再次执行前重新审核」隐藏；回复结束后出现「再次执行前重新审核」。失败：批准后改摘要不保存，执行按钮禁用并显示「计划已改动。请保存并重新批准后再执行。」，保存后回到待审。取消：执行后在实时后台任务里点停止，主运行显示「已取消」，计划仍为已开始并可重新审核。第一次验收发现回复开头一句在实时视图里缺失（刷新后才完整），修复后又发现 `/workflow run` 路径在流式中途重复第一句；两处都按上文修复，并在新起的服务上重走：每秒抽样 11–12 次，抽屉与 `/workflow run` 两条路径的实时文字都完整且只出现一次，「计划已发到这个对话……」提示出现，控制台没有错误。
未测：桌面（Tauri）形态未启动，命令经同一个 `invoke_command` 与注册表；真实 `ai.noexp.net` 网关未测（没有读取已保存的凭据）；远端 SSH 不涉及。运行没能开始（模型退役）只在 Rust 测试里覆盖，界面上会显示后端原因并重新读取计划，未手动走。

<a id="creao-16"></a>
### CREAO-16（来源 codex/creao-home-visual 5c4b1300，附带 fbd18c9f）：预览与恢复定时任务的配置版本

来源分支的做法按今天的结构重做，不照搬：来源在 `kernel::events::Command` 加变体、在 kernel `types.rs` 加三个类型和上限常量、在 kernel `Store` 端口加两个没有默认实现的方法、在桌面壳加两个 Tauri 命令，迁移编号 v012（今天 v012 已是 `schedule_timeout`），版本由 SQLite 视图加三个触发器写入。今天改为：命令注册表的 schedule 领域新增 `list_schedule_versions`、`restore_schedule_version`，两个壳都经同一个 `invoke_command`；类型 `ScheduleDefinition`、`ScheduleVersion`、`ScheduleVersionHistory` 放在 store crate（与 `ScheduleRunRecord` 一样，app 直接用 store），kernel 不改；版本在 `save_schedule_job` 的同一事务里由 Rust 写入，不用触发器，比较的是规范序列化后的定义，所以 `finish_schedule_job` 把触发方式改写成规范文本、开关任务、运行完成都不会产生新版本。来源的定义缺少 `timeoutSecs`，今天与 CREAO-10 任务文件的字段一致（名称、指令、技能、角色、模型、时限、触发方式、标签）。迁移原按预留表用 v049（v044–v047 预留给 P1，v048 预留给 SEED-SKILLS-DEL-01）；合入 main e0dc51a3 时 v049 已被 CTX-CACHE-01 的 `request_cache_key` 使用、v051 预留给 NC-CL 账户的余额删除，改为 v052（CREAO-INT-01），已登记。来源用「禁用的编辑器表单」预览版本；今天另起只读面板，避免把 866 行的 `SchedulesDrawer.tsx` 推过 1000 行，也避免预览时误改字段。

没有移植：fbd18c9f 把 kernel 的导入改成通配并给错误元数据加 `Default`，原因是来源当时 kernel 合计 1,533 行超过合计上限；今天的规则是每个文件不超过 1,500 行（ADR-012），本项也不改 kernel，这一重构已无意义。来源同一提交还把 `save_schedule_job` 的写入改为不再覆盖运行计数与上次运行时间；那是另一个问题（编辑器带着旧的运行计数保存），不在本项范围内，没有改。没有移植 U-20 的任何内容。

改动：
- store：新文件 `schedule_versions.rs`。每个任务保留最近 20 个版本（`VERSION_LIMIT`）；`record_version` 写下一个版本并删掉超出上限的旧版本；`list_schedule_versions` 新到旧返回，读不出的版本报 `STO-001` 并写明是第几个版本，没有历史（任务不存在或已删除）报 `STO-404`；`restore_schedule_version` 在一个 IMMEDIATE 事务里：最新版本号不等于调用方看到的报 `SCH-013`，选中的已是当前版本报 `SCH-014`，版本已不保留报 `STO-404`，版本的模型不在已同步目录里报 `MDL-001`/`MDL-002`；否则只改定义字段，启停开关、关联对话、运行计数与上次运行不动；任务开着且触发方式变了，下次运行由调用方按恢复后的触发方式计算，任务关着则没有下次运行；恢复总是写成一个新版本。`schedules.rs`：`save_schedule_job` 改为事务内写入、读回并记录版本；`get_schedule_job` 与恢复共用 `read_schedule_job`；`decode_stored_trigger` 给迁移复用。
- 迁移 `v052_schedule_versions`（原 v049）：建表 `schedule_versions`（随任务级联删除），已有的每个任务以升级时的配置记为版本 1，保存时间取它自己的 `updated_at`。
- app：`dispatch_schedules.rs` 新增两个处理函数，恢复失败记 `restore_schedule_version_failed` 警告；绑定经 `pnpm gen:bindings` 重新生成。
- 前端：`tasksCommands.ts` 新增两个调用；日程 store 新增 `restoreVersion`（成功后替换列表里的任务）；新文件 `ScheduleVersions.tsx`：版本列表（当前版本有标记）、选中版本的只读字段（技能、角色、模型不可用时标注）、「恢复为当前版本」（当前版本、技能或角色不可用时禁用并说明）、读取中、读取失败带重试、过期时提示并重新读取；`SchedulesDrawer.tsx` 每个任务加历史按钮，打开编辑器时关闭版本面板。
- i18n 三语新增 `schedules.versions`、`versionsOf`、`versionsTitle`、`versionsHint`、`versionOption`、`versionCurrent`、`versionsLoading`、`versionsFailed`、`versionTimeout`、`restoreVersion`、`versionRestored`、`versionStale`、`missingReferenceRestore`；快照经真实翻译器追加，目录测试注释同步。术语表 `SCH` 行加 `SCH-013`、`SCH-014`。

测试（改动前都失败：Rust 测试因方法不存在不能编译，界面没有历史按钮）：
- `crates/store/tests/schedule_versions.rs` 六条，真实 SQLite 文件：v043 的旧库升级后已有任务得到版本 1（内容、时限、保存时间正确，运行计数不变）；改指令增加版本，原样保存、打开开关、运行完成都不增加；25 次修改后只留 20 个；改坏一个版本后读取报错并指出版本号；恢复写成新版本，保留开关、关联对话、运行计数与上次状态，下次运行按恢复后的触发方式计算，关着的任务不计算；过期、已是当前、不保留的版本分别报 `SCH-013`、`SCH-014`、`STO-404` 且什么都不写；模型已不在目录里报 `MDL-002`；删除任务后历史一并删除。
- `crates/app/tests/schedule_versions.rs`：经命令注册表列出与恢复，恢复后下次运行跟随恢复的间隔，过期报 `SCH-013`，重开数据库后历史仍在，删除后 `STO-404`。
- `tests/creao-schedule-versions-real.test.mjs`：构建真实应用，在隔离的无头 Chromium 里对真实 `server` 进程（临时数据目录）与本机 Responses 协议测试网关操作：历史按钮打开面板，当前版本不能恢复；选版本 1 只读显示且不保存；恢复后服务端的指令、触发方式回到版本 1，运行计数与关联对话不变，列表出现版本 3；另一客户端改过任务后恢复被拒并重新读取；技能已删除的版本标注不可用、恢复禁用；关闭不改任何东西；服务停止后显示读取失败与重试；页面没有异常。

验收（浏览器形态，已走）：真实 `server` 进程、临时数据目录、本机协议对端，界面中文，800×600。种子数据：任务「夜间检查」第一版（每小时）运行一次后改成第二版（工作日 9 点 Cron）。成功：定时页的历史按钮打开「配置版本 · 夜间检查」，版本 2 标为当前且恢复按钮禁用；选版本 1 显示第一版的指令、`every 1h`、`#release`；点「恢复为当前版本」后提示「版本 1 已成为「夜间检查」的当前配置。」，列表多出版本 3；关闭后任务卡片显示第一版指令、`every 1h`、仍为运行中、已执行 1 次、下次运行改为一小时后。失败（过期）：在第二个标签页编辑并保存任务，回到第一个标签页对旧列表选版本 2 恢复，提示「加载版本后这个任务又被修改过……请重新选择。」，列表重新读取为 4 个版本，选中回到当前版本。失败（读取）：停止服务后重新打开版本面板，显示「无法读取配置版本：本次操作未能完成。」与「重试」；控制台只有服务停止造成的连接被拒。取消：「关闭」回到任务列表，不写入。手动验收中发现版本标签在窄宽度下被截断，改为可换行。
未测：桌面（Tauri）形态未启动，命令经同一个 `invoke_command` 与注册表；真实 `ai.noexp.net` 网关未测（没有读取已保存的凭据，本功能不调用模型）；远端 SSH 不涉及。技能已删除的版本只在 Chromium 测试里覆盖，未手动走。

<a id="creao-14"></a>
### CREAO-14（来源 codex/creao-home-visual 43f06157）：窗口无法录制时用本机 FFmpeg 导出视频工作室的 MP4

来源分支的做法按今天的结构重做，不照搬：来源在桌面壳加五个 Tauri 命令（只有桌面能用，浏览器形态没有对应路由），用 Tauri 原始请求体加自定义请求头逐帧传 1280×720 RGBA 原始像素，导出的 MP4 直接写进系统「下载」目录并把路径显示给用户；FFmpeg 由 `tokio::process::Command` 在 drivers 里直接派生，自己按 PATH 找程序。今天改为：命令注册表 studio 领域新增 `check_video_encoder`、`begin_video_export`、`append_video_frame`、`finish_video_export`、`cancel_video_export`，两个壳都经同一个 `invoke_command`；每帧以画布 PNG 的 base64 发送（命令只收 JSON，原始像素每帧 4.9 MB base64，PNG 小得多），在 drivers 里用已有的 `png` 依赖解码并要求正好 1280×720，再写成 PPM，FFmpeg 只读到本代码写的像素和文件名；FFmpeg 经 `binary_lookup` 查找（`NOEXP_FFMPEG_BIN`，已登记在 kernel 环境变量表，README 表格重新生成），经 `drivers::process` 运行（超时、停止时杀整棵进程树）；MP4 以 base64 返回窗口，由已有的 `triggerBlobDownload` 下载，不写服务端的「下载」目录（局域网形态下服务端不是用户的电脑）。来源的 `-b:v 2500k` 改为 libx264 `-crf 20 -tune stillimage`（静止画面体积小得多），输出上限 48 MiB（`-fs`）。来源在浏览器录制失败时（窗口没有隐藏）也改用 FFmpeg，今天保留，并告诉用户、记日志；窗口隐藏或停止绘制（`PageHiddenError`）仍按 CREAO-08 拒绝，不改走 FFmpeg。没有移植 U-20 的任何内容。

改动：
- drivers：新文件 `video_export.rs`。`video_encoder` 找程序并用 `-encoders` 选 libx264，否则 mpeg4；`VideoExports` 同一时间只有一次导出（`begin` 校验 1–64 张、每张至少 0.1 秒、合计不超过 300 秒；另一次进行中或 120 秒内有写入报 `VID-005`），`append_png` 校验并写帧，`finish` 写 ffconcat 清单后编码，`cancel` 置停止信号，编码中被停止的 FFmpeg 被杀掉、不返回文件；私有临时目录随导出结束删除。错误码 `VID-001`（配置的程序不存在）、`VID-002`（找不到 ffmpeg）、`VID-003`（列不出编码器或没有 MP4 编码器）、`VID-004`（帧数、时长、帧不是 1280×720 PNG、base64 不合法、导出不存在或不完整）、`VID-005`、`VID-006`（FFmpeg 失败退出，附 stderr 末尾）、`VID-007`（没写出 MP4 或超过上限）；术语表新增 `VID` 行。
- app：新文件 `dispatch_video_export.rs`（`VideoEncoderInfo { name, codec, maxImages, maxSeconds }`，失败记警告，用户停止记 info）；`AppContext` 持有一个 `VideoExports`；绑定经 `pnpm gen:bindings` 重新生成。
- 前端：`studioCommands.ts` 新增五个调用；`localVideo.ts` 新增 `encodeWithFfmpeg`（按预览同一个 `drawVideoFrame` 逐张画到画布、转 PNG、发送，停止或失败时一定取消）；`LocalVideoStudio.tsx`：窗口没有 MediaRecorder 时打开即检查 FFmpeg，可用则写明程序、编码器和上限并允许导出，不可用则说明不能导出并显示原因；浏览器录制自身失败时改由 FFmpeg 编码并在结果下说明。新文件 `src/core/base64.ts` 把原来 `attachments.ts`、`transcription.ts`、`narration.ts` 各自的 base64 转换合成一份，视频导出也用它。
- i18n 三语新增 `video.ffmpegChecking`、`video.ffmpegReady`、`video.ffmpegExporting`、`video.ffmpegFallback`、`error.vid.summary`、`error.vid.next`；快照经真实翻译器追加，目录测试注释同步。

测试（改动前都失败：模块与命令不存在）：
- `crates/drivers/tests/creao_14_video_export.rs` 三条：边界、错误帧、第二次导出、未完成就编码都被拒，取消后槽位释放；程序不存在报 `VID-001` 且导出随之结束，`/usr/bin/false` 报 `VID-003`，一个列出 libx264 但编码失败的真实脚本报 `VID-006` 并带上它的 stderr；本机 FFmpeg 把蓝 0.8 秒、红 1.2 秒编码成 1280×720、约 2 秒的 MP4，FFmpeg 在四个时间点解码出正确颜色，五分钟长片编码中停止在 5 秒内结束并释放槽位。没有 FFmpeg 的机器上编码测试打印原因后不运行。
- `tests/creao-video-ffmpeg-real.test.mjs` 两条：真实 `server` 进程（临时数据目录）经命令把 FFmpeg 写的 PNG 编码成约 1.5 秒、绿后品红的 MP4，640×360、非 base64、非 PNG 都报 `VID-004`，第二次导出报 `VID-005`，配置的程序不存在报 `VID-001`；构建真实应用，在隔离的无头 Chromium 里删掉 `MediaRecorder`（与桌面 WebView 一样）后 `/video`：FFmpeg 不存在时说明不能导出并显示原因、预览仍可用；FFmpeg 存在时导入真实图片、调整顺序和时长，长导出中停止不留文件，导出的 blue.mp4 下载到临时目录，FFmpeg 解码为 1280×720、约 1.6 秒、先蓝后红、边框为 Ink 背景；对话里没有发送任何消息。

验收（浏览器形态，已走）：真实 `server` 进程、临时数据目录，界面中文，1440×900；页面里删掉 `window.MediaRecorder` 模拟桌面 WebView 没有录制能力（浏览器面板打不开系统文件选择器，图片由页面脚本放进真实的文件输入框）。空状态：`/video` 打开工作室，写明「由运行 noexp 的电脑上的 ffmpeg（libx264）编码 MP4。最多 64 张图片、300 秒」，导出按钮在没有图片时禁用；broken.png 被指名为无法读取。取消：红图设为 290 秒后导出，状态为「正在用运行 noexp 的电脑上的 FFmpeg 编码…」，停止后显示「已停止。没有生成文件」；一次停在上传帧时，一次停在编码中，服务端日志显示 FFmpeg 被取消，进程不在、临时目录已删。成功：蓝 0.6 秒在前、红 1 秒在后导出 blue.mp4（在页面里截下文件数据，没有写进你的「下载」目录），video/mp4、4 KB、1280×720、1.58 秒，0.3 秒处为蓝、1.2 秒处为红、左侧边框为 Ink 背景。失败：服务端指向一个列出 libx264 但编码失败的脚本，导出显示「无法用 FFmpeg 编码这段视频。原因：…exited with exit status: 1: Conversion failed: disk full」；指向不存在的程序时显示「此窗口无法录制视频，因此不能导出」与 `NOEXP_FFMPEG_BIN` 不存在的原因，导出禁用，控制台只有预期的 400。手动验收中发现用户停止也被记成警告，改为 info。
未测：桌面（Tauri / WKWebView）形态未启动，命令经同一个 `invoke_command` 与注册表，WKWebView 是否缺少 MediaRecorder 未在本机确认；「浏览器录制自身失败后改用 FFmpeg」这条路径没有自动化测试也没有手动走（Chromium 的 MediaRecorder 不会自行失败，伪造失败就是替身）；真实 `ai.noexp.net` 网关与远端 SSH 不涉及。

<a id="creao-17"></a>
### CREAO-17（来源 codex/creao-home-visual dfaf1891）：首页「noexp 能做什么」加入视频工作室卡片；其余元素逐项记录

来源提交另起一套首页（`WorkspaceHome.tsx` 的 `HomeToolbar`/`HomeScope`/`HomeLaunchers`、`isWorkspaceHome.ts`、写死颜色的 `workspaceHome.css`、三张 `public/home/*.webp` 插图），并改 `Sidebar.tsx`、`TopNav.tsx`、`ChatStream.tsx`、`Composer.tsx`、`ComposerActions.tsx`。今天已有 CREAO-UI-01c 的首页（ADR-019），不再起第二个首页组件。按 CREAO 实际首页（`.claude/reports/creao-full-capture-2026-12-02.md`「Center column — home」）逐项对照，只挂到 noexp 真实有的能力上：

| 来源元素 | 处理 | 原因 |
| --- | --- | --- |
| `isWorkspaceHome`（空闲、无消息、无运行、无待批、工具区关闭、不在切换中才显示首页） | 已覆盖 | `showMainWelcome` 判断同样的条件，并且还要求对话已载入、不是侧聊、没有中断的运行 |
| `HomeScope`：标题上方的工作区药丸，展开后放 `WorkspaceBar` | 已覆盖 | CREAO-UI-01c 的环境切换药丸（`WorkspaceEnvironment welcome`，本机文件夹 / SSH 服务器），对应 CREAO 的团队药丸 |
| 衬线问候 `home.question` | 已覆盖 | CREAO-UI-01c 已有同一文案键与衬线标题 |
| `HomeToolbar`：首页把整条顶栏收进「…」弹层，侧栏收起时显示重新打开按钮 | 不移植 | CREAO 首页的顶栏一直可见（模型档位与媒体下拉），这是来源自己的设计；顶栏的模型与推理档位按 ADR-019 保留；侧栏收起后的入口已由 CREAO-UI-01b 提供 |
| 常用卡「制作一段视频 / 打开视频工作室」 | **移植** | CREAO「能做什么」第一张就是视频卡；视频工作室已是真实能力（CREAO-08/14），ADR-019 当时因它尚未合入才没有放 |
| 常用卡「设计一套幻灯片 / 创建幻灯片」 | 跳过 | noexp 的幻灯片编辑器只能从一条回复打开（「将这条回复做成幻灯片」与 `/slide`，CREAO-05/03），没有从空白新建的能力；空对话的首页上没有回复，放这张卡只能做成空按钮 |
| 常用卡「规划一个工作流 / 开始规划」 | 已覆盖 | 首页已有「规划工作流」卡，打开任务里的工作流 |
| 三张卡片插图 `public/home/{video,slides,workflow}.webp` | 不移植 | 提交没有记录来源与许可，来历不明的图片不进产品；首页卡片按 CREAO-UI-01c 用该能力的步骤线条图标，不放示例媒体 |
| `workspaceHome.css` 的暖色底与写死的颜色、字号 | 已覆盖 | CREAO-UI-01a 的「纸 / 墨」主题令牌与 CREAO-UI-01c 的首页样式；不写死颜色 |
| `ChatStream`：首页去掉旧的大标题，未连网关时一个「配置网关」按钮，示例收进「示例提示」折叠 | 已覆盖 | `ChatWorkspace` 的首页已是：问候、未连网关时的设置按钮、`home.examples` 折叠的对话示例 |
| `Composer` 首页占位文字 `home.placeholder` | 已覆盖 | `chat.placeholder` 已写明 `/` 与 `@`（CREAO-03），不再分首页与对话两份 |
| `Composer` 首页隐藏 @ 按钮、把侧聊和 ego lite 开关挪进「+」菜单、隐藏麦克风、加「转写」按钮、空草稿隐藏「润色」 | 不移植 | ADR-019 的输入框是「+、@、noexp 已有的开关、发送」；侧聊入口在对话栏标题（SIDE-01）；语音输入已按用户要求删除；转写的唯一入口是 `/transcribe`（CREAO-15，UI-04-REG 每种能力一个入口） |
| `ComposerActions` 的 `data-composer-menu` 与首页「+」菜单向下展开 | 不移植 | 只服务于上面的首页顶栏布局；今天首页的输入框在问候下方，菜单位置沿用对话视图 |
| `Sidebar`：字标、搜索、收起、新对话、底部「本地」与设置 | 已覆盖 | CREAO-UI-01b |
| `Sidebar` 导航行：文件、任务 | 已覆盖 | 文件是右侧工具区的标签（首页「工作区文件」卡也能打开），任务是顶栏按钮；按 UI-04-REG 每个工具一个入口，不加第二个 |
| `Sidebar` 导航行：视频工作室 | 本次不做 | 工作室属于某个对话的 Preview，不是工具注册表里的工具，侧栏行由注册表生成；做成侧栏行需要先决定它在注册表里的形态，另立编号 |
| `Sidebar` 底部技能预设折叠 | 不移植 | 侧栏已没有技能预设（种子技能删除） |
| README 与 CHANGELOG 的「本地工作区首页」段 | 改写 | 只写本次真实发生的变化 |
| `tests/creao-home.test.mjs`（只调用 `isWorkspaceHome` 纯函数） | 改为真实界面测试 | 见下 |

改动：首页「noexp 能做什么」第一张卡是「视频工作室」（步骤图标：图片 → 时长 → 影片），说明「把本机图片排好顺序、设定每张的时长，导出成视频」，按钮「打开视频工作室」，点击在 Preview 打开本对话的视频工作室，右侧工具区打开后中间栏照常离开首页。打开动作只有一份：`ChatWorkspace` 里 `/video` 用的同一个 `openVideoStudio`，经 `welcomeActions` 改为接收本对话打开器的渲染函数交给 `WorkspaceHomeActions`；没有对话时打开器不存在，卡片不显示。四张卡时排成两列。i18n 新增 `home.videoDesc`、`home.videoAction`，三种语言，快照同步；卡片标题复用 `video.title`。

测试：`tests/creao-home-real.test.mjs` 一条 `[CREAO-17]`：构建真实应用，真实 `server` 进程（临时数据目录、真实 SQLite），隔离的无头 Chromium 1440×900；选中一个空对话，首页的卡片依次为视频工作室、工作流、技能、浏览器，第一张标题与按钮文字正确；用真实鼠标点「Open video studio」，Preview 出现「Add images」与空状态说明，中间栏离开首页，页面无异常。改动前在卡片列表处失败（只有工作流、技能、浏览器）。

<a id="creao-int-01"></a>
### CREAO-INT-01：把 main e0dc51a3（P1 上下文管理）合入 CREAO 移植分支

合并 main e0dc51a3（CTX-* P1、SEED-SKILLS-DEL-01、M13-CONTEXT-01、SETTINGS-REOPEN-01、PLAT-UPDATE-01）。冲突处理保留两边行为：
- 迁移：main 用掉 v044、v045、v047–v050；本分支的 `v049_schedule_versions` 改为 `v052_schedule_versions`，`LATEST_SCHEMA_VERSION` 为 52；v051 预留给 NC-CL 账户分支的 `drop_balance_usd`（并行合入），迁移列表与[预留表](integration-progress.md#migration-reservations)都已注明。合并时写的「已记录 v049 的 CREAO 测试库仍会补跑 v052」不成立：执行器只按版本号判断，这样的库会跳过 main 的 v049 并在 v052 建表时失败，由 [CREAO-INT-04](#creao-int-04) 修正。
- `/compact` 进入 CREAO-03 的同一张命令表（`composerCommands`），新增 `sentWithDraft`：从 `/` 菜单选中时把 `/compact ` 写进草稿以便接着写说明，回车或发送时不从草稿中取走，交给发送路径的 `parseCompactCommand` 执行；运行中回车也不把 `/compact` 排进队列（CTX-UX-01）。i18n 新增 `composer.commandCompact` 三语。
- 技能搜索：main 删除了种子技能与 `translatePreset`，`matchesSkillQuery` 去掉只为种子技能译名准备的 `localized` 参数，输入框 `/` 菜单与快捷技能选择器直接用技能自己的标题与副标题。
- 运行准备同时保留 CREAO-02 的附件校验与 CTX-UX-01 的“手动压缩中拒绝回复”；`ChatWorkspace` 同时挂载压缩进度条与带工作区路径的输入框；`useWorkspaceActions` 同时保留 `handleAppendToDraft`、`handleAttachWorkspaceFile` 与 `queueUntilCompacted`。
- kernel 导出取并集，去掉 main 已删除的 `calibrated_tokens`、`path_history_tokens`，`context_utilization_pct` 只在 kernel 内部使用不再导出。本分支的两处测试按 main 的接口更新（`PromptCompileInput` 去掉 `rolling_summary`、`calibration_factor`，加 `reported`；`update_conversation_meta` 去掉第五个参数）。
- ts-rs 绑定由 `scripts/gen-bindings.mjs` 重新导出；i18n 快照按两边键的并集由 `createTranslator` 重新生成，保持原有键序。

测试：`node scripts/check.mjs`、`tsc --noEmit`、`cargo test --workspace`、`node --test tests` 的结果见合并提交说明。真机未测。

<a id="creao-int-02"></a>
### CREAO-INT-02（评审）：`/compact` 只在发送路径会压缩的位置提供

问题：合入后 `/` 菜单在任意行首都列出 `/compact`，选中后写进那一行；回车时 `submitDraft` 用光标所在行的 `findDraftCommand` 找到它并交给发送路径，而发送路径的 `parseCompactCommand` 只认整份草稿（去掉首尾空白后）以 `/compact` 开头。草稿「notes\n/compact focus on X」被当普通消息发给模型，没有压缩，菜单说的和做的不一致。

改动：`ComposerCommand.sentWithDraft` 由 `true` 改为发送路径自己的判断 `(draft) => parseCompactCommand(draft) !== null`，规则只有一份：`findDraftCommand` 只在整份草稿会被压缩时把 `/compact` 当命令；`Composer` 的 `/` 菜单按「选中后得到的草稿」调用同一判断，只在草稿第一个非空行提供 `/compact`；其他行的 `/compact` 是普通文字，与 README 写的「其他行的 `/词` 按普通文字发送」一致。

测试：`tests/creao-composer-commands.test.mjs` 第二条加 `findDraftCommand` 的第二行、首行前有空行与大写三种情况；Chromium 条输入「notes」换行 `/comp`，断言菜单没有 `/compact`、显示空状态。`tests/compact-command.test.mjs` 加第二行与首行前空行两种情况（发送路径的规则，不变）。改动前前两处失败（第二行仍找到 `/compact`；菜单仍列出它），改动后通过。真机未测。

<a id="creao-int-03"></a>
### CREAO-INT-03（评审）：压缩摘要读到用户附上的文本文件

问题：合入后 CREAO-02 把附上的文本文件内容随消息发给模型（`crates/core/src/prompt/compiler.rs` 的 `att.text_content()`），也计入用量估计；P1 的 `serialize_conversation`（`crates/core/src/context/summary_prompt.rs`）只写 `node.content`，从不读 `node.attachments`。压缩带附件的一轮时，模型读过的文件内容既不进摘要也不再留在上下文里；只有附件、没有输入文字的用户消息整条消失。

改动：`serialize_conversation` 的 `[User]` 段在文字之后为每个附件写一行 `[Attachment 文件名]`，文本文件接着写 `text_content()` 的内容，与工具结果一样用 `truncate_for_summary` 截到 2000 字符并注明截掉多少；图片等非文本附件只写名字；文字为空但有附件的用户消息照样写出。

测试：`crates/core/src/tests/compaction_summary.rs` 的 `an_attached_text_file_is_part_of_the_turn_the_summary_reads`：真实 SQLite 文件里一条带文本文件的用户消息、一条只有文本文件的用户消息，经 `compact_conversation_with_model` 向本机 Responses 对端（真实套接字）请求摘要，断言请求里两条 `[User]` 段都带文件名与文件内容。改动前失败（请求里只有「[User]: Review this」），改动后通过。真机未测。

<a id="creao-int-04"></a>
### CREAO-INT-04（评审）：合并前把 `schedule_versions` 记为 v049 的 CREAO 数据库能升级

问题：CREAO-INT-01 写「执行器按已应用集合执行（PAR-02），已记录 v049 的 CREAO 测试库仍会补跑 v052」。执行器（`crates/store/src/migrations/mod.rs`）只按版本号跳过已记录的迁移、不看名称。合并前 CREAO 分支建的库把 `schedule_versions` 记为 v049：升级时 main 的 v049 `request_cache_key` 被跳过（`request_usage.prompt_cache_key` 不会加上），v052 的 `CREATE TABLE schedule_versions` 因表已存在而失败，`run_migrations` 返回错误，库打不开。

改动：`run_migrations` 在执行迁移前按 `RENUMBERED` 表（记录时的版本、名称、今天的版本；目前只有 `(49, "schedule_versions", 52)`）把这样的记录改到今天的号码，新号码已被占用时不动。于是 v052 不再重跑（表与升级时写入的版本都保留），v049 `request_cache_key` 照常执行。v052 本身不改。

测试：`crates/store/src/migrations/v052_schedule_versions.rs` 的 `a_creao_database_that_recorded_schedule_versions_as_v049_upgrades`：真实 SQLite 文件按合并前 CREAO 分支的方式建库（v001–v043，加一个定时任务，再用同一份迁移代码以 v049 `schedule_versions` 记录），`run_migrations` 升到最新版本，`prompt_cache_key` 列存在，`schema_migrations` 里是 49 `request_cache_key` 与 52 `schedule_versions`，再次执行不变，`SqliteStore` 能打开并列出该任务升级时保存的 1 个版本。改动前失败（`table schedule_versions already exists`），改动后通过。真机未测。

<a id="creao-int-05"></a>
### CREAO-INT-05（门禁偶发失败）：真机测试先停浏览器与服务器，再删临时目录

问题：门禁里 `tests/creao-schedule-lan-real.test.mjs` 在清理 Chromium 临时目录时报 `ENOTEMPTY`，单独运行通过。`node:test` 的 `t.after` 按注册顺序执行（本机 Node v26.12.0 实测：先注册的先执行），而这几个文件先注册 `rm(dir)`、后注册停止浏览器与服务器，于是删除目录时 Chromium 的配置目录与服务器的数据目录仍在被写入。同样的顺序出现在 `creao-schedule-portable-real`、`creao-schedule-versions-real`、`creao-workflow-run-real`（浏览器的停止还单独注册在更后面）、`creao-workspace-files-real`。

改动：这五个文件里删除目录改为停止钩子的最后一步（先停浏览器、关客户端、停服务器与本机网关），停止钩子在构建前注册，构建失败时目录也会删除。`creao-workflow-run-real` 的浏览器并入同一个停止钩子。产品代码不变。

测试：只是测试清理顺序，无法写出稳定复现的失败测试；五个文件依次运行 8 条全部通过。`creao-composer-files-real`、`creao-mcp-mentions-real`、`creao-narration-real`、`creao-transcription-real`、`creao-video-ffmpeg-real`、`terra-credentials-real` 也是先注册删除、后注册停止，本次未改，待后续统一处理。

<a id="creao-int-06"></a>
### CREAO-INT-06：把 main d8d2ceaf（NOEXP 账户、网关拒绝码）合入 CREAO 移植分支

合并 main d8d2ceaf（NC-CL-* 账户：OAuth 登录、App Key、余额删除 v051、`GatewayOrigin`、灰度网关；NC-CL-08-GRANT-01/READ-01；GWA-WS-01/GWA-ERR-01 网关拒绝码 NET-050–062）。冲突处理保留两边行为：
- 迁移：CREAO-INT-01 的「v051 预留」注释换成 main 的 `v051_drop_balance_usd` 注册，其后是 `v052_schedule_versions` 与 CREAO-INT-04 的改号表，`LATEST_SCHEMA_VERSION` 为 52；[预留表](integration-progress.md#migration-reservations) v051、v052 都记为已用。
- `src/core/randomId.ts` 两边各自新建，函数同名 `randomUuid`；只留一份，始终用 `crypto.getRandomValues` 生成（两边的调用者都已用这一个函数，产品代码里不再调用 `crypto.randomUUID`）。
- `Command` 同时有 CREAO 的旁白、转写、视频导出命令与 main 的账户命令；`AppContext` 同时有 `video_exports` 与 `account`；drivers 同时有 `narration` 与 `open`（系统启动器只此一份，CREAO 没有另写打开器）；kernel `text` 同时有 main 的 `constant_time_eq` 与 CREAO 的附件文本辅助函数。
- `tests/helpers/chromium.mjs` 用 main 的进程树关闭流程，保留 CREAO 的 `extraArgs` 参数；main 给 `dispatch_raw` 加了回环标志，CREAO 的 `crates/app/tests/schedule_versions.rs` 按新接口传入。
- ts-rs 绑定由 `scripts/gen-bindings.mjs` 重新导出；i18n 快照自动合并后与目录一致（HOTSPOT-I18N-01 通过）。

测试：`node scripts/check.mjs`、`tsc --noEmit`、`cargo test --workspace`、`node --test tests` 的结果见合并提交说明。真机未测。

<a id="creao-int-07"></a>
### CREAO-INT-07（门禁挂起）：浏览器停止失败时 CREAO 真机测试照样停服务器与本机网关

问题：CREAO-INT-06 合入 main 的 `tests/helpers/chromium.mjs` 后，`browser.stop()` 在 Chromium 需要强制结束、退出异常或子进程未停时抛错（NC-CL-10-BROWSER-02）。CREAO 的真机测试在 `finally` 或 `t.after` 里逐条 `await` 停止动作，第一条抛错后服务器、本机网关和临时目录都不再处理。合并后的整套 `node --test tests` 里 `[CREAO-05]`（`creao-slide-drafts-real`）在负载下失败，其测试进程因服务器与网关仍开着而一直不退出（超过 10 分钟，手动结束该测试自己的服务器与进程后整套才结束）；单独运行通过。

改动：12 个 `tests/creao-*.mjs` 的清理改用 main 已有的 `tests/helpers/cleanup.mjs` 的 `cleanupResources`：每一步都执行，测试体的错误与清理错误都保留并报告。顺序不变（先停浏览器与服务器，最后删临时目录，见 CREAO-INT-05）。产品代码不变。

测试：只改测试清理，挂起依赖整套运行时的负载，无法写出稳定复现的失败测试。改动后这 12 个文件与 `tool-panes-real`（46 条）依次运行全部通过；整套结果见提交说明。

<a id="seed-skills-del-01"></a>

### SEED-SKILLS-DEL-01（用户决定 2026-12-02）：删除应用自带的种子技能

用户决定（2026-12-02）：只删除应用自带、启动时写进数据库的内置种子技能；技能机制本身保留（技能加载器、`load_skill` 工具、提示词的技能层、技能命令、技能抽屉、用户与工作区技能）。

删除的 8 个种子技能：`code-review`、`academic-translation`、`architecture-design`、`browser-research`、`literature-hypothesis`、`regression-hardening`、`ops-health-audit`、`daily-briefing`。

改动：删除 `crates/store/src/builtin_skills.rs`（`default_skills`、`BUILTIN_SKILLS_VERSION`）、`SqliteStore::init_schema` 里逐条插入与按 `builtin_version` 升级种子的循环、`store` 对 `default_skills` 的导出。新增迁移 v048 `delete_seed_skills`（`crates/store/src/migrations/v048_delete_seed_skills.rs`，号码登记在[迁移版本预留表](integration-progress.md#migration-reservations)，v044–v047 留给另一分支）：`DELETE FROM scenario_presets WHERE is_custom = 0`。旧启动代码写入的种子行 `is_custom = 0`，而 `save_skill`（新建、编辑、导入都走它）总是写 `is_custom = 1`，所以只删除用户从未改过的种子，用户新建的技能和用户改过的种子都保留。前端删除只服务于种子技能的翻译：`src/core/i18n/catalog/preset.ts`（`preset.*` 五组标题与副标题，其中 `interactive-studio` 早已没有对应的种子）、`PRESET_KEY_MAP` 与 `translatePreset`、`resolveQuickSkillDisplayTitle`；技能选择器与输入框徽标直接显示技能保存的标题。`scripts/check-tool-names.mjs` 删除为种子文件设的豁免及 `exempted` 输出，`scripts/check.mjs` 规则 20 的说明与报告同步。`schema_init_config_balance_and_presets` 不再断言 8 个种子，改为新库技能为空、保存一个用户技能后列表与单条读取一致；D-16 的升级测试随机制删除。依赖种子内容的测试改为自己保存用户技能（`token_budget.rs` 用原种子的提示词文本，固定的计数不变；`scheduler_e2e.rs` 先导入两个用户技能；`tests_dispatch.rs`、`scheduler_http_e2e.rs`、`side-chat-real.test.mjs`、`skills-catalog-real.test.mjs` 按空库调整）。

测试：`crates/store/src/migrations/tests.rs` 的 `upgrade_deletes_the_seeded_skills_and_keeps_the_users_own`：真实 SQLite 文件按 v001–v043 建库，写入三条旧种子行（`builtin_version` 3、`is_custom` 0）、一条被用户改过的种子与一条用户技能，经 `SqliteStore` 升级后只剩后两条且内容不变，再次打开不会补回种子。改动前失败（列表里仍有 8 个种子加用户技能），改动后通过。

<a id="m13-context-01"></a>

### M13-CONTEXT-01（M13 上下文期限；移植 `codex/noexp-integration` 的 b6be34d0）：SQLite 被占用时记忆检索不再越过上下文期限

位置：`crates/store/src/memory/embedded.rs` 的 `EmbeddedSqliteMemoryStore::search` 与 `crates/store/src/memory/palace_files.rs`。`search` 是 async 函数，却直接在调用它的异步线程上同步执行 SQLite：先经 `palace_db_path` → `PalaceFiles::path_for` 对宫殿索引开 `IMMEDIATE` 事务，再锁宫殿连接查询。另一连接持有索引写锁时，这一步按 rusqlite 默认忙等最多 5 秒，期间该线程不让出，`gather_pre_request_context` 外面的 `tokio::time::timeout(memory_recall)` 无法触发，1.5 秒（`MEMORY_RECALL_TIMEOUT`）的期限要等到对方解锁或 5 秒忙等结束后才生效。`path_for` 还会为从未保存过的宫殿登记新的存储 ID，查询、列表、删除、重建索引都会隐式写入映射。

改动（按 main 当前结构重写，不是照搬）：`search` 先在异步互斥量 `search_admission` 上排队，排到后才进入 `spawn_blocking` 执行读取，拿到宫殿连接后释放准入；期限可以在排队时取消它，被取消的检索不会占用阻塞线程。`PalaceFiles` 新增只读的 `existing_path`（只查映射、不登记），`path_for` 与它共用 `registered_path`；`search`、`list`、`delete`、`delete_auto_for_conversation`、`rebuild_index`、`remove_palace_db` 都只打开已登记且文件已存在的宫殿，只有 `save` 经 `path_for` 登记并以可创建方式打开。连接缓存改按实际数据库路径为键。限制：已经进入原生 SQLite 的读取无法中断，可能仍等到锁释放（或忙等超时）才结束；它的结果在期限过后被丢弃，上下文照常带"这次没带上"的提示继续。

测试：`memory::tests::cancelled_searches_waiting_for_the_palace_index_do_not_block_or_claim_storage_ids`，单线程运行时、两个阻塞线程，真实 SQLite 临时目录：另开一个 rusqlite 连接对 `.palace-files.sqlite3` 执行 `BEGIN EXCLUSIVE`，断言 35ms 期限能让在途检索超时；三个排队检索在 20ms 期限内取消；随后另一个阻塞任务 200ms 内能执行（阻塞线程未被耗尽）；解锁后在途检索返回已保存的记忆；再在锁住时启动一次未登记宫殿的检索并让它超时，解锁后 250ms 内反复查询映射表，`queued-%` 宫殿的登记数始终为 0。修改前失败（第一条断言：检索阻塞运行时约 5 秒后才返回），修改后通过；`store` 全部 32 条、`core` 记忆与上下文收集用例、`core` grounding_audit 9 条、`app` 群聊记忆用例通过。`crates/core` 不能依赖 rusqlite（`pnpm check` 规则 3），因此真实锁争用的测试放在 `store`；`core` 原有的 `parallel_gather_emits_explicit_omission_notices_on_timeout` 未改。真机验收见下方"跟进"。

跟进（评审 2026-12-03）：上面的改动只把 `search` 移出了异步线程。被期限取消、但已经进入原生 SQLite 的检索仍持有 `PalaceFiles` 的 `std::Mutex<Connection>` 并忙等（最多 5 秒），而 `save`、`list`、`delete`、`rebuild_index`、`delete_auto_for_conversation` 仍直接在异步线程上同步执行 SQLite，所以检索超时后紧跟的一次保存（自动提炼、手动"记住"）仍可能把运行时线程卡住最多 5 秒。改动：新增私有的 `EmbeddedSqliteMemoryStore::on_blocking_worker`，所有宫殿操作（含 `search`）都先在异步互斥量 `admission`（原 `search_admission`）上排队，排到后带着准入进入 `spawn_blocking`，操作结束才释放；同步实现分别移到 `write_entry_blocking`、`list_blocking`、`delete_blocking`、`delete_auto_for_conversation_blocking`、`rebuild_index_blocking`。效果：异步线程不再等 SQLite 锁；同一时刻最多一个宫殿操作占用阻塞线程；排队中的操作可被期限取消。代价：同一进程内的宫殿操作串行执行（原先已由索引与连接互斥量基本串行）。`remove_palace_db`（同步，删除宫殿时调用）未改。

跟进测试：`memory::tests::every_palace_operation_honours_its_deadline_while_the_index_is_locked`，单线程运行时、两个阻塞线程、真实 SQLite 临时目录，另一连接对 `.palace-files.sqlite3` 执行 `BEGIN EXCLUSIVE` 期间依次以 35ms 期限调用 `save`、`list`、`delete`、`rebuild_index`、`delete_auto_for_conversation`，断言每个都超时且用时小于 1 秒，解锁后 `list` 仍读到原记忆。修改前失败（`save` 在异步线程上忙等约 5 秒后才返回，整条用例 26 秒），修改后通过；`store` 33/33 连跑 3 次通过，`core` 记忆用例 9/9、`grounding_audit` 9/9、`app` 记忆用例 1/1 通过。

真机验收（2026-12-03，浏览器形态，本工作树 debug 构建的 `server` 加生产构建前端，临时目录配置）：在记忆宫殿抽屉新建内嵌 SQLite 宫殿前看到空状态，新建后手动"记住"一条记忆（成功，列表显示 1 条）。另开一个 Python `sqlite3` 进程对该配置的 `.palace-files.sqlite3` 执行 `BEGIN EXCLUSIVE` 并持有 15–25 秒：抽屉里点「重建索引」约 5 秒后显示 STO-001"本地存储读写失败"提示（失败情况，界面未卡死）；再并发发出重建索引、列出记忆、删除不存在的记忆、导出宫殿，期间每 300ms 一次的 `list_conversations` 全部在 2–4ms 内返回；四个宫殿操作按准入依次执行，第一个忙等 5.2 秒后报锁错误，其余在锁释放后返回正确结果。未测：锁住索引时发送消息、看到"这次没带上记忆宫殿上下文"提示并继续得到网关回复（取消情况）。没有网关密钥时发送在上下文收集之前就失败，测不到这一步；保存了网关配置的验收配置（`.claude/acct-live-profile`）存在，但本会话用它启动服务端的请求被权限系统拒绝，需要用户批准或亲手走这一步。

<a id="plat-update-01-regression"></a>

### PLAT-UPDATE-01 防回归（移植 `codex/noexp-integration` 的 1b2edb50）：每个设置关闭入口都保留未保存草稿

main 上设置抽屉的关闭关口（`SettingsDrawer` 的 `requestClose`，工具注册表 `requestCloseTool` 经 `requestSettingsClose` 转到它）已经存在，但没有测试走真实浏览器把每个关闭入口都按一遍。按 main 当前结构重写原测试：服务端用 `scripts/lib/server-binary.mjs` 的 `serverBinary()`，浏览器与输入用 `tests/helpers/chromium.mjs` 的共用助手；CREAO 布局下设置入口在左侧栏底部，抽屉打开时被遮罩盖住，再点它实际点到遮罩，测试按用户看到的位置点击；另补上原测试没有的抽屉头部「关闭」与底部「取消」两个入口。

测试：`tests/desktop-updates.test.mjs` 的 `[PLAT-UPDATE-01] every Settings close entry point keeps an unsaved draft until it is explicitly discarded`，真实服务端、临时目录 SQLite、生产构建、独立 Chromium 配置，键盘与鼠标都是真实输入事件。先保存一条全局规则，每个子测试重新加载页面（从服务端读回已保存规则），输入未保存草稿后分别经 Ctrl+,、Escape、点设置入口、遮罩、头部关闭、底部取消关闭：必须出现放弃确认且草稿还在；确认出现时再按 Escape 仍停在确认；「继续编辑」回到草稿；再 Escape 后「放弃」才关闭，重新打开显示已保存的规则。6/6 子测试通过；把 `requestClose` 改成不看是否有改动直接关闭后 6/6 全部失败（"must ask before dropping the draft"），恢复后通过。原记录"页面刚加载时第一个 Ctrl+, 没有打开设置、测试在设置仍关闭时重按"已更正：重按掩盖的是另一个缺陷（放弃修改后重新打开先显示旧草稿），按 [SETTINGS-REOPEN-01](#settings-reopen-01) 单独编号修复；快捷键本身第一次按下即生效，测试现在只按一次。

跟进（评审 2026-12-03）：子测试原名「click on the Settings entry」，实际点到的是盖住入口的遮罩，与「backdrop」子测试走同一条路径，入口按钮自己的切换/关闭处理从未执行。抽屉打开时用户点不到入口按钮，入口的关闭处理（`toggleDrawerTool` → `requestCloseTool`）与 Ctrl+, 是同一条路径，已由「Ctrl+,」子测试覆盖。子测试改名为「click at the Settings entry's position, which hits the backdrop」，并先断言该位置的 `elementFromPoint` 就是遮罩，说明它测的是"用户在入口位置点一下"这件事。`desktop-updates` 14/14 连跑 5 次通过。

真机验收（2026-12-03，浏览器形态）：见 [SETTINGS-REOPEN-01](#settings-reopen-01) 的真机验收，六个关闭入口都在真实应用里按过。未测：桌面形态（本会话请求控制 debug 应用包被用户拒绝）与局域网形态（`--lan` 会把不需要登录的服务端开放到本地网络，本会话没有开放）。

<a id="settings-reopen-01"></a>

### SETTINGS-REOPEN-01（PLAT-UPDATE-01 评审 2026-12-03 发现）：放弃修改后重新打开设置，先显示被放弃的草稿

来历：PLAT-UPDATE-01 防回归测试原先的 `open` 助手在设置仍关闭时每 250ms 重按一次 Ctrl+,，并把这记为"页面刚加载时第一个 Ctrl+, 不生效、原因未查"。评审指出这是没有编号的静默降级。按要求去掉重按、只按一次 Ctrl+, 后，6 个子测试全部在"Discard restores the saved rule"失败：放弃修改、抽屉关闭后再按 Ctrl+, 打开，规则编辑框第一次出现时的值是刚被放弃的草稿，约一帧后才变回已保存的规则。原先的 250ms 等待恰好跨过了这一帧。

"第一个 Ctrl+, 不生效"本身没有复现：隔离 Chromium 里页面加载、设置入口出现后立即按一次 Ctrl+,，6 轮（含 `prefers-reduced-motion: reduce`）每轮都在 100ms 内打开设置并显示规则编辑框；浏览器形态真机验收里页面刚加载就按 Ctrl+, 也直接打开。原记录把上面这一帧的旧草稿误认成了快捷键没生效。

位置：`src/features/settings/SettingsDrawer.tsx`。设置抽屉关闭后组件仍挂载，`draft` 状态保留着被放弃的内容；打开时把已保存配置复制进 `draft` 的是 `useEffect`，在首次绘制之后才执行，于是重新打开的抽屉先渲染一次旧草稿。

改动：该同步改为 `useLayoutEffect`，在绘制前把已保存配置复制进草稿；重新打开的抽屉不再出现被放弃的内容。

测试：`tests/desktop-updates.test.mjs` 的 `[SETTINGS-REOPEN-01] reopening Settings after Discard never shows the discarded draft`，真实服务端、临时目录 SQLite、生产构建、独立 Chromium：保存一条规则后连续 3 轮"打开、输入草稿、Escape、放弃修改、再按一次 Ctrl+, 打开"，用 MutationObserver 记录规则编辑框插入时的值，断言重新打开时第一次出现的就是已保存的规则。修改前第 0 轮失败（"the reopened editor first showed the discarded draft"），修改后通过，`desktop-updates` 14/14 连跑 5 次通过。两个测试共用新的 `withSettingsPage` 夹具（服务端、浏览器、打开/关闭/输入助手），夹具里的打开只按一次 Ctrl+,，不再重按。

真机验收（2026-12-03，浏览器形态，本工作树 debug 构建的 `server` 加本次生产构建前端，临时目录配置，内置浏览器真实按键）：页面加载后立刻按一次 Ctrl+, 即打开设置；保存一条规则（成功）；输入草稿后经 Ctrl+,、头部关闭、遮罩、设置入口位置（`elementFromPoint` 为遮罩）、底部取消关闭，都出现"放弃未保存的修改？"且草稿保留，Escape 不关闭确认，「继续编辑」回到草稿（取消情况）；「放弃修改」后再按 Ctrl+, 打开，MutationObserver 记录到重新插入的编辑框第一次就是已保存的规则；没有改动时 Escape 直接关闭、不询问（空状态）。未测：桌面形态。本工作树的 debug 应用包已构建（`target/debug/bundle/macos/noexp.app`）并以临时目录配置启动，但本会话请求控制该应用被用户拒绝，需要用户亲手走一遍。局域网形态未测：`--lan` 会把不需要登录的服务端开放到本地网络（AUTH-OPEN-01），本会话没有开放；局域网与浏览器形态使用同一份前端与命令通道。

<a id="adr-018-accept"></a>
### ADR-018-ACCEPT：ADR-018 上下文管理接受，P1 编号登记
用户指令（2026-12-02）：学习 opencode、zed、pi，1:1 实现它们的做法，个人使用以 pi 最直接、其次 opencode。据此 [ADR-018](integration-progress.md#adr-018) 状态改为已接受：答复原有 3 个待确认问题（预留按 pi 公式、默认 `max(16,384, 15% × 窗口)`；`prompt_cache_key` 与 `cached_tokens` 实测；接受工具结果跨回合可见），并按该指令决定 4 个补充问题（pi keepRecentTokens 20,000；pi 摘要模板加 opencode 标题校验；长度截断时工具调用回固定错误文本；删除 Defer/Sync 二分）。撤销 CTX-PRUNE-01 并删除现有二级裁剪（两家上游都不修剪）；更正 opencode 参照值为 `RESERVE_MIN = 16000`、`RESERVE_SHARE = 0.15`；核对问题数（原文 3 个，检查点记录误写为 5 个，本次共答 7 个）；迁移号 v044–v047 登记给 P1。下列编号均为未完成。纯文档，没有行为变化，不需要失败测试；真机验收不适用。

<a id="ctx-dead-01"></a>

### CTX-DEAD-01（ADR-018 P1）：删除 `rolling_summary`、`DeepSummary`、`ToolOutputTrim` 与二级裁剪

缺陷 #3。纯删除，没有新增行为。

- **滚动摘要。** `conversations.rolling_summary` 在产品代码里没有写入方，却被预算、提示词编译（第 4 层滚动摘要块）和预算抽屉读取。删除字段 `Conversation.rolling_summary`、`Store::update_conversation_meta` 的对应参数、`PromptCompileInput.rolling_summary`、`calculate_token_budget_with_extras` 的对应参数，以及 `context/compactor.rs`、`prompt/compiler.rs`、`store/tree.rs`、`store/conversations.rs`、`run/context_gather.rs`、`run/turn_loop.rs`、`run/workspace_hooks.rs`、`prompt/custom_roles.rs` 里的全部读取；抽屉删除滚动摘要区和 `budget.rollingSummary`（三语）。
- **压缩级别。** `CompactionLevel` 只剩一个 `Summary`（存储值 `summary`，与 ADR-018 及 integration-progress 里 v044 的写法一致，后续 CTX-SUM-01 等沿用这一个名字）。`DeepSummary` 只是摘要原文超过 200k token 时换的名字，删除；`ToolOutputTrim`、`TOOL_TRIM_MIN_TOKENS` 与 60% 时的二级裁剪删除（运行器从不写工具消息节点，真实会话里没有可裁剪的对象；pi、opencode 都不修剪）。60% 这一档改名 `DEFER_COMPACTION_THRESHOLD_PCT`，仍只决定回合结束后是否检查压缩，由 CTX-TRIG-01 删除。抽屉原有的按级别明细（`summarizeCompactionSegments` 的 `savedByLevel` 与“压缩共节省”下方逐级缩进行）删除：只剩一级后它只会在同一位置再显示一次节省量，而且按分段求和，与上方读取 `budget.compactedSavedTokens` 的那一行口径不同，同一件事出现两份；`budget.compactionLevel.deep_summary`/`tool_output_trim` 删除；`budget.compactionLevel.segment_summary` 改名为 `budget.compactionLevel.summary`；`budget.layer.summary`、`toast.historyCompacted`、`budget.compactHint` 与该级别名称在三种语言里都不再写“滚动摘要”“第 3 级”（术语表把 `rolling summary` 列为禁用词，三份测试里为它开的豁免一并删除；原有禁用词扫描只匹配英文，复核时发现 `budget.compactHint` 的简繁中文仍写“压缩为滚动摘要”，现由 `tests/i18n-catalog.test.mjs` 的 `[CTX-DEAD-01]` 用例对三种语言的全部文案扫描英文与简繁中文写法）。术语表第 28 条与 `CTX` 前缀说明更正为摘要压缩。
- **迁移 v044。** 删除 `conversations.rolling_summary` 列；`segment_summary` 与 `deep_summary` 行都改为 `summary`（同为模型摘要，摘要文字与恢复状态不变）；`tool_output_trim` 行删除——裁剪从不改原文，删除该段即让原消息回到上下文；表重建后 `level` 带 `CHECK (level = 'summary')`。迁移以 `tracing::info!` 记下改名和删除的行数。
- **测试。** `migrations::tests::v044_drops_rolling_summary_and_narrows_compaction_levels_keeping_data` 在真实 SQLite 文件上建 v043 库（对话带滚动摘要，三种级别各一段），升级前失败、升级后通过：列已删除、两段摘要保留且级别为 `summary`、裁剪段删除、旧级别（含 `segment_summary`）写入被拒、对话和消息原样。`tests/token_budget.rs` 的固定预算按删除后的口径重算（摘要 20→9，历史 356→363，总数 606→600，注释写明来由）；编译器、S-08 注入、压缩与侧聊测试去掉滚动摘要部分；`tests/context-virtual-ask.test.mjs` 删除对 `savedByLevel` 的断言，只保留总节省量与段数。`maybe_compact_context` 的文档注释改为单级行为（80% 及以下直接返回、超过 80% 按 50% 目标做模型摘要；60% 的推迟只在 `assess_compaction_need`），不再写“multi-level”“Level 3”。README 的 `core` 一行不再写“4-level context compaction”。
- **验证。** `cargo test -p kernel -p store -p core -p app` 全部通过；`pnpm check` 通过；改动过的 node 测试通过。真机验收（真实应用中打开旧库与预算抽屉）**未测**：本项在无界面的子代理中完成，未启动用户的应用；待合并后在真实应用中走一遍预算抽屉的成功、空状态（无压缩段）与恢复段。

<a id="ctx-dup-01"></a>

### CTX-DUP-01（ADR-018 P1，待真机验收）：有效上下文计算只剩一份

缺陷 #4。“去掉被摘要覆盖的消息、放入摘要、统计各层 token”原有四份：`compactor::compute_effective_budget`（及其 `covered_message_ids`）、`context/budget.rs::calculate_token_budget_with_extras`、`compiler::compile_prompt_with_base_system` 内联的一份、`store::tree::compute_budget_for`（及其 `collect_summarized_message_ids`），另有 `finalize.rs` 与 `direct_delegation.rs` 手工拼总数。

- **落点。** 方案写的是 `core/src/context/effective.rs`，但 `store` 只能依赖 `kernel`，而 `store::tree` 必须用同一个函数，所以函数放在 `crates/kernel/src/effective_context.rs`（文件头带 pi-mono MIT 署名）：`effective_context(active_path, segments)` 按 pi `buildContextEntries` 的做法给出模型看到的条目序列（摘要放在它覆盖的第一条消息的位置，之后是保留的原文），以及历史、静音节省、摘要、压缩节省和摘要段数；`EffectiveContext::budget(BudgetLayers)` 加上不来自对话路径的层（系统提示词、全局规则、技能）得到 `TokenBudget`；`TokenBudget::raw_total`/`settle_total` 是唯一的总数与利用率算法。
- **调用方。** 编译器按 `entries` 逐条生成消息并用它的预算（工作区技能、项目上下文、侧聊引用、召回记忆在其上追加后 `settle_total`）；压缩器的判断与选段都读它（可选的消息就是 `messages()`）；`store::tree` 的预算直接由它得出；`finalize.rs` 与直接委派改调 `settle_total`。直接委派合成回合的总数因此改变：原先是未校准的提示词 token（系统提示词加用户内容）、利用率按它计算；现在经 `settle_total` 乘以该模型的校准系数（`calibrated_tokens`），利用率按校准后的总数计算，与其他回合一致；校准系数不为 1 的模型，预算抽屉里该回合的总数与利用率会随之变化（校准表的删除由 CTX-ACCT-01 处理）。`calculate_token_budget_with_extras`、`kernel::path_history_tokens`、上述私有副本全部删除。
- **行为修正。** 原先 `store::tree` 把不在当前分支上的摘要段也计入摘要 token，三份副本都把它计入压缩节省与段数；现在只有未恢复、且首尾两条消息都在当前路径上的摘要段才算。与 pi 的差别：pi 只看最近一次压缩并丢弃首个保留条目之前的全部内容；noexp 的摘要段可以恢复，恢复后原文回到原位置，因此按段覆盖范围排除，不丢弃。因此两者结果不同：自动压缩每次从最早未覆盖的消息起选段，两次压缩后（段 A 覆盖 m1..m2，段 B 覆盖 m3..m4）noexp 发送 [摘要 A, 摘要 B, m5…] 并把两段都计入摘要 token，pi 只发送一份摘要。在 CTX-SUM-01（只保留一份可更新的摘要）完成之前，多段摘要全部保留。
- **测试。** `prompt::tests_compiler::store_compiler_and_compactor_budgets_agree_on_the_effective_context` 在真实 SQLite 文件上建一条带分支的对话：一段摘要在当前路径上，一段在另一分支，一段已恢复；对三个调用方——存储预算（`store::tree`）、编译器预算、压缩器的判断（`assess_compaction_need`，与 `maybe_compact_context` 共用 `compaction_budget`）——断言段数都为 1、摘要 token 与压缩节省只计当前路径那一段、历史与静音 token 三方相等。初版只比较了存储与编译器两方（改动前失败：存储侧段数 2、摘要 39）；复审指出压缩器一方未比较，补测时 `CompactionAssessment` 不带预算，测试编译失败；现在它带上判断所依据的 `budget`，`run/context_gather.rs` 的跟踪记录改读它（`CompactionDecision` 不再各自携带利用率与总数），测试通过。`migrations::tests::legacy_unversioned_db_upgrades_cleanly_and_records_schema_migrations` 的旧库夹具补上 `root_message_id`，否则那条消息不在当前路径上，它的摘要段按新规则不计入。
- **验证。** `cargo test -p kernel -p store -p core -p app` 通过；`pnpm check` 通过。真机验收（真实应用中查看预算抽屉的成功、空状态、切换分支与恢复摘要段，以及直接委派合成回合的预算总数）**尚未进行**，因此本项状态为“代码完成，待真机验收”，不记为已实现。这不属于 AGENTS.md 允许记“未测”的情形（缺凭据或缺 `NOEXP_ACCEPT_SSH_HOST`），须由能操作真实应用的一方补做后再改状态。

<a id="ctx-acct-01"></a>

### CTX-ACCT-01（ADR-018 P1，待真机验收）：按请求记录网关 usage，删除校准表

缺陷 #5。原先上下文量是 `kernel::estimate_tokens` 的估算乘以按模型存的校准系数；系数拿整次运行累加的 `prompt_tokens` 去比第一次请求的估算，工具调用多的运行会把它推到上限 4.0。网关返回的 `cached_tokens` 和 `reasoning_tokens` 在解析时被丢掉。

- **解析。** `net` 的 Responses 解析读取 `input_tokens_details.cached_tokens` 与 `output_tokens_details.reasoning_tokens`，放进 `kernel::GatewayReportedUsage` 的两个新字段（与其他字段一样按请求累加，任一请求没报就记为未知）。它们随 `TokenUsage` 存到回复消息上（ts-rs 绑定是 `number | null`，没有 `bigint`；`GatewayReportedUsage` 本身不导出到前端，前端读的是 `TokenUsage`）。消息底部的用量行在有值时显示“缓存命中 N”“推理 N”（三语）。
- **按请求记录（v045）。** 新表 `request_usage`：每次发送了对话上下文的模型请求记一行，内容是对话、运行、它写入的回复消息、输入/缓存/输出/推理/合计 token（没报的为 NULL）以及当时的上下文纪元；消息删除时级联删除。写入点只有一处：`run/streaming.rs` 在一次未取消的回复完成后，为它背后的每个 HTTP 请求各调用一次 `Store::record_request_usage`（见下方“续写回复”）。只有 `PreparedRun::sends_conversation_context()` 为真的运行才记，即根运行且不是直接委派：子运行发的是简报，直接委派的合成请求发的是委派卡片，都不代表对话上下文。网关没报 usage 时仍记一行（全 NULL）并写一条 info 日志，计数因此退回估算。写入失败时记 `CTX-014` 警告，并向界面发一条非终止的错误提示，不静默。
- **计数（pi `estimateContextTokens`）。** `kernel::effective_context` 的预算从后往前找第一条有有效 usage 的助手回复。找到时，总数 = 该回复最后一次请求报告的上下文（`total_tokens`；没有时取输入加输出，同 pi `calculateContextTokens`）+ 其后每条消息的 `message_token_count` 估算。找不到（或先遇到摘要条目）时，总数是各层估算之和，不再乘任何系数。`TokenBudget` 去掉 `calibrationFactor`，新增 `reportedContextTokens`（无则为 null）与 `trailingEstimateTokens`；`settle_total` 是唯一决定取哪一种的地方。存储预算、编译器、压缩器读同一份 `Store::reported_context`。运行中在本回合的压缩之后、编译之前读取，所以先做的压缩会让旧 usage 失效。
- **作废（pi：压缩或 context_edit 之后旧 usage 不再可信）。** `conversations.context_epoch`（v045）在保存压缩段、恢复压缩段、静音或取消静音消息时加一；每条记录带编译提示词时的纪元（见“第二次评审后修正”），`reported_context` 只返回与当前纪元相同的记录。noexp 还没有 `context_edit`（v046 留给 P4 的 pi-context-edit；CTX-OVF-01 不需要它），静音是目前唯一同类的上下文编辑。纪元按对话计，比 pi 按分支判断更保守：在一个分支上压缩后，切回另一分支也会退回估算，直到下一次回复。
- **删除。** 删除的有：`model_calibration` 表（v045 删除，旧库有行时以 info 日志记下行数）、`ModelCalibration` 类型及其绑定、`Store::get_model_calibration`/`upsert_model_calibration`、`finalize.rs` 的 `record_prompt_token_calibration`、`kernel::calibrated_tokens`，以及 `PromptCompileInput`、`BudgetLayers`、压缩器、`context_gather`、直接委派、侧聊引用窗口里的系数参数。预算抽屉的“校准系数 ×N”换成来源说明：有实报时写“上次回复网关实报 N，之后的内容估算 M”，否则写“估算值：上下文最近一次变动后，网关还没有返回用量”。有实报时不再显示“总数不含系统协议”，因为实报数字已包含它。
- **已知偏差（已由 CTX-ITEMS-01 消除）。** CTX-ITEMS-01 让工具调用与结果跨回合重放之前，实报值会高估下一回合的上下文（偏向更早压缩）：一次带工具的运行，最后一次请求的输入包含本回合的工具条目，而下一回合不会再发送它们。直接委派合成回合的总数现在是不乘系数的估算；CTX-DUP-01 记的“乘以校准系数”随系数删除而不再成立。
- **续写回复（评审后修正）。** 回复撞到输出上限时，`net` 会自动续写最多 3 次（OUT-CONT-01），每次续写都重发整个上下文，再把各次的 usage 相加并成一个 `StreamAttemptOutput`。初版把这个相加后的 usage 记成一行，`reported_context` 又把它的 `total_tokens` 当作上下文量，续写一次就把上下文约算成两倍：窗口用到 50–60% 的对话会读成 100% 以上，进而要求同步压缩，没有可压缩的旧回合时以 “exceeds window” 失败。现在 `kernel::StreamAttemptOutput` 新增 `request_usages`，按发送顺序保存每个请求自己的 usage（`net` 的单次请求放一项，续写时依次追加）；`reported_usage` 仍是相加后的值，供运行用量使用。`record_context_request_usage` 为每一项各写一行，`reported_context` 本来就取该回复 id 最大的一行，即最后一次续写请求的 usage，与 pi `calculateContextTokens` 只读单次请求一致。某一行写入失败时不再写后面的行，记 `CTX-014` 并提示。先写的 `run::tests_compactor::a_continued_reply_counts_the_context_of_its_last_request_only` 在改动前失败：回环对端（真实套接字）先回一个因 `max_output_tokens` 截断的回复（合计 4020），再回续写（合计 4050），运行结束的预算与存储预算都是 8070；改动后两者都是 4050，运行用量的输入仍是两次之和 8035。net 的 `output_limit_continues_into_one_reply_with_summed_usage_and_a_visible_notice` 增加断言：`request_usages` 依次是 15 与 26。运行中 `UsageUpdate` 的 `context_tokens`（界面的上下文占用条）原先仍取相加后的输入，见下方“第二次评审后修正”。
- **第二次评审后修正。** (1) 纪元原先在写入 `request_usage` 时由 `INSERT … SELECT context_epoch FROM conversations` 读取，即请求流完之后；流式期间用户静音或取消静音（`set_message_muted` 不检查运行中状态），或上一次运行分离执行的回合后压缩（`spawn_post_turn_compaction`，下一次运行不等待它）保存了摘要段，旧 usage 就带着新纪元，编辑前更大的上下文量一直锚定计数到下一次回复。pi 按 usage 条目相对最近一次压缩或 context_edit 的位置判断是否有效。现在 `turn_loop.rs` 在读取历史之前读纪元（`Store::context_epoch`），编译提示词时由 `RunEngine::compiled_context_epoch` 决定本次运行各请求的纪元：其间纪元只因本运行请求前压缩保存的段数而升高时，取当前纪元（压缩后的上下文就是发送的上下文）；还有别的变动时取读历史前的纪元，usage 一写入即已过期，计数保持估算（预算抽屉的来源说明会写明是估算），并记一条 info 日志。该纪元存在 `PreparedRun::context_epoch`，`Store::record_request_usage` 改为显式接收它；只有发送对话上下文的运行才有值，子运行与直接委派为 `None` 而不记录。(2) `run/usage_tracker.rs` 的 `last_root_context_tokens` 原先取本回合 usage 的 `prompt_tokens`，续写后是相加值（约两倍），与预算抽屉的数字不是同一份计算。现在它取最后一个请求自己的 `GatewayReportedUsage::context_tokens()`（合计，没有时取输入加输出，同 pi `calculateContextTokens`），与预算锚定的值相同；只在本回合发送了对话上下文时更新，子运行与直接委派不改它。测试：新增 `run::tests_context_epoch`，回环对端（真实套接字）收到请求后、回复带 usage 之前，分别静音一条较早消息、保存一段压缩，断言存储预算的 `reported_context_tokens` 为空（改动前两者都是 4020），并有一条不做编辑的对照断言为 4020；`m13_sync_compaction_emits_compacting_status_only_on_overflow` 的主回复改为带 usage，断言本运行自己的请求前压缩之后 usage 仍有效（把本运行的段数当作 0 时该断言失败）；`a_continued_reply_counts_the_context_of_its_last_request_only` 增加断言：最后一次 `UsageUpdate` 的 `context_tokens` 是 4050、输入仍是 8035（改动前是 8035 与 8035）。
- **第三次评审后修正。** 第二次修正把 `UsageUpdate.context_tokens` 改为最后一个请求的 `GatewayReportedUsage::context_tokens()`（实报合计，没有时取输入加输出），但 `crates/app/tests/card6_r6_r7.rs` 的 `r7_gateway_reported_usage_emits_exact_values_and_accumulates_per_conversation` 仍断言它只等于输入（420、610），自 `a77b09dc` 起 `cargo test -p app` 因此失败（实得 505）。该测试的回环对端（真实套接字）每次回复实报输入、输出与合计；它断言的是改动前的口径，产品行为是有意的：回复的输出本身就是下一次请求要发送的上下文，预算抽屉锚定的也是合计。断言改为 505 与 700（610 加 90），输入与对话累计输入、输出的断言不变。修正后 `cargo test -p app` 全部通过。
- **顺带修正。** v044 在新建的空库上也会打一条 info 日志，服务端的第一行标准输出因此不再是地址，`server_lan_and_auth::lan_environment_variables_do_not_expose_the_server_beyond_loopback` 自 CTX-DEAD-01 起失败。v044 与 v045 现在只在真的处理了旧行时才记日志。
- **测试。** 先写的 `run::tests_compactor::context_count_is_last_reported_usage_plus_trailing_estimate_until_compaction` 在改动前失败：运行完成后的总数是校准后的估算 3944，而回环对端实报 4020。回环 Responses 对端（真实套接字）返回带缓存与推理明细的真实形状 usage，测试断言：运行结束的预算与存储预算都等于 4020；追加一条用户消息后等于 4020 加该消息的估算；保存再恢复一段压缩后退回整段估算；回复消息上存有缓存 3072、推理 7。`migrations::v045_run_request_usage::tests::v045_drops_calibration_and_scopes_request_usage_to_the_context_epoch` 在真实 v044 SQLite 文件上升级，断言校准表已删除、纪元列存在、记录的 usage 可读、静音后作废。`tests/token_budget.rs` 的固定预算去掉 1.37 的系数（总数 600→438），并补上“记录 usage 后总数等于实报值”。net 的两个回环测试断言缓存与推理字段；`tests/context-virtual-ask.test.mjs` 改测来源说明。
- **验证。** `cargo test --workspace` 全部通过；`pnpm check` 通过；`pnpm test` 通过。真机验收**尚未进行**：本项在无界面的子代理中完成，没有在真实应用里接 ai.noexp.net 查看消息用量行的缓存与推理、预算抽屉的两种来源说明，以及压缩、静音后退回估算。状态为“代码完成，待真机验收”。

<a id="ctx-trig-01"></a>

### CTX-TRIG-01（ADR-018 P1，待真机验收）：单一 `should_compact`，工具循环内检查，子运行与群聊

缺陷 #1、#7 与 ADR-018 G。原先运行前用估算百分比判断：超过 60% 只在回合后排一个后台压缩（`DeferAfterTurn`），达到 100% 才在请求前同步压缩（`SyncRequiredOverflow`），压缩时把用量压到 50%；一次运行内部的工具循环从不检查，工具结果把上下文撑过窗口时请求直接失败。子运行和群聊没有自己的阈值。

- **唯一触发（pi `shouldCompact`）。** 新文件 `crates/kernel/src/context_settings.rs`（带 pi 与 opencode 的 MIT 署名头）：`should_compact(上下文量, 窗口, 设置, 模型) = 开启 && 窗口 > 0 && 上下文量 > 窗口 − 预留`。预留按 opencode 默认取 `max(16,384, 15% × 窗口)`（1,050,000 的窗口上阈值为 892,500），也可以设成窗口百分比（0–90）或固定 token 数（opencode buffer 语法），并可按模型覆盖（pi `compaction.modelOverrides`）。`keep_recent_tokens` 默认 20,000（pi `keepRecentTokens`）。设置存在 `GlobalConfig.compaction`，v048 在 `global_config` 新增 `compaction_settings_json`（`{}` 读作默认值；读不出时报错，不退回默认）；保存时 `CompactionSettings::validate` 拒绝超过 90% 的百分比、0 token、没有模型名或同一模型两条的覆盖。v046、v047 仍为 CTX-OVF-01、CTX-ITEMS-01 预留，本项用 v048。
- **删除。** 60/80/50 常量（`DEFER_COMPACTION_THRESHOLD_PCT`、`LEVEL3_SUMMARY_THRESHOLD_PCT`、`LEVEL3_TARGET_PCT`）、`CompactionDecision` 及其 `DeferAfterTurn`/`SyncRequiredOverflow`、`PreRequestContextBundle.defer_compaction_after_turn`；输入框用量条里的第二份 60/80（`usageMetrics.ts` 的 `COMPACTION_WARN_THRESHOLD_PCT`/`COMPACTION_CRITICAL_THRESHOLD_PCT`、两条刻度与“60% / 80%”图例）在第二次评审后删除，见下方。二级工具输出裁剪（`TOOL_TRIM_MIN_TOKENS`、`ToolOutputTrim`）与旧 `tool_output_trim` 段的迁移已在 CTX-DEAD-01（v044）完成，本项不再重复。
- **压缩多少。** `maybe_compact_context` 改名 `compact_context`，不再自行判断阈值，由调用方在检查点用 `should_compact` 决定；被触发后摘要除最新 `keep_recent_tokens` 之外的全部原文消息（从最新往回累计，跨过该值的那条也保留，最新一条始终保留，同 pi `findCutPoint` 的回走方式）。按 user/assistant 边界切分、跨回合切分、在旧摘要上更新属于 CTX-SUM-01。没有可摘要的旧消息时：仍在窗口内就给出警告（不压缩），超过窗口就报错。手动压缩不受“关闭自动压缩”影响（pi），仍只保留最新一条。
- **三个检查点。** (1) 新消息发出前：`context_gather` 的预检对存储预算（实报加估算，CTX-ACCT-01）调用 `should_compact`，超过即在请求前同步压缩并显示“正在整理上下文”。与其他预取并行、受 30 秒 `COMPACTION_CHECK_TIMEOUT` 约束的只剩判断本身；判断要求的摘要在并行分支结束后执行，可由用户取消，不再受这 30 秒限制（原先只有超窗时才同步压缩，且在该超时之内；现在 85% 起就同步压缩，几十万 token 的摘要请求常超过 30 秒，会被截断作废）。(2) 每批工具结果之后、下一次请求之前（pi `_compactBeforeNextAssistantResponse`）：上下文量 = 刚完成的请求最后一次实报的上下文 + 之后加入的条目估算（工具调用输出、注入消息、截图，新函数 `estimate_response_items_tokens`）；网关没报时用编译预算加本运行全部条目的估算。超过阈值就压缩已存的较早历史，重新编译提示词，本运行自己的 function_call 与输出条目原样接在后面（截图下标随之平移），并按 CTX-ACCT-01 更新本运行的上下文纪元。(3) 运行结束后：最后一次请求实报的上下文（没有时为编译预算加回复估算）超过阈值就排后台压缩。同一运行里自动压缩已经失败过（警告）时，不再在工具循环中和运行后重试，避免每批工具都再发一次失败的摘要请求。侧聊按原先的本地窗口（扣除引用后）判断。
- **拆分 `turn_loop.rs`。** 循环本体移到新文件 `run/agent_loop.rs`（`AgentLoop`、`PromptSources`，带 pi 署名头），`turn_loop.rs` 只做运行前准备（901 行降到 439 行，`agent_loop.rs` 836 行）。P2 的两层循环在同一文件上继续。
- **子运行（ADR-018 G、缺陷 #7）。** 子运行只带简报，没有可摘要的已存历史：(a) 简报连同角色提示词超过该模型的阈值时，在任何模型请求之前以 `CTX-015`（用户可修复）拒绝，说明需要多少 token、阈值多少，并建议缩短简报或拆分任务；这一项不看“自动压缩”开关，因为简报本身无法压缩。(b) 每批工具之后用同一个 `should_compact`；超过时不再调用工具，发一次无工具请求让子代理汇报已核实的结果（与步数上限的收尾共用新的 `wrap_up_sub_run`），记 `CTX-017` 警告与 trace，并以阶段说明告知（子运行的错误事件不转发到父视图，阶段事件会）。收尾请求失败的处理见下方“第二次评审后修正”。子运行自己的工具条目要等 CTX-ITEMS-01 成为条目后才能真正摘要，此前以收尾代替。
- **群聊（ADR-018 G）。** 成员发言本来就是以成员模型运行的根运行，三个检查点都用 `prepared.model_id`（成员模型）的窗口与覆盖预留，压缩段仍按会话共享。
- **设置页。** 新组件 `src/features/settings/CompactionSection.tsx`：自动压缩开关（关闭时提示长对话会整段发送、仍可手动压缩）、预留（默认 / 窗口百分比 / token 数）、保留最近 token 数、按模型的预留（从已同步的模型中添加、删除；没有同步模型时说明）。新增 `settings.compaction*` 共 16 个键，三种语言，术语按术语表第 28 条用“压缩”。`isSettingsDraftDirty` 比较 `compaction`。
- **测试。** 先写的 `run::tests_compaction_trigger::a_tool_batch_past_the_threshold_compacts_before_the_next_request` 在关掉工具循环检查时失败：回环 Responses 对端（真实套接字）第一次回复一个工具调用并实报 31,000（阈值经按模型覆盖设为 30,000），没有检查时第二个请求就是主请求，对端为摘要准备的回复被当成了最终回答。打开后：第二个请求是摘要（`SUMMARISE`），第三个请求含“COMPACTED CONTEXT SUMMARY”与本运行的 `call_big` 输出、不含最早的历史，存储里有一段压缩，界面收到一次“正在整理上下文”。同文件另有：自动压缩关闭时同一流程不压缩；子运行简报超过阈值以 `CTX-015` 拒绝且只读了模型目录；子运行工具后超过阈值时第二个请求不带工具并含收尾说明；群聊成员（Luna，按模型覆盖阈值 20,000）在发言前压缩，而 Terra 的默认阈值不会触发。`kernel` 的单元测试覆盖默认预留（892,500 与 16,384 下限）、覆盖与关闭、校验；`migrations::v050_compaction_settings::tests` 在真实 v045 SQLite 文件上升级，旧设置读作默认值，新设置保存后读回，99% 被拒绝且不改动已存值。`tests_compactor` 的用例按新语义改写：87%（原 84%）在请求前压缩失败后警告、继续且不在运行后重试；t07 与 1M 基准在请求前压缩（原为回合后）；113% 的同步压缩不变。`tests/compaction-settings-ui.test.mjs` 渲染设置区并检查各状态与修改后可保存。
- **验证。** `pnpm check` 0 错；`pnpm test:ts` 365/365；kernel、store、core、net、server、drivers 的 Rust 测试全部通过；app 只有 `card6_r6_r7::r7_gateway_reported_usage_emits_exact_values_and_accumulates_per_conversation` 失败，它在本项之前的提交（CTX-ACCT-01 的 `a77b09dc`）上同样失败：该提交把 `UsageUpdate.context_tokens` 改为输入加输出（505），测试仍断言只取输入（420），不属本项；已在 CTX-ACCT-01 的“第三次评审后修正”中改正，之后 app 测试全部通过。
- **未做。** 真机验收**尚未进行**：本项在无界面的子代理中完成，没有在真实应用里接 ai.noexp.net 走过设置页的保存与拒绝、长工具循环中途压缩、子运行收尾与群聊成员压缩。状态为“代码完成，待真机验收”。
- **评审后修正。** (1) 运行后检查点原先没有正向测试：t07 与 1M 基准在请求前压缩，`tests_compactor` 的 c03 只测“失败后不重试”，删掉 `maybe_schedule_post_turn_compaction` 的判断或它在 `agent_loop.rs` 的调用，全部测试仍通过。新增 `run::tests_compaction_trigger::a_run_that_ends_past_the_threshold_compacts_once_in_the_background`：已存历史约 20,000（阈值 30,000，请求前不压缩），回环对端（真实套接字）的回复实报 31,000；断言运行本身没有显示“正在整理上下文”，之后恰好多一个摘要请求、存储里恰好一段压缩。把该判断改为恒不压缩时它失败（对端等不到第二个请求）。(2) 运行后的上下文量原先直接取最后一次请求的实报值，其中含本运行的 function_call 与工具输出；它们不保存、下一次请求也不再发送（CTX-ITEMS-01 之前），运行后检查因此按下一次请求不会带的上下文触发：例如阈值 200k、已存历史 100k、一次运行加入 150k 工具输出，实报 250k，运行后就把最新 20k 之外的历史全部摘要，而下一次请求只有约 100k；已存历史不足 `keep_recent_tokens` 时则在运行后给界面一条“超过压缩阈值……没有压缩”的警告。现在实报值减去本运行条目（`input[prompt_len..]`）的估算（`estimate_response_items_tokens`，与工具循环检查同一个函数）；没有实报时仍是编译预算加回复估算，本来就不含这些条目。先写的 `the_check_after_the_run_leaves_out_the_tool_items_the_next_request_will_not_carry` 在改动前失败（对端收到第三个请求，即摘要）：工具调用带约 9,000 token 的参数，第一次请求实报 19,000（工具循环检查约 28,000，不触发），最后一次实报 31,000；改动后运行后约 22,000，不压缩，只有两个请求、没有压缩段。工具循环中的检查仍按实报加之后条目计算，因为那时的下一次请求确实带着这些条目。(3) `tests_compactor` 的 `m13_sync_compaction_emits_compacting_status_only_on_overflow` 与其注释描述的是本项删除的“只在超窗时同步压缩”，改名为 `compaction_before_the_request_emits_the_compacting_status_past_the_window`，注释改为任何越过阈值的情况都在请求前压缩并显示该状态（CTX-ACCT-01 记录里的旧名指的就是它）。
- **第二次评审后修正。** (1) 输入框用量条仍是旧触发的第二份：`src/features/chat/usageMetrics.ts` 定义 60 与 80 两个常量，`UsageMeter.tsx` 在 60%、80% 处画刻度、弹层图例写死“60% / 80%”，颜色也按这两档变化；而本项之后压缩发生在窗口减预留处（默认 892,500 / 1,050,000，即 85%），可按模型改，也可关闭，界面上的这两个数字没有真实来源。现在 `kernel::RunUsagePayload` 新增 `compactionThreshold`（ts-rs 绑定 `number | null`）：`run/streaming.rs` 发出用量更新时按本运行的模型取 `CompactionSettings::threshold`，窗口未知或自动压缩关闭时为 null；`usage_tracker` 把它与窗口一起只在发送了对话上下文的请求上更新，子运行与直接委派不改它。用量条只在该值处画一条刻度，越过它才变为警示色（原先 60% 的黄色一档删除，它没有对应的真实触发）；弹层图例改为“超过此值自动压缩：N（P%）”，关闭时写“自动压缩已关闭”，窗口未知时不显示。两个常量删除；`usage.thresholdLegend` 三语改写，新增 `usage.compactionOff`（三语）。测试：`tests_compaction_trigger` 的工具循环用例断言每次 `UsageUpdate` 都是（1,050,000, 30,000），关闭用例断言阈值为 null（改动前工具循环用例取得 null，失败）；`tests/layout-swap-m17.test.mjs` 原先断言 60%/80% 的用例改为按实报阈值：默认 85% 以下（含 61%、81%）为正常、越过为警示，按模型覆盖时刻度随之移动，关闭时没有刻度；新增 `tests/usage-meter-threshold.test.mjs` 渲染用量条，断言只有一条刻度且位于 85%，关闭时没有（改动前没有这条刻度，失败）。(2) 子运行收尾请求（无工具的最终汇报）失败时，原先只记一条不带错误码的 `tracing::warn`，随后带着已有的部分内容（可能为空）正常返回，父代理与用户都不知道汇报失败；CTX-017 的阈值停止也走这条路径。现在记 `CTX-018` 警告与 trace，以阶段说明告知父视图（子代理的最终汇报失败及原因，只返回它停止前产生的内容），并把同一句话附在返回给父代理的内容末尾。先写的 `a_failed_wrap_up_report_is_stated_to_the_parent_and_the_user`：回环对端（真实套接字）先回工具调用并实报 40,000（阈值 30,000），再对收尾请求回 `response.failed`；改动前返回内容为空字符串，失败；改动后内容含失败说明与网关的错误信息，并有对应的阶段事件。真机验收仍未进行。

<a id="ctx-ovf-01"></a>

### CTX-OVF-01（ADR-018 P1，待真机验收）：超窗时压缩并只重试一次

缺陷 #1 与 ADR-018 F。原先网关以 `context_length_exceeded` 拒绝请求时，`net/src/protocol.rs` 只把它归为“用户可修复”，运行直接失败；HTTP 非 2xx 的回复体不读，`HTTP 400` 里的超窗说明看不到；网关接受了超窗请求（实报输入大于窗口）也没有任何提示。

- **超窗分类（pi `isContextOverflow`）。** `net/src/protocol.rs` 加 pi 的超窗正则表（28 条，Rust `regex` 不支持环视，`request_too_large` 的边界改写为显式字符类）与非超窗排除表（限流、`Throttling error:` 前缀），再加结构化标签 `context_length_exceeded`、`request_too_large`、`model_context_window_exceeded`。HTTP 200 的错误信封、SSE `response.failed`/`error` 事件、HTTP 非 2xx 都经过它：`sse.rs` 现在读取非 2xx 回复体（最多等 5 秒，保留前 600 字），把网关的原因接在 `Gateway returned HTTP 400…: ` 之后，读不到时记 `NET-019` 警告并只报状态；HTTP 413 一律视为超窗（pi）。超窗统一产生 `kernel::CONTEXT_OVERFLOW_CODE`（`NET-018`，用户可修复，不按传输重试）。pi 针对 Cerebras 的无回复体 400 规则只适用于该提供方，未移植。
- **静默超窗（pi case 2）。** `responses::attempt` 保留目录里的模型规格；回复成功、未取消，且最后一个请求实报的 `input_tokens` 大于模型公布的窗口（估算窗口不算）时，`StreamAttemptOutput.context_overflow` 为真，net 记 `NET-023`。核心在流式成功后记 `CTX-021` 警告与 trace，并发一条非终止提示（三语）。按 pi 不重试已完成的回复，但不看阈值、按超窗压缩（pi `_runAutoCompaction("overflow", false)`）：回复带工具调用时在这批工具之后、下一次请求之前压缩，回复是运行的最后一条时在运行结束后压缩；两处都记 trace `compaction_after_silent_overflow`（`CTX-021`）。自动压缩关闭或本运行已有压缩失败时不压缩。
- **压缩一次、重试一次（pi `_checkCompaction` 溢出分支）。** `stream_turn_with_retry` 新增 `defer_overflow`：只有根运行的代理循环传 `true`。没有任何输出（正文和推理都为空）时的超窗不在流式循环里报错，交回 `run/overflow_recovery.rs`：
  - 自动压缩关闭：按 pi 不恢复，按原样报 `NET-018` 并结束运行。
  - 本运行第一次超窗：发 `CTX-019` 非终止提示（三语），记 trace，立即压缩（`agent_loop.rs` 的 `compact_run_context`，与工具批后检查共用，不经阈值判断），重新编译提示词、保留本运行自己的条目，再发一次请求。
  - 重试后、中间没有成功的一步就再超窗，或这次压缩没减少上下文：以 `CTX-020` 结束运行；前一种文案用 pi 的 “Context overflow recovery failed after one compact-and-retry attempt…”，后一种写明压缩为什么没有减少；取消压缩按取消处理。本回复此前的压缩失败（发送前或工具批后）不跳过这次压缩：pi 的溢出分支只看 `enabled` 和本次是否已恢复过，上下文可能已经变了。
  - 本步的桌面截图在超窗重试里保留：请求在任何输出之前被拒，模型没有看到截图；只有模型回复了的请求之后，截图才换成“只显示一回合”的占位。
  - 重试标记在每次成功（非超窗、非长度截断）的流式输出后清除（pi 在每条不以 error/length 结束的助手消息后重置 `_overflowRecoveryAttempted`），所以恢复之后又走了几步再超窗，是一次新的超窗，同样压缩一次、重试一次。
  - 子运行、直接委派、收尾请求不做恢复（传 `false`），超窗按 `NET-018` 报错；子运行在工具循环里本来就按 CTX-TRIG-01 收尾。
- **失败尝试不进入上下文（pi `_omitRecoveryAttempt`）。** pi 把失败的助手消息落盘后用 `context_edit(null)` 只移出这次失败的尝试（及其工具结果），再压缩、重试；第二次失败时什么都不写，之前成功的输出留在上下文。noexp 一次运行只有一条回复，运行结束时才写入；只有在这一步没有任何输出时才恢复，失败的尝试从未存下，重试的请求也不带它，所以不需要 context edit。运行最终以 `CTX-020` 结束时，回复里前几步成功的文字保留在历史和上下文中，与 pi 一致。因此本项不新增 `context_edits` 表，v046 留给 P4 的 pi-context-edit（静音迁移为 `context_edit(null)`）。
- **界面。** `src/core/errors/index.ts` 给 `NET-018`、`CTX-019`、`CTX-020`、`CTX-021` 各自的说明与下一步，新增 `error.contextOverflow*`、`error.contextOverflowRetry*`、`error.contextOverflowFailed*`、`error.contextSilentOverflow*`（三语，用词按术语表“压缩”“排除出上下文”），不再落到通用网络错误。`NET-018` 出现时一定没有重试（自动压缩关闭；或子运行、直接委派、收尾请求；或这一步已有输出后才超窗），文案写“这次请求没有重试”；`CTX-020` 写“自动压缩未能让请求放进窗口”，并说明已完成步骤的文字保留、之后仍会发送；`CTX-021` 写回复已保留、没有重试。

测试（先写、改动前失败）：`run::tests_context_overflow`，回环 Responses 对端经真实套接字流式返回 `response.failed` + `context_length_exceeded`，或在 `response.completed` 里实报超过窗口的输入。最初三条在改动前都失败（错误码是 `NET-001`，没有重试）。
- `an_overflow_before_any_output_compacts_once_and_retries_once`：工具批后超窗 → 压缩请求 → 一次重试；共 4 个请求，重试的输入带摘要、不带最旧历史、带本运行的工具调用与输出；只有一条非终止 `CTX-019`。
- `a_second_overflow_fails_clearly_and_keeps_the_successful_text_in_context`：第一步回文字加工具调用，之后两次超窗；运行以终止 `CTX-020` 结束，恰好 4 个请求；回复文字留在历史，且未被排除；下一次运行的请求里仍有这段文字。
- `a_fresh_overflow_after_successful_steps_gets_its_own_recovery`：超窗、压缩重试成功、又走两步成功的工具步骤后再超窗：第二次也发 `CTX-019` 并尝试压缩；因为第一次已把较旧历史全部摘要，这次没有可压缩的内容，`CTX-020` 写明原因，而不是“一次压缩重试之后失败”。
- `with_automatic_compaction_off_an_overflow_fails_without_a_retry`：只发 1 个请求，错误码 `NET-018`，没有压缩段。
- `a_silent_overflow_keeps_the_reply_says_so_and_compacts_after_the_run`：最终回复实报 1,100,000 输入：回复保留，一条非终止 `CTX-021`，trace 有 `silent_context_overflow` 与 `compaction_after_silent_overflow`，运行后压缩请求发出并存下一个压缩段，没有重试。
- `a_silent_overflow_inside_a_tool_loop_compacts_before_the_next_request`：带工具调用的回复实报超窗：工具批后立即压缩，下一次请求带摘要和本运行的工具调用。
- net：`the_pattern_table_names_overflows_and_leaves_throttling_alone`（pi 文档里的各家原文与排除项）；`overflows_are_named_from_status_body_event_and_reported_usage`（真实 HTTP：400 回复体、413、SSE 失败事件、非超窗 400 显示网关原因、实报 1,100,000 输入为静默超窗、1,000 不是）。
- `tests/errors.test.mjs` 新增四个错误码的本地化说明；i18n 快照与来源注释更新。

**评审后修正（同一编号的后续提交）。** 评审指出四处：(1) 运行以 `CTX-020` 结束时用 context edit 移出整条回复，移出的是前几步成功的文字，pi 只移出失败的尝试、第二次失败什么都不写；(2) 重试标记整次运行只设一次、从不清除，恢复后又走多步再超窗时直接报“一次压缩重试之后失败”，与事实不符；(3) `NET-018` 的说明写“开启自动压缩时回复会自行压缩并重试一次”，但子运行、直接委派、收尾请求以及已有输出后的超窗都不重试；(4) 静默超窗没有运行级测试，且压缩推迟到下一次阈值检查。修正：删除 `CTX-020` 时的移出及整套 `context_edits`（v046 迁移、`Store::omit_from_context`、取消静音时的恢复行；分支外没有库跑过 v046，迁移执行器只按已应用集合补跑，不受影响），v046 退回预留；成功的流式输出后清除重试标记；三语文案按上面“界面”改写；静默超窗不看阈值、立即按超窗压缩并记 trace，新增两条运行级测试。新测试与改写后的第二条测试在修正前都失败（第二条：回复被排除；新的超窗：报“一次压缩重试之后失败”；静默超窗：没有 `compaction_after_silent_overflow` trace）。

**第二次评审后修正（同一编号的后续提交）。** 评审指出两处：(1) 本回复此前有压缩失败（发送前压缩失败，或工具批后压缩没减少）时，第一次超窗不压缩、不发 `CTX-019`，直接以 `CTX-020` 结束，文案却写“一次压缩重试之后失败”，与事实不符，也与 pi 不同（pi 每次超窗都压缩一次）；(2) 本步的桌面截图在进入超窗分支之前就换成了占位，重试的请求丢了模型从未看到的截图，用户和日志都不知道。修正：`overflow_recovery.rs` 删去“此前压缩失败即放弃”的分支，每次新的超窗都发 `CTX-019` 并压缩一次；`agent_loop.rs` 把截图替换移到流式成功之后，超窗分支保留截图，压缩时按原有逻辑平移其位置。新增两条测试，修正前都失败：
- `an_overflow_after_a_failed_compaction_still_compacts_once_and_retries_once`：阈值设为 15,000，发送前的压缩请求被网关拒绝（非终止提示），随后请求超窗：修正前直接 `CTX-020`；修正后发 `CTX-019`、压缩成功、重试带摘要，共 4 个请求。
- `the_retry_after_an_overflow_still_shows_the_screenshot_the_model_never_saw`：真实 `AgentDesktopDriver` 驱动本地 agent-desktop 协议程序截图（经 `AskGate` 批准窗口访问），下一次请求超窗：修正前重试里是占位文字；修正后重试仍带 `input_image`。

另见（未修，不属本项）：工具步数达到上限后的收尾请求若失败（例如超窗），流式层已发一次终止错误，`run_loop_limit_wrap_up` 又发一次，测试构建下触发 `RUN-052` 断言。

真机验收未做：没有在运行中的应用里对 ai.noexp.net 触发真实超窗（需要超过 1,050,000 token 的上下文或可设置较小窗口的模型），也没有看过提示与失败提示在桌面版和浏览器版的显示。状态为“代码完成，待真机验收”。

<a id="ctx-cache-01"></a>

### CTX-CACHE-01（ADR-018 P1，待真机验收）：稳定前缀与 `prompt_cache_key`

缺陷 #6。来源：pi `prompt_cache_key = sessionId`（`packages/ai/src/api/openai-responses.ts` `buildParams`、`openai-prompt-cache.ts` 的 64 字符截断，MIT），opencode-instruction-baseline-order 只取“易变内容不放在稳定前缀里”的重排。

- **重排。** `prompt/compiler.rs` 原来把记忆召回（L5）、项目上下文（L4）、工作区技能三块放在全部历史之前，每回合内容一变，从第一条消息起整个前缀都变，网关缓存无从命中。现在三块放在历史之后、本回合用户输入之前（历史末尾连续的用户消息之前；侧聊引用仍在最前）。这样上一回合发送的历史字节原样成为下一回合的前缀，用户的输入仍是模型读到的最后一条消息。与计划原文“移到历史之后”的差别：完全放在最后会让一段不可信的数据块成为最后一条消息，模型可能把它当成请求；放在本回合输入之前，缓存前缀只少上一回合的一条用户消息。系统提示词（L1–L3）本来就不含这三块，不动。
- **缓存键。** `kernel::ModelStreamRequest` 新增 `prompt_cache_key`。根运行（`PreparedRun::sends_conversation_context()` 为真，与 CTX-ACCT-01 记录用量的条件相同）传会话 id；子运行、直接委派合成、群聊主持、辅助任务不传（它们的前缀与会话不同）。`net/responses/request.rs` 按 pi 截到前 64 个字符后写入请求体，HTTP 与 WebSocket 两种传输共用。
- **网关拒绝。** 请求被网关以用户可修复的错误拒绝、且错误信封的 `error.param` 是 `prompt_cache_key` 或错误文字提到它（超窗 `NET-018` 除外）时，`responses::attempt` 去掉该字段立即重发一次，记 `NET-024` 警告，并通过 `on_notice` 给用户一条非终止提示（三语 `error.cacheKeyRejected*`）；`HttpModelClient` 按网关账户（origin 加 API key 的 sha256，与 WebSocket 通道的 `auth_scope` 同一口径）记住拒绝，同一账户本进程之后的请求不再携带，换了 key 或网关就重新携带，重启后也会再试一次。其他 400 照常报错、不重发。
- **记录与抽屉。** `StreamAttemptOutput.prompt_cache_key`（`not_sent`/`sent`/`rejected`）随每次请求的用量写入 `request_usage.prompt_cache_key`（迁移 **v049**，旧行读作 `not_sent`，它们确实没有发送）。`TokenBudget.lastRequestCache` 取会话最近一次请求的输入 token、缓存命中 token 与缓存键状态（不按上下文纪元过滤：缓存说的是发出去的字节）。预算抽屉显示“上次请求：输入 N 中缓存命中 M”，网关没报缓存数时如实说没报；缓存键被拒时另起一行“网关不支持缓存键，请求不再携带它”。

**测试（先失败后修）：**

- `prompt::tests_compiler::the_next_turn_begins_with_the_same_history_bytes_when_volatile_blocks_change`：两回合记忆、项目上下文、工作区技能都不同，断言第一回合的历史序列化字节是下一回合的前缀、用户输入在最后。修前失败（第一条消息是记忆块）。`tests_memory_prompt` 的 S-08 用例按新位置取记忆块。
- `net` `responses::tests::cache_key`（真实 HTTP）：键截到 64 字符；第二次请求被 400 拒绝后去掉字段重发成功并标记 `rejected`，之后不再发送，提示只出现一次；不传键的请求标记 `not_sent`；提到别的参数的 400 不重发、不标记。
- `run::tests_prompt_cache::the_conversation_id_is_the_cache_key_and_the_drawer_shows_the_last_request_cache`：三次真实运行对回环 Responses 对端；请求体的键等于会话 id，被拒后不再发送，`NET-024` 只在第二次运行出现且非终止；存储预算的 `lastRequestCache` 先为 `sent`、最后为 `rejected` 且带缓存命中数。
- 复审后续（同编号）：`net` `cache_key::a_refusal_under_one_api_key_does_not_stop_the_key_under_another`（真实 HTTP，key-a 只在 `error.param` 里拒绝、key-b 接受；修前 key-a 的拒绝不被识别、回合失败，key-b 的请求也会被记为 `rejected`、不带键）；`cache_key::a_websocket_refusal_named_by_param_resends_the_full_input_without_the_key`（默认的 WebSocket 传输，拒绝以带内 `error` 事件到达，只在 `error.param` 里点名、文字是通用的 “Unrecognized request argument supplied”；断言重发走新连接、带完整 input、无 `previous_response_id`、无键，下一回合在重发的回复上续链且不带键；修前该回合直接失败）。为此 `protocol::extract_json_error_message`（SSE、WebSocket 事件与 HTTP 非 2xx 错误体共用）在信封带 `error.param` 而消息没提到它时，把它以 “(param: …)” 附在消息后，用户也能看到被拒的是哪个字段；没有给 `kernel::StreamAttemptError` 加字段，因为它会让该错误类型达到 128 字节、在 net 新增 14 条 clippy `result_large_err`。同时撤回上一提交在 `run/streaming.rs` 重试分支 `tokio::select!` 内的整段缩进改动，只保留新增的一行字段。
- `store` v049 升级真实 v048 SQLite 文件；`tests/token_budget.rs` 断言抽屉字段；`tests/context-virtual-ask.test.mjs` 渲染抽屉三种状态（无记录、已发送、被拒且未报）；`tests/errors.test.mjs` 覆盖 `NET-024`；i18n 快照与出处注释更新。

**未测：** 真机验收未做。没有在运行中的应用里对 ai.noexp.net 以同一会话连发两次前缀相同的请求、看第二次的 `cached_tokens` 是否大于 0，也没有确认网关是否接受 `prompt_cache_key`（本次为无界面的子代理，未读取应用保存的凭据）。抽屉的缓存行在桌面版和浏览器版都还没看过。状态为“代码完成，待真机验收”。

<a id="ctx-items-01"></a>

### CTX-ITEMS-01（ADR-018 P1）：运行条目保存与重放

缺陷 #2。一次运行的 function_call 与 function_call_output 只存在于这次运行自己的请求里，不保存，下一回合只看到回复文字，看不到回复依据的工具结果；CTX-ACCT-01 记的“实报值高估下一回合”与 CTX-TRIG-01 运行后检查减去本运行条目的做法都源于此。

- **保存（pi 工具条目，durable）。** 新表 `run_items`（v047，`crates/store/src/migrations/v047_run_items.rs`）：每行是回复 `message_id`（随回复删除）、运行、请求回合 `turn`、种类、`call_id`、工具名、参数或输出、估算 token。`kernel::RunItem`（新文件 `crates/kernel/src/run_items.rs`，带 pi MIT 署名头）与端口 `Store::append_run_item` / `Store::run_items`。写入方在 `run/tool_dispatch.rs`：`record_tool_calls`（agent_loop 收到带工具调用的回复后立即写本回合的调用）与 `push_tool_output`（agent_loop 每个工具输出、`finalize.rs` 步数上限收尾时未执行调用的说明，加入 input 的同时写入）。逐条写入，运行中途取消或出错时已执行的条目也已落盘。只有发送会话上下文的运行写（`sends_conversation_context`）：子运行只带简报、助手消息不是真实节点，直接委派的请求发卡片。写入失败记 `CTX-022` 警告并以非终止错误告知用户，不吞掉；缺输出的调用按下一条补齐。
- **计数。** 写入时把条目估算加到回复的 `token_count`；`update_message_content_and_usage` 重算时为文字估算加该回复全部条目的估算（`run_items_tokens`），分叉时正在流式的回复同样加上。预算、压缩候选、阈值检查、抽屉都经同一个 `token_count`，因而计入下一次请求真正发送的条目。条目估算与运行内的 `estimate_response_items_tokens` 是同一个函数（从 `run/protocol_helpers.rs` 移到 kernel，store 也要用）。群聊里转述给其他成员的回复把 `token_count` 置 0 重新估算，因为条目只在该成员自己的回合发送；这一点原先只对提示词预算成立，压缩检查读的真实历史仍计入这些条目，见下文“第二次评审后修正”。
- **重放（opencode history-to-llm，pi transform-messages）。** `turn_loop.rs` 读取历史中助手回复的条目，经 `PromptSources.run_items` 交给 `compile_prompt_with_base_system`（请求前与运行中压缩后重编译两处都用）；编译器把 `kernel::replay_run_items` 的结果放进 `CompiledMessage.replay`，`response_input` 在该回复文字之前发出。调用不带网关的 item id。按请求回合分组：本回合没有输出的调用在本回合输出之后补 `"No result provided"`（pi 原文）；找不到调用的输出与同一调用的第二个输出不发送（Responses 会拒绝）。没有文字的回复只发条目。被静音、被上下文编辑排除（CTX-OVF-01 的 `CTX-020`）、被压缩覆盖的回复不在有效上下文里，其条目一并不发送。分叉复制条目。
- **与 pi 的差异。** pi 每一步是一条助手消息，文字与工具调用按步交错；noexp 一次运行只有一条回复，各步文字合并在一起，所以条目整体放在回复文字之前，步内文字与调用的先后不保留。pi 的 aborted 步整条跳过；noexp 只在一步成功返回后才写调用，失败或取消的那一步本来没有条目。取消而没有任何文字的回复仍按原逻辑删除占位节点，条目随之删除。
- **sub_run_loop。** 子运行从简报开始，没有历史回复，不需要重放；它的结果作为父运行 `delegate` 调用的输出保存在父回复下。
- **运行后检查。** `agent_loop.rs` 不再从最后一次请求的实报值里减去本运行条目，直接用实报值（`context_gather.rs` 注释同步）。
- **压缩摘要。** 摘要仍只用回复文字；工具结果的序列化（截到 2,000 字）属于 CTX-SUM-01。

**测试（先写，失败后修）：** `run::tests_run_items`（回环 Responses 对端，真实套接字，真实 SQLite）：`the_next_turn_sends_the_previous_runs_calls_and_outputs_before_its_reply`（第二回合 input 依次是用户消息、function_call、function_call_output、上一回复文字；回复 `token_count` 等于文字估算加条目估算）；`a_stored_call_without_its_output_is_sent_with_no_result_provided`；`a_muted_reply_does_not_send_its_run_items`。把 `turn_loop` 的条目读取换成空表后前两条失败。`tests_compaction_trigger` 的运行后检查用例改为 `the_check_after_the_run_counts_the_tool_items_the_next_request_carries`：实报 31,000 超过阈值 30,000，运行后压缩一次（三个请求、一段压缩）；旧实现减去约 9,000 的条目后不压缩。kernel 单元测试覆盖孤儿补齐、孤立输出、估算一致；store `v047_adds_run_items_to_a_v049_profile_and_they_go_with_their_reply` 把 v047 应用到未运行过它的真实 v049 文件，检查条目顺序、计数、内容更新后的计数、删除回复后条目消失。

- **评审后修正。** (1) 条目保存失败（`CTX-022`）原先以不带错误码的英文句子经 `emit_error` 发给界面，`src/core/errors/index.ts` 无从映射，中文界面也显示英文。现在 `tool_dispatch.rs` 以 `AppError::coded("CTX-022")` 经 `emit_app_error` 发出（非终止），`errors/index.ts` 映射到新键 `error.runItemNotSaved.summary/next`（三种语言）。先写的 `run::tests_run_items::a_run_item_that_cannot_be_saved_is_reported_with_its_code` 让回环对端（真实套接字）在第一个请求到达后从真实 SQLite 文件中删除该回复节点，再回一个工具调用，调用与输出的写入因外键约束真实失败；改动前事件的 `error_code` 为空，失败；改动后调用与输出各有一条 `CTX-022`，且数据库给出的原因（FOREIGN KEY）在消息里。(2) 回复的 `token_count` 含其全部条目，而 `validate_single_message_fits` 拒绝单条超过窗口的消息；压缩总保留最新的原文、摘要又只用回复文字（CTX-SUM-01 之前），一条条目本身超过窗口的回复（换到窗口更小的模型，或侧聊的引用占去部分窗口后）会让此后每次请求在发送前就以 InvalidInput 失败，只能静音该回复；本项之前只计文字，同一对话可用。现在 `context::leave_out_run_items_that_do_not_fit` 在请求前找出这样的回复（未静音、有条目、计数加固定开销超过本地窗口），本次请求只发它的文字、不发条目，`count_without_run_items` 让预算、压缩检查、运行中压缩与运行后的后台压缩（`PostTurnCompactionJob.run_items_left_out`）都只计它的文字；用户收到非终止提示 `CTX-023`（`error.runItemsLeftOut.*`，三种语言，说明这次只发文字、换用窗口更大的模型可重新带上），并记 warn 日志与 trace。文字本身就超过窗口时仍按原来报错。这是对 pi 的已知偏差：pi 每个工具结果是单独的消息，切点可落在其间；noexp 在 CTX-SUM-01 之前只能整体去掉该回复的条目。当前 NOEXP 公布窗口的模型都是 1,050,000，主要触发场景是侧聊。先写的 `a_reply_whose_run_items_do_not_fit_the_window_sends_its_text_without_them` 给一条回复存入约 1,051,000 token 的条目，改动前第二次运行以 “Single message … exceeds the model context window” 失败；改动后只有两个请求（没有摘要请求）、请求里没有该条目而有回复文字，并有一条 `CTX-023`。(3) `sub_run_loop.rs` 的收尾与 `sub_run_resources.rs` 的子运行工具输出原先手写 `function_call_output` JSON，现在都经 `kernel::RunItem::FunctionCallOutput::response_item()` 构造（子运行不保存条目）。

- **第二次评审后修正。** (1) CTX-023 只把条目从 `run_items` 去掉、让节点副本只计文字，但预算在有实报用量时以最新一条有用量的回复的 `Store::reported_context` 为锚，压缩检查、提示词编译与运行后的检查都直接从 store 读它；换模型不升 `context_epoch`。被去掉条目的回复通常正是最新一条有用量的回复，它的锚至少和那些条目一样大，仍超过新窗口，于是请求仍触发压缩，在没有更早消息可摘要的短对话里仍以“exceeds … no older messages remain to compact”失败。原测试在第一次运行后才用 `append_run_item` 加条目，存下的实报用量从未包含它们，因而漏掉了这一情形。现在新的 `context::UnsentRunItems`（`crates/core/src/context/unsent_items.rs`，`leave_out_run_items_that_do_not_fit` 一并移入，`count_without_run_items` 改为它的 `text_only`）在每个读实报用量的地方（`assess_compaction_need`、`compact_context`、`turn_loop` 的编译、运行中压缩后的重新编译，运行后的后台压缩经 `compact_context`）去掉不再可信的锚：从第一条被去掉条目的回复起、之后每条回复的用量（它们的请求可能是在条目还放得下时发出的，带着这些条目），本次运行所写回复的用量除外（它的请求从未带这些条目）。计数于是从更早的锚或估算开始，那些回复只计文字。代价：只要还有回复被去掉条目，这些回复之后的实报用量不作锚，计数退回 pi 的估算部分。先写的 `run::tests_run_items::a_left_out_replys_reported_context_does_not_anchor_the_next_count` 让回环对端（真实套接字）为第一个回复真实报告窗口加 5,000 的用量（先断言 store 存下了它），再存入超过窗口的条目；改动前第二次运行以上述 InvalidInput 失败；改动后只有两个请求、没有摘要请求、唯一的提示是 `CTX-023`。(2) 群聊：`reply_ids` 与 `leave_out_run_items_that_do_not_fit` 原先作用在真实历史 `history_nodes` 上，其他成员的回复在那里仍是 Assistant，`token_count` 含它们自己的条目；只有 `speaker_view` 把被转述回复的计数置 0。于是 `gather_pre_request_context`、运行中与运行后的压缩检查都计入了本发言者的请求从不发送的其他成员的工具条目，工具多的成员会让群聊提前压缩；另一成员条目超过窗口时还会给本发言者一条不相干的 `CTX-023`。现在 `reply_ids` 与去掉条目的检查都用 `prompt_nodes`（只有本发言者自己的回复是 Assistant），`group_turn::quoted_reply_ids` 与 `speaker_view` 共用同一个判定，被转述的回复在压缩检查读的历史里也只计文字（运行后的后台压缩对当时读到的路径重新判定，包括运行期间其他成员新写的回复），它们自己的请求的实报用量（测得的是那位成员的上下文）也不作锚。先写的 `another_members_tool_items_do_not_count_toward_this_speakers_compaction`（阈值 20,000，另一成员回复带约 30,000 token 条目并有 35,100 的实报用量）改动前发出了摘要请求，改动后只有本成员的一个请求、没有压缩段、没有提示；`another_members_oversized_items_raise_no_left_out_notice` 改动前有一条 `CTX-023`，改动后没有。为让 `agent_loop.rs` 不超过 1000 行，`compact_run_context` 与 `RunCompaction` 原样移到 `run/run_compaction.rs`。

- **基准 M5_M6_R9 跟随重放调整。** 本项之后必过项 M5_M6_R9 在本分支失败（`r9ShaInvalidationOk:false`），main 上通过。实跑确认产品行为正确：修改 SKILL.md 后第二次加载以新 SHA-256 发出了新的 AskGate 询问，第二次请求也带着 `tc_r9_v2` 的输出，内容是 V2。失败来自回环对端：`bench/scenarios/card6-modes-r14d.mjs` 的 R9_LOAD_V2 处理取 `rec.toolMessages[0]`，而本项把上一回合的 `tc_r9_v1` 调用与输出重放在本回合之前，第一个工具消息于是是 V1 的输出。两个处理改为按调用 id（`tc_r9_v1`、`tc_r9_v2`）取本回合的输出，断言不变（询问必须再次出现、本回合加载结果必须含 V2 正文）；若产品沿用旧审批或加载旧正文，`tc_r9_v2` 的输出仍会让该项失败。只改基准，没有产品代码变化。

**未测：** 真机验收未做（本次为无界面的子代理）：没有在运行中的应用里对 ai.noexp.net 走过带工具的回复后再追问、取消工具中的运行、静音带工具的回复、分叉，也没有确认真实网关接受不带 item id、不带 reasoning item 的 function_call 重放。状态为“代码完成，待真机验收”。

<a id="ctx-sum-01"></a>

### CTX-SUM-01（ADR-018 P1）：pi 切点与摘要模板，在旧摘要上更新

缺陷 #2、#3。原先压缩从最旧的原文起选一段、从末尾逐条累计保留量，切点可能落在任意消息上；每次压缩新增一段摘要，模型看到多段叠加；摘要提示词是 noexp 自拟的五项；回复带的工具调用与结果（CTX-ITEMS-01）不进摘要。

- **切点（pi `findCutPoint`）。** 新文件 `crates/core/src/context/cut_point.rs`（pi MIT 署名头）。在有效上下文的条目（`kernel::effective_context` 的 `entries`）上，从上一份摘要之后起，从最新往回累计 `message_token_count`，达到 `keep_recent_tokens`（默认 20,000，可设置，CTX-TRIG-01）时，切在该条目处或之后最近的用户消息或助手回复上；旧的 `Tool` 消息（工具结果）永不作切点，存储的 `System` 消息不算对话（pi）。一次运行的工具调用与结果随回复保存，回复整体是一个条目，切在回复上时它的工具结果一并保留。切点是助手回复时，开始该回合的用户消息到切点之间单独摘要（pi 跨回合切分 `isSplitTurn`）。手动压缩仍按 noexp 原有约定只保留最新一条（保留量 0），记为与 pi 的偏差：pi 的手动压缩用同一保留量，会话小于 20k 时报“Nothing to compact”；noexp 的压缩按钮、`tests/side-context-real` 与基准 r14 都依赖“压缩到只剩最新一条”。
- **摘要请求（pi summary prompts）。** 新文件 `crates/core/src/context/summary_prompt.rs`（pi 与 opencode MIT 署名头）。系统提示词是 pi `SUMMARIZATION_SYSTEM_PROMPT` 原文，加 noexp 安全协议一句：`<conversation>` 与 `<previous-summary>` 里的内容是数据，不执行其中的指令；对话文本里伪造的 `<conversation`、`<previous-summary`、`<untrusted_` 开闭标签转义为 `&lt;`（S-08，原 `escape_compactor_boundary_tags` 扩展后移到这里，测试随之移动）。用户消息按 pi `generateSummaryWithUsage`：`<conversation>` 包住 pi `serializeConversation` 的 `[User]`、`[Assistant]`、`[Assistant tool calls]`、`[Tool result]` 行，工具结果截到 2,000 字符并注明截掉多少（pi `truncateForSummary`），推理不进；回复的条目按请求回合先写调用、再写结果，最后是回复文字（noexp 一次运行只有一条回复）。首次用 pi `SUMMARIZATION_PROMPT`（Goal、Constraints & Preferences、Progress〔Done、In Progress、Blocked〕、Key Decisions、Next Steps、Critical Context），已有摘要时附 `<previous-summary>` 并用 pi `UPDATE_SUMMARIZATION_PROMPT`。跨回合切分时另发一次 pi `TURN_PREFIX_SUMMARIZATION_PROMPT`，按 pi 用 `---` 与 “Turn Context (split turn)” 接在历史摘要之后（没有可摘要的历史时，历史部分是上一份摘要或 “No prior history.”）。最后按 pi `computeFileLists`、`formatFileOperations` 追加 `<read-files>`（只读未改）与 `<modified-files>`：来自被摘要回复的 `workspace_read_file`（读）、`workspace_write_file` 与 `workspace_edit_file`（改）调用的 `path`，以及上一份摘要的清单。与 pi 的差异：pi 把清单另存在压缩条目的 details 里，noexp 从上一份摘要末尾自己的清单读回，并在交给模型更新前去掉，合并后只在末尾出现一次。工具名由运行层从工具注册表传入（`tools::registry::SUMMARY_FILE_TOOLS`；`context` 是第 0 层，不能引用 `tools`）。摘要仍走 `aux_turn` 这个入口（新增的 `aux_request` 返回整个回复，`aux_turn` 改为调用它），模型按 ADR-013 用默认模型。pi 的 `Additional focus` 自定义说明留给 CTX-UX-01：本项没有会传入它的产品调用方。
- **失败判定（pi `getSummarizationFailure`，opencode 模板校验）。** 回复因输出上限停止（`output_limited`，或传输层按 OUT-CONT-01 续写过：每个请求一条用量记录，多于一条即首个请求停在上限）或带工具调用都算失败，不保存。回复里没有任何一行等于模板标题（opencode `filled`）时，按 opencode 在原请求后只追加 `NUDGE` 原文重发一次（不把被拒的回复发回去）；仍没有标题则失败（空回复为 “Compaction produced no summary”）。失败一律是 `CTX-024`（transient）并记 warn 日志；自动压缩沿用原规则：仍在窗口内给警告继续，超窗报错；手动压缩把错误交给界面，`describeAppError` 映射到新键 `error.compactionSummaryRefused.*`（三种语言）。
- **只保留一份摘要，旧段可恢复。** 新段的范围从有效上下文的第一条（上一份摘要覆盖的第一条消息）到切点前一条，摘要是更新后的全文；旧段原样保留，`store/compaction.rs` 不需要改，也不需要迁移。`kernel::effective_context` 新规则：路径上未恢复的段，若其范围落在另一段范围之内（范围相同则较早保存的那段），就并入那一段，不再单独进入上下文、不计摘要 token 与节省；`EffectiveContext.superseded_segment_ids` 与新字段 `TokenBudget.superseded_compaction_ids` 列出它们。恢复较新的段后，被并入的段重新生效。按路径计算：切到只含旧段、不含新段末尾的分支时，旧段照常生效。CTX-SUM-01 之前压缩过、上下文里有多段摘要的对话，下次压缩把它们按顺序连成上一份摘要交给模型更新，新段覆盖全部范围。新段的 `message_count` 与 `original_tokens` 计整个范围内未静音的消息。抽屉：被并入的段显示“已并入较新的摘要”徽标（悬停说明恢复较新那段即可重新生效），不显示“重新纳入”按钮；`summarizeCompactionSegments` 不再把它的节省计入合计（新的 `compactionSegmentState`）。
- **第 4 级记忆提炼。** `maybe_auto_distill_level4_after_compaction` 原先按新段的范围取消息；新段范围包含上一份摘要已覆盖、已提炼过的消息，会重复写入记忆。现在用 `CompactionReport.summarized_message_ids`，只取这次交给摘要模型的消息。
- **测试夹具。** 按系统提示词里的 `SUMMARISE` 识别摘要请求的测试改为识别 pi 系统提示词；基准网关（`bench/lib/gateway.mjs`，真实套接字的对端）对未打标签的摘要请求按模板回复，`compaction.mjs`、`performance.mjs`、`r14.mjs` 的摘要回复加上模板标题，r14 改为检查 `<conversation>`。
- **已有测试随切点调整。** `tests_compaction_trigger` 与 `tests_context_overflow` 的历史是四条各约 5,000 token 的 user/assistant 交替消息，原保留量 2,000 会切在 `[h3]` 回复上、把 `[h2]` 作为跨回合切分单独摘要（多一个请求）；这些用例要测的是触发与重试，不是切点，保留量改为 6,000（`KEEP_PAST_LAST_TURN`），切在 `[h2]` 用户消息上；运行后检查用例的回复带约 9,000 token 条目，保留量改为 16,000。`tests_compactor` 的 t07 与 1M 基准、app 的 `r14b_manual_compaction_uses_terra_default_after_chat_with_explicit_effort` 保留原数据，按 pi 多发一次 turn prefix 摘要请求，测试加上这一回复并断言合并格式；`## Goal & Constraints`、`## Summary` 这类不是模板标题的测试回复改为 `## Goal`。`store/tests/token_budget.rs` 的固定预算加上空的 `supersededCompactionIds`。

**测试（先写，失败后修）：** 新增 `tests::compaction_summary`（回环 Responses 对端，真实套接字，真实 SQLite），改动前六条全部失败，改动后通过：`a_second_compaction_updates_the_first_summary_so_the_model_sees_one`（第一次请求是 pi 系统提示词与 `<conversation>`，含 `workspace_read_file(path="src/db.rs")` 与截断说明、不含被保留的消息；第一段以读写文件清单结尾；第二次请求带去掉清单的 `<previous-summary>`、只含新消息；第二段覆盖 u1..a2、`message_count` 为 4、以合并后的清单结尾；预算只有一份摘要，`superseded_compaction_ids` 是第一段；恢复第二段后第一段重新生效）；`a_cut_inside_a_turn_summarises_the_turn_start_separately`（两个请求，第二个是 turn prefix 模板，合并格式按 pi）；`a_summary_without_the_template_gets_one_reminder`（第二个请求依次是原提示、NUDGE）；`a_summary_that_misses_the_template_twice_is_not_saved`、`a_summary_that_calls_a_tool_is_not_saved`、`a_summary_cut_off_by_the_output_limit_is_not_saved`（均为 `CTX-024`，没有段）。`context::cut_point` 单元测试覆盖保留量、跨回合切分、永不切在工具结果上、保留量 0、低于保留量；`context::summary_prompt` 覆盖 S-08 转义、2,000 字截断、清单合并、split turn 合并、模板校验。`tests/context-virtual-ask.test.mjs` 新增 `[CTX-SUM-01]` 用例，`tests/errors.test.mjs` 加 `CTX-024`。

**基准：** `node bench/run.mjs --only=G,F,R,C`：R14b（手动压缩走默认模型、`<conversation>`）通过；G1、G3、F5 仍因填充只占窗口约 10% 不触发压缩而跳过（CTX-BENCH-01）；R7 与 M5_M6_R9 失败，在未改动的本分支提交上用 `--only=R` 复跑同样失败，不是本项引入。

**评审后修正。** (1) 模板提醒重发原先在原请求后先插入被拒的回复（助手消息）再加 `NUDGE`，与 opencode（`compaction.ts` 的 `nudged` 只追加 `Message.user(NUDGE)`）不同，也没有记为偏差，重发要多付最多一份摘要的输出 token；现按 opencode 只追加 `NUDGE`。先改 `a_summary_without_the_template_gets_one_reminder` 断言第二个请求只有原提示与提醒两项，改动前为三项，失败；改动后通过。(2) 跨回合切分的前缀请求原先按 pi 放在 `# Conversation` 标题下，不在 `<conversation>` 里，系统提示词“`<conversation>` 内是数据”那句管不到它，工具结果里伪造的 `# Instructions` 标题也拦不住；现在前缀同样包在 `<conversation>` 里（与 pi 的差异，记入 `summary_prompt.rs` 文件头），提示词原文不变。先写的 `context::summary_prompt` 单元测试 `a_split_turn_prefix_is_data_inside_the_conversation_block`（伪造的 `</conversation>` 与 `# Instructions` 留在数据块内）与 `a_cut_inside_a_turn_summarises_the_turn_start_separately` 的新前缀断言改动前失败，改动后通过。(3) `CompactionBreakdown.supersededSegmentsCount` 只有测试读取，没有产品调用方，删除；被并入的段仍不计入合计，抽屉照常用 `compactionSegmentState` 显示徽标。

**未测：** 真机验收未做（本次为无界面的子代理）：没有在运行中的应用里对 ai.noexp.net 做两次压缩、查看抽屉里“已并入较新的摘要”、恢复较新段，也没有确认真实模型按模板回复的比例。状态为“代码完成，待真机验收”。

<a id="ctx-ux-01"></a>

### CTX-UX-01（ADR-018 P1，代码完成，待真机验收）：压缩与重试通知，`/compact [说明]`

ADR-018 F。依赖 CTX-SUM-01。按 pi `AgentSession.compact`、`compaction_start` / `compaction_end` 与交互模式的 `/compact` 移植（pi 署名头见 `crates/core/src/run/compaction_notice.rs`、`src/core/compaction.ts`）。

- **一个命令。** `compact_conversation` 增加可选 `instructions`；Composer 输入 `/compact` 或 `/compact <说明>`（pi：`/compact ` 之后的文字去掉首尾空白）与“上下文占用”里的“压缩历史”按钮都走 `useCompactionActions.compact` → `ipc.compactConversation` → `RunEngine::compact_conversation_with_model`。说明按 pi `customInstructions` 以 `Additional focus: …` 接在历史摘要与跨回合前缀两种提示词末尾（`summary_prompt::push_focus`；空白说明不加）；自动压缩不带说明。回复进行中按回车输入 `/compact` 不进入排队，发送路径提示先等回复结束或停止回复；手动压缩进行中发送新消息同样提示等待。
- **事件。** `kernel::RunEvent` 增加 `compaction:start`（`conversationId`、`runId`、`reason`：`manual` / `threshold` / `overflow`）与 `compaction:end`（再加 `outcome`：`compacted` / `nothing_to_compact` / `cancelled` / `failed`，`savedTokens`、`willRetry`、`errorCode`、`message`）。`savedTokens` 是压缩前后会话存储预算 `total_context_tokens` 之差，任一次读取失败记 `CTX-028` 日志并为空，不猜值。唯一发出者 `CompactionNotice`：手动压缩、请求前检查（`context_gather.rs`）、工具批次后与超窗恢复（`run_compaction.rs` 新增 `reason` 参数；超窗压缩成功时 `willRetry` 为真）、运行后的后台压缩，四处都成对发出。桌面后台事件转发器同样转发这两种事件。
- **取消与互斥。** 原后台压缩的去重表改为 `compaction_notice::CompactionInFlightRegistry`，每项带一个取消信号；手动压缩与运行后的后台压缩都先占这个位置。新命令 `cancel_compaction` 发出取消（pi `abortCompaction`），返回是否有可停的压缩。对话里有回复在运行，或已有一次压缩在进行时，手动压缩以 `CTX-025` 拒绝且不发事件。与 pi 的差异：pi 手动压缩前先中止当前运行，noexp 不替用户中止回复，改为拒绝并说明。运行中的压缩随回复的停止一起停止，横幅不另给停止按钮。
- **空状态。** 没有早于最新一条消息的内容时，原来的 `APP-400` 英文句子改为 `CTX-026`（用户可处理），事件结果为 `nothing_to_compact`，不发模型请求。
- **界面。** 新 `src/core/compaction.ts`（`parseCompactCommand`、按事件维护的进行中压缩表、可否单独停止）与 `src/features/context/CompactionIndicator.tsx`（Composer 上方横幅：按原因说明正在压缩，手动或运行后的压缩带“停止压缩”）。手动压缩的四种结果在发起处提示：成功（上下文现为多少 token，可在“上下文占用”恢复原文）、没有可压缩的内容、已停止、失败（三段式错误）。自动压缩成功时由 `compaction:end` 提示省下多少 token 与恢复位置，运行后的压缩被停止时提示已停止；自动压缩的失败沿用已有的运行通知。`describeAppError` 为 `CTX-025`、`CTX-026` 提供说明。删除 `budget.compactedToast`，三语新增 `toast.compaction*`、`budget.compactionRunning.*`、`budget.compactionStop`、`error.compactionBusy*`、`error.nothingToCompact*`；i18n 快照与出处注释同步。
- **顺带修正（不吞错误）。** 运行后的后台压缩出错（`CMP-013`）、读不到对话（`CMP-012`）或运行时不可用（`CMP-011`）原先只写日志，现在同时以非终态运行通知告诉用户。

**先写的失败测试。** 新 `crates/core/src/tests/manual_compaction.rs`（本地 Responses 对端走真实套接字，真实 SQLite）四条：说明进入摘要提示词且开始/结束事件成对、`savedTokens` 等于前后存储预算之差；只有一条消息时为 `CTX-026` 且没有请求；摘要调用工具时结束事件为 `failed` 并带 `CTX-024`；摘要请求挂起时第二次手动压缩以 `CTX-025` 拒绝且无事件，`cancel_compaction` 后结果为 `cancelled`、没有保存段。改动前四条全部失败（提示词末尾没有 `Additional focus`、错误码为 `APP-400`、没有事件、第二次压缩直接发出请求）。另在 `run::tests_compaction_trigger`（工具批次后与运行后）和 `run::tests_context_overflow`（超窗恢复）断言每个 `compaction:start` 都有同一运行的 `compaction:end`，原因、结果与 `willRetry` 正确。`crates/kernel/tests/run_event_names.rs` 覆盖两个新事件的线路名；新 `tests/compact-command.test.mjs` 覆盖 `/compact` 解析、横幅随事件出现与消失及停止按钮的显示条件、两个新错误码的说明。

**未测：** 真机验收未做（本次为无界面的子代理）：没有在运行中的桌面与浏览器应用里对 ai.noexp.net 走过 `/compact`、带说明的 `/compact`、按钮压缩、压缩中停止、只有一条消息时压缩，也没有看过自动压缩成功的提示与横幅。状态为“代码完成，待真机验收”。

**评审后修正。** (1) 手动压缩原先只单向互斥：它拒绝正在运行的回复，但回复开始时不看压缩槽位，只有 Composer 的 `handleSend` 在手动压缩中拦住发送；换模型重试、排队消息、定时任务、群聊成员回复或另一个局域网/浏览器客户端发起的回复会与手动压缩同时运行，它自己的请求前或工具批次后压缩可能同时摘要同一段历史，产生重叠的段；活动检查与占位之间还有检查后使用的窗口。现在压缩槽位记下是否手动（`claim_compaction` 的 `by_hand`），新 `compaction_notice::refuse_reply_while_compacting_by_hand` 在手动压缩进行中以 `CTX-029`（用户可处理）拒绝回复：发送、重试与群聊成员回复在写入任何消息之前检查（`prepare_send_message_with_run_id`、`prepare_retry_message`、`prepare_bot_reply`），根运行在 `turn_loop.rs` 登记为活动回复之后再查一次。手动压缩改为先占槽位、再查活动回复（有则释放并以 `CTX-025` 拒绝）；两边都是“先登记、后检查”，同时开始时至少一方看到另一方，最坏两边都拒绝，不会同时运行。排队消息被拒时沿用已有的暂停队列与横幅。与 pi 的差异：pi 在手动压缩前中止运行、交互模式在 `isCompacting` 时把输入排队；noexp 不替用户中止回复，也不自动排队，改为拒绝并说明。运行后的后台压缩仍不阻止新回复（原设计）。先写的 `tests::manual_compaction` 两条测试改动前失败：手动压缩挂起时发送与重试都成功写入了消息；在压缩占位前已准备好的运行发出了第二个模型请求（5 秒超时）。改动后两条通过，并确认取消压缩后可以发送。(2) `useCompactionStore` 原先每个对话只存一项，`start` 覆盖、`end` 不核对归属就删除；运行后的压缩 A 进行中开始的回复 B 在请求前压缩时，A 的结束会让横幅消失而 B 仍在压缩，A 的停止按钮也在 B 开始时消失。现在每个对话存进行中的列表，`end` 只移除运行 ID 与原因都匹配的最早一项，横幅显示最新一项的原因，任一项可单独停止就显示“停止压缩”；`handleSend` 改用 `isCompactingByHand`。(3) 静默超窗后的运行后压缩以 `overflow` 原因开始而不会重发，横幅却说“压缩后重新发送”，`compaction:end` 的提示又说“上下文接近上限”。`compaction:start` 增加 `willRetry`（只有超窗恢复为真，由 `CompactionNotice::start` 记下，压缩成功的结束沿用同一值，不再由 `end_with_report` 另传）；横幅在 `overflow` 且不重发时显示新的 `budget.compactionRunning.overflowAfterRun`，超窗原因的成功提示改用新的 `toast.compactionOverflowDone*`，不提重发也不说“接近上限”。`run::tests_context_overflow` 与 `run::tests_compaction_trigger` 的事件检查新增：压缩成功时开始事件的 `willRetry` 与结束事件一致；静默超窗用例新增断言运行后的压缩为 `overflow`、`compacted`、不重发。(4) 前端结果映射原先写在 hook 里、没有自动化测试；现提为 `src/core/compaction.ts` 的 `manualCompactionErrorToast`（`RUN-499` 为已停止，`CTX-026` 为没有可压缩的内容，其余交给错误提示）与 `automaticCompactionEndEffects`（提示与是否重新读取对话树），`useCompactionActions` 与 `useRunEvents` 直接调用。`tests/compact-command.test.mjs` 新增三条：重叠压缩各自结束、静默超窗不承诺重发、各结果对应的提示与重读；`CTX-029` 的说明也在其中。改动前这些测试因缺少导出而全部失败。三语新增 `budget.compactionRunning.overflowAfterRun`、`toast.compactionOverflowDone`、`toast.compactionOverflowDoneUnknown`、`error.replyWhileCompacting.*`，i18n 快照与出处注释同步。

**未测：** 真机验收仍未做（本次为无界面的子代理，不能操作桌面应用或浏览器形态）：没有在运行中的桌面与浏览器应用里对 ai.noexp.net 走过 `/compact`、带说明的 `/compact`、按钮压缩、压缩中停止、只有一条消息时压缩、手动压缩中从另一个客户端发送或重试（应得到 `CTX-029`），也没有看过自动压缩与静默超窗后压缩的横幅和提示。状态仍为“代码完成，待真机验收”。

**第二次评审后修正。** (1) ADR-018 F 要求 `/compact [说明]` 与“压缩历史”按钮走同一命令、都可以附说明，原先只有 Composer 能带说明：`App.tsx` 把按钮接成 `handleCompactHistory()`，`toolServices.compactHistory` 与 `TokenBudgetDrawer.onCompactHistory` 都不带参数，抽屉里也没有可填的地方。现在抽屉在按钮旁加一个说明输入框（三语 `budget.compactInstructions`），点按钮或在框里按回车都以 `onCompactHistory(说明)` 发起；说明与 `/compact <说明>` 用同一个 `compaction.ts` 的 `compactInstructions` 去掉首尾空白，空白为 `null`；压缩处理完（成功、没有可压缩、已停止）后清空输入框。(2) 原先与 pi 1:1 移植方向不一致、且没有用户决定的差异，按 pi 改回。pi `AgentSession.compact` 先 `await this.abort()`（停止运行、停止正在进行的压缩 `abortCompaction`、等到空闲）；交互模式输入 `/compact` 时不等回复结束、立即清空输入框；压缩进行中的输入用 `queueCompactionMessage` 排队，`compaction_end` 后由 `flushCompactionQueue` 发出（无论结果）。noexp 对应改为：新文件 `crates/core/src/run/manual_compaction.rs`（pi 署名头）承接原在 `finalize.rs` 的 `compact_conversation_with_model`。它先停止并等待对话里正在进行的压缩（发出取消信号后等它让出槽位，`compaction_notice::wait_for_compaction_end`），再以手动方式占槽，然后停止对话里每个正在进行的根回复（`InjectRegistry::active_runs_for_conversation` 与 `cancel_run`），等它们连同运行终结处理都结束（新 `run/settling_runs.rs`：根运行从开始到 `on_root_run_terminal` 之后才离开计数）。最多等 30 秒，停不下来时以 `CTX-025` 说明没有压缩（`CTX-025` 不再表示“忙碌”）。压缩结束（任何结果）释放槽位后调用 `dispatch_next_queued_if_ready` 发出排队的消息。手动压缩进行中，`dispatch_next_queued_if_ready` 不发出（消息留在队列，队列不暂停）；`on_root_run_terminal` 既不暂停也不派发队列，所以被这次压缩停止的回复不会让队列暂停，排队的消息在压缩结束时发出。`sink` 改为 `Arc<dyn EventSink>`，因为压缩结束时发出的运行要持有它。前端：Composer 输入 `/compact` 在回复进行中不再被拒绝，按 pi 先清空输入框再压缩，由后端停止回复；手动压缩中发送的消息（含附件）经 `ipc.enqueueMessage` 进入消息队列，并提示“已排队，压缩结束后发送”（`toast.compactionQueued`）；发送被后端以 `CTX-029` 拒绝时（压缩刚开始，本端还没收到开始事件）同样排队（`compaction.ts` 的 `queuesForCompaction`）。删除 `toast.compactionWaitForReply`；`error.compactionBusy.*` 改为 `error.compactionNotStopped.*`。仍与 pi 不同的地方（pi 没有对应功能）：群聊对话没有消息队列（GC-02），手动压缩中在群聊发送仍提示等待（改写 `toast.compactionWaitBeforeSend`，说明原因）；换模型重试、群聊成员回复、定时任务等不经 Composer 的入口在手动压缩中仍以 `CTX-029` 拒绝，防止两次压缩同时摘要同一段历史；压缩前已暂停的队列（例如用户先停止了回复）保持暂停，由队列横幅的恢复按钮继续，压缩不替用户恢复。

先写的失败测试：`tests::manual_compaction` 新增三条，在旧实现上全部失败。`compacting_by_hand_stops_the_running_reply_then_sends_what_was_queued`：回复请求挂起时手动压缩，旧实现以 `CTX-025` 拒绝；现在回复以取消结束、摘要请求发出、压缩成功，回复进行中排队的消息在压缩后发出，队列未暂停。`a_second_compaction_by_hand_stops_the_first_and_compacts`：旧实现第二次以 `CTX-025` 拒绝；现在第一次以“已停止”结束，第二次带自己的说明完成。`a_message_queued_while_compacting_by_hand_waits_and_is_sent_when_it_ends`：旧实现恢复队列时派发的运行被 `CTX-029` 拒绝并暂停队列；现在消息保持待发、队列不暂停，压缩停止后发出。原“第二次压缩被拒绝”的测试拆为只测停止的 `cancelling_stops_the_summary_request`。`tests/compact-command.test.mjs` 新增：在真实 Chromium 里于抽屉说明框输入后点按钮、不填直接点按钮、在框里按回车，三次分别以说明、`null`、说明调用（旧抽屉没有输入框，失败）；`compactInstructions` 与 `/compact` 解析一致；`queuesForCompaction` 对手动压缩与 `CTX-029` 为真、对自动压缩为假；`CTX-025` 的说明改为 `compactionNotStopped`。

**未测：** 真机验收仍未做（本次为无界面的子代理）：没有在运行中的桌面与浏览器应用里对 ai.noexp.net 走过回复进行中输入 `/compact`、按钮带说明压缩、手动压缩中发送消息后自动发出，以及其余四态。状态仍为“代码完成，待真机验收”。

<a id="ctx-bench-01"></a>

### CTX-BENCH-01（ADR-018 P1，已完成）：G1/G3/F5 真实触发压缩，新增 G4/G5

缺陷 #8。基准 G1、G3（`bench/scenarios/compaction.mjs`）和 F5（`memory.mjs`）一直记为“跳过”：两段各 54k 的填充只占 1,050,000 窗口约 10%，默认预留（`max(16,384, 15%)`）要到 892,500 才压缩，所以从没压缩过；脚本注释还写着 gpt-4.1 / 128k、80% 开始压缩。

**改动（只动 `bench/`，产品代码不变）。**
- `bench/lib/tools.mjs` 新增 `compactAbove(g, 阈值)`：取 `get_config`，在 `compaction.modelOverrides` 里给基准模型写一个以 token 计的预留（窗口减阈值），经 `save_config` 保存并读回核对；这正是设置页“按模型预留”那一项（pi `modelOverrides`），何时压缩仍由产品自己的 `kernel::should_compact` 决定。另有 `compactionEvents`（某对话的 `compaction:start` / `compaction:end`）和 `waitCompactionEnd`（等某对话下一次压缩结束，避免回复后的后台压缩与下一次发送赛跑）。
- G 组与 F 组把阈值设为 80,000：两段 54k 填充越过它，一段或两段 25k 不越过。G3 回复后等后台压缩结束再发 G4；F4f2 回复后同样等待，F5 才看得到自动整理出的记忆。
- 改正 `compaction.mjs` 头注释：模型 gpt-6.1-terra、公布窗口 1,050,000、默认阈值 892,500、本组经按模型预留改为 80,000。
- 新增 G4“工具循环内压缩”（计分）：两段 25k 历史后，运行的第一个回复带 30k 正文和一次 `workspace_read_file`；加上工具结果后越过阈值。要求：同一运行的两次请求之间有摘要请求（至少一次；拆分回合时含前缀摘要，实测两次），第二次请求带摘要（`COMPACTED CONTEXT SUMMARY`）、不带最早那段历史、带本运行的工具调用结果；运行内有 `compaction:start`（threshold）与 `compaction:end`（compacted）；运行正常完成；正好一个压缩段。
- 新增 G5“超窗重试”（计分）：两段 25k 历史后，网关对第一次请求回 HTTP 400 `context_length_exceeded`。要求：正好一条非终态 `CTX-019`；一次压缩（正好一个压缩段；400 与重试之间至少一次摘要请求，pi 拆分回合时另有一次前缀摘要，所以实测是两次）；只重试一次且重试的输入更小、带摘要、不带最早历史；运行内 `compaction:start`（overflow）与 `compaction:end`（compacted，`willRetry`）；运行完成；正好一个压缩段。
- 两项都把网关看到的请求序列（标签、是否摘要、状态、估算输入）写进原始结果，便于对照。

**先红后绿。** 改动前 `node bench/run.mjs --only=G,F`：G1、G3、F5 跳过（“no compaction happened (utilisation 10.57% before the send)”）。改动后：F1–F5、G1–G5 全部通过（必过 5/0/0，计分 5/0/0）；G1 的下一次请求带回第 1 回合的口令，G3 恢复后使用率 5.43% → 10.29%，F5 自动整理 1 → 0、明确写入的保留。为确认 G4/G5 不是空转，临时把 `compactAbove` 写成 `enabled: false` 再跑：G1、G3 跳过，G4 失败（两次请求之间 0 次摘要，第二次输入 83,213），G5 失败（只有一次请求、终态失败、无 `CTX-019`）；随即还原。

**说明。** 填充、回复脚本与 400 应答来自测试用的回环网关（真实套接字、真实 Responses 协议），被测的服务器进程与 SQLite 文件都是真的，符合 AGENTS.md 唯一例外。卡片 ID G4/G5 与主流程里已有的网关标签 `G4`/`G5` 同名，新项因此用 `GL*`、`GO*` 标签，避免按标签取请求时混在一起。

**未测：** 真机验收不适用于本项（只改基准脚本）；完整 `node bench/run.mjs` 未跑，只跑了 `--only=G,F`。

<a id="flaky-load-01"></a>

### FLAKY-LOAD-01：并行测试文件共用的服务端二进制被 cargo 反复替换

**登记时的现象。** P1 期间整套 `node --test` 下偶发失败过一次、单独运行通过的用例：`tests/motion-app-real.test.mjs` 的 [MOTION-01] answered approval exits inert，`tests/folder-picker-race-real.test.mjs` 的两项 [PICKER-RACE-01]（报 `Server startup failed: bootstrap banner was incomplete`），`tests/group-chat-real.test.mjs` 的 members answer over HTTP。当时的服务端输出日志在测试的临时目录里，随 `finally` 删除，失败原因没有留下。

**排查与证据（2026-12-03，本机 16 核）。**
- 整套 `node --test "tests/*.test.mjs"`：单独跑 1 次、与 `cargo test -p core` 同跑 1 次、三套同时跑 1 次、与 60 个并发启动探针同跑 1 次，上述四项全部通过，未复现。三套同时跑时出现的其他失败是同一工作树里同名 `.test-cache-*` 目录互相删除，属于实验本身（一棵工作树只能有一个写入方），不是本项。
- 启动耗时不是原因：同时启动 15 个服务端，打印地址用时 53–61 ms；整套测试同跑时 60 个并发启动中位 184 ms、最长 251 ms，离 `startServer` 的 30 秒上限很远。所以“没打印地址”只能是进程自己退出了，不是等不及。
- **真正的共享资源竞态。** 每个测试文件都调用 `serverBinary()`，它运行真实的 `cargo build`。即使什么都不用编译，cargo 每次也会删掉 `target/debug/server` 再复制回来（实测连续三次无改动构建，inode 依次为 232061750、232061751、232061752，链接数 1）。`node --test` 让这些文件并行，一个文件正要启动服务端时，另一个文件的构建可能正好删掉了这个路径。探针（8–15 个循环启动服务端，同时另一进程循环调用 `serverBinary()`）：60 秒 284 次构建、5,278 次启动中 3 次 `spawn … ENOENT`；120 秒 522 次构建、18,000 次启动中 7 次；40 秒 168 次构建中 7 次。另外，`CARGO_TARGET_DIR` 由几棵工作树共用（`.worktrees/governance/target`），别的工作树构建后，这个路径上就是用别的源码编出来的服务端，测试会在不知情的情况下运行它。
- 登记时的 `bootstrap banner was incomplete` 在本次运行中没有复现，这条竞态也解释不了它：路径被删时报的是 `spawn ENOENT`，不是这条。原因仍然不明：当时的输出已随临时目录删除。下面第二项修复让下次再出现时，原因会写进错误本身。

**修复。**
1. `scripts/lib/server-binary.mjs`：构建或定位之后，把 cargo 的输出复制成 `<target>/noexp-server-snapshots/<profile>-server-<修改时间>-<大小>`。cargo 保留产物的修改时间，只有重新链接时才会变，所以这个名字对应一次链接。返回的是这份副本，之后的构建不会再动它。构建加复制在 `<target>/noexp-server-snapshots.lock` 锁内完成，锁文件里写持有者的 pid，持有者已退出的锁会被接管并在 stderr 说明。一天没被取用的副本会被删除。APFS 上用克隆复制，不额外占空间。`NOEXP_SERVER_BIN` 覆盖时行为不变。
2. `bench/lib/server.mjs`：启动失败的错误现在分三种写明：进程自己退出（带退出码、信号和用时）、等满上限仍未打印地址、就绪请求返回非 200。错误里附带服务端输出的最后 20 行，调用方删掉临时目录后原因也不会丢。没有加重试，也没有放宽超时。

**先红后绿。** 新增 `tests/server-binary-real.test.mjs`：先调 `serverBinary()` 拿到路径，在另一个进程里再调一次（与并行的测试文件相同），然后断言拿到的文件 inode 没变。改动前失败（232066502 → 232066503），改动后通过。同一个探针改动后跑 90 秒：327 次构建、19,778 次启动，0 次失败，最长 134 ms。占用锁的进程已退出时，锁会被接管；用一个不存在的 pid 手工验证过。服务端以未知参数启动时，错误为 “the process exited (code 2, signal null) after 7 ms without printing its address”，后面附上服务端自己的报错。

**未测与限制。** 登记的四项在本次各轮整套运行中都通过，但改动前也没有复现，所以不能声称“已修好那四次失败”。能说的只有：已知的共享路径竞态消除了，下次若再出现启动失败，错误里会带上原因。同一个目标目录下，不经本辅助脚本的 cargo 调用（例如别的工作树里的 `cargo test -p server`）仍会替换 `target/debug/server`，但测试已不再运行那个路径。真机验收不适用（只改测试与基准的辅助脚本）。

<a id="nc-cl-06"></a>
### NC-CL-06：登录后为设备领取 App Key，写入当前网关槽

来源：ACCT-01；共享契约仅引用 sub2api `docs/noexp-client/contract.md` §5、§9。

设备 ID 在同一密钥文档的当前网关槽首次生成并保存（128 位系统随机数、无填充 base64url），退出、换 Key、重启不重建；已有非法 ID 报 STO-026，保留原文档。bootstrap 复用同一个 AccountClient、同一网关源、同一响应原因码映射，携带 App 访问令牌与设备信息；仅 `source=app`、有效 Key、`status=active` 才可覆盖本槽 Key 并标记来源。停用 Key 报 ACC-033，非法成功响应报 ACC-032；bootstrap 的余额不进入界面。存储通过 blocking 任务进行，失败报告 ACC-037。退出在一次槽更新内清 OAuth，并按用户选项只清 App 来源 Key；手填 Key、设备 ID、其他槽及未知字段保留。文件写入的本进程互斥防止首次并发初始化生成多个设备 ID。SecretBackend 的实现从存储引擎拆到 `secret_backend.rs`，每个文件仍低于 1000 行。

先失败：store 集成测试因缺 `ensure_gateway_device_id` 等方法编译失败；net 集成测试因缺 `AccountClient::bootstrap` 编译失败。实现后本地针对性结果：store 4/4（真实临时 SQLite、0600 密钥文件、重启、并发、退出、手填 Key 与其他槽保留）；net 3/3（真实 socket 的 JSON、Bearer、无 Origin/cookie、停用/错误/非法 Key、错误脱敏）；app 1/1（真实 socket + 临时 SQLite 的失败保留手填 Key、成功切换 App Key、重启保持设备 ID）。完整 OAuth 状态机接线、全量门禁和桌面/Web 四态由本批集成统一记录；本条局部证据不代表真机验收。

#### 2026-12-02 NC-CL-06 评审修正：Key 校验与旧网关迁移

`save_gateway_app_key` 原先只检查非空，导致异常网关响应可把含换行或超长 Key 写入槽，覆盖现有可用手填 Key；现复用 `save_config` 的唯一 `require_key_shape`，任何不合规值均在写入前拒绝，不另建第三套规则。同一入口写入成功后清除 `global_config.gateway_key_needs_replacement`，使从旧网关迁移过来的用户能实际使用刚领取的 App Key，保留迁移说明；SQLite 仍不保存密钥。

先失败：含换行 Key 的测试因保存返回 `Ok` 而失败；旧网关迁移标志为 1 时的测试因成功登录后 `has_api_key=false` 而失败。修后 `cargo test -p store --test account_bootstrap` 6/6 通过，新增用例用真实临时 SQLite 和密钥文件断言失败时 Key、来源及文件字节不变，成功迁移后当前与重启读取均可使用新 App Key。

<a id="nc-cl-10"></a>
### NC-CL-10：账户实现状态与验收记录归一

问题：ACCT-01 当前表仍写“未开发”，与已接线的账户模块不符；发现接口历史可达记录也没有区分当前下线状态。更新现有 integration-progress、repair-plan、README 与 CHANGELOG，当前实现、完整门禁、真实验收及后续任务只在 [NC-CL-05～10](integration-progress.md#nc-cl-parallel) 汇总；历史手动 Key 基线继续保留，不充当 OAuth 成功证据。共享契约不复制。此项只改文档，不以源码字符串断言代替行为测试，也不预填尚未完成的检查结果。

<a id="nc-cl-10-bindings"></a>
### NC-CL-10-BINDINGS：账户返回类型进入统一绑定校验

合入主线的命令结果生成器后，`SignInStarted.ts` 会由命令返回值导出，但全量类型校验遗漏了该类型；重新运行生成脚本仍不能消除差异。真实 `export_all_ts_bindings` 比较先失败，差异仅为这个文件。现把 `SignInStarted` 加入既有统一导出清单，保留完整生成结果比较，不手写绑定、不放宽校验，修后原比较通过。

<a id="nc-cl-07-08"></a>
### NC-CL-07/08：账户摘要、授权轮换与退出的同一生命周期

来源 ACCT-01。两种壳共用 `app/account`，`net/account` 只处理协议，余额只来自 `/api/v1/client/account`。访问令牌仅在内存，刷新前消费旧刷新令牌，成功后保存轮换值；401 最多刷新重试一次，403/503 不触发轮换，Retry-After 在同一 AccountClient 的克隆间共享。账户操作使用同一锁，HTTP 调用方离开后仍由拥有任务完成凭据提交；登录已存在时拒绝覆盖，设备设置进入提交阶段后不宣称能取消回滚。退出先清本地授权，撤销失败明确返回警告，可选清除本地 App 来源 Key，手填 Key 保留。取消过程中已取得的授权会尝试撤销，失败显示 ACC-039。

15 项 AppContext 回归使用真实临时 SQLite、密钥文件与外部网关 TCP 对端，覆盖完整授权/bootstrap/account/重启/轮换/401、取消、存储失败和退出；另有 3 项 net 摘要/轮换/冷却回归，发现/回调 8 项与 bootstrap 3 项见前条。先失败后修复的边界包括限流冷却、取消后撤销失败、重复登录、调用方取消与阻塞存储提交，以及 Key 已保存但 SQLite 迁移标志更新失败时丢失重试入口。最后一项用真实 SQLite BEFORE UPDATE 触发器制造失败，修后 `setupNeeded` 同时检查 Key 是否可用，解除触发器后重试复用同一设备 Key。独立复审核对共享网关源码，未发现新增阻断。真实账户授权与实际扣费仍未测，详见本批进度。

<a id="nc-cl-08-grant-01"></a>
### NC-CL-08-GRANT-01（ACCT-01）：续期失败不再无故退出，也不再让作废的 App 登录占用名额

续期前先清掉本地刷新令牌（防止重放）之后，任何失败都只记日志并返回，不区分失败类型，也不撤销。离线唤醒时（访问令牌已过期、发现结果仍缓存），一次连不上网关的续期就让用户退出登录，旧授权却仍在网关上占用每人 10 个 App 登录名额中的一个（契约 §3.3），最长 30 天；几次之后同意页返回 409 `APP_GRANT_LIMIT`，客户端只能报超时。

改动：`net::account::AccountClient::refresh` 失败时返回 `RefreshFailure { error, token_sent }`，仅当请求确定未离开本机（reqwest `is_connect()`：拒绝连接、DNS、TLS；或 `is_builder()`）时 `token_sent=false`。此时令牌仍是授权的当前令牌，会话把原登录写回安全存储，状态保持已登录，网关恢复后用同一令牌续期。其他失败（超时、5xx、`invalid_grant`、响应中断）尽力调用撤销接口：网关的 RevokeToken 对已轮换的旧刷新令牌同样找到并作废整组授权，名额释放；撤销结果（成功或失败及错误码）都记日志。写回失败时同样尽力撤销并返回 ACC-037。界面文案未改：用户看到的仍是原错误码，退出与否由状态反映。

测试（`crates/app/tests/noexp_sign_in/refresh_failures.rs`，真实 AppContext、临时 SQLite 与 `0600` 文件、真实 TCP 网关对端）：对端停止监听时续期返回 ACC-034，改动前登录被清掉（失败），改动后登录与令牌原样保留、`signedIn=true`，对端恢复后同一令牌续期成功且没有撤销请求；令牌端点 503 与轮换后断开响应两种情况，改动前对端仍有 1 个有效授权（失败），改动后为 0。测试对端补充：可停止并在同一端口恢复监听、可设置访问令牌有效期、统计有效授权数，撤销已用过的刷新令牌时与网关一样作废整组授权。真机验收记为"未测"（自动化修复任务，未启动应用，未连真实网关）。

<a id="nc-cl-08-read-01"></a>
### NC-CL-08-READ-01（ACCT-01）：安全存储读取失败不再报成"凭据无法保存"

账户模块把读取（状态、开始登录、刷新前读登录、退出前读登录）和写入共用同一个 `stored()`，任何错误都改写成 ACC-037"无法保存，请重新登录"，并丢掉存储自身的错误码。钥匙串条目不可读（STO-026 等）时，重新登录走同一个失败的读取，无法修复。现新增 `read_stored()` 原样返回存储的 `AppError`（仅阻塞任务异常退出时报内部错误）；ACC-037 只用于清除登录、保存登录与保存 App Key 三类写入。

先失败：`crates/app/tests/noexp_sign_in/storage_reads.rs` 在临时目录写入损坏的 `0600` 降级文件后，经真实 AppContext 调 `noexp_account_status`、`noexp_sign_in_start`、`noexp_account_refresh`，改动前得到 ACC-037（期望 STO-026），改动后三处都返回 STO-026 且网关对端没有收到任何请求。真机验收记为"未测"（自动化修复任务，未启动应用）。

<a id="nc-cl-09"></a>
### NC-CL-09：账户设置、双壳一致性与设置保存边界

来源 ACCT-01。设置中的 NOEXP 账户区域提供设备名称、浏览器授权链接、取消、初始化重试、余额/本月用量刷新、低余额提示及退出选项；简中、繁中、英文同步。LAN 页面隐藏本机专属账户操作，后端按 TCP 对端限制，不能以 Host 冒充本机。前端状态通过代次和请求序号拒绝迟到结果，账户变化只合并凭据字段；设置保存、配置同步和本页账户修改互斥，关闭重开仍保留在途操作。刷新失败清掉旧金额；服务端时区无效时保留原始更新时间，不让页面崩溃。此保护不构成跨独立客户端的凭据 CAS。

针对性 14 项回归覆盖真实 HTTP/SSE、状态 reducer、三语组件和文案快照。4 项状态回归在旧实现失败；真实 ACC-030/class=bug 响应曾被通用错误提示覆盖，修复后显示账户配置原因。独立复审覆盖迟到配置、保存与账户变更交错和关闭重开；协议/SSR 用例不等同于 React Hook 的全部异步竞态验收。真实灰度 Web 已走过发现/注册/PKCE 等待、关闭重开、取消、保存禁用与恢复；成功授权后的并发保存仍未测。

<a id="nc-cl-10-log"></a>
### NC-CL-10-LOG：日志真实文件回归与运行时保留基准隔离宿主过滤器

来源：NC-CL-10 总检。宿主 `RUST_LOG=warn` 会合法地过滤 INFO 日志，但四个真实文件脱敏集成测试和 T6 运行时保留基准依赖自己发出的 INFO 事件；原测试把“没有写入事件”误报成脱敏/清理失败。四个独立测试进程统一通过测试 fixture 显式设置 `NOEXP_LOG=info` 后初始化真实 logger，T6 启动的隔离 server 同样显式指定 INFO 过滤器。产品过滤器优先级和默认行为、脱敏内容断言、T6 的 2048 字节上限与运行时删除断言均未改变。

先失败：`RUST_LOG=warn` 下 `log_redaction_after_escapes` 缺少 `escape-marker line1`；T6 对父集成树编译的真实 test-gateway server 测得 `old1Deleted=false,todayKept=false`。修后在更严格的宿主 `NOEXP_LOG=error RUST_LOG=off` 下四个真实日志文件集成测试 4/4 通过；T6 在同一真实 server 上保留当天日志并删除最旧日志。所有数据均在临时目录，真实 SQLite、真实 HTTP 命令、真实文件写入与删除，不访问用户应用数据或系统钥匙串。全量门禁由父集成树统一记录。

<a id="nc-cl-10-test-features"></a>
### NC-CL-10-TEST-FEATURES：双构建协议回归显式启用本机测试网关

全量工作区 720 项通过、4 项人工/外部环境用例忽略后，灰度附加 net/store 套件编译失败：新账户协议测试使用的 `HttpModelClient::for_loopback` 仅在 test-gateway feature 提供，灰度命令此前没有启用它。现在两次测试运行都显式启用 `net/test-gateway`，灰度同时保留 `kernel/gray-gateway`；三个依赖该能力的 net 集成测试声明 `required-features`，单独运行无 feature 的 crate 时不会意外编译不存在的接口。完整 `pnpm test` 仍执行这些测试，不删除用例或弱化断言。测试入口本身仍受测试构建与显式测试配置限制，产品构建默认不启用。

<a id="nc-cl-10-test-resources"></a>
### NC-CL-10-TEST-RESOURCES：为真实浏览器测试设置明确的并发上限

本机 Node 默认同时执行 15 个测试文件，每个文件还会启动真实 Chromium 子进程、esbuild 或 Rust HTTP 服务。完整运行 390 项中 383 项通过，7 项失败都由浏览器在既有 5 秒退出期限内没有完成清理触发。`test:ts` 现显式设置文件并发数为 4；测试集合、断言和退出期限不变，不把强制结束计为成功。对照完整运行没有再发生浏览器退出失败，但另有两项因 Cargo 公共 server 路径在启动时消失而失败（379 项，377 通过，2 失败；对应失败阻止了后续嵌套用例执行），因此该对照不记为全量通过。同期观察到外部会话正在清理工作树，但不能证明它造成这两次路径消失；本机 Cargo 的依赖产物位于 `build/.../out`，`deps` 不存在也不能作为删除证据。原因保留未确认，不为未复现的 Cargo 竞争增加锁或快照抽象。换用独立 target 后完整 Node 390/390 通过、0 跳过；最终完整门禁统一记录在当前进度。

2026-12-03 最终复验（`142f2976`）：独立 target 下完整 `pnpm test` 通过；完整基准中的 S1 又执行一次同样的完整测试并通过，Node 390/390、Rust 含灰度复跑 849 次通过、5 次人工/外部环境忽略，钥匙串条目 0→0。原 helper 保留，未增加锁、快照或重试。基准所有已观测项目零失败；未测环境及真实账户四态见[当前进度](integration-progress.md#nc-cl-parallel)。

<a id="nc-cl-09-native-open"></a>
### NC-CL-09-NATIVE-OPEN：桌面授权页重开接入系统浏览器

来源 NC-CL-09 双壳真机验收：`031992f6` 原生设置的「打开登录页」仍渲染 `target=_blank` 链接，WebView 未注册新窗口处理，点击后没有可观察的新授权页。首次登录的自动打开已经接到系统 launcher；未观察到 Chrome 新页不能证明该路径没有执行，本次不把它归因为同一个缺陷。

新增桌面专属 `noexp_sign_in_open { loginId }`，只从 AccountService 当前 Pending 取内存授权 URL，不接收前端 URL、不持久化、不重新 discovery/register，也不延长等待期限。有效回调到达时在同一 pending 锁下移除 URL；交换、取消、超时及完成后拒绝重开，提交中返回既有 ACC-009，其余无可用授权页返回 ACC-011（三语）。读取 URL 后释放锁再调用既有 driver；若取消发生在读取之后，操作系统仍可能打开旧页，但旧 flow 无法提交凭据。重开只报告打开请求结果，不把它标成授权成功。错误只返回 code/class 与通用说明，避免 OS stderr 回显 URL 参数；复制链接入口保留。独立复审发现关设置再开会清掉前端 URL 缓存，现由 Pending 的同一 URL 推导 `canOpenAuthorizationPage`；桌面凭 loginId 恢复按钮，交换期间禁用，不为恢复入口持久化 URL。

先失败：新增 3 条真实 AppContext/桌面 JSON 命令回归在旧实现全部返回 STO-404，组件回归仍得到原生 `<a>`，因此失败；关设置再开后的按钮恢复回归亦先红后绿。修后登录生命周期 18/18 通过；新增用例通过真实 HTTP 网关协议与回环回调覆盖等待、旧 ID、取消、超时、令牌交换阻塞、bootstrap 阻塞与完成，并验证重开不增加网关请求、不改变待授权状态，HTTP 来源（含本机）不能调用桌面 launcher。测试使用临时 SQLite 与显式文件密钥后端；真实 launcher 对本地测试 URL 返回 ACC-117，未打开用户浏览器，这只证明真实调用与校验边界，不冒充成功打开的真机证据。组件/真实 HTTP 链接 12/12、三语快照与 launcher 2/2 通过；`pnpm check` 21 项零错误，前端、默认 features server 与正式 macOS debug `.app` 构建通过。构建日志为 `/tmp/nc-native-open-{build,server,native}.log`；独立只读复审覆盖锁顺序、URL 所有权与关闭恢复。完整基准（含 S1 全量测试）与新版桌面真机结果由本次最终验收补记。

2026-12-03 `4e0e3f1e` 正式原生复验已完成：关闭/重开设置后按钮恢复，点击实际打开系统 Chrome，取消后重新登录成功并恢复同一 App Key，余额手动刷新成功。最终同意点击未由 agent 记录；完整基准及双壳同版证据统一见 [当前验收](integration-progress.md#nc-cl-parallel)。

<a id="l1-01"></a>
### L1-01：测准检查点耗时，并行无依赖的 Git 读取

来源：L1 原始 150 ms 验收线；`875e6eea` 总检的 warm p95 314.4 ms、独立 250.3 ms，以及旧 `031992f6` 独立 243.4 ms 均未达标。请求前计时在 `maybe_create_turn_checkpoint` 之前结束，基准把整个检查点阶段算进所谓 `http_connect_ms`。独立临时工作区实测该阶段才是主要等待：仅补测量、尚未优化的一轮检查点 p50 86.0 ms，测量区间外残差 p50 1.58 ms。真实 Git Trace2 还观察到每轮 17 次进程；Git 内部中位耗时 1.862 ms，不能把总等待解释成真实 HTTP 连接耗时。

最小改动：HEAD 与 Git 目录读取并行；初始 HEAD/index 状态与禁止刷新 index 的 status 并行；用已捕获 HEAD 的 SHA 查询 tree，与独立临时 index 建树并行。三处均用 `join!` 等待两支收尾后按原次序处理错误，避免短路取消写树支路。`read-tree → add → write-tree`、`commit-tree → update-ref → 后置 HEAD/index 校验` 仍按依赖串行，模型请求仍等待完整检查点完成。没有缓存工作区状态、删安全检查、延后快照或改变 150 ms 阈值。运行 trace 新增真实 `checkpoint_ms` 并将总时间边界移到检查点后；原 HTTP 标签改为明确的 `unattributed_ms` 残差。L1 同时要求每轮存在成功检查点，不能靠跳过检查点达标。

先失败的真实 AppContext 回归在收到完整 HTTP 模型请求时已能读到检查点，但缺 `checkpoint_ms`；修后通过，并验证快照保存工作区当前字节与未跟踪文件、HEAD 和用户暂存区字节不变。app 检查点套件 3/3、driver 的无提交仓库/损坏引用/worktree/回滚套件 16/16 通过；`pnpm check` 21 项零错误、零警告。只读独立复审未发现安全阻断。所有测试使用临时 SQLite、真实 Git、真实 HTTP/SSE 与显式文件密钥后端，未读取用户 profile、钥匙串或浏览器。

完整 L 组做了五组配对，每轮为 1 cold + 10 warm；保留全部结果，未挑选过线结果。按前后对应的 warm p95，前三组为 `332.5 → 274.9`、`168.1 → 280.0`、`130.6 → 91.1` ms，最后两组为 `215.3 → 194.1`、`150.5 → 108.0` ms。各轮都有成功检查点；负载变化仍能让修后超线，因此这里只记录局部改善，不宣称 L1 最终验收通过。原始 JSON 与汇总位于本隔离工作树的 `bench/results/*-nc-l1-{pair,final-pair}-*.json`、`bench/results/nc-l1-comparison.md`（本地证据，未入库）。实现批次当时未测桌面/Web 真机路径；后续同产品快照的双壳实测、完整 `pnpm test` 与冻结二进制 strict 基准已由集成树统一记录在 [当前验收](integration-progress.md#nc-cl-parallel)。

<a id="m14b-fixture-01"></a>
### M14B-FIXTURE-01：并行浏览器基准使用显式 HTTPS 测试入口

来源：M14b 剩余验收。旧夹具直接让 Researcher 导航 `127.0.0.1`，与真实产品 S-10 内网限制冲突。旧实现真实运行的地址契约测试先失败（得到 `http:`，要求 `https:`）。现只改基准环境：`NOEXP_EGO_CONTRACT_PUBLIC_ORIGIN` 指向临时 HTTPS 入口，`NOEXP_EGO_CONTRACT_PORT` 指定该入口唯一转发的本轮 loopback 端口。监听器仅返回三个固定 GET 页面和独立、禁止缓存的本轮 health 标记；其他路径 404、其他方法 405，不读文件、不代理请求。开始浏览前必须通过公网 HTTPS 读回同一本轮标记；不接受重定向。三名 Researcher、三次重叠页面请求和模型请求、三个不同页面关闭与会话空间保留的断言不变；同源的三个页面仍须并发。显式 profile 配置不匹配时记失败。清理复用 `cleanupResources`，一项失败仍尝试关闭监听器及释放空间，并保留原错误。

`node --test tests/m14b-fixture.test.mjs` 三项真实 socket 回归通过：固定路由与方法、health 不污染访问记录、三请求重叠、挂起请求关闭、重复关闭和非法 HTTPS 配置。它们不启动浏览器或 tunnel，不证明公网 HTTPS 或完整 M14b 已通过。`pnpm check` 21 项零错误、零警告，初始 test-gateway server 与前端构建通过。独立复审要求结果只能在清理成功后写入，现清理失败只产生一行 FAIL，不会同时计 PASS；复审无剩余阻断。完整门禁由集成树统一执行。

**本次环境证据（2026-12-03）：BLOCKED，未执行完整 M14b。** 新建独立 user-data-dir 的 Ego 实例；浏览器启动侧必须使用 `--startup-ego-browser-service=<名称>`，CLI 使用 `--ego-server-name=<同名>`。正确命名后真实 CLI 能连接，但返回 `Please complete the onboarding process first`；用户暂时无法操作，未写偏好绕过初始化。官方 `help()` 只提供 `profiles()` 列已有 profile 和 `taskSpace(..., { profileId })` 选择，未提供创建 profile API。未执行个人 profile 枚举、页面操作或显式钥匙串操作，未创建 tunnel；noexp 测试指定文件密钥后端。未观测 Ego 初次启动内部是否访问系统钥匙串，不能据此宣称浏览器的钥匙串隔离已验证。仅停止本轮具备匹配 user-data-dir 与服务名的实例，保留隔离目录供后续引导；默认 Ego 服务与用户页面未清理。日志及红绿证据保存在本机 `/Users/leon/Documents/Codex/2026-12-03/nc-m14b/evidence/`。

**重跑条件与命令。** 用户先完成隔离实例引导且不导入个人数据，创建本轮专用、非默认 `noexp-contract` profile；记录实际 ID，不能以环境变量有值代替隔离证明。为该实例准备一个仅转发参数的可执行脚本，统一供产品 driver、基准检查和清理使用，不修改已安装 CLI：

```sh
#!/bin/sh
exec "/absolute/path/to/real/ego-browser" --ego-server-name=noexp-m14b-contract "$@"
```

只允许临时 HTTPS tunnel 转发至下列本轮专用端口；不得指向 noexp、Ego 调试端口、文件服务器或其他服务。入口由验收操作者创建和销毁，基准不管理 tunnel，也不自动探测个人环境。在独立 target 构建 `server --features test-gateway` 和前端后运行（路径、profile ID、HTTPS 域名及已保留的专用端口按实际环境填写）：

```sh
EGO_BROWSER_BIN=/absolute/path/to/ego-contract \
NOEXP_EGO_CONTRACT_PROFILE='<test-owned-profile-id>' \
NOEXP_EGO_CONTRACT_PUBLIC_ORIGIN='https://<temporary-fixture-host>' \
NOEXP_EGO_CONTRACT_PORT=49671 \
NOEXP_SERVER_BIN=/absolute/path/to/test-gateway/server \
NOEXP_TEST_MODE=1 NOEXP_SECRET_BACKEND=file \
node bench/scenarios/r2-parallel.mjs
```

该入口执行 R2 与 M14b，失败或未观测返回非零；完整报告用相同环境执行 `node bench/run.mjs --only=R --skip-build --strict`。结束后关闭本轮 tunnel 和测试实例、删除本轮临时 profile；禁止清默认浏览器或复用个人 profile。当前未完成这些前置条件，不能将 M14b 记为通过。

2026-12-03 L1 与 M14b 集成、四笔真实 App Key 消费及余额自动刷新证据已统一写入 [NC-CL-05～10 当前验收](integration-progress.md#nc-cl-parallel)。L1 在完整基准中过线；M14b 仍因隔离实例首次引导缺失而未测。该记录不关闭上方 Chromium 间歇性问题。


<a id="ego-ready-01"></a>
### EGO-READY-01：区分浏览器能力、连接健康与首次引导

来源：用户要求同时评估 Ego Lite 在客户端中的使用与替代 Chrome 验收。`BrowserDriver::is_available` 被每轮模型工具能力计算调用，旧实现跑 `--version` 并永久信任版本缓存；CLI 删除后仍可用，只有版本应答的程序也能通过自检。真实独立 Ego `0.6.4.28` 在未完成引导时返回 exit 0 和 stdout `Please complete the onboarding process first.`，旧双流选择丢弃无 sentinel 的 stdout，界面只见通用协议错误。

修复：能力发现只解析当前 CLI 路径，不派生进程、不读取版本缓存，继续允许用户请求开启可恢复的能力。显式自检才执行常量 JavaScript，验证本轮随机 marker，再读版本摘要；两步共用 10 秒执行预算，超时交现有 `Process::output` 终止并回收子进程。这个无 profile/页面访问的探测来自 Ego 官方 Skill 的 `references/install-macos.md`（其 runtime 验证示例为 `console.log('ego-browser ready')`）；不另建驱动、服务或浏览器。诊断直接调用 `health_check`，不先吞成“未安装”。删除失去产品调用的版本 getter。真实首次引导提示统一映射 `BRW-051`，自检运行时未通过映射 `BRW-052`；现有错误呈现与浏览器提示使用三语对应恢复步骤。未知动作错误不假定是离线，也不自动安装、启动或升级 Ego。

先失败：`cargo test -p drivers --lib ego_readiness` 三项在旧版全部失败：捕获的真实 onboarding 输出变成 `BRW-001`；指向真实 Node 的临时链接删除后可用性仍为 true；只有版本输出的真实 Node 被当作已连接的 Ego。新增前端恢复提示测试也先失败。修后新增 Rust 四项通过（含真实 Node 执行产品探测脚本并读回随机 marker，正常 framed 页面文本提到 onboarding 不误判），Ego 模块 16/16，通过的前端浏览器/共享错误/i18n 检查 9/9。测试没有启动真实 Ego，没有浏览器替身来证明就绪；原有协议 peer 测试只算驱动分支回归。现有两处 peer 的版本健康断言由上述真实程序反例取代。`pnpm typecheck` 通过，`pnpm check` 21 项零错误/零警告，app diagnose 定向匹配 3/3 通过。独立只读复审无剩余阻断；集成总检与两端真机结果由父集成树补记。

UI 触发路径：打开右侧 ego lite 面板或执行浏览动作，若 CLI 返回已捕获的首次引导提示，显示 `BRW-051` 的“完成首次引导后重新检测”；诊断 → 自检在有 CLI 但运行时探测不通过时返回 `BRW-052`。不存在的显式 CLI 仍走原来的 `BRW-001`，测试模式禁止发现用户 CLI 仍为 `BRW-050`。普通脚本/未知连接失败仍保留通用动作错误，未用推测的字符串扩大“服务不可达”分类。

验收边界与后续：本批只运行独立 target 下的真实 Node、文件系统与捕获回执解析，没有访问个人 profile、系统钥匙串或 SSH，也没有启动 M14b 隔离实例。浏览器服务成功、首次引导 GUI 与恢复重试的真实两端路径未测；完整 M14b 仍 BLOCKED。Desktop/Web 控制的是 noexp 宿主的 Ego，面板是快照/截图，真实网页登录在 Ego 独立窗口。Ego 可承担真实 Web UI/M14b 验收；替换现有 Chrome 用例前，必须逐项验证隔离 profile、TaskSpace/Page 关闭、CDP Fetch/iframe/event 语义。`finish` 不等于进程退出，crash/强停/临时 profile 销毁测试仍须独占浏览器进程，不能通过更换工具掩盖原 Chromium 关闭缺陷。没有新 ADR：这次澄清并修复现有驱动职责，未改变产品架构。

本机红绿日志：`/Users/leon/Documents/Codex/2026-12-03/ego-readiness/evidence/` 的 `rust-red.log`、`rust-green.log`、`frontend-red.log`、`frontend-green.log`、`ego-tests.log`；捕获输入随 `crates/drivers/src/ego/tests/onboarding-output.json` 保存（仅 exit code 与公开引导文案）。


EGO-READY-01 渲染闭环补充：交付前沿真实调用路径发现自检条目直接渲染 `HealthCheckItem.message`，共享三语 mapper 尚未接进该处。新增 `tests/ego-diagnostics.test.mjs` 实际 SSR 渲染 `DiagnosticsDrawer`，旧版在第一条 localized summary 断言失败；现所有带 errorCode 的自检条目复用 `describeAppError`，显示本地化摘要与恢复步骤，保留 code 标记和可展开的原始诊断消息，不新增浏览器专用分支。三个语言、051/052 的实际组件回归通过，与浏览器/共享错误/i18n 合计 10/10；typecheck 通过。红绿日志为本机证据目录的 `diagnostics-ui-red.log` / `diagnostics-ui-green.log`。这仍是组件渲染验证，不是实际 Ego 服务或首次引导 GUI 验收。
<a id="nc-cl-10-browser-03"></a>
### NC-CL-10-BROWSER-03（GATE-01）：按真实进程状态清理 Chromium，不依赖退出通知或调试响应

来源：`dd79ae11` 全量 Node 393/394，AUTH-OPEN-01 行为断言通过但清理误报或实际发生强停。原日志没有进程状态与最终退出结果，因此无法确认那一次的唯一原因。`2912ee95` 上四文件真实浏览器并发 41/41，随后 120 次 AUTH 定向运行有 119 次成功、1 次独立的启动端口文件读取竞态，均未复现原退出现场；不把正常样本当作排除问题的证据。

确定性真实反例一：让真实 Chrome 收到 `Browser.close`，在其页面调试连接关闭后阻塞测试 Node 线程 5.2 秒。Chrome 已正常退出，`ps` 显示主 PID 为 `Z`；5 秒回调却因 Node 尚未派发 exit 事件而发送 SIGKILL，系统对 zombie 的 kill 返回成功，原 helper 因此报告 forced；紧接着派发的 exit/close 仍为 `code=0, signal=null`。这反证了 [NC-CL-10-BROWSER-02](#nc-cl-10-browser-02) 中“不会把已经退出的主进程误记为强停”的旧断言。红灯 `/Users/leon/Documents/Codex/2026-12-03/nc-chromium-ego-acceptance/evidence/browser-shutdown/nc-chromium-zombie-red.log` 与现场 `/Users/leon/Documents/Codex/2026-12-03/nc-chromium-ego-acceptance/evidence/browser-shutdown/nc-chromium-pending-block-repro.log`。

确定性真实反例二：在 stop 前 SIGSTOP 本次 Chrome 主进程及其 utility。原 helper 先等待 `SystemInfo.getProcessInfo`，该请求无法回复，owned 列表仍空，5 秒只强杀主进程，漏掉仍存活的 utility。红灯 `/Users/leon/Documents/Codex/2026-12-03/nc-chromium-ego-acceptance/evidence/browser-shutdown/nc-chromium-stalled-cdp-red.log`，测试最终恢复了该测试拥有的暂停进程。

修复复用 `bench/lib/processes.mjs` 唯一进程读取入口，POSIX 在 stop 开始后直接读取本实例 Chrome 执行子进程及启动身份，不依赖 CDP 回复；watchdog 与退出后的等待共用同一运行态判据，`Z`/已消失不当活进程，存活的暂停进程仍须被终止。子进程以 PID 与 `lstart` 比较身份，不能用可能因重托管而变化的父 PID 排除孤儿。`lstart` 为秒级且 ps→signal 并非原子进程句柄，只降低旧 PID 复用风险，不宣称消除所有竞态。进程表失败报告清理错误，不当成退出；watchdog 错误路径仍收集强停失败。5 秒 timer 仍在查询前创建，未延时、重试或忽略真正强杀。强停错误现含受控 PID、类别、状态和最终 code/signal，不打印命令路径。Windows 保留原 CDP/OS liveness 分支，本轮未实测 Windows/Linux。

候选实现曾错误地把所有物理后代作为 profile 资源：四文件 40/41、侧聊独立复验均在 main 正常退出后强停了两项仍运行的 GoogleUpdater `--wake-all`/`--wake`。该安装级更新器不是本次临时 profile 的资源。最终所有权限定为 main 与其带 `--type` 的 Chrome 执行子进程，不向安装级 updater 发信号；并按 [Chromium 官方开关](https://chromium.googlesource.com/chromium/src/+/refs/heads/main/chrome/common/chrome_switches.h)及[官方浏览器测试](https://chromium.googlesource.com/chromium/src/+/4a136627abe8f89cf403b13cf55689f01bc05826/chrome/test/base/in_process_browser_test.cc)加入本次启动参数 `--disable-updater-scheduler`，避免本测试唤起 updater，不修改系统更新配置。失败日志 `/Users/leon/Documents/Codex/2026-12-03/nc-chromium-ego-acceptance/evidence/browser-shutdown/nc-chromium-03-focused-green.log`、`/Users/leon/Documents/Codex/2026-12-03/nc-chromium-ego-acceptance/evidence/browser-shutdown/nc-chromium-extra-children-diagnostic.log` 保留。

真实 Chrome 与进程读取回归 8/8：通知延迟后正常退出、请求前/后分别暂停真实 main+utility 且原 5 秒强杀继续失败、未完成 CDP 立即断线、共享清理及缓存删除、第二浏览器不受影响、真实崩溃仍失败、进程表读取错误仍失败。日志 `/Users/leon/Documents/Codex/2026-12-03/nc-chromium-ego-acceptance/evidence/browser-shutdown/nc-chromium-whole-tree-green.log`。收紧所有权与加入 updater 启动开关后，四文件浏览器清理均正常，但 SIDE-01 的既有“Side two 预览历史”子断言超时，计 38/41（三层失败属于同一断言），保留 `/Users/leon/Documents/Codex/2026-12-03/nc-chromium-ego-acceptance/evidence/browser-shutdown/nc-chromium-03-owned-green.log`；随后关闭/进程读取与完整侧聊二并发复验 29/29，含该预览断言，日志 `/Users/leon/Documents/Codex/2026-12-03/nc-chromium-ego-acceptance/evidence/browser-shutdown/nc-chromium-03-final-targeted.log`。未改侧聊产品代码或断言。`pnpm check` 21 项零错误、零警告，独立只读复审未发现阻断。所有浏览器使用临时 profile，没有操作用户浏览器或读取用户凭据。最终完整门禁由集成树执行；原 AUTH 失败的现场因果仍未证明。

<a id="nc-cl-10-browser-04"></a>
### NC-CL-10-BROWSER-04（GATE-01）：等端口文件写完整再连接真实 Chromium

来源：03 定向四并发的第 20 个真实 AUTH-open 样本在浏览器启动阶段失败，`DevToolsActivePort` 已存在但 `new WebSocket` 得到 Invalid URL，尚未建立任何调试连接；主进程随后正常退出。这是独立启动竞态，不是关闭超时。日志 `/Users/leon/Documents/Codex/2026-12-03/nc-chromium-ego-acceptance/evidence/browser-shutdown/nc-chromium-auth-startup-red.log`。

原 helper 只等待文件存在，再一次性读取。新实现保留原 10 秒启动总期限，等到端口为 1–65535 的整数、第二行为带完整 UUID 的 browser 调试路径后才连接（路径格式见 [Chromium 实现](https://chromium.googlesource.com/chromium/src/+/refs/heads/main/content/browser/devtools/devtools_http_handler.cc)）；文件尚未出现、为空或尚未写完整继续在原期限内等待。只对 ENOENT 继续等待，真实读取错误立即抛出；spawn 错误、正常/信号退出均及时终止，过期明确报告未发布有效 endpoint，不打印文件内容。没有重试浏览器启动或修改 5 秒清理期限。

真实回归在临时 profile 分别预留空文件和端口完整但 UUID 截断的内容，随后由真正 Chrome 自己写入可连接的 endpoint。空文件在旧实现先报 Invalid URL；截断路径也证实仅校验前缀仍会提前连接失败。修复后两种情况都通过真实 CDP 求值并正常关闭。红灯 `/Users/leon/Documents/Codex/2026-12-03/nc-chromium-ego-acceptance/evidence/browser-shutdown/nc-chromium-endpoint-red.log`、`/Users/leon/Documents/Codex/2026-12-03/nc-chromium-ego-acceptance/evidence/browser-shutdown/nc-chromium-endpoint-truncated-red.log`；最终绿灯 `/Users/leon/Documents/Codex/2026-12-03/nc-chromium-ego-acceptance/evidence/browser-shutdown/nc-chromium-endpoint-final.log`，2/2。未替换 Chrome、WebSocket 或文件系统，也未操作用户 profile。后续综合门禁由集成树记录。

2026-12-03 集成补充（NC-CL-10）：上述 Chromium/Ego 修复及 FLAKY-SIDE-02 已在 `19263d93` 收口，完整 check 与 pnpm test 通过，非 quick strict 必过 54/0/1（仅 M14b 未测）；双端真实预览、七笔分构建计费、延迟与工具边界统一见 [当前验收](integration-progress.md#nc-cl-parallel)。这不将真实 Ego、Windows/Linux 或历史单次强杀的唯一因果记为已验证。

<a id="gwa-ws-01"></a>
### GWA-WS-01（GW-01）：WebSocket 升级被 408/429/5xx 拒绝时按 Retry-After 重试

来源：网关只读审计。网关对每个 Key 的 `/v1/responses` WebSocket 入站连接上限为 64（sub2api `backend/internal/config/config.go` 的 `max_ingress_connections_per_api_key`），满额时升级请求得到 429、`Retry-After: 5` 和 `{"error":{"type":"rate_limit_error",...}}`（`backend/internal/handler/openai_gateway_handler.go:2578-2582`）；取连接租约失败时为 503（同文件 2573-2575）。客户端 `crates/net/src/responses/websocket.rs` 的升级失败分支走 `Accumulator::error()`，固定 `retryable=false`、`retry_after=None`，不读响应头；运行引擎只在 `retryable` 为真时重试（`crates/core/src/run/streaming.rs`），所以默认传输下一次 429 直接让这一轮失败，而同样的 429 走 HTTP 会按 Retry-After 重试。

改动：把 HTTP 路径对非 2xx 回复的处理从 `send_gateway_request` 中提出为 `sse::unsuccessful_reply_error`（状态、`Retry-After`、回复体三项输入），HTTP 与 WebSocket 升级失败都调用它；`Retry-After` 由同一个 `sse::reply_retry_after` 读取（reqwest 与 tungstenite 共用 `http` 1.x 的 `HeaderMap`）。重试判断仍只有 `is_retryable_status` 一份。WebSocket 升级回复的回复体（tungstenite 已读入的部分）也因此和 HTTP 一样接在状态后面并参与超窗识别。404/405/426/501 仍按原样退回 HTTP。

先失败：`crates/net/src/responses/tests/refusals.rs::an_upgrade_refused_with_408_429_or_5xx_is_retryable_and_keeps_retry_after`，本机回环对端在真实套接字上对 `GET /v1/responses` 升级依次回 429（`Retry-After: 5`，网关原文回复体）、408、503、403。改动前 429 得到 `(retryable=false, retry_after=None)`（失败），改动后 429 为 `(true, 5s, Transient)`，408 与 503 为 `(true, None, Transient)`，403 为 `(false, None, UserFixable)`。真机验收记为"未测"：需要真实 Key 并占满 64 个连接，自动化修复任务未启动应用、未连真实网关。

<a id="gwa-err-01"></a>
### GWA-ERR-01（GW-01、ACCT-01）：网关拒绝请求时按它给的原因分别说明，告诉用户怎么做

来源：网关只读审计。CTX-OVF-01 之后 `sse.rs` 已读取非 2xx 回复体并把原因接在状态后，但错误码一律是通用的 `NET-001`；界面见到文字里的 401/403 就显示"网关拒绝了密钥"，余额用完、Key 过期、Key 停用、分组不可用都是同一句话，429 的额度用完还会被当作限流重试。网关（sub2api `backend/internal`）对 `/v1/responses` 实际发出的拒绝：

| 网关回复 | 出处 | noexp 码 | 分类 |
| --- | --- | --- | --- |
| 401 `{"code":"API_KEY_REQUIRED"}` | `server/middleware/api_key_auth.go:99` | `NET-050` | 用户可修复 |
| 401 `{"code":"INVALID_API_KEY"}` | 同文件 50、82、110 | `NET-051` | 用户可修复 |
| 401 `{"code":"API_KEY_DISABLED"}` | 同文件 136 | `NET-052` | 用户可修复 |
| 403 `{"code":"API_KEY_EXPIRED"}` | 同文件 233、239 | `NET-053` | 用户可修复 |
| 401 `{"code":"USER_INACTIVE"}` | 同文件 165 | `NET-054` | 用户可修复 |
| 403 `{"code":"INSUFFICIENT_BALANCE"}` | 同文件 274 | `NET-055` | 用户可修复 |
| 403 `{"code":"GROUP_NOT_ALLOWED"}` | 同文件 432 | `NET-056` | 用户可修复 |
| 403 `{"code":"ACCESS_DENIED"}`（Key 的 IP 限制） | 同文件 151 | `NET-057` | 用户可修复 |
| 403 `{"error":{"type":"billing_error"}}` | `handler/gateway_handler.go:2579`，经 `handler/openai_gateway_handler.go:626-631、638-643` | `NET-058` | 用户可修复 |
| 429 `{"error":{"type"/"code":"insufficient_quota"}}`（Key 额度用完） | `server/middleware/middleware.go:84-91`，经 `api_key_auth.go:318-322` | `NET-059` | 用户可修复，不重试 |
| 429 `{"error":{"type":"rate_limit_exceeded"}}` 且 `Retry-After` 不超过运行引擎上限 120 秒（分组/用户 RPM，或即将重置的平台额度） | `handler/gateway_handler.go:2556-2569` | `NET-060` | 暂时性，按 Retry-After 重试 |
| 429 `{"error":{"type":"rate_limit_exceeded"}}` 无 `Retry-After`（Key 的 5h/1d/7d 时间窗）或超过 120 秒（日/周/月平台额度） | `handler/gateway_handler.go:2544-2554、2562-2569` | `NET-062` | 用户可修复，不重试 |
| 404 `{"error":{"type":"model_not_found"}}`（分组里没有能提供该模型的上游），或 404 `{"error":{"type":"invalid_request_error","code":"model_not_found"}}`（分组的模型白名单不含该模型） | `handler/no_account_error.go:132`，经 `openai_gateway_handler.go:733-738、749-753`；`server/middleware/group_model_allowlist.go:86`，经 `middleware.go:131-137` | `NET-061` | 用户可修复 |

只登记以上网关源码里确有的码；`USER_NOT_FOUND`、`GROUP_DELETED`/`GROUP_DISABLED`、`SUBSCRIPTION_*`、`USAGE_LIMIT_EXCEEDED` 等未列入，仍按 `NET-001` 报出并带网关原文。

改动：新增 `crates/net/src/gateway_refusal.rs`，按回复体的平铺 `code` 或 OpenAI 式 `error.code`/`error.type` 识别上表（12 个码只在这一个产品文件里出现，符合规则 13）。GWA-WS-01 提出的 `sse::unsuccessful_reply_error` 在不是超窗时用它给出 `AppError::coded(码, 分类, "Gateway returned HTTP 403: [INSUFFICIENT_BALANCE] …")`，HTTP 与 WebSocket 升级两条路径都经过它；用户可修复的拒绝即使是 429 也不重试、不带 Retry-After。前端 `src/core/errors/gateway.ts` 在通用"密钥被拒"判断之前按码给出说明与下一步（三语 `error.gateway*`），涉及 Key、登录、充值的带"打开设置"按钮，文案指向设置里的「NOEXP 账户」及其已有的「充值」「API 密钥」页面按钮，不新增链接；网关原文仍作为详情显示。

先失败：`crates/net/src/responses/tests/refusals.rs::gateway_refusals_reach_the_caller_as_their_own_codes_over_both_transports`，本机回环对端在真实套接字上按网关原样的状态、回复体（429 限流另带 `Retry-After: 7`）回应，HTTP 与 WebSocket 两种传输各 12 种；改动前第一种即得到 `("NET-001", Transient, …)`（失败），改动后每种都是表中的码与分类、带网关原文，只有 `NET-060` 可重试且保留 7 秒。`tests/errors.test.mjs` 的 `[GWA-ERR-01]` 用三种语言真实目录跑 `describeAppError`，改动前 `NET-050` 显示通用"网关拒绝了密钥"（失败），改动后 12 个码在三种语言下各有不同的说明与下一步、"打开设置"按钮按表出现、网关原文保留为详情。真机验收记为"未测"：需要真实 Key 且处于欠费、过期、停用等状态，自动化修复任务未启动应用、未连真实网关。模型目录（`catalog.rs` 的 `NET-401`/`NET-429`）与流已开始后的 `response.failed` 事件不在本项范围内。

复审补正（同一编号）：网关 `billingErrorDetails` 对三种限制都回 429 `rate_limit_exceeded`，只有 `Retry-After` 不同：RPM 给出不到 60 秒，Key 的 5h/1d/7d 时间窗不给，平台日/周/月额度给出到重置的秒数（可达数小时或数天，取不到重置时间时为 60）。原先三者都是可重试的 `NET-060`，额度用完的周期也会被重试到上限、每次等 120 秒，文案还说"会自动重试"。现在 `gateway_refusal::recognise` 带上回复的 `Retry-After`：存在且不超过 `MAX_HONORED_RETRY_AFTER` 时仍是 `NET-060`，否则为新码 `NET-062`（用户可修复，不重试），界面说明周期用量上限已用完、周期结束后恢复，并指向「NOEXP 账户」里的「API 密钥」查看限额（三语 `error.gatewayUsageWindow.*`）。`MAX_HONORED_RETRY_AFTER` 从 `core/src/run/limits.rs` 移到 `kernel`，运行引擎与网关客户端共用这一份。先失败：上述 Rust 测试新增无 `Retry-After` 的 7d 时间窗与 `Retry-After: 86400` 的日额度两例，改动前得到 `("NET-060", Transient, …, true)`；`tests/errors.test.mjs` 新增 `NET-062`，改动前没有对应说明。真机验收仍记为"未测"：需要真实 Key 处于时间窗或平台额度用完状态。

复审补正（同一编号）：`model_not_found` 还有第二个发出方，分组模型白名单中间件 `server/middleware/group_model_allowlist.go:86` 经 `OpenAIErrorWriter`（`middleware.go:131-137`）回 404 `{"error":{"type":"invalid_request_error","code":"model_not_found"}}`，原文为该模型"is not available for this group"。客户端按 `error.code` 已给出 `NET-061`，但说明写的是"网关没有可提供这个模型的账号"：既不符合白名单这一种，也把网关内部的上游账号暴露给用户，与用户自己的「NOEXP 账户」混淆。改为"网关不向你的 API 密钥提供这个模型"（三语），上表与源码注释补上第二个出处。先失败：`tests/errors.test.mjs` 的 `[GWA-ERR-01] the model refusal reads right for both gateway emitters…` 用两个发出方的原文跑 `describeAppError`，改动前英文说明含 "account"（失败）；Rust 测试补白名单回复体一例，确认它在两种传输下都是 `NET-061`。

<a id="test-cleanup-01"></a>
### TEST-CLEANUP-01（DBG-10、DBG-11、DBG-12）：测试资源按后建先放的顺序释放，一项失败也放完其余各项

来源：CREAO 分支全量检查（creao-gate5，2026-12-03）在 `tests/creao-narration-real.test.mjs` 卡了约 2 小时后被中止。CREAO-09 报 `ENOTEMPTY: rmdir …/chromium/Default`，随后整个测试文件不再退出。

原因：`node:test` 的 `t.after` 按注册顺序执行，并且一个钩子抛错后跳过剩下的钩子（本机 Node 26.12 实测）。这个测试最先注册删除临时目录，于是先删目录，而这时服务器、网关和 Chromium 都还在用它；删除失败后，停服务器、关网关、停浏览器的钩子都没有执行，进程一直留着。DBG-10 里残留数小时的测试服务器、DBG-11 的卡死，都是同一个原因。

修复：`tests/helpers/cleanup.mjs` 新增 `deferCleanup(t, release)`。每个测试上下文只注册一个 `t.after`，按后建先放的顺序调用 `cleanupResources`，任何一项失败都继续释放其余各项，最后把所有错误一起报告。注册了两个以上 `t.after` 的 16 个测试文件全部改用它。

先失败：`tests/cleanup-resources.test.mjs` 的 `[TEST-CLEANUP-01]` 在临时目录写一个测试文件，按顺序登记临时目录、真实 HTTP 服务器和一个会失败的释放动作，再用独立的 `node --test` 进程运行它。用普通 `t.after` 时，释放顺序不对，服务器也没关；改用 `deferCleanup` 后，释放顺序为浏览器、服务器、目录，子进程按时退出，并且仍然报告失败。改过的 16 个文件和这个测试共 68 项，在本机真实运行全部通过，其中包括 CREAO-09。

<a id="rel-gh-01"></a>
### REL-GH-01（发布）：签名安装包和更新清单发布到 GitHub Releases

来源：2026-12-03 用户决定，公开仓库 kwannz/noexp，用 GitHub Releases 做自动更新。原有 Release Installers 只产出 Actions artifacts，不建发行；`latest.json` 里的地址带 `macos/universal/` 这类构建目录，而 GitHub 的发行附件不分目录，按这个清单下载会 404。构建时也没有传入默认更新地址 `NOEXP_UPDATE_ENDPOINT`。

修复：`clients/update-manifest.mjs` 新增 `assetUrl` 和 `--flat`。用 `--flat` 时，地址只用文件名，并拒绝同名附件。`release.yml` 构建时传入 `vars.NOEXP_UPDATE_ENDPOINT`；新增 `publish-github-release` 作业，只在 v* 标签时运行，权限只有这个作业是 `contents: write`。它先建草稿发行并上传全部安装包，再上传 latest.json，最后公开。`clients/test-release.mjs` 在 CI 里用真实签名包额外验证 `--flat` 清单，每个目标都对应一个不同的文件名，验证完恢复原清单。

先失败：`tests/update-release.test.mjs` 的 `[REL-GH-01]`，导出 `assetUrl` 之前不能运行。

<a id="sto-squash-01"></a>
### STO-SQUASH-01（计划 01 阶段 2）：合并 `v001..v052` 为单一基线 DDL 并对旧架构自动归档重建（取代 CE-01）

来源：激进重构计划阶段 2 预上线存储瘦身与反例 `CE-01`。旧迁移栈跨 38 个历史增量文件维护逐版 `ALTER TABLE`，并曾存在部分升级失败后留下混合架构的风险。

修复：删除 `v001..v052` 全部历史迁移模块，收敛为单一基线 `crates/store/src/migrations/baseline.rs` 与 `SchemaFingerprint` 指纹校验（自动豁免 `sqlite_%` 内部对象）。遇到指纹不匹配的旧版合法 SQLite 库时，先执行 WAL checkpoint 并将主库及 `-wal`/`-shm` 安全归档至 `<db>.bak.<ts>`，重建干净基线库并返回结构化告警 `STO-044`；损坏的非 SQLite 文件直接拒绝打开，绝不静默覆盖。

验证：`crates/store/src/migrations/tests.rs`、`crates/store/tests/terra_migration.rs`、`schedule_versions.rs`、`trace_order.rs` 全量验证新库幂等初始化、旧库归档含 `-wal`/`-shm` 清理及损坏文件拒绝，`cargo test -p store --locked` 107/107 通过。

<a id="sto-ce04-01"></a>
### STO-CE04-01（计划 01 阶段 2 / CE-04）：按槽位单调代数 `SlotRecord<T>` 合并密钥文档，根除解锁抹除与已吊销令牌复活

来源：形式化审查反例 `CE-04` 指出系统钥匙串锁屏降级至 `0600` 文件后重新解锁时，整份文档覆盖合并会导致降级期新登录凭据被旧钥匙串快照抹除，或使已吊销/已轮换的 `refresh_token` 从旧后端复活。

修复：在 `crates/store/src/secret_document.rs` 与 `secrets.rs` 引入按槽位单调递增代数 `SlotRecord<T>`（含显式墓碑代数与盲降级期 HLC 代数基线抬升），合并钥匙串与降级文件时逐槽位取最大代数，严格保证更高代数的更新与删除墓碑绝不被低代数快照回滚。

验证：新增 `crates/store/tests/ce04_secret_slot_merge.rs`，覆盖解锁交错保留降级期登录、已消费/吊销 `refresh_token` 绝不复活，以及钥匙串与文件后端随机交错序列单调不变量测试。

<a id="gwa-ws-02"></a>
### GWA-WS-02（计划 01 阶段 2 / CE-11a）：复用 WebSocket `previous_response_id` 前校验请求模型一致性

来源：形式化审查反例 `CE-11a` 发现在同一 WebSocket 通道切换模型时，客户端仍沿用上一轮不同模型生成的 `previous_response_id` 发送增量输入，导致上下文与模型状态错配。

修复：`crates/net/src/responses/websocket.rs` 在通道 `Previous` 状态中记录请求 `model`；当后续轮次切换模型时自动放弃增量 `previous_response_id` 并重发完整对话输入。

验证：`crates/net/src/responses/` 通道回归测试覆盖同通道模型切换自动回退全量输入与同模型正常增量续接。

<a id="gwa-ws-03"></a>
### GWA-WS-03（计划 01 阶段 2 / CE-11b）：校验 `prompt_cache_key` 一致性并隔离辅助请求 WebSocket 通道

来源：形式化审查反例 `CE-11b` 发现共享取消通道的辅助请求（如标题生成、摘要）会污染主对话 WebSocket 通道的 `previous_response_id`，且 `prompt_cache_key` 变化时未阻断增量续接。

修复：`crates/net/src/responses/websocket.rs` 引入 `LaneScope` 将带键会话、无键轮次与辅助请求严格隔离到独立通道，并在复用 `previous_response_id` 前校验 `prompt_cache_key` 完全匹配。

验证：`crates/net/src/responses/tests/cache_key.rs` 验证辅助请求穿插不污染主通道续接，且 `prompt_cache_key` 变更时重发完整输入。

<a id="out-cont-02"></a>
### OUT-CONT-02（计划 01 阶段 2 / CE-11c）：跨自动续接轮次使用 `|=` 累积静默 `context_overflow` 标记

来源：形式化审查反例 `CE-11c` 发现多轮输出截断续接（continuation）时，后续较短续接响应的 `context_overflow = false` 会覆盖前序轮次已触发的静默上下文溢出标记，导致上层漏触发自动压缩。

修复：`crates/net/src/responses/mod.rs` 与 `events.rs` 在合并续接结果时改为 `context_overflow |= next.context_overflow`，确保任一子轮次溢出信号持久保留。

验证：新增 `crates/net/src/responses/tests/continuation.rs` 验证首轮溢出、次轮未溢出的续接序列最终准确上报 `context_overflow == true`。

<a id="ctx-cache-02"></a>
### CTX-CACHE-02（计划 01 阶段 2 / CE-11d）：仅按结构化 JSON 参数路径识别 `prompt_cache_key` 不支持错误

来源：形式化审查反例 `CE-11d` 发现 `crates/net` 原先通过原始响应体 `.contains("prompt_cache_key")` 子串匹配判断网关是否拒绝该参数，若自由文本报错或回显内容恰好包含该词会误触发缓存键降级。

修复：`crates/net/src/protocol.rs` 改为解析结构化 JSON 错误字段（`error.param`、`response.error.param`、`param`、`detail[].loc`），仅当参数路径明确指向 `prompt_cache_key` 时才执行无缓存键重试。

验证：`crates/net/src/responses/tests/cache_key.rs` 验证正文中含 `"prompt_cache_key"` 的普通错误不会误判，而结构化参数报错仍正常降级重试。

<a id="ssrf-pin-01"></a>
### SSRF-PIN-01（计划 01 阶段 2 / CE-12）：拦截 IPv6 Teredo/站点本地地址并通过 `PinnedResolver` 消除出站 DNS 重绑定 TOCTOU

来源：形式化审查反例 `CE-12` 指出 `site_policy` 未拦截 IPv6 Teredo（`2001::/32`）与废弃站点本地（`fec0::/10`）内网映射段，且校验域名解析结果后再由 HTTP 客户端二次解析存在 DNS rebinding TOCTOU 窗口及重定向绕过风险。

修复：`crates/core/src/guard/site_policy.rs` 与新增 `crates/net/src/outbound.rs` 统一封禁 `2001::/32` 与 `fec0::/10` 等非公网段，禁用 Qdrant 客户端自动重定向（`redirect::Policy::none()`），并通过 `PinnedResolver` / `PinLease` 将通过校验的解析 IP 直接绑定到 `reqwest` 连接层（文档同时明确浏览器侧 DNS 仍由 `ego-browser` 边界承担）。

验证：`crates/core/src/guard/site_policy.rs`、`crates/net/src/outbound.rs` 与 `crates/net/src/qdrant/tests.rs` 覆盖 Teredo/站点本地拒绝、重定向拒绝与 DNS 重绑定固定 IP 连接验证。

<a id="evt-replay-01"></a>
### EVT-REPLAY-01（计划 01 阶段 2 / CE-08）：事件重放游标 `since_seq > max_seq` 时显式返回 `resync_required`

来源：形式化审查反例 `CE-08` 发现当客户端携带超前于服务端当前最大序号的 `since_seq` 请求 `EventReplayLog::replay`（如服务端重启或游标错位）时，旧逻辑静默返回空事件集与 `resync_required: false`，导致前端永久失步。

修复：`crates/app/src/event_log.rs` 在 `replay(run_id, since_seq)` 中增加纵深防御校验，当 `since_seq > max_seq` 时立即返回 `resync_required: true`。

验证：`crates/app/src/event_log.rs` 单元测试验证 `since_seq == max_seq` 返回空增量而 `since_seq > max_seq` 必返回 `resync_required: true`。

<a id="ask-merge-01"></a>
### ASK-MERGE-01（计划 01 阶段 2 / CE-02）：`AskGate` 合并隔离 `RuleLayer::Fixed` 并将固定层批准钳制为单次生效

来源：形式化审查反例 `CE-02` 发现同一轮运行中 `AskGate` 合并待批卡片时未区分 `RuleLayer`，导致不可绕过的 `RuleLayer::Fixed` 请求可能混入普通规则卡片，或被 `ApproveForRun` 放大为整轮免审。

修复：`crates/core/src/guard/ask_gate.rs` 在合并键中纳入 `rule_layer`，禁止 `RuleLayer::Fixed` 请求参与跨请求合并，并将针对 `Fixed` 规则的任何批准决策强制钳制为 `ApproveOnce`。

验证：`crates/core/src/guard/ask_gate.rs` 新增测试验证 `Fixed` 规则独立弹窗且 `ApproveForRun` 不会放行后续同指纹 `Fixed` 调用。

<a id="ask-lock-01"></a>
### ASK-LOCK-01（计划 01 阶段 2 / CE-03）：锁重获前检查已取消状态并延后发出 `AskResolved(true)`

来源：形式化审查反例 `CE-03` 发现在释放资源互斥锁等待人工审批、随后重新竞争互斥锁的窗口内，若取消信号已先到达会导致等待挂起，且在锁重获前提前广播 `AskResolved(true)` 会使取消或重获失败的任务留下虚假已批准事件。

修复：`crates/core/src/guard/ask_gate.rs` 在等待审批与重新获取独占资源锁前均显式检查 `*cancel.borrow()`，并严格在独占资源锁重新获取成功之后才发出 `AskResolved(true)`。

验证：`crates/core/src/guard/ask_gate.rs` 并发与取消竞争测试验证预取消不挂起、锁等待期取消不发出 `AskResolved(true)`。

<a id="prop-harness-01"></a>
### PROP-HARNESS-01（计划 01 阶段 2）：接入 `proptest` 与 `fast-check` 双端属性测试基座

来源：激进重构计划阶段 2 要求为 Rust 状态机与前端状态收敛建立可复现种子的全称属性测试设施，防止仅靠单点示例回归遗漏交错边界。

修复：工作区接入 Rust `proptest` 与 TypeScript `fast-check`，新增 `tests/props/runner.mjs` 统一管理确定性种子回放、用例规模配置与失败最小化反例输出。

验证：`pnpm test:ts` 与 `cargo test --locked` 全量接入属性测试运行器并通过静态依赖检查。

<a id="run-store-ce07"></a>
### RUN-STORE-CE07（计划 01 阶段 2 / CE-07）：`runStore` 保持终态单调不可逆并补齐首帧序号缺口检测

来源：形式化审查反例 `CE-07` 发现前端 `src/core/runStore.ts` 在运行进入终态（`completed`/`failed`/`cancelled`）后收到乱序或冲突终态事件时可能覆写终态，且 `prevSeq === 0 && seq > 1` 的首包丢帧未被识别为序号缺口。

修复：`src/core/runStore.ts` 严格封锁终态后的 `RunPhase` 逆转或跨终态覆写，并将 `prevSeq === 0 && seq > 1` 纳入序号缺口检测以立即触发重放恢复（预期序号为 `1`）。

验证：新增 `tests/run-store-lifecycle.test.mjs` 的 `[CE-07]` 用例与 `tests/props/run-store.prop.test.mjs` 的两条 `fast-check` 属性测试（任意事件流终态单调幂等、首帧与中段缺口精确报告 `expectedSeq` 并在重放后收敛）。

<a id="krn-contract-01"></a>
### KRN-CONTRACT-01（计划 01 阶段 2）：建立零 `core::*` 耦合的黑盒内核运行契约测试套件

来源：激进重构计划阶段 2 要求在阶段 3 切换 `pi` 混合内核前，先在 `app` IPC 与 HTTP/SSE/WS 边界固化与内部实现解耦的黑盒运行契约。

修复：新增 `crates/app/tests/kernel_contract.rs`（零 `core::*` 内部引用，含 `proptest` 状态序列校验）与 `tests/props/run-contract.test.mjs`，通过真实本地套接字网关与真实 SQLite 端到端覆盖：流式增量化、序号单调性、工具续接、中途取消与重放恢复；`GW-01` 网关 `NET-050..062` 错误分类、WebSocket/SSE 传输切换与部分输出中断保留；超长输出落盘卸载与上下文压缩；默认 `Yolo` 与强制 fail-closed `Plan` 模式下对变更工具、`0600` 宫殿密钥文件及 `.noexp_secret` 的拦截与审批门控。

验证：`PROPTEST_CASES=256` 下 `kernel_contract` 6/6 全通过，`tests/props/run-contract.test.mjs` 全通过，`pnpm check --strict` 21/21 零告警。

<a id="sto-squash-02"></a>
### STO-SQUASH-02（计划 01 阶段 2 集成）：规范化 SQLite 双引号裸标识符避免 `ALTER TABLE` 往返误触发归档

来源：阶段 2 三分支集成联调执行全量 `pnpm test:ts` 时，捕获两处跨层交互失败：(1) SQLite 在执行 `ALTER TABLE ... RENAME` 往返（如 `tests/side-chat-real.test.mjs` 故障注入恢复）后会将 `sqlite_master.sql` 中的裸标识符重写为双引号标识符（如 `"message_nodes"`），而 `normalize_sql` 未将其与无引号裸标识符归一，导致重启重开时误判指纹漂移并归档重建数据库；(2) `tests/managed-workspaces.test.mjs` 延迟外键故障注入分支在 `reopen()` 前仅清理了触发器而遗留了故障辅助表 `release_fault`/`release_parent`。

修复：`crates/store/src/migrations/mod.rs` 的 `normalize_sql` 将双引号包裹的合法裸 SQLite 标识符（`[A-Za-z_][A-Za-z0-9_]*`）统一规范化为大写无引号词元，同时原样保留单引号字符串字面量与含特殊字符的引号标识符；`tests/managed-workspaces.test.mjs` 在 `reopen()` 前同步清理故障注入表 `release_fault` 与 `release_parent`。

先失败：`crates/store/src/migrations/tests.rs` 新增 `sto_squash_02` 往返回归与 `proptest` 属性测试（随机多表 `ALTER TABLE ... RENAME` 往返、大小写引号裸标识符等价及单引号字符串字面量区分），修复前在最小反例 `ops = [0]` 立即失败，修复后 `PROPTEST_CASES=256` 下 `store` 全套测试与 `managed-workspaces`、`side-chat-real` 42/42 全通过。


<a id="pi-core-01"></a>
### PI-CORE-01（计划 01 阶段 3 / ADR-018）：锁定官方 `pi` v1.7.0 侧车清单、SHA-256 校验值与离线解包门禁

来源：激进重构计划阶段 3（`ADR-018`）确定收敛至 `pi` v1.7.0 混合代理内核，要求在不将大体积二进制直接入库的前提下，强制锁定跨平台发行版版本、SHA-256 摘要与许可证合规校验。

修复：新增 `third_party/pi/{manifest.json,checksums.sha256,LICENSE}` 与 `scripts/pi-sidecar.mjs`，并在 `scripts/check.mjs` 规则 22 中强制校验侧车清单、哈希摘要与未提交二进制约束。

验证：`pnpm check --strict` 第 22 项检查与 `scripts/pi-sidecar.mjs --verify` 全通过。

<a id="pi-ext-01"></a>
### PI-EXT-01（计划 01 阶段 3A）：实现首方受控 `pi` 扩展 `sidecar/pi-extension/noexp.ts` 与共享 `kernel::pi` 协议契约

来源：`pi` 混合内核需要在单进程内以零本地监听端口方式桥接 `noexp` 的工具审批、记忆召回、手动压缩、受管 MCP 发现与单回合网关代理令牌，并对全部异常保持 fail-closed。

修复：新增 `crates/kernel/src/pi.rs` 与 `sidecar/pi-extension/noexp.ts`，通过 `__noexp_bridge_v1__` stdio JSONL 协议实现闭包内单回合代理令牌握持与终态擦除、`before_tool_call` 工具前置门控（含敏感凭据与符号链接双层预检）、`context` 记忆注入、`session_before_compact` 无损压缩回调、`/noexp_mcp_discover` 工具发现及 7 个桥接产品工具注册。

验证：`tests/pi-extension.test.mjs`（含 `fast-check` 属性测试）与 `kernel` 协议序列化属性测试全通过。

<a id="pi-drv-01"></a>
### PI-DRV-01（计划 01 阶段 3A）：实现 `drivers::pi` 二进制摘要校验、OS 级双沙箱隔离、严格 LF 分帧与温进程池

来源：外部 `pi` 子进程在接触不可信工作区时必须确保二进制未被篡改、工作区 `.pi/` 配置永不自动加载、宿主敏感目录与凭据零暴露，且热路径避免每轮冷启动开销。

修复：新增 `crates/drivers/src/pi/{manifest,sandbox,frame,transport,lock,pool,error}.rs`，强制启动前 SHA-256 校验、注入 `--no-extensions --no-skills --no-prompt-templates --no-themes` 与独立 `--agent-dir`、启用 macOS `sandbox-exec` / Linux `bwrap` 隔离（`allow_unsandboxed: false` 硬编码拒绝静默降级）、清洗全部敏感环境变量，并提供 `<= 4` 容量 LRU 温进程池与严格 LF JSONL RPC 传输。

验证：`crates/drivers/tests/pi_sandbox_tests.rs` 与 `crates/drivers/src/pi/*` 单元及 `proptest` 属性测试全通过。

<a id="pi-net-01"></a>
### PI-NET-01（计划 01 阶段 3A）：实现 `net::PiGatewayProxy` 单回合随机令牌鉴权、上游凭据注入与旁路用量采集

来源：`pi` 进程不得持有真实网关 API Key，同时 `noexp` 必须保留完整的 `GW-01` 错误码分类（`NET-050..062`）、WebSocket/HTTP 双传输切换与零估算真实 `usage` 计量。

修复：新增 `crates/net/src/pi_gateway_proxy.rs`，仅绑定 `127.0.0.1:0` 回环端口，按活跃回合颁发 256-bit 随机 Bearer 令牌并以常量时间比对校验，校验请求模型与工具声明后通过 `HttpModelClient` 注入真实上游凭据转发至唯一受支持网关，同时向 `PiRunSequencer` 旁路推送真实网关 `usage` 与结构化错误事件。

验证：`crates/net/src/pi_gateway_proxy.rs` 鉴权、伪造令牌拒止、取消断流与错误分类测试全通过。

<a id="pi-store-01"></a>
### PI-STORE-01（计划 01 阶段 3A）：实现 Tier-1 `pi` JSONL v3 真相源、Tier-2 SQLite 增量投影与存量会话无损幂等迁移

来源：混合架构以 `pi` JSONL v3 会话文件作为回合历史真相源，同时需保持前端 `ConversationTreeView`、全文检索、分支切换、用量预算与存量 SQLite 会话 100% 兼容。

修复：新增 `crates/store/src/{pi_sessions,pi_exporter}.rs` 及相应表结构，维护字节偏移游标（`SessionProjectionCursor`）增量投影至 `message_nodes`/`run_items`/`compaction_segments`，并在启动时将 `pi_session_file IS NULL` 的存量多分支对话、草稿、定时任务关联与群聊幂等导出为 JSONL v3。

验证：`crates/store` 投影幂等性 `proptest` 属性测试与 `crates/app/tests/pi_redteam_e2e.rs` 存量迁移端到端测试全通过。

<a id="pi-app-01"></a>
### PI-APP-01（计划 01 阶段 3B-1）：全量接线 `crates/app/src/pi` 混合运行时并对齐黑盒运行契约

来源：需将根对话、旁支分叉（`SIDE-01`）、手动压缩（`/compact`）、中期排队插入（`steer`）、并行扇出（`R15`）、多模型群聊（`GC-01`）、子代理委派验收与受管 MCP 全部切入 `PiRuntime`，且不修改阶段 2 锁定的黑盒契约测试。

修复：新增 `crates/app/src/pi/{runtime,turn_exec,turn_sub,sequencer,projector,side_chat,compaction,bridge,bridge_tools,mcp,delegate,fanout,group,queue,config,credentials}.rs`，修复旁支对话从早期复制祖先再分叉时的 `<untrusted_history>` 引用保持不变量并补充 `proptest` 属性测试，恢复 `CTX-013` 错误码，实现 `flush-before-terminal` 落盘与 `mcp__<server>__<tool>` 受管工具发现及篡改拦截（`PLG-010`）。

验证：`crates/app/tests/kernel_contract.rs` 与 `tests/props/run-contract.test.mjs` 零行改动 100% 通过。

<a id="pi-retire-01"></a>
### PI-RETIRE-01（计划 01 阶段 3B-2）：退役旧版自研 Rust 运行引擎与 `McpStdioPluginHost`（净削减逾 3.4 万行产品代码）

来源：在 `PiRuntime` 与原生受管 MCP 全量接管后，旧版 `crates/core/src/run/**`、重复提示词/上下文拼接器、内置文件/终端工具执行器与 `crates/drivers/src/plugin_host/**` 已成为死路径与双重维护负担。

修复：彻底删除 `crates/core/src/{run,tests}`、`crates/drivers/src/plugin_host` 及已被替代的 `prompt`/`context`/`orchestrate`/`tools/workspace_*`/`plugin_tool` 模块，完整保留 `ModePolicy`、`AskGate`、`site_policy`、`workspace_sandbox`、`workspace_files`、`computer_*`、`ssh_*`、`ego`、检查点/Worktree 与 `ReviewPane` 等核心领域守卫与驱动，同步收敛 `core::tools::registry` 为 7 个桥接产品工具并清理全部无调用公开导出。

验证：`node scripts/metrics.mjs` 诚实产品代码量从阶段 3B-1 后的 `174,743` 行（阶段 2 基线 `156,342` 行）净削减 `33,878` 行至 `140,865` 行（`crates/core` 产品代码从 `45,755` 行降至 `13,615` 行），`pnpm check --strict` 22/22 零错误零警告。

<a id="pi-redteam-01"></a>
### PI-REDTEAM-01（计划 01 阶段 3B-2）：建立真实 `pi` v1.7.0 恶意工作区红队对抗与安全边界端到端验收套件

来源：引入外部侧车进程后，必须以真实对抗用例实证工作区注入、符号链接越权、子进程环境泄露、桥接故障、只读模式逃逸与局域网越权均被严格阻断。

修复：新增 `crates/app/tests/pi_redteam_e2e.rs`，启动真实 `pi` v1.7.0 对抗包含恶意 `.pi/extensions/evil.ts` 与 `.pi/mcp.json`、指向 `.noexp_secret`/`.noexp_palace_<id>.secret`/`~/.ssh/id_test` 的工作区符号链接、`bash env` 环境探测、桥接断连与超时注入、`Plan` 模式写操作尝试以及非回环 LAN 桌面专属命令调用的完整攻击矩阵。

验证：`NOEXP_TEST_MODE=1 NOEXP_SECRET_BACKEND=file cargo test -p app --test pi_redteam_e2e --locked` 全量通过，零凭据泄露、零越权落盘、零孤儿侧车进程。

<a id="cua-01"></a>
### CUA-01（计划 01 阶段 4A）：电脑控制全面迁移至 Trycua `cua-driver`（v0.73+）JSON-RPC 2.0 引擎

来源：阶段 4A 要求移除旧版私有 `agent-desktop` 协议与遗留符号引用，切换至开源 Trycua `cua-driver`（v0.73+）原生 JSON-RPC 2.0 传输、语义可访问性角色树与结构化动作集。

修复：新增 `crates/drivers/src/jsonrpc.rs` 与 `crates/drivers/src/computer/actions.rs`，重构 `crates/drivers/src/computer/{driver,protocol,tree_diff}.rs`、`crates/core/src/tools/{computer_control,computer_tools}.rs` 及 `crates/kernel/src/computer.rs`，清零全仓 `AgentDesktop*` 引用，替换测试对端为 `tests/support/cua_driver_peer.rs`，保留 `AskGate` 动作前遮挡复验、敏感应用黑名单与全局急停不变量。

验证：`cua-driver 0.73.0` 协议契约校验、`computer_driver_tests`、`computer_use_e2e`、`computer_global_stop` 与 `computer_http_e2e` 全量通过。

<a id="pi-harden-01"></a>
### PI-HARDEN-01（计划 01 阶段 4）：加固 `drivers::pi` 编译期摘要、OS 双沙箱边界、取消安全温池与 `PiGatewayProxy` 请求级断流

来源：阶段 4 对 `pi` 侧车驱动与本地网关代理进行深度安全与并发加固，要求消除外部清单篡改面、收紧会话叶子目录隔离、保证池租约取消安全及代理请求级精确断流。

修复：在 `crates/drivers/src/pi/{manifest,sandbox,pool,lock}.rs` 固化编译期 64 位十六进制 SHA-256 校验、macOS SBPL/APFS 与 Linux `bwrap` 会话叶子目录隔离、取消安全进程池与 `ephemeral_permits` 限流及快速失败文件锁；在 `crates/net/src/pi_gateway_proxy.rs` 落地单请求级连接中断与 `validate_model_and_tools` 强校验。

验证：`crates/drivers/tests/{pi_driver_tests,pi_pool_and_lock_tests,pi_sandbox_tests}.rs` 与 `crates/net/tests/pi_gateway_proxy.rs` 配合真实 `pi` v1.7.0 全量通过。

<a id="halve-fe-01"></a>
### HALVE-FE-01（计划 01 阶段 4B）：前端代码无损减半、单文件 `bindings.ts` 收敛与零 `any`/`bigint` 严格类型门禁

来源：阶段 4B 要求在零功能退化与完整三语文案对等的前提下，删除前端重复抽屉样板、散碎单类型绑定文件与冗余状态胶水层。

修复：升级 `scripts/gen-bindings.mjs` 将 180+ 个独立绑定文件合并为单一零依赖 `src/core/bindings.ts`（零 `bigint` 类型），精简 `src/app/*` 与全部 `src/features/*` 视图组件（单文件上限 `<= 757` 行，零 `: any`/`as any`），保持 `en`/`zhCN`/`zhTW` 占位符与命名空间 100% 对齐。

验证：前端生产代码从 `59,276` 行降至 `33,151` 行（净减 `26,125` 行 / `-44.1%`），`tsc --noEmit`、`vite build` 与 `tests/props/runner.mjs` 全量通过。

<a id="halve-be-01"></a>
### HALVE-BE-01（计划 01 阶段 4B）：后端跨 crate 瘦身、命令声明注册表统一、`pi` 桥接/MCP 不变量收口与纯测试合入

来源：阶段 4B 要求消除单实现 `Store` 端口透传、散落密钥文件模块、重复命令派发样板与碎片化纯集成测试二进制，同时收口 `pi` 桥接、受管 MCP 与子代理工作树隔离边界。

修复：裁剪单调用方 `Store` 特征方法并在 `crates/store/src/{repo,secrets,pi_jsonl,context_store}.rs` 统一 SQLite CRUD、密钥后端与 JSONL v3 编解码；移除应用内 `code_metrics` 并在 `crates/app/src/command_registry.rs` 统一声明式命令与返回类型导出；收紧 `crates/app/src/pi/{bridge,mcp,compaction,turn_exec,turn_sub,delegate}.rs` 的空哈希/库错/篡改 MCP fail-closed 拦截、受污 `AskGate`、`AtomicU32` 步数硬上限、会话叶子目录 `--session-dir` 对齐及可写委派独立 worktree 隔离；合并 65 个纯隔离集成测试文件并对齐 `bench/scenarios/*` 与 `pi` 运行时契约。

验证：单分支 Rust 生产代码从 `80,924` 行降至 `69,966` 行（四分支合并后全仓 Rust 生产代码 `71,755` 行、诚实产品总代码 `106,153` 行），全仓集成合并后静态检查、属性契约测试、红队验收、全量前后端测试与 `bench/run.mjs --quick` 必过项全量通过。

<a id="pi-harden-02"></a>
### PI-HARDEN-02（计划 01 阶段 4 集成）：`drivers::pi` 沙箱实施严格四项纯白名单与 APFS 大小写前缀防绕过，并分离集成测试 `data_dir`

来源：阶段 4 四分支合流测试暴露出 `R15` 并行对比（`fanout.rs`）、`R2` 可写子代理委派（`delegate.rs`）在 `<data_dir>/worktrees/<leaf>` 创建受管 worktree，以及测试模式托管工作区位于 `<data_dir>/Documents/noexp/<leaf>`（`wiring.rs`）；同时审查指出禁止使用易漏放 `cua-driver`/`Documents` 及受 APFS 大小写不敏感绕过的子目录黑名单，且若干历史集成测试将测试仓库直接置于 `data_dir` 下。

修复：`crates/drivers/src/pi/sandbox.rs` 采用平台感知的大小写不敏感敏感前缀剥离与零 `..` 正规分量校验，对敏感目录内工作区实施**严格四项纯白名单**（仅允许 `<repo>/.worktrees/<leaf>`、`<data_dir>/pi/scratch`、`<data_dir>/worktrees/<leaf>` 与 `<data_dir>/Documents/noexp/<leaf>`，其余如 `cua-driver`、`Documents`、`Documents/noexp`、`Worktrees`、`PI/sessions/*`、`Palaces/*` 与任意未知状态子目录一律 fail-closed 返回 `PI-006`）；同步将 `group_chat_memory`、`r14a_plan_and_prompt`、`review_active_run`、`turn_checkpoint_plain_folder`、`workflows_background_e2e`、`workspace_http_e2e` 与 `multitask_full_e2e` 的应用数据目录分离至 `dir.path().join("data")`。

先失败：`crates/drivers/tests/pi_sandbox_tests.rs` 覆盖 `cua-driver`、`unknown_state`、`Documents`、`Documents/noexp`、`Palaces/x`、`PI/sessions/c1`、`Worktrees` 等 `PI-006` 拒绝断言、真实 Seatbelt 兄弟工作树读写阻断及 64 组随机叶子目录名 Linux `bwrap` 属性测试，配合全量 `pnpm test:ts`（499/499）与 `pnpm test:rust`（official + gray）100% 通过。

<a id="motion-click-01"></a>
### MOTION-CLICK-01（计划 01 阶段 4 集成）：消除同容器 `<Presence>` 退场卸载引发的真实点击位移竞态并对齐预热租约 RPC 超时

来源：阶段 4 集成全量并发运行 `pnpm test:ts`（10 路隔离 Chromium 与真实后端并行）时，`creao-workflow-run-real.test.mjs` 在批准计划后立即点击 `workflow-run-approved` 偶发落空（上方同容器 `PlanApprovalCard` 的 `.ease-apple-in[inert]` 退场动画保持高度 `180ms` 后卸载，恰好在坐标采样与鼠标事件派发之间令下方按钮上移），且 `motion-app-real.test.mjs` 的 `pointOf` 在首帧进场动画尚未稳定时提前采样；此外重负载下 `prewarm_conversation` 刚派生的 `pi` 进程可能耗时 `>5s` 完成冷启动，使 `prepare_warm_lease` 的 `5s` 超时过短。

修复：`tests/helpers/chromium.mjs` 的 `clickFound` 等待同父容器前序 `.ease-apple-in[inert]` 退场块完成卸载后再采样坐标，`tests/motion-app-real.test.mjs` 的 `pointOf` 补齐两帧几何稳定与顶层命中检测；`crates/app/src/pi/turn_exec.rs` 的 `prepare_warm_lease` 将控制命令超时对齐至 `15s`。

验证：`creao-workflow-run-real.test.mjs`、`motion-app-real.test.mjs`、`tool-panes-real.test.mjs` 与全量 `pnpm test:ts`（`499/499`）零失败通过，零孤儿进程。

<a id="cua-02"></a>
### CUA-02（阶段 4 对抗审查加固）：`CuaDriver` 单调 `stop_epoch` 急停栅栏、变更动作至多一次派发与 `wait_cancelled` 收敛

来源：阶段 4 三视角对抗审查（`#132` #2、#3、#5）发现：（1）`execute_action` 前后置 `capture_raw_snapshot` 吞掉 `AppError::Cancelled` 且等待 `op_lock` 的并发调用在全局急停后仍可能继续执行桌面动作；（2）`call_tool` 在子进程崩溃断连时对非幂等写动作自动重试；（3）`computer_tools.rs` 在 `watch::Receiver::changed()` 错误分支存在重复执行或 `unreachable!` 风险。

修复：在 `crates/drivers/src/computer/{driver,session}.rs` 引入单调递增 `stop_epoch: Arc<AtomicU64>` 急停栅栏、透传 `AppError::Cancelled`、仅对 `initialize` 与只读查询工具允许断连单次重试（写动作与 `bring_to_front` 严格至多一次派发），并在会话重启时清空且限制 `window_cache`/`snapshot_owners` 容量上限；在 `crates/core/src/tools/computer_tools.rs` 统一切换为 `wait_cancelled(&mut rx)`。

验证：`crates/drivers/tests/computer_driver_tests.rs`（含 20 组并发调度属性测试与中途崩溃至多一次测试）、`crates/core` 48 组 `proptest`、`computer_global_stop` 与 `computer_use_e2e` 全量通过。

<a id="pi-harden-03"></a>
### PI-HARDEN-03（阶段 4 对抗审查加固）：`drivers::pi` APFS 大小写不敏感 `is_under_denied_prefix` 护栏与 `bwrap` 全目录有界秘密掩码

来源：阶段 4 对抗审查（`#132` #4、#7）指出 macOS APFS 下 `is_allowed_pi_read_only_path` 及嵌套子目录重拒绝需防范混合大小写与非正规分量绕过，且 Linux `bwrap` 扫描工作区敏感文件不能在 2,048 项提前截断或跳过 `node_modules`/`.git`/`target`。

修复：`crates/drivers/src/pi/sandbox.rs` 统一复用 `strip_denied_prefix` 与 `has_non_normal_component` 并导出共享 `is_under_denied_prefix`；将 `bwrap` 保护文件扫描升级为覆盖 `node_modules`/`.git`/`target` 的 `collect_protected_files_bounded`（上限 `500,000` 项、深度 `64`，超限 fail-closed 返回 `PI-006`）。

验证：`crates/drivers/tests/pi_sandbox_tests.rs` APFS 混合大小写 Seatbelt 实测、2,300+ 文件仓库 `bwrap` `/dev/null` 掩码及超限 fail-closed 测试全量通过。

<a id="pi-harden-04"></a>
### PI-HARDEN-04（阶段 4–7 集成加固）：Linux `Plan` `--unshare-net` UDS 网关桥接、共享 APFS 前缀护栏、MCP 零端口探测与受验委派合并

来源：阶段 4 对抗审查（`#132` #1、#4b、#6）发现：（1）Linux `bwrap --unshare-net` 下 `Plan` 模式、只读子代理、`/compact` 与 stdio MCP 探测因环回命名空间隔离触发 `PI-006`；（2）`is_allowed_mcp_host_file_path` 需复用统一 APFS 护栏；（3）`delegate.rs` 需阻断未验证子运行合并并在取消或合并失败时保护/清理工作树。

修复：`crates/net/src/pi_gateway_proxy.rs` 在 Unix 下并行绑定 `0700` 目录内的 `0600` Unix 域套接字，`crates/drivers/src/pi/sandbox.rs` 与 `sidecar/pi-extension/noexp.ts` 在 Linux `!allow_outbound_network`（`--unshare-net`）下仅挂载该单套接字并通过沙箱内 `127.0.0.1:<port> -> UDS` 流式桥接转发（macOS Seatbelt 保持不变）；`crates/app/src/pi/mcp.rs` 将探测 `loopback_proxy_port` 置 `None`；`crates/app/src/pi/config.rs` 复用 `drivers::pi::is_under_denied_prefix`；`crates/app/src/pi/delegate.rs` 增加 `SubRunWorktreeGuard` 且仅在 `status == "completed"` 通过验收时合并，合并失败保留现场并显式告警。

验证：`crates/app/src/pi/{config,mcp}.rs`、`crates/drivers/tests/pi_sandbox_tests.rs`、`crates/net/tests/ws_pool_isolation.rs`、`tests/pi-extension.test.mjs` 与 `crates/app/tests/hotpath_speed_props.rs` 全量通过。

<a id="halve-be-02"></a>
### HALVE-BE-02（阶段 4 对抗审查瘦身）：清理 `computer_tools.rs` 死派发路径并收口 `drivers::jsonl_frame`

来源：阶段 4 对抗审查（`#132` Minimalist Cuts #1、#2）识别出 `crates/core/src/tools/computer_tools.rs` 残留无生产调用的旧派发分支，且 `drivers::jsonrpc` 与 `drivers::pi::frame` 重复实现严格 LF JSONL 分帧器。

修复：删除 `computer_tools.rs` 死派发代码并提取单一 `crates/drivers/src/jsonl_frame.rs`（`LineFramer` + `encode_jsonl_record`）供 `jsonrpc` 与 `pi::frame` 共用，净减 200+ 行生产 Rust 代码。

验证：`cargo test -p core -p drivers --locked` 与 `node scripts/check.mjs --strict` 全量通过。

<a id="gtm-01"></a>
### GTM-01（计划 01 阶段 5）：下沉共享 `src/core/account/` 账户与就绪度核心层（`App.tsx` 单实例挂载）

来源：阶段 5 GTM 体验闭环要求首页、顶栏、对话区与设置抽屉共享同一份 NOEXP 账户状态、错误恢复映射与本地能力就绪度，且严禁跨 `features/*` 互相引用或重复轮询。

修复：新增 `src/core/account/{accountFlow,useNoexpAccount,recovery,readiness}.ts`，在 `src/App.tsx` 挂载唯一 `useNoexpAccount` 实例并通过 props / `ToolServices` 分发；实现覆盖 8 类网关/账户拒绝码的确定性 `recoveryActionForErrorCode` 与实时四项本地能力就绪度推导（`ego`、`computer`、`ssh`、`git`）。

验证：`pnpm check --strict`（零跨层导入）、`tests/props/gtm-and-streaming.prop.test.mjs` 与 `tests/gtm-and-streaming-real.test.mjs` 全量通过。

<a id="gtm-02"></a>
### GTM-02（计划 01 阶段 5）：首屏一键 `Sign in with NOEXP` OAuth 英雄卡与实时四项能力就绪条

来源：首次启动空对话主页需以零门槛一键 OAuth 登录替代繁琐手动配钥，同时如实展示真实余额/内测额度（不可用时显式标注 `unavailable`，绝不编造数字）与本地四项核心能力状态。

修复：重构 `src/app/WorkspaceHome.tsx`，落地自动填充 `suggestedDeviceName` 的一键 OAuth 登录英雄区（含实时阶段反馈、重开授权页、复制链接与取消）、折叠式手动 API Key 备选入口及 `ego lite` / `cua-driver` / `OpenSSH` / `Git` 四项实时就绪条。

验证：真实 Rust `server` + 隔离 Chromium `1440x900` / `390x844` 端到端回归 `tests/gtm-and-streaming-real.test.mjs` 全量通过。

<a id="gtm-03"></a>
### GTM-03（计划 01 阶段 5）：顶栏常驻余额与一键充值胶囊及对话流内联拒绝恢复卡

来源：用户在桌面宽屏与 `390px` 窄屏下均需直观感知余额变化与低余额提醒，且遇到 `NET-050..053`、`NET-055`、`NET-058`、`NET-059`、`ACC-006` 时需在对话流就地一键恢复与重试，消除重复浮动报错干扰。

修复：升级 `src/app/TopNav.tsx` 常驻余额与一键 `Top up` 胶囊（桌面走 `ipc.openNoexpPage("purchase")`，Web 走 `noopener noreferrer` 外链），在 `src/features/chat/ChatStream.tsx` 增加内联 `chat-turn-error-card` 恢复 CTA 与一键 `Retry`（与浮动 `ErrorToast` 去重），并接入前后台焦点切换与回合结束防抖余额刷新。

验证：`tests/gtm-and-streaming-real.test.mjs`（含 `390px` 零横向溢出断言）与账户单测全量通过。

<a id="gtm-04"></a>
### GTM-04（计划 01 阶段 5）：精简主页四大本地差异化起步卡并支持一键配方导入导出

来源：阶段 5 要求聚焦本地核心差异化场景（文件工作区、浏览器自动化、桌面电脑操作、多步工作流），降低首屏认知噪音并打通配方分享复用。

修复：`src/app/WorkspaceHome.tsx` 收敛起步卡至 `["files", "browser", "computer", "workflow"]`（保留 `/video`、`/narrate`、`/transcribe`、`/slide` 斜杠命令一等公民支持），新增复用 CREAO-10 / Skill JSON 与 Markdown 的一键导出/导入配方入口，并清理退役 `home.*` 词条且保持三语词典 100% 对齐。

验证：`tests/i18n-catalog.test.mjs`、`tests/creao-home-real.test.mjs` 与 `tests/gtm-and-streaming-real.test.mjs` 全量通过。

<a id="stream-60hz"></a>
### STREAM-60HZ（计划 01 阶段 6 前端）：`useStreamingBufferStore` 局部订阅隔离与 O(delta) 增量围栏扫描（63x–108x 提速）

来源：流式输出期间若每帧克隆 `ConversationTreeView` 并全量重扫 Markdown 代码围栏，会导致整棵 `<App>` 与历史 `<ChatMessageItem>` 随每个流式帧重复重渲染。

修复：在 `src/features/chat/{store,StreamingMessage,ChatMessageItem,ChatStream}.tsx` 与 `src/app/runStreamBuffer.ts` 将 60Hz 正文/思考增量隔离至仅由 `<StreamingMessage>` 按 `messageId` 订阅的 `useStreamingBufferStore`，流式期间保持 `treeView`/`nodes`/`activePath` 引用恒等（`===`）直至终态提交，并以 O(delta) 仅追加 `createStreamingBlockScanner` 替代全量重扫。

验证：真实 Chromium 200 条历史消息 60 帧流式基准实测 `<App>` 与 200 个历史 `<ChatMessageItem>` 重渲染及 DOM 变更为 **0**，总耗时从 `303.6 ms` 降至 `4.8 ms`（`p50: 0.0 ms`，`p95: 0.2 ms`），`tests/streaming-raf-coalescing.test.mjs` 与 `fast-check` 属性测试全量通过。

<a id="res-save-01"></a>
### RES-SAVE-01（阶段 4 对抗审查加固）：`createResourceStore::runSave` 并发在途计数与单调代数守卫

来源：对抗审查（`#132` #8）发现重叠调用 `runSave` 时，先完成的请求会过早将 `saving` 置 `false`，且晚失败的旧请求可能覆盖新请求的状态与提示。

修复：`src/core/createResourceStore.ts` 引入 `savesInFlight` 计数器与单调递增 `saveGen` 代数守卫，确保并发保存期间 `saving` 精准维持且过期成功/失败绝不覆盖较新结果。

验证：`tests/props/gtm-and-streaming.prop.test.mjs` 并发交错排列 `fast-check` 属性测试全量通过。

<a id="perf-lazy-cp"></a>
### PERF-LAZY-CP（计划 01 阶段 6 后端）：保守惰性 Git 检查点与热索引预种（纯问答检查点开销 `86.4 ms -> 0.00 ms`）

来源：`L1` 剖析定位首包前最大瓶颈在于每轮无条件同步执行预回合 Git 检查点（`checkpoint_ms` p50 `86.4 ms` / p95 `91.7 ms`），使纯问答回合也承担多进程 Git 开销。

修复：`crates/app/src/pi/{bridge,turn_exec}.rs` 将检查点推迟至 `beforeToolCall` 首次放行 `edit`、`write`、`bash`、`UserBash` 或 `mcp__*` 工具前惰性单飞创建（纯问答 `0.00 ms`）；`crates/drivers/src/workspace_git/checkpoint.rs` 通过 `OnceLock` 缓存 `git` 路径、单次 `rev-parse`、预种 `.git/index` stat 缓存、`tokio::join!` 并行 `commit-tree`/`diff-tree` 及进程内 SHA-256 校验提速检查点构建。

验证：`bench/scenarios/{latency,r3-r10}.mjs` 与 `crates/app/tests/hotpath_speed_props.rs` 实证纯问答 `0` 检查点、变更回合字节级无损回滚，`L1` 温态 `Send -> gateway arrive` 从 `95.0 ms` 降至 `~9 ms`（逾 10 倍提速）。

<a id="perf-swr-cat"></a>
### PERF-SWR-CAT（计划 01 阶段 6–7 集成）：非阻塞 SWR 模型目录缓存与 SQLite `model_directory.spec_json` 持久化绑定

来源：回合启动前校验模型规格若阻塞等待 `/v1/models` 网络请求或重启后丢失规格缓存，会拖慢首轮响应并增加冷启动延迟。

修复：`crates/net/src/{catalog,sse}.rs` 实现短锁 `Arc<[ModelSpec]>` 温缓存（`< 0.05 ms`）、单飞可取消冷拉取与网络 I/O 零持锁后台 SWR 刷新；`crates/store/src/sqlite.rs` 扩展 `model_directory.spec_json`（`save_model_catalog_cache`/`load_model_catalog_cache`），并在 `crates/app/src/wiring.rs` 绑定 `SqliteCatalogPersistence`，实现跨重启 `< 1 ms` 规格命中与后台刷新自动回写 SQLite。

验证：`crates/app/tests/hotpath_speed_props.rs`（含跨重启 `< 1 ms` 命中与 150ms 慢上游后台回写测试）及 `crates/store` 集成测试全量通过。

<a id="perf-sse-flush"></a>
### PERF-SSE-FLUSH（计划 01 阶段 6 后端）：消除每增量 SQLite 写事务、终态前刷盘栅栏与零拷贝预序列化 SSE（`31.0x` 提速）

来源：流式热路径在 `PiRunSequencer::emit_delta` 中逐 token 克隆累积文本并执行同步 SQLite 写事务，且多订阅端重复 JSON 序列化 SSE 帧，限制高吞吐流式表现。

修复：`crates/app/src/pi/{sequencer,turn_exec,turn_sub,runtime}.rs` 与 `crates/app/src/dispatch.rs` 移除 `emit_delta` 逐增量落库、在 `get_conversation_tree` 叠加实时内存快照并严格执行终态事件前 JSONL 刷盘 + SQLite 投影提交栅栏；`crates/app/src/event_log.rs` 与 `crates/server/src/routes.rs` 采用 `Arc<SequencedStreamEvent>` 预序列化 `sse_frame: Arc<[u8]>`（`Bytes::from_owner` 零拷贝多端广播）。

验证：同机 `C3` 5,000 块流式吞吐从 `2,040 chunks/s` 提升至 `63,194 chunks/s`（**`31.0x` 提速**，`C2` `69,315/69,315` 字节零丢失），`hotpath_speed_props` 零拷贝指针恒等测试通过。

<a id="perf-ws-pool"></a>
### PERF-WS-POOL（计划 01 阶段 6 后端）：四元组隔离上游 WebSocket 连接池与跨回合 `previous_response_id` 续接

来源：每次独立 `PiProxyRunLease` 用户回合重新发起 TLS + WebSocket 握手会造成额外往返开销，而盲目共享连接则会破坏会话、子运行或密钥隔离。

修复：`crates/net/src/responses/{websocket,request,mod}.rs` 与 `crates/net/src/pi_gateway_proxy.rs` 建立按 `WsPoolKey = (origin, api_key_hash, conversation_id, lane)` 严格隔离的 LRU（64）+ 空闲 TTL 上游 WS 连接池，跨用户主回合复用同一连接与 `previous_response_id`，并在临时通道结束或删除会话时精确驱逐。

验证：`crates/net/tests/ws_pool_isolation.rs` 跨回合零额外握手、多通道/多密钥严格隔离与空闲驱逐测试全量通过。

<a id="sto-fts5-01"></a>
### STO-FTS5-01（计划 01 阶段 7）：SQLite `session_search_fts` FTS5 `trigram` 全文索引、覆盖索引与 64 KiB JSONL 尾窗读取（`77.9x` 提速）

来源：全局会话检索原先对消息与元数据执行全表扫描匹配，在大规模历史消息库上耗时近 20ms，且长会话尾部读取无需扫描整份 JSONL。

修复：`crates/store/src/{migrations/mod.rs,conversations.rs,messages.rs,pi_sessions.rs,pi_jsonl.rs}` 新增由 `SessionIndexProjection` 按整数 `rowid` 增量维护并支持 `rebuild_all()` 无损重建的 `session_search_fts USING fts5(..., tokenize = 'trigram')` 虚表（含 `<3` 字符 CJK/ASCII 精确回退）、`idx_conversations_updated_created` 与 `idx_run_trace_parent_run_id` 覆盖索引、`prepare_cached` 预编译语句以及 64 KiB 反向分块 `read_pi_jsonl_tail_window`。

验证：同机 `C4` 全局检索（220 会话 / 10,120 消息）均值从 `18.211 ms` 降至 **`0.234 ms`**（p95 `0.470 ms`，**`77.9x` 提速**），64 组中英文标点 `proptest` 重建等价性测试全量通过。

<a id="mem-100x-01"></a>
### MEM-100X-01（计划 01 阶段 7）：Qdrant 服务端 `text` 负载索引与内嵌记忆宫殿 FTS5 `trigram` + 读写分离池（`29.9x–677.4x` 提速）

来源：Qdrant 记忆宫殿检索/列表原先拉取全集 `scroll_all()` 在客户端过滤，内嵌 SQLite 宫殿使用 `unicode61` + `LIKE` 且受单一全局互斥锁串行化限制。

修复：`crates/net/src/qdrant.rs` 按 `(base, collection)` 缓存集合初始化与 `content`/`room`/`created_at` 服务端索引，将 `search`/`list` 切换为服务端 `match.text` 过滤与游标分页 `list_page`（保留 `ce12` 单次 DNS 解析不变量）；`crates/store/src/memory/embedded.rs` 与 `crates/app/src/memory_router.rs` 原地升级 `memories_fts` 至 `trigram`、配置 WAL/64MiB mmap PRAGMA、合并批量导入单事务，并切换为每宫殿 `tokio::sync::RwLock` + 4 连接只读池。

验证：同机 10,000 条记录召回实测 Qdrant 从 `415.67 ms` 降至 **`0.614 ms`（`677.4x` 提速）**，内嵌宫殿中文召回从 `8.968 ms` 降至 **`0.300 ms`（`29.9x` 异步 / `43.8x` SQL 提速）**，`M13-CONTEXT-01` 与官方/灰度测试全量通过。

<a id="sto-pool-01"></a>
### STO-POOL-01（计划 01 阶段 7）：主库 256 MiB `mmap` + 4 连接 `query_only` 只读池、单事务启动恢复与后台孤儿工作树清理

来源：主 SQLite 存储读写共享单连接锁在高并发流式落盘期间易阻塞只读查询，且冷启动多次独立恢复事务与同步 `git worktree` 扫描拖慢启动速度。

修复：`crates/store/src/sqlite.rs` 启用 256 MiB `mmap_size` 与 4 连接 `SQLITE_OPEN_READ_ONLY | query_only = ON` `ReadConnPool` 并迁移只读路径至 `with_read`；将四项启动崩溃恢复合并为单事务 `recover_startup_state()`；`crates/app/src/{wiring,startup_cleanup}.rs` 与 `crates/desktop/src/lib.rs` 通过 `StartupCleanupHandle` 将孤儿工作树清理异步卸载至后台执行。

验证：`crates/app/tests/p7_startup_and_files_tests.rs` 含孤儿工作树与崩溃残留的冷启动 `AppContext::open` 实测 `32.37 ms` 完成且残留运行归零。

<a id="git-diff-01"></a>
### GIT-DIFF-01（计划 01 阶段 7）：工作区文件树 `WorkspaceDirtyCache`（`45.6x` 提速）与零临时索引只读 `structured_diff`

来源：连续展开工作区子目录时重复调用 `git status` 造成冗余子进程开销，且 `structured_diff` 原先创建临时索引执行 `read-tree`/`add`/`write-tree` 存在写盘开销。

修复：`crates/app/src/dispatch_files.rs` 引入写操作即时失效的 2 秒 `WorkspaceDirtyCache`；`crates/drivers/src/workspace_git/diff.rs` 重写 `structured_diff` 为并行只读 `git --no-optional-locks diff` + `ls-files -z --others --exclude-standard` 与纯 Rust 未跟踪文本/二进制/截断差异构建，实现 `.git/index` 与 `.git/objects` 零写入。

验证：15 目录展开从 `230.33 ms` 降至 **`5.05 ms`（`45.6x` 提速）**，300 文件仓库 `structured_diff` 从 `70.94 ms` 降至 **`33.14 ms`（`2.14x` 提速）**，`crates/drivers/tests/structured_diff_p7_tests.rs` 32 组 `proptest` 等价性测试全量通过。

<a id="p8-formal-doc"></a>

### P8-FORMAL-DOC：形式化检查命令与 README 同步

合入 Phase 8B 后，已有 `tests/packaging-and-docs.test.mjs` 的 A-10 检查因 README 缺少 `pnpm verify:formal` 说明而失败。补齐命令、原生工具缺失时的诚实结果以及 `--require-native` 严格模式，并把静态门禁数量更新为实际的 22 项。原始失败见 `bench/results/overhaul/p8c-first-test.log`；修复后的文档检查单独复跑。

<a id="p8-structure"></a>

### P8-STRUCTURE：共享回合启动、命令分发与 JSONL 编解码

按 Phase 8C 的零功能损失要求，合并根回合与子回合的启动配置、桥接上下文、辅助模型调用和有界并行执行；命令注册表直接调用单纯转发的方法目标；共享 JSONL 工具记录编解码；桌面驱动的会话、取消与有界缓存统一放入共享状态。

接手快照的三路只读审查发现侧聊 token 余量翻倍、工具结果文本被误当附件丢弃、fanout 错误日志丢失，以及 serde 改写改变了严格协议边界。保留原有手工协议解析器，撤回有兼容性差异的两份解析器改写。修复另一个实际失败：并行任务 panic 后结果不能从返回列表消失，群聊与委派现在保留该任务的失败结果。桌面取消也等待正在读取的目标缓存释放，再完整清空窗口与快照归属；回归 `cancellation_waits_for_cached_target_readers_and_invalidates_targets` 在修复前确实失败，避免合并锁之后取消跳过失效处理。

回归先在快照上失败，修复后通过：`pi::runner::tests::bounded_workers_keep_a_result_for_a_panicking_worker`、`pi::side_chat::boundary_tests::side_reference_keeps_the_256_token_instruction_boundary`、`computer::driver::boundary_tests::action_reply_rejects_malformed_shapes_counts_and_evidence`、`computer::protocol::tests::window_sharing_indicator_is_filtered_before_window_validation` 和 `crates/store/tests/p8_jsonl_tool_text.rs`。检查直接执行实际解析器、Tokio 任务及 JSONL 编解码器，未替换被测对象。完整门禁与未测环境见 `overhaul-execution.md`；审查过程与失败日志保留在 `bench/results/overhaul/`。

### P9-MENTIONS — 工作区提及与按文件加载指令

- 出处：Phase 9 交付项 3。
- 问题：输入框不能模糊选择工作区文件、目录与当前差异，pi 文件上下文缺少按路径加载的项目指令。
- 修复：共享 MentionTarget 与真实文件索引；文件/目录清单/差异走受保护读取并作为附件；现有 stdio 上下文桥按文件加载工作区内祖先 AGENTS.md 与 .noexp/rules/*.md。
- 边界：不跟随链接，不读取敏感路径，索引 10,000 项显式截断；附件与匹配指令各限 32 KiB，超限拒绝且给出原因。
- 验证：`crates/app/tests/p9_workspace_mentions.rs`、`tests/p9-workspace-mentions.test.mjs`、`tests/p9-workspace-mentions-real.test.mjs`；包含真实 pi 动态规则与 Chromium 选择/取消/失败。


### P9-CHROME — 导航、设置、通知与实体管理全页

- 出处：Phase 9 交付项 5。
- 修复：50px 折叠图标栏；设置居中模态框；真实待答复请求、定时结果与网关用量通知；角色、集成、技能复用 EntityView 全页和单一入口注册表。
- 边界：页面状态和覆盖层状态分离，浏览器历史只切底层页面，设置草稿保留到明确保存或放弃；无数据时显示空状态或未报告，网络失败显式报错。新增、选择对话返回聊天区域。
- 验证：`tests/p9-chrome-real.test.mjs` 的 `[P9-CHROME]` 在真实 server/SQLite/pi/Chromium 验证三语、50px 宽度、居中位置、路由历史、草稿确认、实报 tokens、真实审批和任务结果以及网络失败。历史导航回归修复前把 `/skills` 错变 `/`，修复后保留路由及草稿。注册表实际 UI 测试继续覆盖每个入口、键盘焦点与移动宽度。
<a id="p9-cli"></a>

### P9-CLI：共享内核命令行与 JSONL RPC

来源：Phase 9 同内核 CLI/RPC 交付项。`noexp` 是现有 `server` crate 的第二个二进制，`default-run = "server"` 保留原 HTTP 启动行为；未新增 crate。登录、状态和诊断调用既有服务；提示、Steer、FollowUp、ResolveAsk 和 Cancel 使用相同 pi 运行时、消息队列、审批和 OpenSSH 入口。原生上下文复用 ego lite、cua-driver 和唯一 App Key。输出事件保留 RunEvent 契约，日志统一写 stderr，EOF 待审批默认取消，退出前取消并等待运行资源释放。

显式本地 Yolo 通过现有 Git worktree 和权限入口建立安全检查点。连续 RPC 提示保留工作树；初版重复应用命令行 cwd 导致第二次 Yolo 提示重绑并撞上同名工作树，`rpc_explicit_yolo_uses_a_real_dedicated_worktree` 已实际复现失败，改为只在建立会话时应用命令行默认值。后续显式参数仍通过相同应用守卫。

验证：`crates/server/tests/cli_rpc.rs` 直接运行 CLI 二进制、真实 pi、SQLite 和 Git，只将不可在本机运行的外部模型网关替换为真实环回 HTTP 协议对端。覆盖帮助不打开存储、参数/空状态/锁失败、真实提示和 RPC、网关失败、取消归还进程、交互审批先阻止后真正写文件、EOF 取消审批、Steer 进入下一次模型请求、FollowUp 持久化及连续提示上下文。基线无 noexp 二进制目标；工作树重绑回归有修复前失败证据。测试不改三个不可变黑盒契约，不访问用户钥匙串或真实 SSH 主机。真实远端 SSH 和真实账号登录由整合验收按外部环境条件单独记录。

额外变异验证：临时恢复原 stdout 日志出口后，`binary_prompt_and_rpc_stream_real_gateway_answers` 因输出混入日志确实失败；恢复 stderr 后通过。该变异未保留。定向测试在 `--features test-gateway` 下 12/12 通过，日志脱敏回归通过，严格 22 项检查与 `RUSTFLAGS="-D warnings"` 检查通过。


### P9-CLI-PATH — 命令行相对工作目录

CLI 帮助中的 `--cwd .` 示例在真实二进制中被应用层绝对路径守卫拒绝（APP-400）。CLI 入口现在把本地相对路径解析为进程工作目录下的绝对路径，再交给原有受保护路径验证；显式 SSH 目录仍按远端路径处理。

验证：`crates/server/tests/cli_rpc.rs::binary_prompt_and_rpc_stream_real_gateway_answers` 在临时目录中真正执行 `-p --cwd .` 和绝对路径 RPC。修复前 APP-400，修复后 12 项 CLI/RPC 测试全部通过，真实 pi、SQLite 和外部网关协议对端均未替换产品实现。

<a id="p9-undo"></a>

### P9-UNDO：逐块审阅与崩溃可恢复的回合撤销、重做

来源：Phase 9 第 4 项。原先没有同一内核的 `/undo`、`/redo`，Git 回滚和会话投影分别写入，且 ReviewPane 只有整文件还原。

实现：`undo_turn` / `redo_turn` 通过 `UndoIntent` 的 `pending`、`git_done`、`committed` 阶段绑定真实 pi entryId 与 `refs/noexp/checkpoints/*`。意图和阶段提交使用 SQLite WAL 的 FULL 同步；先恢复 Git，再原子写入带固定 ID 的原生 pi custom 历史标记，最后提交活动叶子与重做状态。重启在暴露 AppContext 前重放未完成意图，文件或会话无法恢复时明确失败，禁止进入半恢复工作区。旧基线库仅在指纹完全匹配时原地新增三张表，保留用户数据。新回合清除历史截点，旧分支保留；暖池 pi 在撤销后重新加载会话。恢复保留原生 compaction/session-info 条目链，不仅保存可见消息 ID；专门回归曾在重做时丢失 compaction 顶端条目，已先失败再修复。工具关口将首个写前检查点绑定到用户消息，避免分支后同名 Turn 标签混淆。根回合、群聊、压缩和子回合登记共用历史修改互斥边界；子回合可绕过租约的回归先失败后修复。

审阅沿用现有回合筛选。每块“接受”以真实 `git apply --cached` 暂存，“拒绝”反向应用到工作文件；后端重新查找完整相同的块，陈旧选择或冲突明确失败。拒绝重命名文件的内容块保留重命名路径和用户索引。三语按钮说明接受会暂存该块。生成器只统一去除声明行尾空格，绑定由 Rust 重新生成。

验证载体：`crates/app/tests/p9_undo.rs` 覆盖真实 SQLite/Git 的撤销、重做、空状态、新分支、随机操作序列，以及两种操作各六个持久化边界的无析构进程退出；重复重启后文件和可见消息一致且标记不重复。`crates/app/tests/p9_undo_live_pi.rs` 直接运行锁定 pi 和真实套接字网关，验证暖池上下文恢复。`crates/drivers/tests/review_hunks.rs` 验证单块暂存、拒绝、陈旧选择、无末尾换行的新文件和重命名文件。`tests/review-hunks-ui.test.mjs` 执行真实 React 组件的三语渲染。原始失败日志包括未知 undo 命令、空撤销产生多余检查点和重命名块无法定位，保留于 `bench/results/p9-undo/`。最终整合与人工验收由整合工作树报告记录，不以自动化测试替代。

<a id="p9-pty"></a>

### P9-PTY：真实交互终端、后台保留审批与退出清理

来源：Phase 9 交互终端验收项。原有命令执行只提供管道输出，不能与真实终端程序交互或调整行列；离开调用方后缺少经明确审批的后台保留流程。

实现：`portable-pty` 只经 `drivers/process.rs` 派生，复用现有终端沙箱和统一 AskGate；xterm 显示真实输出、发送键盘输入并同步 rows/cols。后台保留是固定单次确认，所有权限模式都必须确认。活跃会话可重新选择、停止或强制终止；附着请求断开会取消，获批保留的请求断开后继续完成历史与任务记账。重复执行 ID 在审批前拒绝。桌面退出和 HTTP 服务停止先终止终端，再等待请求收尾。Unix 根据真实 session ID 枚举全部进程组，包含交互 shell 的后台 job；Windows 使用 Job Object，无法加入时拒绝启动。局域网浏览器有三语提示，交互控制、相关审批及通用取消入口都校验真实 peer。

失败与回归：`crates/drivers/tests/pty_sessions.rs` 先因缺少 PTY API 失败；真实 `/bin/sh -i` 后台 job 暴露了仅杀前台/root 进程组会留孤儿的问题（`job-group-red.log`），已由会话进程组枚举修复。`crates/app/tests/pty_commands.rs` 先复现获批后台请求断开后任务永久 running（`disconnect-red.log`），现由独立执行任务收尾。两者共 8 个真实测试覆盖输入、resize、UTF-8 分块、Stop 最后输出排空、空命令、失败、取消、detach 拒绝/批准、重复 ID、LAN 拒绝和进程清理。`tests/terminal-pty.test.mjs` 通过真实 HTTP 服务验证前台/后台子进程及待审批请求在正常退出时全部结束，同时用真实 Ask payload 检查三语渲染；既有 terminal/permissions Node 回归保留。

真机：macOS arm64 上的真实 server + ego lite 已走过空状态、键盘输入、`stty size`（38 × 83）、exit 0、exit 7、后台保留审批、离开再选择及 Kill。通过局域网 IP 访问时，输入框禁用且实际 HTTP 调用返回 `ACC-040`。审批标题与原因已在真实中文界面和三语 SSR 中核验。截图与原始日志保存在当前隔离工作树的 `bench/results/p9-pty/`。Linux/Windows 原生 PTY、打包后的桌面窗口以及真实远程 SSH 未在此分支验收；桌面编译与清理接线受 workspace 编译门禁检查。CLI 两条退出路径由 Phase 9 集成调用 `AppContext::shutdown_terminals()`；本分支不宣称 CLI 已接线。
### P9-MENTIONS-HARDEN — 上下文候选、工作区归属与实际扫描预算

- 出处：Phase 9 交付项 3 的配对审查与真实回归。
- 问题：失败文件工具或伪附件标签导致整批动态指令丢失；同会话重新绑定目录后旧附件仍进入草稿；目录先完整枚举再截断，被过滤项不计预算。
- 修复：按调用 ID 与工具名关联成功结果；候选路径单独过滤，真实规则错误继续返回；索引与读取结果归属同时绑定会话、实际目录和请求序号；共享目录枚举在迭代时限额计数，所有文件/目录/规则阻塞读取由 spawn_blocking 承载。
- 边界：达到扫描预算即标记截断，包含敏感条目与链接；不额外探测超预算条目；规则输出在追加时检查 32 KiB 总量。
- 回归：`tests/p9-workspace-mentions-real.test.mjs` 真实 pi 验证被拒绝读取、伪附件混入后合法规则仍在，真实 Chromium 延迟响应验证同会话 A→B 重绑定；`crates/app/tests/p9_workspace_mentions.rs::mention_scan_budget_counts_filtered_directory_entries` 在旧实现返回 false、新实现返回 true；`crates/core/tests/workspace_entry_budget.rs` 与 `tests/p9-workspace-mentions.test.mjs` 各运行 512 次实际属性输入。
- 证据纠正：旧 pi 会捕获上下文钩子错误并继续回答，真实失败为动态规则缺失，不能表述为整轮持续阻断。原始失败与通过日志位于独立 worker 的 `bench/results/mentions/`。


### P9-MENTIONS-MATCH — 保留角色与技能提及的精确文字匹配

工作区模糊补全接入后，把角色长描述也纳入任意子序列匹配，`@Release` 会优先选中无关角色而不是真实的 Release 技能。文件/目录继续模糊补全；已有角色、技能、MCP 候选恢复大小写无关的包含匹配。

真实 Composer 回归 `tests/creao-composer-commands.test.mjs::[CREAO-03]` 已复现技能插入失败；修复后保留菜单、键盘、技能和命令行为。失败见 `p9-history-ui-green.log`，通过见 `p9-history-ui-final.log`，均在 `bench/results/overhaul/`。


### P9-REVIEW-WIRING — 真实逐块审阅的差异目标与基线

应用命令把结构化差异中的 `working-tree` 显示标签误传为 Git ref，驱动独立测试未覆盖这条接线；首次操作创建的安全快照又会替代无回合检查点时的 HEAD 基线，让第二块消失。现在明确将工作目录目标映射为驱动的无目标引用，自动范围只选择普通检查点，安全快照仍保留供显式恢复。

`crates/app/tests/p9_review_commands.rs::registered_review_command_handles_working_tree_hunks` 直接运行实际注册命令、SQLite 和 Git，先后复现 bad revision 与第二块失效，修复后分别接受第一块、拒绝第二块，用户索引和工作文件都只保留第一块。原始证据为 `bench/results/overhaul/p9-review-wiring-red.log`、`p9-review-safety-red.log`、`p9-review-wiring-green.log`；真实浏览器的对应操作也通过。


### P9-HISTORY-UI — 输入框历史命令与真实视图同步

`/undo`、`/redo` 复用同一命令注册表和 `undo_turn` / `redo_turn`。它们在本地执行，不进入模型消息或队列；运行中执行时由内核拒绝，草稿保留，排队/插入按钮不能把控制命令当普通消息发送。成功后同步聊天树、工作区状态及当前审阅，再清理原命令；并发编辑的草稿保留。空会话、失败和等待中的操作均给出提示，成功提示覆盖三语。

回归 `tests/p9-history-composer-real.test.mjs::[P9-HISTORY-UI]` 实际运行 pi 写文件，然后通过 Chromium 输入命令检查 Git 内容和活动历史双向恢复，再真实暂存第一块、拒绝第二块，最后验证空历史错误保留输入。接线前 `/undo` 进入模型导致历史不变，真实 RED 为 `bench/results/overhaul/p9-history-ui-red.log`；最终四项真实 Composer/History 检查全部通过于 `p9-history-ui-final.log`。`tests/props/ledger-ui-props.test.mjs` 的菜单/执行谓词属性同步覆盖新增控制命令。
### P9-HISTORY-OWNERSHIP：撤销检查点必须属于当前回合

来源：Phase 9 第 4 项配对审查。旧历史没有 `pi_turn_checkpoints` 映射时，原逻辑从创建时间不早于用户消息的同名 `Turn N` 检查点中选择最新一条；同会话不同分支或重试可产生相同标签，因此会恢复另一分支或中途尝试的文件。只读回合也可能误用碰巧同名的检查点而丢失手动修改。

修复：`dispatch_history.rs` 只接受明确的用户消息到检查点 ID 映射，不猜测标签和时间归属。没有对应检查点且记录包含可写工具时，沿用明确错误并引导显式恢复；只读回合只移动会话历史，文件保持不变。没有新增 UI、命令、绑定或词条；仍由原有三语错误呈现入口展示详情。

回归：`crates/app/tests/p9_history_ownership.rs` 在临时真实 Git 仓库、SQLite 与 JSONL 中构造两分支、同一回合重试及只读回合。RED 为 1 通过／3 失败：两个无映射写回合错误成功并回滚到中途内容，只读回合丢失手动编辑；修复后 4/4 通过。拒绝路径同时验证文件、Git HEAD、原索引、JSONL、活动历史、检查点数量及待恢复意图均未变化；正常映射的分支和重试仍可撤销／重做。证据保存在本独立工作树的 `bench/results/history-ownership/red.log`、`green.log`，既有崩溃和真实 pi 回归结果见同目录 `undo-regression.log`；完整集成门禁和桌面／Web 真机验收由集成分支统一记录。

验证：既有 `p9_undo` 7/7（`PROPTEST_CASES=512`）与真实 pi 暖会话 1/1 通过，覆盖双向六个崩溃边界、重启重做、原生压缩叶子和空状态。fmt、绑定同步、typecheck、严格 22 项及 app 全测试目标 `-D warnings` 编译检查均通过。三个不可变契约文件零差异；本次产品 Rust 减少 8 行。


<a id="p9-terminal-history"></a>

### P9-TERMINAL-HISTORY：终端与历史修改共用生命周期互斥

来源：Phase 9 交付项 2 与 4 的集成边界。原有历史守卫只记录当前目录；终端不经过该守卫，待审批、附着和获批后台命令均可与撤销同时修改工作区。另有会话改绑绕过身份守卫、排队文件写在获锁后未复查恢复状态，以及删除赶在终端登记完成前移除会话的窗口。

实现：终端在审批或派生之前，通过同一个生命周期锁登记规范化工作区租约；真实执行任务持有到进程清理与记账结束。目录别名、父子目录及其他会话使用同一目录都参与互斥，普通回合仍可与终端并行。历史修改同时保留会话身份与目录，改绑、创建工作树、分支切换和删除不能绕过；提交 Git 使用同一历史守卫及工作区写锁。删除先取消并等待运行与终端租约全部释放，再移除会话数据。管道命令和 PTY 统一由现有执行任务监督，调用方断开不提前释放租约；获批后台终端保留原行为。排队编辑获锁后再次检查未完成恢复日志。

失败与验证：`crates/app/tests/p9_terminal_history.rs` 使用真实 PTY、管道、Git、JSONL 与 SQLite，覆盖待审批、子目录附着、后台保留、断连、停止后撤销/重做、会话删除、排队文件写及 pending 状态拒绝改绑/删除。`crates/app/src/pi/history.rs` 直接执行生产守卫与命令入口，覆盖反向启动、Git 提交、身份改动、路径别名、多个终端计数、普通回合并行、32 轮双线程登记互斥及删除等待登记收尾。四份修复前行为失败日志与修复后结果保存于 `bench/results/p9-terminal-history/`：待审批命令仍可撤销、改绑绕过历史租约、排队写覆盖恢复文件、删除提前移除会话。既有撤销崩溃恢复和终端审批套件同时通过。本项真机证据使用 macOS 本机真实进程与 Git；整合后的 UI、远端 SSH 和其他系统由最终验收单独记录。


### P9-FIRST-RUN-MODE — 新配置持久化内核默认权限模式

原生 macOS 桌面验收发现全新隔离配置显示协作模式。`GlobalConfig::default()` 已设为 YOLO，但首次 SQLite INSERT 未写 `default_permission_mode`，因而落入历史 Schema 的 supervised 默认值。初始化现在显式写入内核默认模式；既有配置不更新，Schema 指纹和迁移保持不变。

`crates/store/tests/integration_cases/account_bootstrap.rs::fresh_profile_uses_yolo_and_reopening_preserves_the_saved_mode` 在真实临时数据库复现 Collaborate ≠ Yolo，修复后验证初次配置与新对话均使用 YOLO；用户保存协作模式后重开仍保留该模式，新对话继承已保存的选择。失败与通过日志位于 `bench/results/overhaul/p9-first-run-red.log`、`p9-first-run-green.log`。


### P9-HISTORY-PERMISSION — Git 提交写锁保留专属权限契约

终端/历史互斥集成新增 Git 提交写锁后，通用文件写检查抢先拒绝 Plan 模式，错误码从 GitCommit 的 PRM-012 变成 FileWrite 的 PRM-010。不可变 `kernel_contract.rs::contract_d_secret_isolation_and_plan_mode_proptest` 在真实应用分发中直接发现该回归（5/6 通过）。共享工作区变更锁现在接收调用方能力，获锁前后均检查同一种能力；提交传 GitCommit，其余文件变更传 FileWrite，不增加平行校验实现。

失败证据 `bench/results/overhaul/p9-first-run-contracts.log`；通过证据 `p9-history-permission-green.log`。三个不可变契约文件均保持零差异。


### P9-PTY-STREAM — 交互终端只订阅一次实时事件

真实 ego lite 操作发现 PTY 回显和命令输出重复。父 `TerminalPane` 已持续订阅唯一终端记录，子 `InteractiveTerminal` 又添加同一订阅，导致每个真实输出块追加两次；命令完成后的完整结果会覆盖重复缓冲，所以仅检查结束状态无法发现。移除子组件的重复订阅，由父面板持有完整生命周期。

`tests/p9-terminal-stream-real.test.mjs::[P9-PTY-STREAM]` 运行真实 Chromium、HTTP、SQLite 和 PTY，审批命令后在仍运行时检查输出只出现一次，再关闭面板并验证会话回收。RED 为实际出现两次，GREEN 为一项完整流程通过；日志为 `bench/results/overhaul/p9-pty-stream-red.log`、`p9-pty-stream-green.log`。
真机：macOS arm64 上的真实 server + ego lite 已走过空状态、键盘输入、`stty size`（38 × 83）、exit 0、exit 7、后台保留审批、离开再选择及 Kill。通过局域网 IP 访问时，输入框禁用且实际 HTTP 调用返回 `ACC-040`。审批标题与原因已在真实中文界面和三语 SSR 中核验。截图与原始日志保存在当前隔离工作树的 `bench/results/p9-pty/`。Linux/Windows 原生 PTY、打包后的桌面窗口以及真实远程 SSH 未在此分支验收；桌面编译与清理接线受 workspace 编译门禁检查。CLI 两条退出路径由 Phase 9 集成调用 `AppContext::shutdown_terminals()`；接线见 P9-CLI-HARDEN。

<a id="p9-cli-harden"></a>

### P9-CLI-HARDEN：SSH 后续回合权限与阻塞输出下的取消收尾

来源：Phase 9 CLI/RPC 同内核权限、交互审批与退出资源归属验收。真实复现三处边界问题：首次 SSH Yolo 在绑定远端前误入本地 worktree 守卫；已完成或运行中排入的 FollowUp 丢失统一 SSH 回调，直接执行绕过只读档案审批；stdout 不被读取时，写入阻塞使 Cancel、EOF 与 Ctrl-C 无法推进。

实现：先绑定远端，再按显式参数或已保存的有效模式执行权限守卫；本地 Yolo 始终强制独立 Git worktree，省略 --mode 也不绕过。队列继续、注入、压缩结束及计划任务复用 AppContext 的 SSH 回调，无回调时明确拒绝执行。所属回合的取消信号传入统一 SSH 审批与执行流程，等待真实收尾；OpenSSH 的 exit 255 指纹拒绝进入现有 TrustHost 审批，取消不写 known_hosts。CLI 事件和输出分别使用最多 1,024 帧、合计 4 MiB、每帧 1 MiB 的缓冲；写 future 保留部分帧进度，同时处理输入和取消，满缓冲明确停止，清理后两秒仍无法排空则以错误退出并在 stderr 说明未交付输出。流开始后的 I/O 错误不往部分 JSON 帧追加另一个错误帧。两条 CLI 退出路径先关闭附着及保留终端，再等待 pi 清理。

验证：`crates/server/tests/cli_hardening.rs` 使用真实 pi、临时 SQLite/Git、真实本机 sshd、32 字节双工管道与真实二进制 SIGINT。回归覆盖 SSH Yolo、运行中及空闲队列的审批、拒绝/取消/EOF、未知指纹取消、输出溢出、持续读取 2,000 个增量的正常突发、迟读完整 JSONL 和阻塞 stdout 清理；旧实现的权限绕过及阻塞取消均先实际失败。最初 32 帧上限在快消费者突发回归中同样先失败，现以帧数和字节双上限容纳正常调度波动。省略 --mode 的真实二进制也先复现 Yolo 未建 worktree，再验证 -p 与 --rpc 均执行守卫。原始日志与报告位于 `bench/results/p9-cli-hardening/`。自动化 SSH 仅连隔离本机 sshd；真实远端 SSH 与完整组合验收由整合报告如实记录。

集成补验：测试夹具提取后遗留的两个未使用 import 被最终 workspace `-D warnings` 检查捕获；已删除，保留首次失败日志 `bench/results/overhaul/final-warnings-first.log`，最终完整门禁重新执行。


<a id="p9-gate-migration"></a>

### P9-GATE-MIGRATION: explicit acceptance prerequisites and current page controls

The final full Node run initially failed 15 cases. Approval scenarios implicitly relied on the former Collaborate default. They now explicitly select Collaborate and still assert real approval, execution, denial and cancellation. Skills checks follow the Phase 9 full page and compact rail, preserving narrow-screen bounds and keyboard focus on entering and returning. Settings checks click the actual centered modal backdrop and retain all six unsaved-draft close paths. Layout tests use the current shared close operation. The catalog snapshot adds only 42 reviewed keys per language; every previous key and value is unchanged.

Evidence: `bench/results/overhaul/final-test-pre-fixture-migration.log` records the failures; `bench/results/overhaul/p9-fixture-migration.log` records 43 passing targeted tests with real Chromium, SQLite, Git, PTY and approval paths. The draft-switch failure disappeared when the preceding approval scenario completed correctly. SSH passes unchanged in isolation; its reload wait could match the old document. The updated test waits for a new timeOrigin and also asserts the real SSH manager state is stopped before checking the same UI label; 12/12 cases pass. The keyboard return assertions specifically require the rail opener at compact width and the sidebar toggle or composer at narrow width. The unbound Rust terminal approval fixture also explicitly selects Collaborate, and the default-config contract now checks Yolo. Both prior Rust failures are retained in final-rust-preflight.log and p9-rust-mode-contract-red.log. No immutable contract was changed.


<a id="p9-cli-input"></a>

### P9-CLI-INPUT: reject blank prompt arguments before opening storage

Real binary acceptance found `-p` containing only whitespace returned runtime exit 1 and opened the database. Argument parsing now rejects it before initialization with the documented invalid-argument exit 2. Runtime RPC prompt validation remains at its own protocol boundary. The existing binary argument test was extended first and failed with 1 instead of 2; all 12 CLI/RPC tests then passed, including real gateway answers. Logs: `bench/results/overhaul/p9-cli-input-red.log` and `p9-cli-input-green.log`. Imports used only by the server/test-gateway binary test live inside that gated function, so both feature configurations compile without warnings.


<a id="p9-history-error"></a>

### P9-HISTORY-ERROR: preserve active-workspace refusal codes

The shared history lease correctly refused Git commits during a live turn, but its earlier generic APP-400 rejection replaced the established WKS-060 contract. The existing real app integration failed 86/87 with both error codes recorded in `bench/results/overhaul/p9-history-error-red.log`. The atomic history guard now reports WKS-060 for an active conversation sharing the workspace. Both refusal paths use one shared error constructor; rule 13 caught an intermediate duplicate definition, recorded in p9-history-error-duplicate-red.log. Lock order, refusal and cleanup behavior remain intact, including cross-conversation overlap. No assertion changed. App integration, backend regressions and terminal/history tests pass 96/96 in `p9-history-error-green.log`.


<a id="p9-history-ui-wait"></a>

### P9-HISTORY-UI-WAIT: observe the complete redo acknowledgement

The combined real browser suite read conversation history as soon as redo restored the file. WAL intentionally restores Git before committing the history leaf, so that observation could occur mid-operation. The test now waits for the real Composer success acknowledgement, which follows history refresh, then asserts both exact file content and restored assistant history. It still verifies no control command enters model history. Full-suite RED: `bench/results/overhaul/final-test-async-red.log`; real browser GREEN: `p9-async-ui-check.log`. That targeted run also repeats the unchanged isolated Chromium shutdown tests, including the five-second watchdog and crash cases; 7/7 pass. The prior full-suite forced Chromium shutdown remains recorded, not relabeled as success.


<a id="p9-bindings-verify"></a>

### P9-BINDINGS-VERIFY: match the generator whitespace normalization

The Phase 9 generator removes trailing whitespace from ts-rs declarations. The independent Rust artifact verifier still compared untrimmed declarations, so the complete Rust run failed on AccountSignInPayload even though gen-bindings --check passed. Its existing cleaner now applies trim_end per line, preserving indentation and all declaration tokens; bigint and complete-declaration checks remain. RED: `bench/results/overhaul/final-rust-complete-preflight.log`, export_all_ts_bindings. GREEN: `p9-bindings-verifier-green.log` contains both the real Rust export test and the exact generated-file check. No generated declaration or product type was altered.
<a id="ssh-close-01"></a>

### SSH-CLOSE-01：SSH 关闭以实际主进程退出为准

来源：Phase 9 全量整合中 SSH 环境切回本地的转发关闭断言失败，随后的真实生命周期审查。该次全量失败的直接原因仍未确定：原 UI 定向回归和修复前 128 次空闲转发关闭循环均通过，不能据此声称已复现退出回执窗口或排除端口复用。

确定复现的问题：暂停真实本机 OpenSSH ControlMaster 后，`ssh -O exit` 超时，驱动仍返回成功并删除活主连接的 socket，转发仍可接受 TCP。修复先读取真实 master PID，退出请求后通过统一进程边界观察 `ps`，仅在进程退出或成为已关闭文件描述符的僵尸后解除清理登记、移除遗留 socket。无法识别、探测超时或退出未确认都会失败并保留控制能力；显式 disconnect 不依据 PID 发送终止信号（退出兜底见 SSH-OWNED-01），PID 复用为活进程时保守失败。清理前复核原 socket 的设备与 inode，重试连接替换了 ControlPath 时保留新对象并报错。无 master 的空状态和已崩溃遗留 socket 仍可关闭。Windows 无 ControlMaster，保留既有直接连接行为。

状态层另有真实失败回归：驱动已经报告关闭失败，SshManager 仍广播 `Stopped` 且丢弃转发表。现在本地关闭未确认时报告 `Failed` 并保留既有转发；本地主连接已结束、仅远端作业无法确认的 `SSH-033` 保留原 `Stopped` 与明确警告。

验证：`crates/drivers/tests/ssh_disconnect_barrier.rs` 的真实暂停 master 回归先失败后通过；128 次循环始终在 disconnect 返回后立即连接原端口检查，不新增等待重试。`crates/core/src/tools/tests/ssh_manager_sshd.rs::failed_local_disconnect_preserves_forward_state_and_reports_failure` 先观察到错误的 `Stopped`，修复后通过，并在恢复 master 后真正重试关闭。既有真实 SSH 进程组、取消、重连、转发与前端环境套件同时验证。原始 RED/GREEN 日志位于隔离工作树 `bench/results/ssh-lifecycle/`；本项不冒充原全量间歇失败的确定归因。


<a id="p9-memory-bench"></a>

### P9-MEMORY-BENCH：热查询基准先预热实际被计时的连接

整合测试两次复现记忆检索 SQL 加速比低于原有 20 倍门槛。采样发现正式 `store.search` 已预热，但随后新开的直接 SQL 连接没有预热，首次查询 671µs，其后为 225–390µs；20 次均值因此混入首次准备与读页成本。测试现在对这条独立连接执行一次相同查询后再计时，与原有热查询口径一致。保留原有 20 次平均值、SQL 20 倍与异步 15 倍门槛，以及全部 10,000 条数据、结果、短词、升级和并发断言，不改产品实现。

证据：`bench/results/overhaul/p9-memory-store-recheck.log` 与 `p9-memory-profile.log` 为 RED，`p9-memory-warmup-check.log` 的完整 store 单元套件 69/69 通过。守护测试为 `crates/store/tests/memory_recall_bench.rs::bench_p7_embedded_palace_10k_chinese_recall_short_fallback_and_parallel_palaces`。

<a id="p9-ask-snapshot"></a>

### P9-ASK-SNAPSHOT：迟到的审批快照不能覆盖实时请求

来源：Phase 9 最终全量中的真实审批按钮间歇不可达。原 motion 用例在独立、浏览器并发及诊断全量中均通过，不能据此确定原始单次失败原因。随后控制真实 HTTP 响应的交付顺序，稳定复现另一项明确缺陷：服务端已完成的初始空快照在新审批 SSE 后返回，覆盖刚显示的卡片；后端仍有一个真实终端等待批准。失败截图与 DOM 确认英文界面、没有覆盖弹窗、卡片已消失。混合快照同时证明已拒绝请求会重新出现。

修复：审批状态库分别追踪事件版本与加载代次。读取期间收到审批事件时，重新读取服务端完整待办，既保留尚未进入前端的旧请求，也保留新请求并移除已解决请求；并发读取只有最新一代可提交成功或失败状态。读取失败保留已知请求并沿用可见错误与重试入口，不吞错误。

验证：`tests/motion-app-real.test.mjs::[P9-ASK-SNAPSHOT]` 暂停真实服务端响应，再让实际终端审批事件与拒绝事件交错；两个用例先分别失败于卡片不可达、旧请求复活，修复后用真实鼠标点击批准所有仍待处理命令并确认真实进程完成。混合用例额外保留一个页面从未收到的旧请求，防止以丢弃整个快照掩盖问题。`tests/pending-asks-real.test.mjs::[P9-ASK-SNAPSHOT]` 使用真实 HTTP 拒绝与延迟响应，验证重新读取失败保留已知请求、旧失败不覆盖新成功、旧成功不复活已解决请求。原四条动画/布局断言和 15 秒命中测试上限不变。原始失败、截图、DOM 与通过日志保存在隔离工作树 `bench/results/p9-motion/`；本项不把新复现的竞态当作原全量单次失败的确定归因。

<a id="ssh-owned-01"></a>

### SSH-OWNED-01：失败连接在重试、删除和退出之间保留实际所有权

来源：SSH-CLOSE-01 整合后的真实生命周期审查。暂停本机 OpenSSH master 后，失败状态隐藏 Disconnect；前端删除跳过断开，后端直接删除配置；仍暂停的 master 又令退出清理无限等待。真实 RED 分别验证了配置被删除、退出子进程超过四秒仍未结束，以及旧 executor 通过被替换的 ControlPath 关闭新 master。

失败状态现在保留 Disconnect；释放最后一个绑定也尝试关闭。删除只有一个后端入口，实际断开未确认就保留配置和运行态。每主机生命周期 gate 串行连接、断开、删除、转发和自动重连；排队调用获锁后重读配置。gate 使用 Weak 表，过期记录在下一次入场回收，删除不残留主机运行态。远端目录写回同样复查配置，避免删除后复活旧数据。

普通命令在同一 gate 内登记读租约后释放 gate，允许真实命令并行执行。Disconnect/Delete 先取消，再等命令 future 实际完成和租约排空，最后关闭主连接。调用者取消与主机关闭共用取消合并器，单方 channel 关闭不会吞掉另一方取消；pi 原调用者一起迁移，能力没有复制。调用者异常丢弃使远端完成无法确认时保留 SSH-033 警告。真实并行 sleep 的 PID、晚到命令、取消结果及主连接退出都有运行回归。

驱动在实际连接时记录原生进程出生身份，并在记录前后核对真实控制协议 PID；socket 身份包含设备、inode、纳秒级变更时间及文件系统提供的出生时间。退出先对仍匹配的所有者发送最多 500ms 的控制退出请求，再由统一进程边界终止仍匹配的进程，最多等待一秒确认退出；身份未知或变化时不猜测、不删除别人的控制 socket。macOS 使用 libproc 的精确出生时间，在信号前再次检查；Linux 使用 /proc 与 pidfd。多个主机各自执行有界清理，不宣称主机数量无关的总耗时。

验证位置：`crates/drivers/tests/ssh_owned_shutdown.rs` 覆盖仍 SIGSTOP 的隔离退出与真实替换 master；`crates/drivers/src/process/identity.rs` 覆盖旧进程退出后不影响另一真实活进程；`crates/core/src/tools/tests/ssh_manager_sshd.rs` 覆盖失败删除、并发生命周期、并行命令取消和调用者丢弃；`tests/ssh-environment-real.test.mjs` 用真实后端、SQLite、本机 sshd 和前端 store 验证 Failed 按钮、删除拒绝、解绑失败与恢复后重试，保留既有 Chromium 390px 实测。RED/GREEN 与交付记录位于隔离工作树 `bench/results/ssh-ownership/`。

原生验证平台为 macOS arm64。Linux 的 pidfd 路径、Windows 直接连接和真实远端主机未在本轮执行；`NOEXP_ACCEPT_SSH_HOST` 未配置。macOS 没有 pidfd，出生身份检查与 kill 间仍受操作系统原语的非原子边界限制，未声称跨平台原子保证。此前全量 SSH TCP 间歇断言的原始原因仍未确定，不将本项真实缺陷冒充其唯一原因。


<a id="p9-memory-isolation"></a>

### P9-MEMORY-ISOLATION：固定检索基准的进程负载

最终全量的官方测试通过后，灰度 store 单元进程再次在记忆 SQL 20 倍门槛处失败，显示四舍五入值为 20.0 倍。仅预热连接仍不足以消除同进程内迁移属性测试的并发负载。现在把整个原始基准函数逐字移入 `crates/store/tests/memory_recall_bench.rs`，由 Cargo 在独立测试进程执行；统一条目构造函数移入 `tests/support/memory_entry.rs` 供原单元测试和新目标共同使用。

这不是删测或放宽阈值：10,000 条数据、20 次平均值、SQL 20 倍及异步 15 倍门槛、短词、迁移和真正的多宫殿并发断言均不变。默认 `cargo test --workspace` 与灰度测试都发现该目标。RED：`bench/results/overhaul/final-test-memory-contention-red.log`；定向 GREEN：`p9-memory-isolated-green.log`，68 条存储单元测试及独立基准 1 条均通过；`p9-memory-isolated-gray-green.log` 另验证灰度目标 1/1 通过。测量结论只适用于此固定负载下的热检索，不宣称在任意竞争负载下都满足相同比值。

<a id="p9-context-role"></a>

### P9-CONTEXT-ROLE：动态工作区规则保持文件来源权限

最终真实 S2 基准发现，Phase 9 的 `workspaceInstructions` 被与记忆召回一起放进系统消息。首次请求没有项目文档泄漏，但显式读文件后的规则进入了高权限角色，违反项目内容隔离边界。修复统一复用文件来源收集器，只把规则附加到实际用户附件或同 ID、同工具名且成功的文件工具结果；保留原角色、工具调用身份和内容，不修改持久化消息。不存在有效来源时直接拒绝，不退回系统消息。

RED：`bench/results/overhaul/p9-context-role-red.log` 与 `final-bench-context-role-red.log`。GREEN：真实扩展回归覆盖来源之后的无关消息、输入不变、空来源及失败读取；不修改断言的真实 pi / server S2 再次通过，确认初始与工具返回后的请求均无 instructions/system/developer 泄漏。证据为 `p9-context-role-unit-green.log`、`p9-context-role-s2-green.log`。

<a id="p9-ui-navigation"></a>

### P9-UI-NAVIGATION：浏览器重载验收等待新文档完成

S1 内嵌全量测试在 390px SSH 切换场景收到 `Inspected target navigated or closed`。此前同一最终产品提交的独立全量 532 项 Node 测试通过。检查发现该场景把 `Page.reload` 的命令确认当作加载完成。真实延迟响应回归确认命令已经返回时新文档尚未提交或加载；它没有证明旧文档断言实际通过。原失败日志没有保留确切 CDP 命令，不将这一时间窗口冒充原异常的唯一确定归因。

新增真实 Chromium + HTTP 回归暂缓第二份文档响应，证明旧流程在响应仍被扣留时已经继续。共享验收 helper 现在按顶层 frame 与新 loader 的实际 load 事件等待；四处显式导航统一使用它，不吞 CDP 错误，不放宽原断言或 15 秒等待上限。RED：`bench/results/overhaul/p9-navigation-red.log`；GREEN：`p9-navigation-green.log` 14/14 与 `p9-navigation-cleanup-green.log` 1/1。

<a id="ssh-shutdown-01"></a>

### SSH-SHUTDOWN-01：外壳退出显式关闭 SSH，保留上下文副本也不泄漏

来源：最终全量测试虽通过，进程审计仍观察到 `cli_hardening` 所属的三组本机 SSH 会话。真实 TCP 对端定位出三条已双重派生的客户端 master。RPC 退出只关闭 pi 和终端，另一个 `AppContext` 副本延迟了 SSH Drop；临时目录已被删除，Drop 无法核对控制 socket，因而正确拒绝向未知所有者发信号。这是缺失显式关闭边界，不应通过放宽身份检查修复。

各外壳现在复用 `AppContext::shutdown`，沿用既有终端与 pi 关闭入口，另显式执行 SSH 关闭。SSH 先禁止新命令和重连入场，取消并等待已登记命令实际结束，再复用同一受管 master 清理实现。清理失败保留登记并记录错误，调用者可重试。两个上下文副本的关闭共用异步锁，避免分别持有不同主机 gate 的反序死锁。HTTP 外壳先完成上述取消与关闭，再等待在途 handler，保证 handler 不会等待尚未取消的命令。此处不扩大既有 pi 关闭接口对活动运行的保证。

首次普通 SSH 命令也可能隐式创建 master。原实现只在命令成功时登记归属，真实 `exit 7` 及取消回归均重现泄漏；现在成功、失败、超时和取消在实际命令完成后统一登记，且仍处于管理器的完成租约内。登记失败保留已有归属，成功命令返回该错误；原命令已失败时保留原错误并另记归属错误。

回归位于 `crates/server/tests/cli_shutdown_ssh.rs`，七条测试使用真实 pi、本机 sshd、临时 SQLite 和 TCP 转发，覆盖正常完成、EOF、取消、错误、仍暂停的 master、双主机并发关闭及在途 HTTP 请求。测试保留上下文副本，确认 master PID、远端命令、服务端会话及转发端口退出；关闭后连接和命令拒绝重新入场，配置仍在。初始泄漏、并发死锁、HTTP drain 顺序以及首次命令失败/取消均先获得真实 RED；最终该目标 7/7、既有 CLI 23/23、core SSH 14/14、drivers SSH 16/16 通过。日志和输出报告见 `bench/results/overhaul/workers/ssh-lifecycle/bench/results/ssh-session-leak/acceptance.md`。

原观察到的九个进程在调查期间自行消失，没有对它们发送信号；已保存原始出生身份、所属 runner、TCP 对端和最终空进程列表。`ControlPersist` 到期是可能原因，未经证明。原生执行平台为 macOS arm64；Linux、Windows、真实远端 SSH 未测，缺少 `NOEXP_ACCEPT_SSH_HOST`。桌面实际 Quit 与完整集成门禁由根集成分支另行验收，不能用本轮定向结果代替。


<a id="p9-workflow-snapshot"></a>

### P9-WORKFLOW-SNAPSHOT：迟到的任务与计划快照不得回退实时状态或返回过期计划

来源：Phase 9 最终全量的工作流按钮等待失败。在 `54bc7161` 隔离树中，保留真实点击与原超时的原 UI 用例再次失败。失败 JSON、DOM 与截图显示服务端计划已审批到 `execute`，真实 pi 回合和后台任务均已完成，界面仍显示该任务 `Streaming`，因此禁用“运行已批准计划”。原全量缺少同等网络交付证据，不能断言它必定来自同一交错。

确定性复现：`tests/workflow-snapshots-real.test.mjs::[P9-WORKFLOW-SNAPSHOT]` 加载生产状态库和 HTTP/SSE 传输，连接真实 server、SQLite 与 pi，仅延迟已经收到的真实响应。旧后台列表在运行完成与新会话任务事件之后交付会把运行恢复为 `running`；审批后交付旧计划读取会返回 `awaiting_approval`；保存、审批、推进阶段和启动计划的迟到结果分别返回已过期的 `awaiting_approval`、`execute`、`verify`、`dispatched`。相同扩展回归对旧 store 为 0/7，修复后为 7/7，包含四个变更子用例。

修复：`src/core/snapshotReader.ts` 共用审批快照已有的事件版本与加载代次策略。跨事件的快照重新读取完整服务端状态，避免丢失前端从未见过的旧项；过期请求跟随最新读取的结果，成功和失败都不能覆盖新状态。工作流读取按会话各自归属，后台事件使相关在途读取失效；保存、审批、推进与启动各只写一次，完成后读取当前持久化计划再返回。当前失败保留已知状态并沿统一日志与现有错误区域报告；旧代错误不覆盖新操作反馈。并发读取和变更按实际未完成数量维护忙碌状态。公开错误字段保持一个，内部按资源保留当前失败，其他会话或计划读取成功不会清掉后台列表失败；变更完成后的新权威读取按自己的代次报告错误，不沿用旧变更的反馈资格。待审批状态库迁移到同一读取器，不引入功能模块间引用。

验证还覆盖：未知旧任务与新会话任务同时保留、真实工作流取消事件、重新读取失败、旧失败晚于新成功、旧成功晚于新失败、变更失败晚于新成功、当前变更失败可见，以及所有变更的返回值与其他会话保留。只读审查提出的“后台读取失败被并行计划成功掩盖”与“迟到变更的新权威读取失败无人显示”均经真实 HTTP 验证先 0/2 后通过，另一个三步窗口中，旧请求的成功或失败在较新读取完成、再收到取消事件之后到达，两种变体均先返回过期计划而失败；共用读取器跟随最新结果时复查提交版本，失效成功快照再读，当前失败不额外重试。最终快照组 12/12。原 `tests/creao-workflow-run-real.test.mjs::[CREAO-12]` 仅增加失败证据采集，未放宽断言、点击方式或等待上限；审批原浏览器和 HTTP 回归保留。五文件定向组合覆盖原工作流 UI、审批与快照回归，26/26 且无跳过；TypeScript 和 22 项严格门禁通过。诊断与 RED/GREEN 日志保存在隔离工作树 `bench/results/p9-workflow-snapshots/`。本项不将原全量、此前 S1 或其他一次性失败归因扩大为已经证实的结论；最终组合门禁由集成树单独执行。

<a id="sto-no-keychain-01"></a>

### STO-NO-KEYCHAIN-01：凭据只存本地 0600 文件，移除系统钥匙串

来源：用户 2026-12-05 明确要求“密钥不用保存在密钥串里面”。桌面、服务和 CLI 默认共用各数据目录 `.noexp_secret`，删除 keyring 依赖与运行时调用。旧系统条目不读取、不迁移、不删除；旧条目中的独有凭据需重新登录或录入。宫殿密钥继续使用原有独立 raw 文件。

旧文件后端的真实回归先暴露：默认入口仍选择 OS；独立并发实例争用固定临时文件；读取失败后仍保留可用缓存；另一进程持锁时旧后端仍完成写入；诊断在文件失效后仍向模型目录发送缓存凭据。新后端以稳定 `.lock` 文件序列化重读、分槽更新、0600 临时写入、sync_all、原子替换和目录同步。只以新读磁盘为基准，保留 generation/HLC 与撤销墓碑，拒绝版本溢出和不安全文件。读取/写入失败清空可用缓存，诊断用真实读取结果。默认文件、显式 file、测试 memory、无效/旧配置均有真实子进程验证；桌面隔离目录也先解析配置再开锁。

验证载体包括 `crates/store/tests/no_keychain.rs`、`secret_configuration.rs`、`ledger_secrets_props.rs`、真实子进程 `formal_trace_export.rs`、CE-04 集成测试、实际文件单元测试、诊断/UI 回归和 S1。形式模型改为单一持久文件与临时替换状态，保留旧协议名称兼容轨迹验证；不声称文件操作锁覆盖整个 OAuth 网络事务，正常外壳沿用数据目录 InstanceLock，刷新服务沿用进程内串行边界。静态门禁禁止生产 keyring 调用，既有沙箱规则和三个不可变契约不改。

RED/GREEN 原始日志与最终提交后验收报告保存于 `bench/results/no-keychain/`。原生 Kani/TLC、真实远端 SSH、其他操作系统等缺失环境按实际结果记录，不能以镜像或本机替代品冒称验收。

同项入口补齐：实际 `noexp status/--rpc` 在不支持的后端配置下虽已返回错误，仍先创建锁与日志目录。CLI 现在先验证后端再取得锁，真实二进制回归对 `keychain`、`os`、`invalid` 与非测试 `memory` 的两种入口共 8 种组合检查错误码、RPC Error 帧和目录未创建。RED/GREEN：`bench/results/no-keychain/cli-startup-{red,green}.log`。首次完整门禁的 Node 测试出现一次 Chromium 关闭超时，强制清理后观察进程余留为零；失败原始日志归档到 `first-run/`，未放宽关闭断言或超时，最终重跑结果单独记录。

<a id="test-sqlite-lock-01"></a>

### TEST-SQLITE-LOCK-01：真实界面故障注入等待短暂 SQLite 写锁

来源：本地凭据集成验收的完整 Node 测试中，`tests/tool-panes-real.test.mjs` 的 fanout 读取失败用例在 `ALTER TABLE` 注入故障之前直接报 `database is locked`。服务端始终运行，测试另开的 `DatabaseSync` 连接默认不等待其他连接写锁；该次失败未执行到预期的用户错误界面。

修复只给此故障注入连接配置 SQLite 原生 `busy_timeout=5000`，不更改生产连接、浏览器等待时限或 UI 断言。用例仍真实改表、读取失败、恢复表、点击重试并确认成功空状态。原始失败见 `bench/results/no-keychain/second-run/final-test.log`，原样界面流程修复后通过见 `bench/results/no-keychain/sqlite-fixture-green.log`。这是测试注入边界的忙锁处理，不宣称应用原先无法处理正常数据库写入。

<a id="p9-workflow-run-wait"></a>

### P9-WORKFLOW-RUN-WAIT：运行命令等待本会话审批响应并保留失败

来源：本地凭据集成验收的完整 Node 测试未观察到 `/workflow run` 的第二次执行。该次失败没有完整 DOM，不能确定唯一原因；随后保持真实按钮、Composer 输入与等待时限，延迟真实服务端第二次批准请求的成功响应，稳定证明后端已批准但前端 `mutating` 尚未结束时，运行命令被直接返回 null 丢弃。

运行入口现在等待本会话在途变更完成，成功后重读当前状态，但仍将命令发起时的计划修订号交给同一后端校验。等待期间改版并重新审批的计划不能被旧命令自动执行。其他会话不被该等待阻塞；待完成编辑真实返回 403 时，运行失败并显示该操作的错误，即使中间刷新使原错误代次过期也不静默丢失。同一审批期间重复命令只产生一次真实模型运行，第二条仍由后端修订/执行状态检查拒绝，不声称前端只发一次 HTTP。

真实回归使用实际 server、SQLite、pi 和 HTTP/SSE，仅延迟原响应或发送被真实服务端拒绝的 Origin；不替换被测实现。确定性 RED、20/20 GREEN（含等待期间改版后旧请求拒绝与显式新请求成功）、typecheck、22/22 strict 与前端构建证据见 `bench/results/no-keychain/workflow-evidence/`。验证载体为 `tests/creao-workflow-run-real.test.mjs` 与 `tests/workflow-snapshots-real.test.mjs` 的 `[P9-WORKFLOW-RUN-WAIT]`。不修改焦点实现、浏览器时限或不可变契约。

<a id="ssh-cancel-start-01"></a>

### SSH-CANCEL-START-01：远端登记前取消、真实组确认与可重试清理

来源：凭据集成的第四轮完整测试中，SSH 终端 Stop 返回后 `ps` 仍匹配两个命令 shell；进程观察器在门禁结束时记录到它们和一个 sleep，父子链属于该用例独立的本机 sshd。它们稍后自然结束，不算取消成功。原日志没有 PID 文件内容/发布时间，不能判定具体触发了登记缺失还是半写入窗口。

随后用真实 sshd ForceCommand 仅暂停命令会话，等实际取消会话入场后放行，证明取消后仍会迟发三个进程。其余实际回归覆盖未确认任务的重试归属、确认时仍存活的包装进程组、非法 PID、同批部分成功和回执超时。全部使用真实执行器、远端 shell 和本机进程；调度器最终执行真实系统命令，不替换被测逻辑。

远端先原子发布完整 PID，取消标记阻止登记前取消的命令迟发；空、负数、零和非数字 PID 不得冒充成功。停止确认仍等待实际进程组消失。停止与记录删除分成可重试的两个阶段，共享原有异步 3 秒/同步 4 秒预算；本地状态保留已知停止事实，删除回执丢失只重试元数据清理，不反转为“进程可能仍在运行”。自然返回与 Drop 不得提前删掉正在清理的登记。同 inode 硬链接终态和先删源的顺序防止已进入停止流程的旧请求在清理完成后重建记录；用户命令执行前恢复原 umask。

真实协议回归 14/14（新增 10 项与原释放 4 项）、相邻驱动组 26/26、核心管理 10/10、严格 22/22、格式与驱动零警告检查通过，独立只读复审无剩余阻断。一次空 filter 仅编译且未执行测试，单独保留，不计通过数。原 UI 与根全套验证在集成后执行，不用 worker 定向结果代替。

原失败与进程链见 `bench/results/no-keychain/fourth-run/`；确定性 RED/GREEN 和最终方案见 `bench/results/no-keychain/ssh-cancel-evidence/`。保证限于已验证的登记、确认、回执与晚发布窗口，不声称任意远端 helper 交付延迟都不留元数据；真实远端 Linux 未配置，不能以本机 sshd 替代该环境验收。原 UI 的退出/零进程断言与等待时限不放宽；README 删除无法普遍保证的“一秒内”承诺。

<a id="test-cdp-fetch-lifetime-01"></a>

### TEST-CDP-FETCH-LIFETIME-01：浏览器请求拦截先结束回调，再关闭协议域

来源：凭据集成第五轮 Node 全套 553/554，通知错误状态用例报告 `Fetch domain is not enabled`。原夹具丢弃继续/拒绝请求的 Promise，且关闭 Fetch 后才移除事件监听；真实 Chromium 重现关闭已发出后八个排队回调仍向失效协议域发命令。

共用 `interceptFetch` 先移除监听，再等待已接管回调结算，最后关闭 Fetch；所有回调与清理错误继续上报，重复关闭共用同一个结果。通知故障注入和工作流 `holdCommand` 复用该入口；不改变产品、Browser.stop、用例时限或界面失败断言。

真实本机 HTTP/CDP 回归先得到 2 FAIL/1 PASS，修复后 3/3；原通知和工具面板 16/16、严格门禁 22/22 通过。测试验证排队回调、已接管异步回调，以及实际无效 CDP 命令错误仍可观察；关闭后真实 HTTP 请求完成。早期第三条错误回归的观察时序问题另行保留，不充作被测实现 RED。证据在 `bench/results/no-keychain/chrome-fetch-evidence/`。首轮未重现的 Chromium 退出超时仍单独记录，不能由此次结果声称修复。

<a id="ssh-cancel-settle-01"></a>

### SSH-CANCEL-SETTLE-01：启动前与自然完成后的取消保留准确归属

来源：凭据集成第六轮 Node 557/557 后，Rust app 原有远端终端测试在最后 disconnect 返回 SSH-033。该轮 1,059 个已观察子进程及后续全工作树扫描均无余留；不能把停止未确认说成存在残进程。原测试隔离复现，确定性回归另证明入场前已取消仍派发 SSH，以及远端正常结束、退出回执尚未收到时取消会失去确认依据；不把原完整失败唯一归因于某个受控窗口。

驱动在登记、派生前检查取消；首次认证在用户任务登记前完成，复用固定探测及自有主连接身份，原 255/诊断交原 Ask 与批准重试流程。认证中取消与用户执行共用原总预算，成功认证后再次检查取消。真实用户命令退出 255 仍需 Stop 验证，不能当作未执行。

正常结束以原 PID inode 的 `.finished` 硬链接保存正面证据，取消仍等待实际进程组消失，不向可能复用的 PGID 发信号。完成记录须为同 inode 的普通、非符号链接文件；发布失败撤下可用于发信号的 PID，保持未确认。自然结果仅可把仍 Running 的任务转入 Clear，不能覆盖已有 Stopping；原退出码及 stdout/stderr 保留。Clear 失败保留重试责任并写日志，当次结果没有新增 UI 提示；后续断开仍失败才向用户报告。Stop/Clear 的原 3/4 秒预算不变。

真实协议 25/25（包含于驱动 37/37，不重复相加）、core SSH 10/10、原 app integration 88/88、strict 22/22、fmt 与驱动零警告检查通过；独立只读复审无剩余阻断。新增 11 项真实回归还覆盖完成记录目录/软链冲突、0/7/255 输出、Clear 失败重试、完成标记后的存活进程组，以及首次 connect/execute 拒绝后信任重试。原应用断言及预算未改；旧协议仅增加新文件的回收断言。

证据见 `bench/results/no-keychain/ssh-settle-evidence/report.md` 与原 `sixth-run/`。两个夹具观察/编译错误单独保留，不计产品 RED；任意迟到远端 helper 的未验证交错及 Linux/Windows 原生环境仍不扩张保证。根工作树完整门禁在整合后执行。

<a id="test-s1-suite-budget-01"></a>

### TEST-S1-SUITE-BUDGET-01：完整测试增长后保留 S1 验收范围并调整看门狗

来源：第七轮所有命令退出为 0，但基准真实必过结果仍为 50 PASS / 1 FAIL / 4 SKIP，唯一失败 S1 不得被命令退出码掩盖。外层完整测试实际 394.172 秒、Node 557/557、Rust 1,048 PASS / 0 FAIL / 4 ignored；S1 再跑相同完整套件时被原 300 秒看门狗以 SIGTERM 终止，testExitCode 为 null。此前文件为真实普通 0600 文件，测试后仍为 0600，系统条目数量 1→1；门禁观察 2,896 个子进程，结束及后续扫描均无余留。

S1 的挂起保护改为 600 秒，并将实际测试耗时、预算、退出信号及底层错误码写入原始结果。测试命令、官方/灰度范围、属性例数、S1 通过条件与全部性能评分阈值均不变。S1 仍须完整测试退出 0、前后实际 0600 文件及系统条目数不变；最终报告另核对 S1 与外层的 Node/Rust 完整测试数量一致。不存在固定时长、常量镜像或跳过测试来替代验证。

真实 RED 见 `bench/results/no-keychain/seventh-run/benchmark.json`、`s1-timeout.log` 和 `failure.json`。修复后通过与否以随后提交后的完整门禁和 S1 新运行记录为准，不从外层成功推定 S1 已成功。

<a id="app-qa-settings-draft-01"></a>

### APP-QA-SETTINGS-DRAFT-01：设置草稿在重载后丢失

来源：APP-QA-BENCH-01 Pillar B.4。真实生产页面中输入未保存规则，Esc 后选择继续编辑，再重新载入并打开设置，规则变成空字符串。RED 为 `bench/results/app-eval/baseline/settings-regression-red.log`。

在当前标签页保留经过白名单挑选的非凭据偏好，重载时只把编辑字段合回最新服务配置；保存或显式放弃后清除。API Key、账户状态不写入 localStorage/sessionStorage；尚未保存的凭据和桌面更新来源使用浏览器 beforeunload 保护。存储读取、格式或写入失败显示三语提示并记日志，不能静默宣称草稿已保留。默认模型也纳入脏草稿检测。

回归 `tests/settings-draft-reload-real.test.mjs` 实际执行输入、Esc、继续编辑、重载、恢复、未提前保存配置、凭据零浏览器落盘、取消重载和明确放弃。修复后与原三语设置/通知、账户和 i18n 套件共 15 项通过；GREEN 见 `bench/results/app-eval/settings-green.log`。

<a id="app-qa-delegate-protocol-01"></a>

### APP-QA-DELEGATE-PROTOCOL-01：委派基准正确处理独立验收请求

来源：APP-QA-BENCH-01 Pillar F。原 H3 把 verifier/rework 请求计为 worker，H4 给 verifier 返回普通文本且工具调用拼入 `ok` 前缀，真实严格解析拒绝该结论后按设计丢弃隔离修改。失败证据为 `bench/results/app-eval/baseline/delegation-protocol-red.log`；这不是产品提交丢失。

协议对端现在区分 worker 与 verifier，验收实际读取工作区内容并返回约定 JSON。保留两 worker 并发、逆序完成、结果调用序与父子权限一致断言，另要求两个 verifier 和真实完成状态。`tests/delegation-benchmark-real.test.mjs` 实际重跑 H3/H4；`tests/delegate-working-tree-real.test.mjs` 证明通过的未提交编辑合入父仓、未通过的编辑隔离删除，父仓原有脏文件不变且分支/工作树清理。GREEN 两项见 `bench/results/app-eval/delegation-protocol-green.log`。

<a id="app-qa-nav-stream-01"></a>

### APP-QA-NAV-STREAM-01：连续文档导航后事件流占满同源连接

来源：APP-QA-BENCH-01 三语双尺寸巡检。旧页面 SSE 在文档导航后继续占用连接，后续字体和命令挂起，集成页停在加载中。真实隔离 Chromium 的 10 次导航回归先在第六次附近超时；RED 为 `bench/results/app-eval/baseline/navigation-stream-red.log`。

HTTP 客户端在 pagehide 中止事件流及重试，pageshow 恢复订阅和已有游标。流退出始终 abort；订阅仍有效且页面恢复时重开，最后一个订阅移除时解除页面监听。未改变服务端协议、超时或字体断言。`tests/navigation-stream-real.test.mjs` 与真实重连/服务重启回归两项通过，见 `bench/results/app-eval/navigation-stream-green.log`。

<a id="app-qa-web-readiness-01"></a>

### APP-QA-WEB-READINESS-01：Web 就绪条请求桌面专有命令

来源：应用层巡检真实服务日志。浏览器每次加载都请求 `get_computer_status`，被现有 desktop_only 边界拒绝为 STO-404。新增真实浏览器网络回归在修改前失败，见 `bench/results/app-eval/baseline/web-readiness-red.log`。

就绪条仅在 Tauri 中请求桌面状态；Web 保持未就绪并使用原三语桌面客户端引导，仍执行真实共享诊断。不开放任何新 Web 电脑控制接口，不伪造可用性。真实回归及既有属性套件共七项通过，见 `bench/results/app-eval/web-readiness-green.log`。

<a id="app-qa-skills-route-01"></a>

### APP-QA-SKILLS-ROUTE-01：直接打开技能页被初始化关闭

来源：APP-QA-BENCH-01 窄屏巡检。/skills 在会话尚未初始化时绑定空 owner，被既有所有权保护关闭并改回 /。新增真实回归先失败，见 `bench/results/app-eval/baseline/skills-route-red.log`。

实体 URL 恢复等到真实会话 ready 后再绑定入口，保留技能只能应用到当前主/侧会话的所有权保护。直接访问、重载及原三语页面/通知回归通过，见 `bench/results/app-eval/skills-route-green.log`。不通过删除所有权断言修复导航。

<a id="app-qa-pty-input-01"></a>

### APP-QA-PTY-INPUT-01：PTY 已输出但首批键盘输入被丢弃

来源：APP-QA-BENCH-01 Pillar B.3。真实 PTY 已输出 READY，前端却在等 500ms 会话列表轮询，把 onData 输入静默丢弃；会话状态改变重建 xterm 还会移除当前焦点。协议正确的键盘 RED 见 `bench/results/app-eval/pty-keyboard-protocol.log`；诊断观察到实际 keydown 到达，而 accepting 为 false。早期缺少虚拟键码的夹具尝试不计产品 RED。

输入可用性改用实际执行记录，后台恢复会话继续使用会话列表；取消中拒绝输入，远端边界不变，真正写入仍由后端校验。xterm 生命周期只随语言/挂载变化，输入和尺寸回调读取当前会话；尺寸观察在下一帧执行，开始执行时同步真实终端尺寸。

`tests/terminal-keyboard-real.test.mjs` 驱动真实键盘，校验单次回显、stty 尺寸、用户审批保留、关面板后存活及 Stop 后 PID 消失；原单次输出回归一并通过。GREEN 为 `bench/results/app-eval/pty-input-green-3.log`。十轮 Stop/Kill 与全局异常检查继续纳入主套件。

<a id="app-qa-resize-01"></a>

### APP-QA-RESIZE-01：分栏缩放触发布局观察循环错误

来源：APP-QA-BENCH-01 十轮 PTY 缩放验收。捕获真正 window error 后发现每次 Composer 宽度变化都在 ResizeObserver 回调内修改被观察元素高度，引发 undelivered notifications。真实多行草稿与六次窗口缩放回归先失败，见 `bench/results/app-eval/baseline/resize-observer-red.log`。

将宽度变化后的高度适配推迟到下一帧，卸载/下一次调整时取消旧帧；不屏蔽 ResizeObserver 错误、不降低断言。共享验收同时监听 window error、unhandledrejection、CDP 异常、控制台 error 与静态资源失败。三项真实回归通过，见 `bench/results/app-eval/resize-and-pty-green.log`；十轮 PTY 完整通过，见 `bench/results/app-eval/terminal-ten-green.log`。


<a id="app-qa-review-index-01"></a>

### APP-QA-REVIEW-INDEX-01：只读审阅刷新改写 Git 索引缓存

来源：APP-QA-BENCH-01 多文件修改、逐块 Accept/Reject 后执行 undo/redo 的真实浏览器测试。工作区文件按检查点替换后，Review 的 `git diff` 刷新会更新用户索引中的 inode/时间缓存，虽不改变暂存内容，仍违反只读索引逐字节不变的约束。

新增独立驱动回归先失败：以相同内容替换真实文件 inode，再读取实际审阅 diff 并比较索引原始字节，见 `bench/results/app-eval/baseline/review-index-red.log`。Git 的 `--no-optional-locks` 单独不足以阻止 diff 自动刷新，已用四组真实命令比对确认。统一 Git 调用禁用 `diff.autoRefreshIndex`，只读 review_patch 同时保留无可选锁；不影响显式 Accept Hunk 的正常暂存、权限检查或历史 WAL。该配置仅控制 diff 的自动缓存更新，参见 [Git 官方说明](https://git-scm.com/docs/diff-config.html)。

驱动完整文件回归与真实浏览器多文件流程通过，见 `review-index-green.log` 和 `multifile-review-green.log`。浏览器分别验证 Accept/Reject 结果、另一文件不被误改、实际索引内容，以及审阅后 undo/redo 两次操作的索引字节不变。


<a id="app-qa-bench-01"></a>

### APP-QA-BENCH-01：应用层交互与可复跑能力对照

来源：用户 2026-12-05 的六维应用层验收计划。在已完成的本地 0600 凭据存储之上新增 `pnpm bench:app`，默认构建真实前端/服务并执行完整非 quick 基准，落盘 JSON、中文评分卡和截图。Codex/Cursor 仅作为能力维度参照，没有竞品同机测量就不生成相对性能分数。

实际覆盖生产浏览器流式渲染计数与 CDP 主线程轨迹、200 条约 100k token 历史、220 条对话搜索、双尺寸三语、键盘提及和 IME、十轮 PTY、非回环 LAN、多文件逐块审阅、历史 WAL、二十轮对话、OAuth/CLI 登录和配方文件往返。现有不可变红队、受控本机 SSH、队列/审批乱序及进程回收用例复用真实执行路径。窗口适配器补齐原生 EventTarget；CLI 复用 Cargo 锁内二进制快照，避免被另一轮测试构建替换。

新增验收先暴露并独立修复 APP-QA-SETTINGS-DRAFT-01、APP-QA-NAV-STREAM-01、APP-QA-WEB-READINESS-01、APP-QA-SKILLS-ROUTE-01、APP-QA-PTY-INPUT-01、APP-QA-RESIZE-01、APP-QA-REVIEW-INDEX-01；委派基准协议问题另见 APP-QA-DELEGATE-PROTOCOL-01。旧评分项保持原断言，未承接策略与真实缺口保留失败并逐项说明。

入口：`bench/app-eval/run.mjs`；文件往返：`tests/recipe-roundtrip-real.test.mjs`；CLI：`tests/cli-login-real.test.mjs`。最终结果以 `bench/results/app-eval/final-report.md` 和 `scorecard.json` 中的 SHA/范围/时间为准，外部账号、远端主机及原生证明工具缺失明确列为 UNTESTED。


<a id="app-qa-settings-compat-01"></a>

### APP-QA-SETTINGS-COMPAT-01：旧配置的默认设置被误判为编辑

来源：APP-QA-BENCH-01 首轮全量测试。设置草稿比较统一后遗漏既有默认值归一化，旧记录缺少推理强度或提交风格时，显式默认被误认为用户修改。既有 `r14b-routing-ui` 回归真实失败，见 `bench/results/app-eval/first-final-run/gate-test.log`。

在唯一 preferences 投影中恢复 defaultReasoningEffort 和 commitStyle 的既有缺省值语义，草稿比较与恢复共用；不放宽真实改动的脏态判断。扩充提交风格默认/实际编辑断言，连同浏览器重载草稿回归 3 项通过，见 `settings-compat-green.log`。


<a id="app-qa-harness-02"></a>

### APP-QA-HARNESS-02：并发浏览器回归与终端尺寸观测同步

来源：APP-QA-BENCH-01 首轮全量运行。PTY 验收在会话控件尚未挂载时抓到中间尺寸，后续真实 stty 已反映最新布局；另有两次 Chromium 五秒关闭失败，原始日志保留于 `first-final-run/gate-test.log`，未把强杀当作成功。

终端尺寸验收先确认实际会话控件挂载，再要求后端尺寸与 xterm 绘制行数一致，随后执行真实 stty 逐项比较。首批键盘测试仍在 READY 后立即投递，不增加任意睡眠。常规测试使用仓库已有的隔离 BrowserContext 池，避免每个新回归额外启动整套 Chrome；`pnpm bench:app` 本身没有池配置时仍使用新独立配置目录。

原五秒 watchdog、强杀失败断言、真实暂停/崩溃测试全部保持。定向并发回归 9/9 通过，见 `harness-load-green.log`；完整测试与 S1 仍须独立再验，不把定向复跑当作原关闭失败根因已经证实。


<a id="app-qa-resize-measure-01"></a>

### APP-QA-RESIZE-MEASURE-01：终端缩放读取先于浏览器布局完成

来源：APP-QA-BENCH-01 第二轮全量应用验收。CDP 窗口变更确认早于布局与 xterm 下一帧适配，旧验收把会话控件引起的尺寸变化误认作窗口缩放已经完成。诊断记录显示捕获 41×67，而随后真实网格、驱动与 stty 均为 31×56，见 `second-final-run/pty-resize-observation.json`。

将键盘回归扩展为十轮真实缩放，先失败于 `baseline/pty-resize-red.log`。尺寸观测等待实际动画帧完成，比较紧邻缩放前的会话尺寸，再要求网格与驱动一致；随后仍严格比较 stty 的两维结果。未延迟 READY 后首批键盘输入，没有删除断言或放宽阈值。十轮回归通过，见 `pty-resize-green.log`。


<a id="app-qa-pty-ready-01"></a>

### APP-QA-PTY-READY-01：审批前尺寸同步误报终端已经结束

来源：APP-QA-BENCH-01 真实 PTY 十轮验收中的界面诊断。发起执行即写入前端 running 历史，但真实进程仍在等待 AskGate 批准；启动/布局 effect 此时发送 resize_terminal，后端正确拒绝不存在的 PTY，界面却残留“终端已结束”提示。

新增真实浏览器审批回归，实际保持请求待批并确认没有会话，原实现发送尺寸命令导致失败，见 `baseline/pty-ready-red.log`。尺寸同步以实际 session 存在为条件，session 就绪时主动同步当前网格；不改后台权限、不隐藏服务错误、不延迟 READY 后键盘输入。审批后真实 shell 输出、尺寸同步与 Stop 回收，以及十轮键盘回归通过，见 `pty-ready-green.log`；默认应用验收纳入此用例。


<a id="app-qa-ssh-socket-01"></a>

### APP-QA-SSH-SOCKET-01：SSH 退出先移除 socket 时被误判为归属改变

来源：APP-QA-BENCH-01 CLI 全量回归中的双连接并发退出，见 `third-final-run/cli-rpc.log`。OpenSSH 可在退出进程前先 unlink 控制 socket；清理代码把 socket 不存在与被替换混为一谈，因此原有主连接身份仍有效时错误返回失败。

新增真实本机 sshd 回归：建立主连接及转发，移除自己的 socket，确认进程和转发仍存活，再调用实际 shutdown；旧实现失败于 `baseline/ssh-socket-red.log`。缺失 socket 时继续依赖已捕获的原生进程身份执行有界回收；出现不同 socket 仍拒绝，PID 身份校验没有放松。真实替换连接不误杀、暂停进程有界退出、新回归，以及 CLI 七项关闭测试通过，见 `ssh-socket-driver-green.log`、`ssh-socket-cli-green.log`。


<a id="app-qa-compaction-status-01"></a>

### APP-QA-COMPACTION-STATUS-01：自动压缩未接入却显示可开启

来源：APP-QA-BENCH-01 原生桌面设置实测与 G4/C7 分诊。当前 pi 回合明确关闭自动压缩，但设置仍允许编辑并呈现为开启，误导用户以为偏好正在生效。

新增三语真实浏览器回归先失败，见 `baseline/compaction-status-red.log`。设置明确说明此版本不可用、保存偏好不生效及 /compact 手动入口；原偏好只读保留，使用原生 disabled fieldset 禁止无效编辑，不启动尚未验证的自动策略。原偏好展示、默认值、覆盖与草稿比较断言全部保留，增加不可用状态断言；三语浏览器、组件及完整 i18n 回归 8 项通过，见 `compaction-status-green.log`。此修复只纠正界面真实性，G4/G5/C7 仍按实际能力保留失败。


<a id="app-qa-pty-order-01"></a>

### APP-QA-PTY-ORDER-01：并发终端 HTTP 写入打乱键盘字符

来源：APP-QA-BENCH-01 第四轮十次 PTY 启停。真实键入 size 后 shell 输出 ECHO:isze，见 `fourth-final-run/terminal-failure.json`，并非 stty 测量误差。xterm 的逐字符回调并发发出 HTTP 命令，后端按请求实际到达顺序写入，不能保证键盘顺序。

新增真实浏览器回归，仅通过 CDP 延迟首个 HTTP 写入；旧实现仍发送后续四次写入并失败，见 `baseline/pty-order-red.log`。每个 execId 使用确认链串行发送输入，成功完成即释放链；失败链保留拒绝状态，显示错误并阻止后续命令后缀，不重试可能已经投递的字节。Stop 保持独立，可中断等待中的输入。实际 shell 文件逐字节匹配、Stop 后失败不发送后续字节、十轮 PTY 及审批就绪共四项回归通过，见 `pty-order-green.log`。


<a id="app-qa-side-lock-01"></a>

### APP-QA-SIDE-LOCK-01：侧聊故障注入抢占真实 SQLite 写锁

来源：APP-QA-BENCH-01 第五轮完整测试，侧聊测试在实际 ALTER TABLE 故障注入前遇到 database is locked，见 `fifth-final-run/gate-test.log`。独立测试连接默认不等待服务后台写事务，导致失败发生在被测恢复流程之前。

沿用现有真实工具面板故障注入的 SQLite busy_timeout=5000，让注入连接等待写锁；不更改产品数据库或任何恢复断言，不重试测试用例。完整侧聊流程 23 项原断言通过，见 `side-lock-green.log`。


<a id="app-qa-pty-stop-01"></a>

### APP-QA-PTY-STOP-01：会话就绪时替换 Stop 吞掉鼠标点击

来源：APP-QA-BENCH-01 第五轮新终端回归，点击 Stop 后真实 PTY 未回收，见 `fifth-final-run/gate-test.log`。原界面在启动期间把 Stop 放在命令表单里，实际 session 轮询完成后销毁它并在头部新建按钮；鼠标按下与松开之间发生该更新时点击丢失。

新增真实浏览器回归暂停会话轮询请求，在 Stop 上按下鼠标，再释放轮询并松开鼠标。旧实现的控件身份断言失败，见 `baseline/pty-stop-red.log`。运行期间始终保留同一组头部控制，未就绪的后台保留和 Kill 禁用，Stop 根据实际状态取消待启动请求或停止现有进程；没有延迟或重试用户点击。控件保留、实际鼠标释放回收进程及其他终端回归共五项通过，见 `pty-stop-green.log`。


<a id="app-qa-settings-copy-01"></a>

### APP-QA-SETTINGS-COPY-01：设置运行端标签暴露内部通信和框架术语

来源：APP-QA-BENCH-01 第六轮截图人工复核。设置页英文显示 Local HTTP Shell，桌面显示 Tauri Native；中文也暴露实现术语。三语真实浏览器回归先在实际设置文本失败，见 `baseline/settings-copy-red.log` 与 `baseline/settings-runtime-before.png`。

保持真实运行端检测，将三语标签统一改为用户可理解的浏览器/桌面应用名称；不改变连接、权限或密钥存储行为。真实三语浏览器回归和完整 i18n 回归通过，见 `settings-copy-green.log`；双尺寸视觉矩阵增加这些已发现术语的阻断，并将新回归纳入默认应用套件。


<a id="final-pi-pin-01"></a>

### FINAL-PI-PIN-01：五个发布目标固定并校验 pi 二进制 SHA-256

来源：FINAL-INTEGRATION-01。缺少 binarySha256 时真实 Linux 打包先失败，见 pi-pin-red.log。五份上游归档与解压二进制重新校验通过，见 pi-pin-green.log；不将未固定的 Windows ARM64 纳入五目标发布。


<a id="final-windows-test-01"></a>

### FINAL-WINDOWS-TEST-01：Windows 测试编译只排除 Unix 可执行脚本夹具

来源：FINAL-INTEGRATION-01。Windows GNU 交叉编译先因 std::os::unix 与 set_mode 失败，加入 cfg(unix) 后在 -D warnings 下通过。平台无关解析测试仍编译。Job Object 只做进程清理，未实现 Windows pi 文件系统沙箱，仍拒绝启动。证据 windows-guard-red.log / windows-guard-green.log。


<a id="final-linux-resources-01"></a>

### FINAL-LINUX-RESOURCES-01：安装后的 Linux 与 AppImage 从资源目录定位 pi 及扩展

来源：FINAL-INTEGRATION-01。共享资源搜索保留可执行文件目录、macOS Resources 和源码回退，补充 executable/resources、APPDIR/usr/lib/noexp、/usr/lib/noexp。真实临时目录在旧搜索中先失败，修复后五种布局、缺失与优先级通过。证据 linux-resources-red.log / linux-resources-green.log。


<a id="final-package-target-01"></a>

### FINAL-PACKAGE-TARGET-01：异构 Mac 只生成 CLI/server 暂存包，原生安装包要求当前架构

来源：FINAL-INTEGRATION-01。按本轮五目标交付范围收紧 native 判断，ARM Mac 不再将 x64 视为本架构安装器。既有目标选择测试先失败后通过，归档、敏感文件、符号链接和清单篡改检查均通过。README 记录全部入口、依赖与 dist-release 边界。


<a id="sub2api-adapt-sync-02"></a>

### SUB2API-ADAPT-SYNC-02：推理选择器按网关元数据过滤，主聊天采用可执行的默认强度

来源：FINAL-INTEGRATION-01。协议和真实组件渲染先失败，修复后 efforts/levels 两种字段、低中高特高极高、空元数据、错误输入通过；真实 Chromium 三语聊天与设置只显示声明档位，真实 pi 请求实际发送 xhigh 默认强度。未知 ultra 记录警告并展示不支持，不承诺自动委派。共享契约只更新 sub2api/docs/noexp-client/contract.md。绑定经生成脚本更新，bigint 为 0。


<a id="sub2api-adapt-sync-01"></a>

### SUB2API-ADAPT-SYNC-01：合入 Worker B 的模型上下文、别名及公开网页目录同步回归

来源：FINAL-INTEGRATION-01。合入 69ede89e17e3e91266a1a09664e9c3b344c23862，目录提供的上下文优先，显式未知不猜测，图像模型不进入聊天入口。需公开快照的跨仓测试以本轮实际运行结果为准。


<a id="cross-platform-package-01"></a>

### CROSS-PLATFORM-PACKAGE-01：合入 Worker C 的五目标打包、递归安全审计及原生 CI

来源：FINAL-INTEGRATION-01。客户端 f7880a63a7a54bec039ab5475626e0cfcfccd215 与 sub2api CI 859deafff114015d41dced9567612da8133f9153 均以 no-ff 合入。发布版本保持 0.1.0，产物均忽略，原 Worker 报告属于历史记录；本轮最终 SHA、产物哈希与原生边界以 FINAL-INTEGRATION-01 报告为准。


<a id="final-integration-01"></a>

### FINAL-INTEGRATION-01：三路合入、下游文件树同步与最终五目标验收

来源：FINAL-INTEGRATION-01。按用户指定两棵隔离工作树执行，不触碰 main/生产工作树，不 push/tag，不改三个不可变契约文件。Worker A 已有 APP-QA-BENCH-01 及各修复映射；B/C 与集成新增编号补齐。sub2api 的 FINAL-TOPUP-FLOOR-01 由其 backend/internal/service/payment_minimum_test.go 验证，客户端不复制网关契约。最终验证矩阵、源码同步哈希、清理证明与未测项写入忽略目录 bench/results/final-integration/FINAL-INTEGRATION-01-report.md；本条记录流程，不预先宣称所有门禁通过。


<a id="final-sync-fixtures-01"></a>

### FINAL-SYNC-FIXTURES-01：模型元数据变更同步真实渲染输入与三语翻译快照

来源：FINAL-INTEGRATION-01。首轮完整测试发现旧 SSR 输入遗漏必需 models，翻译快照遗漏三个新增提示。只更新实际新增字段与九条翻译，不改变产品逻辑、历史译文或既有断言。RED 见 full-test-attempt1.log，GREEN 见 sync-fixtures-green.log。


<a id="final-side-idle-01"></a>

### FINAL-SIDE-IDLE-01：侧聊回传回归等待前一条队列与浏览器主聊状态收尾

来源：FINAL-INTEGRATION-01。首轮全量运行在断言取消文本必须通过普通 send_message 回传时失败，隔离诊断运行通过。该用例前一步主动排入消息，旧前置条件仅检查后台瞬时无运行，未等待排队消息消耗与浏览器终态。现在检查真实队列为空和主聊已显示 Send 控件，再执行原始逐字、单次发送、角色与技能断言；不加睡眠、不延长时限、不允许改走排队来满足断言。修复后完整侧聊 23 项通过。首次控件观测错误把空草稿禁用当作忙碌，已单独保留，不计产品失败。


<a id="ws-live-fix-01"></a>

### WS-LIVE-FIX-01：合入 WS 零进展断流恢复及脱敏关闭诊断

来源：PE10-INTEGRATION-01。按计划合入 58d46155，保留全部关闭码穷举、512 例属性测试和真实环回套接字回归。已有进展禁止重放；NET-015 通知接线随第三路合入。
### CODE-AUDIT-01-SHA：派生前重新读取 pi 二进制内容

来源：Track 2 安全审计。旧缓存以路径、inode、长度和 mtime 代替内容校验。原地改变一个字节后恢复 mtime，会继续接受旧摘要。删除该缓存及仅测试使用的 `cache_hit` 字段，每次验证读取当前文件字节。此修复不宣称消除了校验完成到操作系统执行之间的并发替换窗口。

回归：`crates/drivers/tests/audit_pi_integrity.rs` 的固定反例与 512 次 `proptest` 均先失败后通过。覆盖等长原地修改、恢复修改时间、重复校验与任意非零字节变化。现有 pi 驱动 3 项测试通过。红绿日志位于 `bench/results/audit-100/CODE-AUDIT-01-SHA-{red,green}.log`。

### CODE-AUDIT-01-CANCEL：取消失败保留真实运行状态

来源：Track 2 并发与真实性审计。`markUnconfirmedStop` 曾把失败或未确认的取消请求写成不可逆 cancelled，导致后续合法增量与完成事件被丢弃。现仅记录未确认标记，保留停止按钮和真实阶段，由服务端事件确定终态。

验证：生命周期固定回归、512 次 fast-check 与真实 Chromium/HTTP/pi 回归均先红后绿。浏览器通过修改请求 Origin 让真实服务端返回拒绝，确认错误可见、停止按钮保留、后续文本完整、真实完成后停止按钮消失。日志在 `bench/results/audit-100/CODE-AUDIT-01-CANCEL-*`。

### CODE-AUDIT-01-HISTORY：回滚入口复用工作区历史互斥

来源：Track 2 并发审计。整库检查点回滚、单文件恢复和逐块撤销原先只检查当前会话，活跃终端仍可被覆盖。三个入口现统一持有既有 begin_history_edit 守卫，覆盖同目录与父子目录、同会话与其他会话。

验证：三条固定回归及64次proptest在真实临时Git/PTY上先红后绿，终端结束后同一操作正常执行；p9_terminal_history全部11项通过。红绿日志保存在 `bench/results/audit-100/`。

### CODE-AUDIT-01-EVENT：并发事件按同一顺序入环和广播

来源：Track 2 并发审计。旧实现释放排序锁后广播，多发布者能将较大stream_id先投递，HTTP SSE会丢掉随后较小的事件。现将同步广播放入同一个临界区，不跨await，不新增队列或锁。

验证：16个真实线程的固定回归和128次proptest均先红后绿；两个广播通道逐项等于重放环顺序。红绿日志保存在 `bench/results/audit-100/`。

<a id="bench-100-01"></a>

### BENCH-100-01：Track 3 百场景独立评测入口

来源：`CODEX_100_SCENARIO_BENCH_PLAN.md` Track 3 架构及最终门禁。新增 `pnpm bench:100`，十个分组具名导出 S001..S100，支持 group/only/json/fail-fast，复用既有 bench/lib 与 app-eval 的实际服务、浏览器、命令和资源回收路径。每项保留独立证据、实测耗时、契约边界与环境缺失原因；报告不生成竞品成绩。

登记器回归先因入口缺失失败，随后验证漏号、重复编号、空选择、空证据和非法指标均拒绝。完整实跑及缺陷记录位于 `bench/results/bench-100/`；当前实现提交不提前宣称最终门禁通过。真实公网账户、原生桌面、专用 Ego/CUA 配置和非本机 OS 验收单列。

<a id="bench-100-chrome-01"></a>

### BENCH-100-CHROME-01：测试浏览器凭据存储未隔离导致临时 HOME 导航阻塞

来源：Track 3 首跑 S001/S002/S004/S005/S007 的真实失败。Chromium 原生采样定位到 `SecItemAdd`、`defaultKeychainUI` 等系统授权调用栈；发现后立即终止所属进程，不推断实际条目写入。独立启动器与池化启动器统一使用浏览器 basic 密码存储及测试钥匙串后端参数，不改 noexp 产品认证逻辑。新增真实环回 HTTP Cookie 往返及正常退出回归，首跑失败和修复后通过日志保存在 `bench/results/bench-100/bugs/BENCH-100-CHROME-01/`。

<a id="bench-100-chrome-port-01"></a>

### BENCH-100-CHROME-PORT-01：真实浏览器重启误连旧调试端口

来源：Track 3 浏览器隔离回归。复用同一独占临时配置重启浏览器，旧 DevToolsActivePort 在新进程发布前被读取，真实 WebSocket 连接失败。启动前仅删除该独占配置的旧端点，保持 Cookie 等配置。真实 HTTP 测试先复现失败，修复后重启回读同一个随机 Cookie 并正常退出。证据位于 `bench/results/bench-100/bugs/BENCH-100-CHROME-PORT-01/`。

### BENCH-100-MCP-01：匿名 HTTP MCP 探测误入 OAuth 存储

来源：Track 3 S068 的真实 pi 沙箱执行失败。受管插件清单没有 OAuth 配置能力，pi 却默认尝试创建 `mcp-auth.json` 并被沙箱拒绝。现在在生成的 HTTP 配置中明确提供空 Authorization 头，关闭 pi 的隐式 OAuth 路径，不扩大目录写权限。真实回归覆盖初始化、发现、加法计算及 401 拒绝，确认不创建 MCP OAuth 凭据文件。修复前后记录位于 `bench/results/bench-100/bugs/BENCH-100-MCP-01/`。

### BENCH-100-GIT-01：Git 提及丢失真实基准提交标识

来源：Track 3 S023，真实 Git 仓库的 dirty diff 附件缺少其 HEAD 来源。复用 `StructuredDiff.base_ref` 和 `notice` 生成附件上下文，保留实际最新提交标识与空仓库等说明。独立真实应用回归先验证缺失，再验证修复后的提交 SHA 与工作区新旧正文；不另建 Git 读取实现。

### BENCH-100-MODELS-01：目录错误地提供 TTS 和嵌入模型

来源：Track 3 S011 实际 HTTP 目录加入 TTS / embedding 后，七个文本模型断言失败。在唯一目录过滤器排除已知非聊天模型家族；真实 HTTP 回归覆盖 24 组版本化模型与聊天别名，及全非聊天目录的 NET-011 拒绝。

### BENCH-100-WS-01：pi 代理丢失 WS 回退用户提示

来源：Track 3 S014，WS 握手 405 后 SSE 正常完成，但前端没有收到 NET-015。代理沿既有 Rust sideband 发送 Notice，顺序器记录 trace 并发出非终态错误提示。独立真实 pi / HTTP / Chromium 回归同时核验正文完成、仅一次非终态提示及聊天 DOM 显示。三语提示明确正常继续且无需重发，保留原始诊断；新增真实解析器/翻译器回归。`crates/net/src/responses/**` 未改动。

### BENCH-100-02：补齐百场景真实组合与逐阶段证据

来源：Track 3 矩阵 S006、S029–S030、S060、S069、S084、S093、S099 及最终门禁。补充十个拒绝码、真实发送断连保留附件与重试、Composer 压缩与预算、SSH 转发重启、MCP 未知/断连/超时、角色插件 CRUD、500000/500001 文件条目扫描、同一服务内二十轮对话加十次 PTY。每阶段保留独立证据，worker 释放自己拥有的编译服务并验证进程退出。旧基准新增显式 `--skip-system-keychain`，只将 S1 记为未测，不伪造系统条目计数；其余断言与阈值保留。


<a id="code-audit-01-palace"></a>

### CODE-AUDIT-01-PALACE：宫殿密钥与集合名拒绝有歧义的 ID

来源：PE10-INTEGRATION-01。候选固定回归及 512 例属性测试均在修前失败。文件名和 Qdrant 集合共用 kernel 的原值校验，拒绝大小写、空白和路径分隔符碰撞，删除重复清洗器；不改写现有密钥文件。证据：bench/results/pe10-integration/palace-{red,store-red,green}.log。


<a id="code-audit-01-delegate"></a>

### CODE-AUDIT-01-DELEGATE：委派工作区隔离失败立即拒绝子回合

来源：PE10-INTEGRATION-01。真实临时 Git 的工作树父目录被普通文件阻挡时，旧实现吞掉 GIT-005 并进入原目录回合，最终暴露为 PI-006。现传播原错误并记录 run_id、conversation_id、code、transport、elapsed_ms 与脱敏原因。固定回归及 64 例随机目录回归先红后绿；未修改审计来源工作树。


<a id="code-audit-01-queue"></a>

### CODE-AUDIT-01-QUEUE：并发恢复队列只领取并登记首条消息

来源：PE10-INTEGRATION-01。固定 12 线程回归修前领取 12 条，修后只领取 FIFO 首条。领取和注册共用既有 lifecycle_gate，不增加锁或缓存；广播前释放锁。固定回归与 64 例真实线程属性测试通过。


<a id="pe10-search-01"></a>

### PE10-SEARCH-01：搜索命中集留在 SQLite，消除动态参数上限和 Rust 重复拷贝

来源：PE10-INTEGRATION-01。16400 命中回归先失败于 too many SQL variables，修复后通过。保留已有 prepare_cached 和列投影，用单个参数的物化命中集及已建工作区所有者索引回查；空命中从 hits 驱动避免全表扫描。原有 Unicode、工作区继承、短词、属性对照和基准四项通过；同机 2048 会话 p50 19.50ms→15.71ms，空结果 8.9µs→22.1µs，完整数据见报告。


<a id="pe10-redact-01"></a>

### PE10-REDACT-01：单趟扫描令牌并合并已知秘密的重叠区间

来源：PE10-INTEGRATION-01。先复现重叠秘密残留字节和替换标记被再次处理。复用 regex 已锁定的 aho-corasick 自动机，按终点保序合并区间，不缓存凭据或自动机，不增加传递依赖。kernel 三类令牌共用一趟扫描，未命中分支不复制正文，赋值规则独立保留以防语义退化。512 例重叠 Unicode 属性测试、kernel 全套和 52 项 Responses 回归通过；同机基准原始数据保留。


<a id="pe10-counters-01"></a>

### PE10-COUNTERS-01：续传用量以宽整数参考值验证饱和累加与超窗聚合

来源：PE10-INTEGRATION-01。真实 HTTP/SSE 协议对端运行生产 stream_turn，固定四轮极值与 512 组随机用量覆盖 u32 饱和、逐请求用量保留、早期 context_overflow 不被末轮覆盖；原实现通过，没有为测试修改计算逻辑。


<a id="pe10-utf8-01"></a>

### PE10-UTF8-01：流式 Unicode 分片与真实 PTY 分段写入保持原字节

来源：PE10-INTEGRATION-01。SSE 任意 Unicode/分片 512 例及固定分片测试、64 字符缓存键边界，真实 PTY 分次写入 64 例中文、emoji、组合与 ZWJ 字符；与已合入的 256B WS 诊断截断属性测试共同覆盖字符边界。


<a id="pe10-hunks-01"></a>

### PE10-HUNKS-01：真实 Git 多块补丁验证混合换行与行号漂移

来源：PE10-INTEGRATION-01。临时真实 Git 仓库执行局部暂存和撤销，固定边界与 64 组随机输入检查工作区和索引逐字节结果、CRLF/LF、末尾无换行、旧补丁拒绝后刷新补丁再应用；没有修改原本正确的补丁算法。


<a id="pe10-expiry-01"></a>

### PE10-EXPIRY-01：令牌到期边界和凭据 generation 合并增加随机参考验证

来源：PE10-INTEGRATION-01。保留 generation 穷举并增加 512 例随机合并；OAuth expires_in 的 0、1、86400、86401、u64 极值和 512 例随机边界；生产访问令牌读取提取传入 Instant 的私有判定，固定与 512 例属性验证等于到期时刻即失效。


<a id="pe10-order-01"></a>

### PE10-ORDER-01：全局搜索、审批快照和流事件在乱序回复下保持最新状态

来源：PE10-INTEGRATION-01。真实 HTTP 响应控制搜索与审批快照到达顺序，各 200 例 fast-check；512 例流事件重复和延迟序号验证生产 runStore。测试先确认请求进入服务端再安排下一批，避免测试自身取消尚未发出的请求造成死锁。


<a id="pe10-checklist-01"></a>

### PE10-CHECKLIST-01：角色与技能清单用线性集合去重并保留首次顺序

来源：PE10-INTEGRATION-01。移除两轮 Vec::contains 二次扫描，以借用字符串 HashSet 记录已见条目，不新增缓存、不复制文本；512 例随机输入与独立顺序参考实现对照，保留清单语义。


<a id="pe10-input-01"></a>

### PE10-INPUT-01：CLI 拒绝缺失参数与登录时被忽略的运行选项

来源：PE10-INTEGRATION-01。失败测试复现选项吞掉 --help、login 静默忽略运行参数；解析器在打开应用前拒绝并给出期望格式与下一步命令。RPC 行长度与 JSON 格式错误补充格式和修复指引。


<a id="pe10-log-01"></a>

### PE10-LOG-01：命令入口与运行失败补齐结构化排障上下文

来源：PE10-INTEGRATION-01。真实 AppContext、SQLite 与 JSON 日志的先失败后通过测试证明：HTTP/本机命令失败共用日志入口，记录 code、command、transport、可用会话/运行 ID、elapsed_ms 与脱敏原因；不序列化请求参数。运行失败补齐 PI 传输和定位字段，HTTP 参数错误给出形状及修复动作。


<a id="pe10-test-boundary-01"></a>

### PE10-TEST-BOUNDARY-01：测试模块归入 tests 目录以准确区分产品与测试边界

来源：PE10-INTEGRATION-01。新增独立单元测试原位于 src 下且含真实 Git 进程或基准输出，静态门禁按产品扫描后失败。移动至 tests 子目录并更新模块路径及台账引用；没有修改门禁、执行代码或任何断言。


<a id="pe10-pem-union-01"></a>

### PE10-PEM-UNION-01：令牌前缀与 PEM 私钥重叠时完整遮蔽私钥正文

来源：PE10-INTEGRATION-01。独立复核发现单趟扫描先消费 Bearer 后跳过 PEM 头，失败测试确认正文泄漏。扫描扩展相交令牌范围至整个 PEM 末尾；固定 Bearer/令牌前缀及 512 例随机正文验证完整遮蔽和周边文本保持。


<a id="pe10-log-values-01"></a>

### PE10-LOG-VALUES-01：参数错误日志拒绝任意原始值与未验证标识

来源：PE10-INTEGRATION-01。真实落盘失败测试证明 serde 类型错误及未知命令名可带入无前缀秘密。日志只保留注册表中的静态命令名、有效 UUID、输入错误的安全类别；详细参数错误仍返回原调用方。三个真实失败请求验证原始值不落盘且每个失败都有日志。


<a id="pe10-palace-input-01"></a>

### PE10-PALACE-INPUT-01：宫殿 ID 在写入元数据前统一校验且失败无残留

来源：PE10-INTEGRATION-01。真实 AppContext 保存测试复现无效 ID 被存入 SQLite 后才由密钥层拒绝。SqliteStore 写入前复用 kernel 校验器；带密钥和不带密钥的大小写、斜杠及空白 ID 都拒绝，列表与文件目录均无残留；空 ID 仍生成合法 UUID。


<a id="pe10-pty-evidence-01"></a>

### PE10-PTY-EVIDENCE-01：真实 PTY 大于读缓冲的 Unicode 输出逐字节往返

来源：PE10-INTEGRATION-01。补充 34816 字节真实 cat/PTY 输出，断言至少两次生产输出回调和流/最终内容完全一致；64 例随机分段写入仍保留。OS 决定实际 read 的拆分位置，分段写入不能证明每次都在指定字节切开，相关文案按实测边界收窄。


<a id="pe10-cross-test-01"></a>

### PE10-CROSS-TEST-01：跨平台测试辅助项遵循所属测试的编译条件

来源：PE10-INTEGRATION-01。Windows/Linux 的 -D warnings 交叉检查暴露 Unix/macOS 专用测试导入及辅助函数被无条件编译。按既有用例 cfg 标记导入与辅助项；超出文件预算的 macOS 沙箱协议探针提取为测试支持模块，保留所有用例和断言。五目标 drivers 测试编译以及本机工作区严格编译通过。


<a id="pe10-delegate-barrier-01"></a>

### PE10-DELEGATE-BARRIER-01：委派并发基准等待两个真实请求到达后再控制回复顺序

来源：PE10-INTEGRATION-01。H3 原先 B 的 150ms 回复可能早于另一个冷启动 worker 请求，造成真实并发误报。协议对端使用有界十秒双请求屏障，只有第二请求实际到达才开始 150/700ms 回复；串行执行仍超时失败。所有原有重叠、逆序完成、调用顺序和 verifier 断言保持；现有真实基准回归已通过。


<a id="pe10-ssh-refusal-01"></a>

### PE10-SSH-REFUSAL-01：SSH 主机密钥最终拒绝写回权威运行态且重载不丢失

来源：PE10-INTEGRATION-01。真实本机 sshd 轮换主机密钥并拒绝确认，新增 list/reload 断言复现后端仍返回最初 OpenSSH 错误。SshManager 在生命周期锁中仅替换同一初始失败，避免覆盖后续连接状态；前端测试等待最终 SSH-032 而非提前匹配中间 host key 文本。13 项真实 SSH 测试通过。


<a id="pe10-workflow-draft-01"></a>

### PE10-WORKFLOW-DRAFT-01：工作流迟到刷新保留未保存计划

来源：PE10-INTEGRATION-01。真实应用中延迟 get_workflow_state 响应会将用户新编辑覆盖成旧计划。先在 CDP 响应边界暂停真实 HTTP 刷新，编辑后放行，两条应用用例均稳定失败；草稿只在会话切换或未修改时采纳服务端快照，同会话已修改内容保留，审批与执行仍走原版本校验。修复后完整工作流测试 4/4 通过，typecheck 通过。


<a id="pe10-workflow-save-01"></a>

### PE10-WORKFLOW-SAVE-01：工作流保存期间撤回编辑仍保留用户输入

来源：PE10-INTEGRATION-01。独立复核发现提交 B 后、响应回读前改回旧值 A，会被与旧基线的相等比较误判为未编辑。真实应用暂扣 save_workflow_plan 成功响应后用实际输入恢复 A，两条流程稳定失败；表单记录实际编辑，直到新快照内容与草稿相同才清除。修复后完整流程 4/4 通过。同步纠正前条记录：原有版本校验属于审批/执行，保存原本不校验修订。


<a id="pe10-workflow-revision-01"></a>

### PE10-WORKFLOW-REVISION-01：计划保存原子校验修订并保留冲突草稿

来源：PE10-INTEGRATION-01。真实 SQLite 先复现陈旧覆盖及同一修订 8 个并发写入全部成功。唯一保存入口在 IMMEDIATE 事务内验证 updatedAt，空值只允许首次创建，并在同一事务内调整 Plan 权限；冲突返回 WFL-013，零计划或权限副作用。Verify 后续写回承接进入阶段的新修订，取消也遵守同一检查。前端保留草稿基线，遇到不同修订明确提示并阻止覆盖，用户可先复制草稿再明确载入最新版；自己的保存回读只有内容一致才推进基线，切换会话会使旧完成失效。真实双客户端界面、保存中编辑及已有乱序快照共 20/20 通过，8 线程首次和后续写入各仅一个赢家。p8_projection_contract 仅将首次创建输入修订置空，断言完整保留；三份用户指定不可变契约未改。


<a id="pe10-workflow-permission-01"></a>

### PE10-WORKFLOW-PERMISSION-01：审批状态与权限原子提交，旧审批不能提升新草稿权限

来源：PE10-INTEGRATION-01。真实 Git 仓库与独立 worktree 中，检测到 Execute 后立即提交新计划，稳定复现旧审批随后把只读 Plan 改回 Yolo。提取并复用原权限前置校验，所有异步工作区检查和检查点先完成，再在原修订 CAS 事务中一次提交审批状态与权限；新计划先保存则旧审批失败，审批先完成则后续新计划保留 Plan。原始失败为 Yolo/Plan 不符，修复后包含此用例的 3 项原子保存回归通过；不使用替身工作区，不放宽断言。


<a id="pe10-i18n-snapshot-01"></a>

### PE10-I18N-SNAPSHOT-01：补齐工作流冲突提示的三语批准快照

来源：PE10-INTEGRATION-01。全量测试发现新增 wf.draftConflict 和 wf.loadLatest 未登记到目录快照。仅新增两键的三种语言文本，保留原有键、顺序、翻译及全部相等断言；真实 createTranslator 对照测试恢复 3/3 通过。首轮全量失败记录保留，最终全量重新运行。


<a id="pe10-workflow-error-01"></a>

### PE10-WORKFLOW-ERROR-01：计划修订冲突统一显示三语恢复指引

来源：PE10-INTEGRATION-01。针对真实格式化入口补回归，先复现 WFL-013 在前端直接显示原始英文详情。将该错误码接入现有统一错误映射，复用已登记的三语草稿保留与载入最新计划文案，不新增翻译或独立报错入口。完整错误格式化测试通过，诊断仍保留错误码。


<a id="pe10-input-contract-01"></a>

### PE10-INPUT-CONTRACT-01：未知命令契约保留逐字断言并登记修复指引

来源：PE10-INTEGRATION-01。全量 Rust 测试发现两个契约仍期待旧版未知命令短文本。真实 HTTP 与桌面封装已按 PE10-INPUT-01 返回命令名、受支持示例和修复动作；两条旧逐字相等断言均先失败。仅扩充完整预期字符串，保留 NotFound 类型、STO-404、桌面专属命令隔离及双入口一致性断言，未改为子串或忽略错误。两项定向测试通过。


<a id="pe10-ssh-ready-01"></a>

### PE10-SSH-READY-01：SSH 取消回归等待两个真实命令启动并验证停止回执

来源：PE10-INTEGRATION-01。全量 Rust 测试先出现最终断连 SSH-033，单独重跑通过，原等待条件只确认任务登记而不能证明远端命令已开始。补充本机真实 sshd 中两个 shell PID 的执行屏障，保持两个命令文本相同；取消断言进一步要求收到远端停止回执，保留另一命令完成、重复 ID 拒绝与最终干净断连断言。四线程完整 app integration 88/88 通过。该变更修正测试前置条件，不将单次失败推断为已证实的产品缺陷。


<a id="pe10-ws-notice-contract-01"></a>

### PE10-WS-NOTICE-CONTRACT-01：WS 降级代理契约逐字验证合入后的统一通知

来源：PE10-INTEGRATION-01。完整 Rust 测试复现三路合入后的预期文本冲突：WS-LIVE-FIX-01 将通知扩展为适用于升级失败与零进展断流的通用正文，BENCH-100-WS-01 代理测试仍期待只提升级失败的旧正文。仅更新该完整预期字符串，保留 NET-015、通知顺序、事件数量、HTTP/WS 状态一致性、禁止重试及零秘密泄漏断言；真实套接字代理用例 5/5 通过。三份指定不可变契约未修改。


<a id="pe10-dependency-01"></a>

### PE10-DEPENDENCY-01：主机名复用现有系统库，移除 drivers 的 gethostname 直接依赖

来源：PE10-INTEGRATION-01。保持原有主机名清理与设备建议行为，Unix 复用 rustix uname，Windows 复用 windows-sys GetComputerNameExW；失败记录 ACC-041 与修复动作，不新增系统库依赖。真实 uname 对照、五目标 drivers 测试编译的 -D warnings，以及包含 official 和 gray 的完整 pnpm test 均通过后才提交。仅删除一条直接依赖边：gethostname 仍由 x11rb 间接使用；dunce 和 glob 因既有 Windows 路径安全与匹配语义保留，不声称包总数减少。


<a id="pe10-outbound-contract-01"></a>

### PE10-OUTBOUND-CONTRACT-01：出站安全基准逐字验证带修复指引的未知命令正文

来源：PE10-INTEGRATION-01。非 quick 全量基准先复现 D8a 必过项失败：已删除的 telemetry 命令仍被拒绝，真实 canary 零命中且正向网关控制成功，但旧完整错误预期未包含 PE10-INPUT-01 的修复指引。只扩充该逐字相等预期，保留 HTTP 404、STO-404、地址策略、零 canary 与正向一请求断言。原 D 组真实服务/套接字复跑全部通过。生产代码和正式测试入口均未修改；8 个旧评分项失败与 4ecdfc6f 非 quick 基线相同，继续如实保留。


<a id="purge-legacy-engine-01-a"></a>

### PURGE-LEGACY-ENGINE-01-A：清理旧上下文与提示编排接口

来源：PURGE-LEGACY-MERGE-01。合入 48cd2104。删除旧 FileTools、RunHistory 包装、恒定裁剪参数及无调用导出，保留压缩、摘要持久化、取消与祖先历史错误处理；生产净减 88 行，测试净减 36 行。切片已有真实路径回归；集成验证另见 PURGE-LEGACY-MERGE-01。


<a id="purge-legacy-engine-01-b"></a>

### PURGE-LEGACY-ENGINE-01-B：收拢在用工具目录并删除旧模式与冗余包装

来源：PURGE-LEGACY-MERGE-01。合入 bc6d2d32。删除旧工具 schema、调度包装和重复导出，保留七个在用桥接工具、权限目录、截图授权与取消边界；净减 420 行，其中生产 270 行、测试 150 行。真实角色保存与生产截图入口回归继续覆盖拒绝和授权路径。


<a id="purge-legacy-engine-01-c"></a>

### PURGE-LEGACY-ENGINE-01-C：删除前端退役编辑路径并要求形式模型的非空可达性见证

来源：PURGE-LEGACY-MERGE-01。合入 834c4b48。删除只读压缩设置中不可达的编辑分支与八个三语键，保留真实已存偏好与不可用说明。凭据模型改为 OAuthRefreshAndFile 并新增 CredentialFileCommit，四模型要求 35 条非空见证与 40 个必达动作；边界缩小和不安全提交的反向测试必须失败。原生 Kani/TLC 是否执行按本轮验证输出记录，不将 JS 镜像写成原生证明。


<a id="purge-legacy-merge-01"></a>

### PURGE-LEGACY-MERGE-01：三路旧引擎清理合入与同版验证交付

来源：PURGE-LEGACY-MERGE-01。基于 13b81593 依次合入 A/B/C，保留 PE10、WS 与百场景修复。唯一文本冲突在三语目录快照测试注释，保留两侧说明；完整键集合与译文相等断言不变。三个指定不可变契约逐字节复核，沿用 Chromium 隔离参数。全量验证、下游文件树同步、五目标重打包和临时工作树清理的结果记录在忽略目录 bench/results/purge-legacy-engine/PURGE-LEGACY-MERGE-01-report.md；此条不预先宣称门禁或人工验收通过。


<a id="purge-merge-send-01"></a>

### PURGE-MERGE-SEND-01：发送失败基准等待真实浏览器拦截就绪

来源：PURGE-LEGACY-MERGE-01。首轮百场景 S029 失败，额外十轮记录再次复现一次：Fetch.enable 返回后约 3 ms 发出的 send_message 未收到 requestPaused，后续请求才开始暂停，aborted=0 而真实消息已完成。基准改为导航前安装已有 interceptFetch，并等待真实 read_workspace_mention 请求通过拦截后才发送；沿用统一回调收尾。保留一次中断、草稿和附件逐字相等、一次真实重试及文件字节到达网关的全部断言，新增被中断请求零网关命中的断言；不加 sleep、不扩超时、不改产品实现。修复后直接调用同一真实 S029 场景连续 20/20 通过，完整门禁另行重跑。

<a id="ui-erg-02"></a>
### UI-ERG-02（计划 02 阶段 1）：`TopNav` 解析畸形网关地址不再抛 `Invalid URL` 崩溃

来源：UI 对标审计发现 `src/app/TopNav.tsx:85-87` 直接执行 `new URL(config.gatewayBaseUrl).host` 且无异常处理，而 `src/app/useCodeWorkspaceActions.ts:294-301` 另写了一套带 `try/catch` 的主机名解析。

修复：在 `src/ui/format.ts` 沉淀唯一纯函数 `formatGatewayHost(baseUrl)`，同时替换 `TopNav.tsx` 与 `useCodeWorkspaceActions.ts` 两处重复解析逻辑；非法地址安全回退为原始非空字符串（空值回退 `t("common.live")`）。

先失败：`tests/shell-ux.test.mjs` 新增畸形 `gatewayBaseUrl`（`"not-a-valid-url"`）渲染 `TopNav` 用例，修复前抛出 `TypeError [Error]: Invalid URL`，修复后 8/8 通过且 `pnpm typecheck` 通过。

<a id="ui-erg-03"></a>
### UI-ERG-03（计划 02 阶段 1）：`ReasoningEffortPill` 补齐点击外部收起、`Escape` 拦截、`dismissSignal` 与禁用态

来源：UI 审计发现 `src/features/chat/ReasoningEffortPill.tsx` 缺少外部点击监听、`Escape` 捕获拦截、`dismissSignal` 响应与 `!onChange` 禁用态，点开后无法点空白处或按 `Escape` 收起，与同排 `PermissionModePill` 行为不一致。

修复：`ReasoningEffortPill` 接入 `dismissSignal?: boolean`、`mousedown` 外部点击收起、带 `isImeComposing` 守卫的捕获阶段 `Escape` 关闭、移动端安全浮层定位及 `disabled={!onChange}`，并在 `Composer.tsx` 传入 `dismissSignal={dismissPopovers}`。

先失败：`tests/creao-composer-commands.test.mjs` 在真实 Chromium 中新增 `UI-ERG-03` 断言，修复前在 `disabled` 检查即失败（`false !== true`），修复后禁用态、`Escape` 不冒泡至窗口、点击外部收起全部通过。

<a id="ui-erg-04"></a>
### UI-ERG-04（计划 02 阶段 1）：流式期点击入队与立即注入统一经过 `submitDraft()` 守卫

来源：UI 审计发现 `src/features/chat/Composer.tsx:901-925` 在流式生成期间点击“加入队列”或“立即注入”直接触发 `onQueueSend`/`onInjectNow`，绕过了 `submitDraft()` 与 `/compact` 判断，导致 `/slide`、`/workflow`、`/compact` 被当作普通消息入队；同时“立即注入”仅发送文本却在纯附件草稿时出现。

修复：在 `Composer.tsx` 中提取统一 `submitPrimaryDraft` 与 `submitInjectDraft`，让回车键、入队按钮与立即注入按钮共享同一 `submitDraft()` 与 `/compact` 守卫，并仅在存在非空文本时展示“立即注入”按钮。

先失败：`tests/creao-composer-commands.test.mjs` 新增流式态 `<Harness name="streaming" streaming />` 真实 Chromium 回归，修复前点击入队执行 `/slide outline` 断言失败，修复后 `/slide`、`/compact` 与 `/workflow` 三条流式点击路径全部通过。

<a id="ui-erg-05"></a>
### UI-ERG-05（计划 02 阶段 1）：统一分屏自动收起、快捷键修饰键/IME 守卫与清理死 `AskBanner` 挂载

来源：UI 审计发现三处壳层隐患。(1) `shouldAutoCollapsePeerPane`（`<1240px` 自动收起侧栏）仅在 `handleToggleSplit` 内执行，从工作区条、`openTool`、首页卡片等路径打开右侧分屏会绕过自动收起导致中屏三栏挤压；(2) `useGlobalShortcuts.ts` 的 `⌘K`、`⌘B`、`⌘⇧O` 与 `toolForShortcut` 缺少 `!e.shiftKey`/`!e.altKey` 及 IME 组合守卫；(3) `App.tsx:778` 恒传 `pendingApprovals={[]}`，导致 `SplitWorkspace.tsx` 内部 `<AskBanner>` 为死挂载。

修复：(1) `useLayoutStore` 追踪 `viewportWidth` 并在 `setSplitOpen(true)` 内统一执行 `<1240px` 自动收起侧栏与窄屏清浮层，`useCodeWorkspaceActions.ts` 删除重复逻辑，首页 Browser 卡片统一走 `handleToggleSplit("browser")`；(2) `useGlobalShortcuts.ts` 接入 `isImeComposing(e)` 并为 `⌘K`/`⌘B`/`⌘⇧O` 及 `toolForShortcut` 补齐修饰键守卫，同时保留 `⌘\` 对欧式键盘 Option 组合的兼容；(3) 删除 `SplitWorkspace.tsx` 死 `AskBanner` 挂载与透传属性，`App.tsx` 与 `ChatWorkspace.tsx` 直接从 `@/features/ask/AskBanner` 导入。

先失败：`tests/layout-store-single-owner.test.mjs` 新增 `UI-ERG-05` 断言 `1180px` 下调用 `setSplitOpen(true)` 自动收起侧栏，修复前失败（`true !== false`）；修复后 `layout-store-single-owner` 与 `tests/tool-registry-real.test.mjs` 真实 Chromium 1180px 视口及 `Ctrl+Shift+K`/`Ctrl+Shift+B` 回归全部通过。

<a id="ui-erg-06"></a>
### UI-ERG-06（计划 02 阶段 2）：根治透明令牌、沉淀 `DiffView` 并合并右侧单一审查面板

来源：UI 审计与 Codex/Claude Code 对标发现右侧并存 `diff` 与 `review` 两个标签、3 套重复 Diff 渲染器、`subtle`/`hairline` 缺少 RGB 通道导致 25 处 `/opacity` 失效、`DiffFileBlock` 用 `<button>` 包裹代码行阻断拖选复制、批注堆在文件尾、无变更时 `CommitFooter` 常驻占屏以及 `SplitWorkspace` 最大化写死 `top-12`。

修复：(1) `src/index.css` 全部 4 套浅深预设补齐 `--bg-subtle-rgb`/`--bg-subtle-alpha` 与 `--border-hairline-rgb`/`--border-hairline-alpha` 并接入 `tailwind.config.ts` `<alpha-value>`，同时将 `.workspace-tool-tabs` 激活下划线统一为主强调色；(2) `src/features/workspace/diff.ts` 提升至 `src/core/diff.ts`（保留 C-quote 解码、512 KiB 保护、未跟踪文件与 Git blob `revision` 锚点并新增 `fromStructuredDiff`），新建共享 `src/ui/DiffView.tsx`（吸顶文件头、行号槽按钮、代码区自由拖选复制、三语状态徽章），迁移 `FanoutComparisonBar` 并删除 `classifyDiffLines`；(3) 从 `SplitPaneTab` 与 `TOOL_REGISTRY` 移除 `diff` 并把脏点迁至 `review`，删除 `WorkspaceDiffPanel.tsx` 与 `DiffFileBlock.tsx`；`ReviewPane` 保留 `working_tree` / `this_turn` / `conversation` 三档范围、展示分支与 worktree 上下文、文件头支持一键在 `Files` 中打开（经 `SplitWorkspace` 调用 `useFilesStore.getState().openFile`）、批注直接锚定到目标行下方、无变更时折叠 `CommitFooter`、用可折叠检查点与注入式 `hooksSlot: ReactNode` 替代二级子标签并统一由 `useReviewStore` 持有检查点状态；`SplitWorkspace` 动态测量最大化 `top` 偏移。

验证：新增 `tests/ui-erg-06-unified-review.test.mjs` 并同步更新 9 组回归与三语 i18n 快照；`pnpm check` 21/21、`pnpm typecheck` 与 11 组 Node/Chromium 套件 46/46 通过。

<a id="ui-erg-07"></a>
### UI-ERG-07（计划 02 阶段 3）：消除顶部重复工作区路径与欢迎页干扰，修全欢迎页会话边界守卫

来源：UI 审计发现非欢迎态本地会话上方 `EnvironmentSwitcher` 与 `WorkspaceBar` 重复显示路径、欢迎页仍常驻 `WorkspacePanelHeader`、右侧 Dock 底部重复出现 `openSideAction`、后台会话待审批 Ask 或 Workflow Plan 会误关空白新会话首页，且 `WorkspaceBar` 在 `conversationId === null` 时发起 `refreshStatus("")`。

修复：`WorkspaceEnvironment` 与 `WorkspaceBar`（`inline={!welcome}`）收紧为单行自适应条并保留 `FLAKY-FANOUT-01` 弹窗顺序；`showMainWelcome === true` 时隐藏 `WorkspacePanelHeader`（在 `<main>` 补 `aria-label` 并在 `.workspace-home-secondary` 保留轻量群聊与侧聊入口）；移除 `DualRegionContainer` 重复的 `openSideAction`；将 `pendingApprovals` 与 `activeWorkflow` 均收窄至当前 `activeConvId`；`WorkspaceBar` 在 `conversationId === null` 时跳过刷新。

验证：新增 `tests/ui-erg-07-chrome-welcome.test.mjs`（含真实 Chromium 空 ID 守卫与跨会话审批隔离）并同步更新受影响测试。

<a id="ui-erg-08"></a>
### UI-ERG-08（计划 02 阶段 3）：清理 `@ego lite` 重复入口、合并行内提示槽并瘦身 `Composer.tsx`

来源：UI 审计发现 `Composer.tsx` 达 968 行逼近 1,000 行上限、`@` 菜单重复提供底部已有开关的 `@ego lite`、条件提示胶囊分散且流式 3 按钮并排易在窄屏折行。

修复：保留 `@` 菜单中的技能项（对齐计划 01 阶段 9），移除重复的 `@ego lite`；合并 `commandNotice` 与 `skillInjectNotice` 为单一 `ComposerInlineNotice`；将流式队列与立即插话收拢进紧凑按钮组 `ComposerSubmitControls`（`ComposerActions.tsx`）并抽离横幅到 `ComposerBanners.tsx`，将 `Composer.tsx` 降至 756 行。

验证：扩展 `tests/creao-composer-commands.test.mjs` 与 `tests/creao-mcp-mentions-real.test.mjs`，15 组 Node/Chromium 套件 89/89 通过。

<a id="ui-erg-09"></a>
### UI-ERG-09（计划 02 阶段 4）：沉淀共享 `useCommandList` 无头 Hook 并升级 `⌘K` 为可搜索命令面板

来源：UI 审计发现占用 `⌘K` 的 `ModelCommandPalette` 无搜索、无键盘方向键导航、无滚动上限且缺 `ariaLabel`，而 `GlobalSearch` 已有一套独立的键盘列表状态机；同时 `Dialog` 的 `Escape` 处理缺少 CJK IME 组合守卫。

修复：新建 `src/ui/useCommandList.ts` 供 `GlobalSearch` 与 `ModelCommandPalette` 共享（含 `combobox`/`listbox`/`aria-activedescendant`、方向键、IME 守卫、滚动跟随、缩容夹紧与跳过禁用项）；为 `src/ui/primitives.tsx` 的 `useFocusTrap` 补齐 `isImeComposing` 守卫；`ModelCommandPalette` 增加自动聚焦过滤框、`max-h-[55dvh]` 滚动列表、`<Dialog ariaLabel>`、空过滤态、`InlineNotice` 报错以及由 `src/app/AppDrawers.tsx` 注入的 `quickActions`（严守 `features/` 零依赖 `app/` 与 ADR-013 目录校验）。

验证：新增 `tests/command-list.test.mjs`（含 150 轮随机不变量扫描）与 `tests/command-palette-real.test.mjs`（真实 Chromium `Ctrl+K`、切模型、跳转工具与中文 IME Enter/Escape 守卫），8 组套件 39/39 通过。

<a id="ui-erg-10"></a>
### UI-ERG-10（用户批准方案 A）：重设计 Composer 单行底部控制栏与环形 `UsageMeter`

来源：用户提供深色模式输入框实拍并要求重新设计，核心问题为底部控制栏被 145px 宽的 `Unknown` 用量框与常驻宽文字按钮挤成错位两行、两行括号教程 placeholder 过长以及深色表面层次发平；用户审阅概念对比稿后批准采用方案 A（Claude Code × CREAO 极简无分割单行）。

修复：(1) `UsageMeter.tsx` 在未收到真实网关用量时返回 `null` 不再占位显示 `Unknown`，收到真实用量后渲染 16px SVG 环形进度与真实压缩阈值刻度（点击仍弹出完整 5 项网关明细与进度条）并补齐 `isImeComposing` 守卫；(2) `Composer.tsx`、`ComposerActions.tsx`、`QuickSkillPicker.tsx`、`ReasoningEffortPill.tsx` 统一 `h-7` 单行布局：`+`/`@`、细分隔线、带下拉箭头的 `Collaborate`/`Default`、关闭态图标化的 `ego lite`（开启展开 `ego` 标签），右侧放环形用量、图标化 `Enhance`（流式期隐藏）与高对比圆形发送钮，将激活技能徽章与行内提示抽到独立上方条带杜绝折行，并补足深色顶部内高光与欢迎页向下展开 `+` 菜单的 `sm:bottom-auto sm:top-9` + `z-20` 定位；(3) 三语 `chat.placeholder` 收敛为单行 `"Ask noexp anything…"` / `"向 noexp 提问…"` / `"向 noexp 提問…"` 并同步快照。

验证：`pnpm check` 21/21、`pnpm build` 与 `usage-meter-threshold`、`i18n-catalog`、`r14b-routing-ui`、`creao-composer-commands`（含真实 Chromium 单行坐标断言）、`ui-audit-fixes`、`layout-swap-m17`（31/31）以及 `creao-composer-files-real`、`creao-home-real`（3/3）全通过，并完成深浅 Paper 主题真实截图目测核验。


<a id="main-merge-01"></a>
### MAIN-MERGE-01：主分支与集成分支无损合并、全量验证及下游同步

来源：用户 2026-12-06 指定 `7d1d9bb7` 与 `5e41d570` 正常三方合并。保留 UI-ERG-02..10、BASE_EXEC 23 项静态门禁和 Condition B 精简结构，同时保留 Safe pi、文件凭据、WS 降级、PE10、形式化见证、百场景及全部不可变契约。原有 pi 门禁顺延为第 24 项；旧钥匙串正向允许条款改为零调用的更严格规则。

冲突先失败证据与逐文件决议保存在 `bench/results/main-merge/`。UI 共用 DiffView 并接回逐块审阅、钩子审批；工作区状态仍由单一 store 拥有；三语按键迁移。保留指定台账与变更记录，README 保持 Phase 4 快速入口结构。历史迁移编号表随已退役迁移体系删除，现有 SchemaFingerprint/基线数据库测试继续守护新存储契约。

真实回归暴露并修复合并接缝：默认 working_tree 范围接通逐块接受/拒绝；恢复文件引用读取取消；环境菜单层级高于 Composer；命令面板保留实体页入口；失败读取不再显示空差异成功态。旧检查点、折叠侧栏与欢迎页测试改走实际新控件，原有成功/失败/取消断言保留。

本条不预先宣称门禁或人工验收通过。最终提交、全量日志、哈希校验、两仓快进、WIP 保护及五目标产物见 `bench/results/main-merge/MAIN-MERGE-01-report.md`。
