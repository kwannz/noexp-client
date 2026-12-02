# 问题台账

## 本轮追踪索引

本轮按现行范围登记 16 个需求编号（ACCT-01、GC-01、GC-02 为 2026-12-02 新增），覆盖用户附件 A–E、关联侧聊和最终交付。下表把已有问题编号对应到需求，以便找到复现与修补记录。每个需求的开发余项、验收余项和实证仅在同一张交付表维护。[当前范围](repair-plan.md#current-scope) · [实现契约](repair-plan.md#current-contract) · [验收口径](integration-progress.md#current-acceptance) · [当前交付状态](integration-progress.md#current-status)

| 需求 | 对应的本轮问题或工作项 |
| --- | --- |
| GW-01 | P1-7、UI-Run-Usage，覆盖 Terra Responses 两种传输、工具续接、推理档位与用量收尾 |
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
| ACCT-01 | ACCT-PLAN-01、ACCT-LIVE-01，NOEXP 账户登录、设备 Key、内测额度、余额与充值 |
| GATE-01 | 完整静态检查、完整测试、非 quick strict 基准、双端真机与本地整合 |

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
| D-16 | **已修。** 内置技能改了文案，老用户的数据库永远不更新（`v004` 迁移引入 `builtin_version`/`is_custom`，启动自动升级未修改内置技能） | 存储的种子数据 | 实测 | 3 |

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

### FLAKY-SIDE-01（SIDE-01）：侧聊回传排队用例在全量负载下偶发失败

FLAKY-FANOUT-01 验证时，全量 Node 三次中一次（316/318）失败于 `tests/side-chat-real.test.mjs` 的 "an explicit side return enters its parent's queue before the original send acknowledgement arrives"，单独运行 20/20 通过。待查是否为测试等待条件依赖时序，或回传排队与发送确认之间存在产品竞态；修复前不计为回归，不放宽超时。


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

### FLAKY-SIDE-02（SIDE-01）："a later artifact from the same side keeps its explicitly selected version" 偶发失败（仅登记）

FLAKY-SIDE-01 验证时，`tests/side-chat-real.test.mjs` 单独连跑 15 次中一次为 17/20，失败的是同文件用例 "a later artifact from the same side keeps its explicitly selected version"：同一侧聊先后产出的产物中，用户显式选中的版本应在后续产物到来后保持不变，断言时预览在 15 秒内没有显示 "Side two"。与 FLAKY-SIDE-01 修复的排队用例无关，单独重跑通过，全量 `node --test tests` 两次均 320/320。待查是测试等待条件依赖时序（预览渲染与产物到达的先后），还是产品在后续产物到达时覆盖了显式选择；查清前不计为回归，不放宽超时。本条只登记，未修改。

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

### CTX-DESIGN-01：上下文管理调研与设计提案（D10，待批准）

用户决定 D10 第二部分要求参照 pi agent 或 opencode 解决上下文管理。本项只做调研和设计，未改产品代码；提案写在 [ADR-018](integration-progress.md#adr-018)，状态为待用户批准。读代码确认的问题：一次运行内部的工具循环从不检查上下文用量；二级“工具输出裁剪”在真实会话中永远不会生效（工具结果不保存为消息节点，下一回合也看不到）；`rolling_summary` 没有写入方；有效上下文计算有三份重复；校准系数拿整次运行累加的 `prompt_tokens` 对比单次请求的估算，工具调用多的运行会把系数推高；易变块插在历史之前，破坏前缀缓存；基准 G1/G3/F5 因为 1,050,000 的窗口下填充只占约 10%，从未触发压缩而一直跳过。提案的分阶段编号为 CTX-DEAD-01、CTX-DUP-01、CTX-ACCT-01、CTX-TRIG-01、CTX-OVF-01、CTX-ITEMS-01、CTX-PRUNE-01、CTX-SUM-01、CTX-CACHE-01、CTX-UX-01、CTX-BENCH-01，批准后再登记。纯文档，没有行为变化，不需要失败测试；真机验收不适用。

### FLAKY-SIDE-03（SIDE-01）：草稿超过保活上限的刷新用例偶发失败

`tests/side-draft-reload-real.test.mjs` 的 "[SIDE-01] a draft longer than the keepalive limit is not lost silently on reload" 在 `92b2a2da` 全量运行中失败，单独运行 5 次 1 次失败。待查等待条件或产品竞态；修复前不计为回归，不放宽超时。

### BENCH-J1-01（GATE-01）：J1 插件场景因基准脚本 `ps` 输出缓冲不足中止

`7c05ca2d` 的严格基准中 J1（Demo MCP plugin）报 `spawnSync ps ENOBUFS` 未观测。原因在基准脚本调用 `ps` 时未设足够的 `maxBuffer`（机器进程多时输出超限），不是产品缺陷。修复：基准脚本改为只查询需要的进程或提高缓冲上限，并让该错误显示为脚本错误而非"未观测"。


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

测试：`tests/creao-composer-commands.test.mjs` 三条 `[CREAO-03]`。真实构建的 `skillHelpers` 断言行首 `/` 的位置与只删除该词、路径/网址/行内斜杠/邮箱不触发、`@` 照旧，按 ID、标签、标题、系统提示与翻译名匹配，`filterSkills` 按 ID 找到技能；真实构建的 `composerCommands` 断言行首命令（含缩进、大小写）被找到并得到剩余草稿，`/workflow/notes`、行内 `/slide`、`/slides` 不算命令，缺少界面的命令能找到但不能运行。隔离的无头 Chromium 加载真实 `Composer` 与真实样式表，用真实按键与文字输入：`/` 列出两条命令与全部技能；按标签找到技能，回车后只删掉输入的词并应用技能；按 ID 找到并用 Tab 选择；`/sli` 回车打开幻灯片、草稿保留前一行、未发送；`/workflow 文字` 点发送打开工作流、草稿留下文字；无匹配时显示空状态、回车不发送，Esc 后回车发送原文；`/tmp/project` 不弹菜单、回车发送；没有这两个界面的输入框只列技能，输入 `/slide` 回车不发送并显示不可用说明；`@Release` 回车照旧插入 `@local-123 `。改动前前两条与 Chromium 条失败（函数不存在、菜单不出现）。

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

来源分支的做法按今天的结构重做，不照搬：来源在 `kernel::events::Command` 加变体、在 kernel `types.rs` 加三个类型和上限常量、在 kernel `Store` 端口加两个没有默认实现的方法、在桌面壳加两个 Tauri 命令，迁移编号 v012（今天 v012 已是 `schedule_timeout`），版本由 SQLite 视图加三个触发器写入。今天改为：命令注册表的 schedule 领域新增 `list_schedule_versions`、`restore_schedule_version`，两个壳都经同一个 `invoke_command`；类型 `ScheduleDefinition`、`ScheduleVersion`、`ScheduleVersionHistory` 放在 store crate（与 `ScheduleRunRecord` 一样，app 直接用 store），kernel 不改；版本在 `save_schedule_job` 的同一事务里由 Rust 写入，不用触发器，比较的是规范序列化后的定义，所以 `finish_schedule_job` 把触发方式改写成规范文本、开关任务、运行完成都不会产生新版本。来源的定义缺少 `timeoutSecs`，今天与 CREAO-10 任务文件的字段一致（名称、指令、技能、角色、模型、时限、触发方式、标签）。迁移按预留表用 v049（v044–v047 预留给 P1，v048 预留给 SEED-SKILLS-DEL-01），已登记。来源用「禁用的编辑器表单」预览版本；今天另起只读面板，避免把 866 行的 `SchedulesDrawer.tsx` 推过 1000 行，也避免预览时误改字段。

没有移植：fbd18c9f 把 kernel 的导入改成通配并给错误元数据加 `Default`，原因是来源当时 kernel 合计 1,533 行超过合计上限；今天的规则是每个文件不超过 1,500 行（ADR-012），本项也不改 kernel，这一重构已无意义。来源同一提交还把 `save_schedule_job` 的写入改为不再覆盖运行计数与上次运行时间；那是另一个问题（编辑器带着旧的运行计数保存），不在本项范围内，没有改。没有移植 U-20 的任何内容。

改动：
- store：新文件 `schedule_versions.rs`。每个任务保留最近 20 个版本（`VERSION_LIMIT`）；`record_version` 写下一个版本并删掉超出上限的旧版本；`list_schedule_versions` 新到旧返回，读不出的版本报 `STO-001` 并写明是第几个版本，没有历史（任务不存在或已删除）报 `STO-404`；`restore_schedule_version` 在一个 IMMEDIATE 事务里：最新版本号不等于调用方看到的报 `SCH-013`，选中的已是当前版本报 `SCH-014`，版本已不保留报 `STO-404`，版本的模型不在已同步目录里报 `MDL-001`/`MDL-002`；否则只改定义字段，启停开关、关联对话、运行计数与上次运行不动；任务开着且触发方式变了，下次运行由调用方按恢复后的触发方式计算，任务关着则没有下次运行；恢复总是写成一个新版本。`schedules.rs`：`save_schedule_job` 改为事务内写入、读回并记录版本；`get_schedule_job` 与恢复共用 `read_schedule_job`；`decode_stored_trigger` 给迁移复用。
- 迁移 `v049_schedule_versions`：建表 `schedule_versions`（随任务级联删除），已有的每个任务以升级时的配置记为版本 1，保存时间取它自己的 `updated_at`。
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
