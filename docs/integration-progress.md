# 全量交付进度

<a id="current-status"></a>
## 当前交付与验收状态

2026-12-02，本表按 13 个需求编号记录用户附件 A–E、关联侧聊与最终门禁在隔离工作树里的交付证据。产品范围、实现契约和通过条件分别由三份文档维护。历史台账与工作日志保留下方各批次当时的判断。[当前范围](repair-plan.md#current-scope) · [当前实现契约](execution-manual.md#current-contract) · [当前验收口径](benchmark.md#current-acceptance)

| 需求 | 状态 | 当前证据与范围 | 待开发或修复 | 待验收 |
| --- | --- | --- | --- | --- |
| DOC-01 文档一致性 | 已验证（已提交检查点） | 十份文档与 README 已统一 13 个需求和权威职责；保留历史并标明替代。独立复审发现的 LAN 边界、凭据来源、排期、Windows 文件权限与侧聊摘要缺口已修订。初批 250 个链接与凭据检查通过；后续 293 个链接/锚点、围栏和冲突检查通过。[初批记录](../bench/results/integration-2026-12-02/docs-unification.json) · [后续核对](../bench/results/integration-2026-12-02/docs-current-links.json) | 文档已随 4f1aa89 / 36cac4b 合入 main；后续批次持续同步事实与验收。 | 仅文档一致性已验证，不代表产品验收完成。 |
| GW-01 模型网关 | 已实现待验证 | 产品仅接入 `https://ai.noexp.net/v1` 的 `gpt-6.1-terra`。真实 WebSocket 回复、五档推理、工具读取本地文件后继续回答均已操作。原生桌面通过 HTTP Responses 收到回复并恢复发送按钮，另有界面停止生成的操作记录。网关未报的费用保持未知。[五档响应记录](../bench/results/integration-2026-12-02/live-noexp-efforts.json) | 处置完整严格基准中与现行网关契约有关的旧场景及行为差异。 | 补真实图片输入、失败与降级路径，以及两端逐项四态。使用回环协议对端的自动化单独计。 |
| WS-01 本地工作区与终端 | 开发中 | v024 创建预留归属、v025 放弃后回执清理已落地，真实 HTTP/SQLite/文件系统/Git 与进程重启 19/19 通过。覆盖外部空/非空占用拒绝、共享目录、重绑、最后 owner 删除、清理事务中断、临时移走父目录及 macOS ACL 拒绝重命名。自有回执可重试清理，最终目录和用户文件保留。[19 项目录回归](../bench/results/integration-2026-12-02/noexp-workspace-cleanup-green.log) · [终端回归](../tests/terminal-real.test.mjs) | 完成本地审查、提交与回滚流程。 | 最终桌面/Web 文件、审查、提交、回滚四态仍待验。自动化中断是实际终止进程，不声称覆盖断电；权限拒绝实测为 macOS。 |
| SSH-01 远端环境 | 开发中 | 临时本机 OpenSSH 服务覆盖连接、转发及本地客户端取消，取消保留“远端可能仍在运行”。[本机 SSH 运行记录](../bench/results/integration-2026-12-02/noexp-folder-ssh-real.log) | 补齐统一环境入口中的远端目录、文件、转发与重连流程。 | 本轮缺 `NOEXP_ACCEPT_SSH_HOST`。真实远端 Linux SSH 的连接、文件、转发和清理记为未测。 |
| M7-01 电脑操作 | 开发中 | Tauri 装配原生驱动。HTTP 拒绝原生电脑命令已有真实服务回归。独立桌面配置已实际启动应用并收到模型回复。敏感目标策略及窗口发现有定向程序回归。[HTTP 边界回归](../bench/results/integration-2026-12-02/m7-http-after.log) | 收口逐应用授权、规划模式屏幕边界、屏幕数据生命周期和系统停止。移除常规自动化中枚举用户窗口/Dock 的探针，缺驱动不能直接返回算通过。 | 用真实桌面核对逐应用授权、敏感目标拒绝、屏幕隔离、全局停止时限及四态。 |
| M9-01 远程控制 | 未开始 | WIP 提供 kernel 类型和部分存储测试草稿。集成服务器实际登录后请求远程控制配置返回 HTTP 404。 [真实 HTTP 失败回归](../bench/results/integration-2026-12-02/m9-remote-control-red.log) | 实现六位配对码、限时锁定、设备凭据和撤销、Host 限制、命令与审批来源。 | 使用受控通道验证配对成功、过期/第五次错误锁定、撤销后活动流关闭、远端受限命令和窄屏。 |
| M10-01 团队协作 | 未开始 | 只读审查发现独立 WIP 中的 kernel 类型、事件和端口草稿。集成树缺少对应产品入口与存储实现。 | 沿 M9 身份实现项目成员、权限、成员工作树、待审记忆、用量、看板与可见事件补发。 | 用两个实际成员验证权限、隔离工作树、持久用量及断线期间的事件可见性。 |
| SIDE-01 关联侧面聊天 | 开发完成部分，继续补齐 | 统一 ForkConversation / ChatWorkspace / chat store / run store / ModelClient。根预览扩展回归 20/20，真实 iframe 正文覆盖跨主聊返回、同 owner 后续产物不抢手选版本、关闭重开、分支替换与删除清理。侧聊引用与工具并排复用现有目录。[20 项回归](../bench/results/integration-2026-12-02/noexp-approved-side20-root.log) | 未发送正文按对话存入 SQLite（v027）；页面隐藏或卸载时以 keepalive 立即保存主侧草稿，真实 Chromium 在输入后 100 ms 内整页刷新的回归通过。草稿只含正文。运行内仍是单条聚合回复。 | 真实 NOEXP Web 已回复且侧关系/回复刷新可恢复；草稿刷新失败已留档。最终同版桌面/Web/LAN 四态、重启与数据保留待验。[部分实测](../bench/results/integration-2026-12-02/approved-root-web-partial.json) |
| UX-01 交互与会话 | 开发完成部分，继续补齐 | 批准的首页、单一右工具区上工具/下侧聊、390px 主任务/工具/侧聊三视图、文件选区引用、空态和新预览提示均已接入。根 side/files 17/17，预览扩展 20/20；check 与生产构建通过。[布局/文件](../bench/results/integration-2026-12-02/noexp-approved-files-side-root.log) · [设计批准](architecture-governance.md#adr-010) | 浏览器 stderr 回执的 502 已修，根真实公开网页 200/实际 DOM、私网 BRW-021 及双草稿保持通过。[浏览器记录](../bench/results/integration-2026-12-02/browser-framed-integration.json)。草稿持久化及未完成功能与底层并行。 | 真实 Web 390/1440 无横向溢出，文件引用、真实 pwd 与 NOEXP 侧聊已操作；最终桌面与 Web 四态/三语/主题等待功能汇合后的固定快照。 |
| SIDE-01 关联侧面聊天 | 开发完成部分，继续补齐 | 统一 ForkConversation / ChatWorkspace / chat store / run store / ModelClient。根预览扩展回归 20/20，真实 iframe 正文覆盖跨主聊返回、同 owner 后续产物不抢手选版本、关闭重开、分支替换与删除清理。侧聊引用与工具并排复用现有目录。[20 项回归](../bench/results/integration-2026-12-02/noexp-approved-side20-root.log) | 未发送正文目前只在内存，真实整页刷新丢失主侧草稿；沿原聊天存储补齐持久化。运行内仍是单条聚合回复。 | 真实 NOEXP Web 已回复且侧关系/回复刷新可恢复；草稿刷新失败已留档。最终同版桌面/Web/LAN 四态、重启与数据保留待验。[部分实测](../bench/results/integration-2026-12-02/approved-root-web-partial.json) |
| UX-01 交互与会话 | 开发完成部分，继续补齐 | 批准的首页、单一右工具区上工具/下侧聊、390px 主任务/工具/侧聊三视图、文件选区引用、空态和新预览提示均已接入。根 side/files 17/17，预览扩展 20/20；check 与生产构建通过。[布局/文件](../bench/results/integration-2026-12-02/noexp-approved-files-side-root.log) · [设计批准](architecture-governance.md#adr-010) | 浏览器 stderr 回执的 502 已修，根真实公开网页 200/实际 DOM、私网 BRW-021 及双草稿保持通过。[浏览器记录](../bench/results/integration-2026-12-02/browser-framed-integration.json)。草稿持久化及未完成功能与底层并行。本轮补齐：未绑定任务在改动审查、终端和文件中只显示绑定提示，不再混入其他任务的失败；关闭工作区、停止终端命令、关闭 SSH 抽屉与并行对比窗口后键盘焦点回到打开它的控件；390px 下文件、终端、改动审查、浏览器与 SSH 抽屉无横向溢出；并行对比可在运行中离开，显示运行、代理失败、读取失败与重试、丢弃结果和空态；浏览器地址与选择器按任务保留（仅内存，不跨重载）。真实服务端、真实 SQLite/Git 与独立 Chromium 的 `tests/tool-panes-real.test.mjs` 8/8 通过。 | 真实 Web 390/1440 无横向溢出，文件引用、真实 pwd 与 NOEXP 侧聊已操作；最终桌面与 Web 四态/三语/主题等待功能汇合后的固定快照。 |
| MOTION-01 布局与动效 | 开发中（设计已批准） | 1024px 窗口的窄聊天区从实测 212.8px 恢复到 360px，390px Web 文件视图已截图。[修复前](../bench/results/integration-2026-12-02/noexp-ui-chat-minimum-before.png) · [修复后](../bench/results/integration-2026-12-02/noexp-ui-chat-minimum-after.png) · [390px 文件视图](../bench/results/integration-2026-12-02/noexp-files-390.png) | 在受影响流程接入统一动效，并补齐可中断和减弱动效行为。 | 在多尺寸深浅主题下实测帧率，并操作中断与减弱动效。 |
| GOV-01 架构治理 | 开发中 | `pnpm check` 15 项、0 错误、0 警告，其中规则 15 阻断 kernel 总量；2026-12-02 用户把上限定为合计 2,500 行（ADR-012），现 `crates/kernel/src/*.rs` 共 1,453 行。此前已生成 142 个类型。模型目录统一校验和缓存已接入。[检查记录](../bench/results/integration-2026-12-02/noexp-side-current-check.log) · [绑定](../bench/results/integration-2026-12-02/noexp-side-bindings.log) | 收敛 kernel 职责和重复实现；ADR-007 装配依赖差异仍待确认；继续真实路径替换旧 Mock 测试。 | 最终同一快照检查、总行数、绑定及 12 维独立复审。 |
| PLAT-01 平台 | 开发完成待统一验收 | 原生/打包 r2 和唯一设置 r4 已接入。单一底部保存、源持久化、旧回执保护、默认“稍后”、重复 Enter 和 dirty 关闭入口已收口。根状态 6/6，当前全 Node 232/232、check 12/12 与构建通过；Chrome/真实 HTTP 的关闭保护红绿已复验。[集成记录](../bench/results/integration-2026-12-02/settings-r4-integration.json) | 独立平台功能快照已有真实 AppImage / Deb 升级证据；待所有功能与 UI 汇合后给平台统一不可变源码重新构建，避免重复打包漂移版本。 | 三平台编译/包/安装/升级分项；最新两项键盘/关闭修复仍待同版原生复验。Windows 实机、Intel Mac、Linux 物理机和正式 HTTPS 更新源缺环境，未测。 |
| GATE-01 自动化与严格基准 | 未通过 | 当前完整 Node 232 PASS/0 FAIL（前次 230/2 为旧图标标题断言，已按批准的可见文字契约运行修复）；完整 Rust 审计 368 PASS/94 FAIL/3 ignored、30 目标失败。其后 app lib 15/15、手动压缩 5/5、目录动态响应 1/1 等定向修复已过；完整测试尚未重跑。最新完整 strict 仍为必过 47 PASS/5 FAIL/4 SKIP。单子 Agent 栈溢出已修，稳定默认栈副本 H/R14c 六项通过，H2 两子连接 1.2/1.3ms 取消。[Rust 审计](../bench/results/integration-2026-12-02/noexp-side-full-rust-audit.log) · [app](../bench/results/integration-2026-12-02/noexp-app-dispatch-noexp-green.log) · [目录](../bench/results/integration-2026-12-02/noexp-catalog-contract-green.log) · [H/R14c](../bench/results/integration-2026-12-02/delegation-default-stack.json) · [完整严格旧快照](../bench/results/2026-12-01T19-36-16-terra-integration.json) | 继续迁移旧测试契约并保留实际行为覆盖；C7 完整输入估算已修订，[根 C/D 严格](../bench/results/2026-12-01T20-49-55-responses-input-complete.json)必过 11/11、计分 7/7，C4 p95 16.4ms。之前 C4 68.7ms 失败及不完整 C7 证据仍保留。本地整合索引已登记并提交；禁止恢复其他模型或降低阈值。 | 同一最终快照全量 check/test/build/bindings 和非 quick strict，以及两端真机。本次 main 合入是用户另行授权的开发检查点，不关闭本门禁。 |

**执行顺序（用户最新决定）：** 先补齐未开发完的既定功能，与批准 UI/平台并行。根负责集成和浏览器修复；电脑操作线负责 M7；协议线先收口任务模型再核对 Git/SSH；身份线先 M9 再 M10；界面线沿既有 SQLite/chat store 补草稿。每批保留必要回归与复审，功能/UI/平台汇合后固定同一源码与构建进行最终验收。缺环境记未测，不能阻塞其他可开发项。

**界面执行前置条件已满足：** 用户已明确批准具体设计版本；按该版继续首页、侧聊、单一右工具区、窄屏及更新设置接线，复用现有能力并保留数据。批准文件快照、此前暂停及分工见 [ADR-010](architecture-governance.md#adr-010)，实现后仍需逐项真实验收。

本轮尚未通过交付验收。用户随后明确要求将当前代码本地合入 main，并保留未完成验收继续开发；此次 Git 操作不以完整门禁全绿作为额外前置。集成分支 `codex/noexp-integration` 基于 `2aaf3b4` 整合备份 `ad6067c`；原主树 `9f72cec` 的 204 个变更路径已与备份逐文件核对一致。主线程已登记原有 52 个合并索引并本地快进 main 至 `4f1aa89`；原工作区另保留 stash，合入后 main 干净，没有推送或 tag。[合入记录](../bench/results/integration-2026-12-02/main-integration-checkpoint.json)[原树保护核对](../bench/results/integration-2026-12-02/main-premerge-preservation.json)严格报告记录了运行起点的 HEAD 和未提交文件清单，这些字段记录当批来源；文件清单不是内容摘要，不能证明后续修改仍与当批相同。最终交付需保存提交或内容摘要，并重跑同一快照的全量验证。



### 本地整合检查点的验证范围

本检查点 `pnpm check` 12/12、TypeScript/Vite 构建通过；主包仍有大于 500KB 的构建提示。969 份文本的高风险密钥模式及冲突标记扫描无发现。最新完整 Node/Rust/strict 仍采用表中旧批次的失败状态，以下定向结果不叠加成完整通过。

- 压缩真实 Responses 6/6，修复完成事件覆盖目录窗口来源；插件/计划 8/8、委派 5/5、app 生命周期/监控 10/10、server HTTP/监控/双壳 7/7。[压缩](../bench/results/integration-2026-12-02/noexp-compactor04-root-green.log) · [插件与计划](../bench/results/integration-2026-12-02/noexp-plugin-plan-root.log) · [委派](../bench/results/integration-2026-12-02/noexp-delegation05-root-green.log) · [app](../bench/results/integration-2026-12-02/noexp-app20-root.log) · [server](../bench/results/integration-2026-12-02/noexp-server21-root.log)
- 循环/重试原 3 通过/2 失败已由 RUN-RECOVERY-01 / RUN-TRACE-01 修复：联合回归 5/5，SQLite 迁移/并发 2/2，应用生命周期 3/3；首次迁移联合编译缺测试 import 已补正。均为真实本地协议和临时数据库测试，不代替最终应用验收。[原失败](../bench/results/integration-2026-12-02/noexp-loop06-root.log) · [修复后](../bench/results/integration-2026-12-02/noexp-loop06-root-green.log) · [迁移](../bench/results/integration-2026-12-02/noexp-trace-order-root-green2.log) · [生命周期](../bench/results/integration-2026-12-02/noexp-trace-lifecycle-root.log)
- GOV-003 移除 Store 的 92 个默认 body，137 项契约由唯一 SqliteStore 完整实现；编译器拒绝不完整测试实现。原 CountingStore 转发器已删除，改用真实 SQLite 源表不可读及实际 Node 插件求和验证快照执行。该实验不声称统计全部数据库读次数。[编译约束红灯](../bench/results/integration-2026-12-02/noexp-gov003-required-store-red.log) · [SQLite 实验](../bench/results/integration-2026-12-02/noexp-gov003-plugin-real-green.log)
- 更新原生 6/6；七包清单验证缺 MSI、缺签名、缺 DEB、架构错放、重复和混合版本均拒绝，并保留原清单。测试 MSI 为简化安装数据库，尚无 Windows 真机结果。[原生](../bench/results/integration-2026-12-02/noexp-native-updater-root.log) · [清单](../bench/results/integration-2026-12-02/noexp-release-manifest-root.log)

<a id="migration-reservations"></a>
## 迁移版本预留

执行器按"已应用集合"执行（PAR-02），版本号只要求唯一。新迁移先在此登记再使用；停放分支的号保留，不再分配给别人。

| 版本 | 名称 | 归属 | 状态 |
| --- | --- | --- | --- |
| v027–v030 | chat_drafts、schedule_model、fanout_reported_usage、model_directory | 治理分支 | 已用 |
| v031、v033 | — | — | 空号，不再分配 |
| v032 | ssh_remote_dir | SSH-01 | 已用 |
| v034–v035 | remote_devices、run_origin | M9-01（`worktree-wf_0ee71a2f-e19-7`，停放） | 预留 |
| v036–v039 | team_projects、team_ownership、pending_memories、offloaded_refs_workspace_root | M10-01（`claude/m10-team`，停放） | 预留 |
| v040 | conversation_ssh_host | SSH-01-UI | 已用，不重编号 |
| v041–v042 | schedule_job_origin、queued_message_origin | M9-01（停放） | 预留 |
| v043 | group_bots | 多 bot 群聊（`claude/multi-bot-group-chat-plan-96152b`） | 待合入 |

## 历史批次记录

### 更新设置接入前的 PLAT 状态（已替代）

| 需求 | 当时状态 | 当时证据 | 当时开发 | 当时验收 |
| --- | --- | --- | --- | --- |
| PLAT-01 平台 | 开发中 | 原生更新与三平台发布工具 r2 已接入，设置 UI 仍在按批准设计修订。根原生 6/6 和七包八目标清单正负验证已通过。清单输入混用历史包及简化测试 MSI，不能算最终发行或 Windows 安装证据。[平台编译](../bench/results/integration-2026-12-02/noexp-linux-cargo-check.log) · [装配归属](architecture-governance.md#adr-009) | 原生更新与发布工具 r2 已接入，原生文件/URL/检查绑定定向 6/6 通过；更新设置按批准设计继续修订接入。平台报告独立原生基线已验证更新源恢复，主线原生界面与实际升级尚未复验。随后提供统一客户端不可变快照重新构建。 | 分别验证三平台编译、打包、安装启动、签名升级和用户数据保留。Windows 实机、Intel Mac、Linux 物理机和正式 HTTPS 更新源缺环境，均未测；容器原生窗证据单列。 |


### 批准界面接入前的 SIDE/UX 状态（已被当前表替代）

| 需求 | 当时状态 | 当时证据 | 当时开发 | 当时验收 |
| --- | --- | --- | --- | --- |
| SIDE-01 关联侧面聊天 | 开发中 | 单一分叉/ChatWorkspace/chat store/run store/ModelClient 链路，v023 持久父子、参考截止点及共享目录。队列/历史 HTTP 6/6、传输 15/15；主集成 UI13 批次 14/14（Node 统计含父测试与子测试，不含 C7），预览版本归属、主产物完成不抢侧预览、空会话解锁清预览，父发送 ACK 前回传入队、取消后可见部分的显式回传按字面处理 @、390px 主侧输入焦点通过。真实 NOEXP Web 重启后侧聊回复、主草稿保留及英/繁体 390px 已部分操作。[UI13](../bench/results/integration-2026-12-02/noexp-side-ui13-green.log) · [队列与历史](../bench/results/integration-2026-12-02/noexp-side-receipt-branches-green.log) · [最新部分 Web 实测](../bench/results/integration-2026-12-02/side-live-web-restart-partial.json) | 独立复审新复现跨主聊返回与同对话后续产物会重置手动预览版本，预览选择候选已接入并构建通过，根新增回归待补跑。首页候选在暂停前已接入单一工作区并构建通过，完整真机验收未完成。运行内仍沿用单条聚合回复，不声称历史树复现逐段插话交错。 | 桌面与 Web/LAN 最终同快照四态、三语、重启、多尺寸和数据保留仍未全部验收；旧 Web/原生证据不充作最终通过。 |
| UX-01 交互与会话 | 开发中（设计已批准） | 真实 Web 操作确认工作区栏由两条恢复为一条，打开分栏后保留创建位置通知。两个真实 HTTP 服务与同一独立 Chromium 配置的会话回归 1/1 通过，退出 A 后 B 仍可用。[Chromium 会话实测](../bench/results/integration-2026-12-02/noexp-session-browser-green.log) · [创建位置通知](../bench/results/integration-2026-12-02/noexp-workspace-created-notice.png) | 首页已复用原 Composer、文件夹入口与 TasksHub 接入；[构建通过](../bench/results/integration-2026-12-02/noexp-unified-home-build.log)。新的 UI 改动按 ADR-010 已批准版本继续，保留终端、SSH、浏览器及多 Agent 余项。 | 分别记录桌面和 Web 的成功、失败、取消和空态。 |


### 2026-12-02 05:00 状态更新前的表项（已被当前表替代）

以下保存更新前的判断。目录归属、预览待修与 Rust 审计未结束等状态均指旧批次。

| Requirement | Then status | Then evidence | Then development | Then acceptance |
| --- | --- | --- | --- | --- |
| DOC-01 文档一致性 | 已验证（未提交） | 十份文档与 README 已统一 13 个需求、当前行为/任务/验收/状态职责；保留历史并标明替代。独立复审发现的 LAN 边界、旧凭据来源、历史排期、Windows 文件权限表述和侧聊摘要缺口均已修订。250 个本地链接及锚点、围栏、冲突与凭据检查通过。[文档核对记录](../bench/results/integration-2026-12-02/docs-unification.json) | 本批文档变更尚未提交；整合索引与后续产品修改归 GATE-01。 | 仅文档一致性已验证，不代表产品验收完成。后续需求变化继续维护同一套文档。 |
| GW-01 模型网关 | 已实现待验证 | 产品仅接入 `https://ai.noexp.net/v1` 的 `gpt-6.1-terra`。真实 WebSocket 回复、五档推理、工具读取本地文件后继续回答均已操作。原生桌面通过 HTTP Responses 收到回复并恢复发送按钮，另有界面停止生成的操作记录。网关未报的费用保持未知。[五档响应记录](../bench/results/integration-2026-12-02/live-noexp-efforts.json) | 处置完整严格基准中与现行网关契约有关的旧场景及行为差异。 | 补真实图片输入、失败与降级路径，以及两端逐项四态。使用回环协议对端的自动化单独计。 |
| WS-01 本地工作区与终端 | 开发中 | 默认目录与 worktree 绑定 8 项真实 HTTP 回归通过，另有 SQLite 绑定竞态覆盖。真实服务、数据库和文件系统覆盖并发预留、跨日/改名/重启、共享目录、非空占用拒绝，以及创建 worktree 期间重绑仍保留新目录并清理新建 checkout。模型按需建目录 W1 定向通过。Web 已操作文件 CRUD、冲突和 Git 初始化；终端验证跨聊天并发、等待批准时停止及实际批准后写入。[8 项实际运行](../bench/results/integration-2026-12-02/noexp-side-workspace-green.log) · [终端回归](../tests/terminal-real.test.mjs) · [W1](../bench/results/2026-12-01T19-35-58-workspace-green.json) · [Web 文件实测](../bench/results/integration-2026-12-02/noexp-files-browser-real.log) | 空预留目录目前无法区分外部占用和自身中断恢复，需补可靠归属；完成本地审查、提交与回滚流程。 | 完成桌面与 Web 的文件、审查、提交、回滚四态。W1 属单组运行。 |
| SSH-01 远端环境 | 开发中 | 临时本机 OpenSSH 服务覆盖连接、转发及本地客户端取消，取消保留“远端可能仍在运行”。[本机 SSH 运行记录](../bench/results/integration-2026-12-02/noexp-folder-ssh-real.log) | 补齐统一环境入口中的远端目录、文件、转发与重连流程。 | 本轮缺 `NOEXP_ACCEPT_SSH_HOST`。真实远端 Linux SSH 的连接、文件、转发和清理记为未测。 |
| M7-01 电脑操作 | 开发中 | Tauri 装配原生驱动。HTTP 拒绝原生电脑命令已有真实服务回归。独立桌面配置已实际启动应用并收到模型回复。敏感目标策略及窗口发现有定向程序回归。[HTTP 边界回归](../bench/results/integration-2026-12-02/m7-http-after.log) | 收口逐应用授权、规划模式屏幕边界、屏幕数据生命周期和系统停止。移除常规自动化中枚举用户窗口/Dock 的探针，缺驱动不能直接返回算通过。 | 用真实桌面核对逐应用授权、敏感目标拒绝、屏幕隔离、全局停止时限及四态。 |
| M9-01 远程控制 | 未开始 | WIP 提供 kernel 类型和部分存储测试草稿。集成服务器实际登录后请求远程控制配置返回 HTTP 404。 [真实 HTTP 失败回归](../bench/results/integration-2026-12-02/m9-remote-control-red.log) | 实现六位配对码、限时锁定、设备凭据和撤销、Host 限制、命令与审批来源。 | 使用受控通道验证配对成功、过期/第五次错误锁定、撤销后活动流关闭、远端受限命令和窄屏。 |
| M10-01 团队协作 | 未开始 | 只读审查发现独立 WIP 中的 kernel 类型、事件和端口草稿。集成树缺少对应产品入口与存储实现。 | 沿 M9 身份实现项目成员、权限、成员工作树、待审记忆、用量、看板与可见事件补发。 | 用两个实际成员验证权限、隔离工作树、持久用量及断线期间的事件可见性。 |
| SIDE-01 关联侧面聊天 | 开发中 | 复用分叉、SQLite、ChatWorkspace、草稿和运行状态。v023 保存父子关系、参考截止点和共享目录。存储 6/6、插话归属/取消恢复/确认落盘/分支顺序 HTTP 6/6、传输 15/15；SSE、WS 和 JSON 受理回调不会重复确认。最终回复快照及直接委派分叉已修，新建聊天期间隐藏旧输入框。真实 NOEXP Web 和原生桌面已部分操作独立回复、取消和草稿保留，证据明确注明旧快照。[队列和历史](../bench/results/integration-2026-12-02/noexp-side-receipt-branches-green.log) · [传输](../bench/results/integration-2026-12-02/noexp-side-receipt-net-green.log) · [部分真机记录](../bench/results/integration-2026-12-02/side-live-partial-acceptance.json) | 侧聊错误反馈、后台诊断、迟到改名和技能抽屉归属修复已集成待回归；预览版本列表归属仍在修复。运行内仍沿用单条聚合回复，不声称历史树能够复现插话前后的逐段交错。 | 最终快照重跑桌面和 Web/LAN；三语、重启、多尺寸及成功/失败/取消/空态未全部完成。自动化对端为本地协议程序，不等同真实网关。 |
| UX-01 交互与会话 | 开发中 | 真实 Web 操作确认工作区栏由两条恢复为一条，打开分栏后保留创建位置通知。两个真实 HTTP 服务与同一独立 Chromium 配置的会话回归 1/1 通过，退出 A 后 B 仍可用。[Chromium 会话实测](../bench/results/integration-2026-12-02/noexp-session-browser-green.log) · [创建位置通知](../bench/results/integration-2026-12-02/noexp-workspace-created-notice.png) | 继续处理终端、SSH、浏览器及多 Agent 的交互与状态余项。 | 分别记录桌面和 Web 的成功、失败、取消和空态。 |
| MOTION-01 布局与动效 | 开发中 | 1024px 窗口的窄聊天区从实测 212.8px 恢复到 360px，390px Web 文件视图已截图。[修复前](../bench/results/integration-2026-12-02/noexp-ui-chat-minimum-before.png) · [修复后](../bench/results/integration-2026-12-02/noexp-ui-chat-minimum-after.png) · [390px 文件视图](../bench/results/integration-2026-12-02/noexp-files-390.png) | 在受影响流程接入统一动效，并补齐可中断和减弱动效行为。 | 在多尺寸深浅主题下实测帧率，并操作中断与减弱动效。 |
| GOV-01 架构治理 | 开发中 | 两处吞错目录查询已迁入统一 ModelClient 的真实模型目录校验与缓存；最新 `pnpm check` 12 项、0 错误、0 警告。此脚本未覆盖 kernel 总量硬约束；当前 `crates/kernel/src/*.rs` 共 1,715 行，仍超 1,500 行，142 个类型绑定已重新生成。[检查记录](../bench/results/integration-2026-12-02/noexp-side-current-check.log) · [绑定](../bench/results/integration-2026-12-02/noexp-side-bindings.log) · [规则定义](../scripts/check.mjs) | 收敛 kernel 实际职责和重复实现；ADR-007 装配依赖文字与实现差异仍待确认，不能以检查全绿掩盖。 | 最终同一快照重跑检查、kernel 计数和绑定，并完成 12 维独立复审。 |
| PLAT-01 平台 | 已实现待验证 | macOS 和 Linux 工作区 `cargo check` 编译通过。macOS 完成临时 HTTP 壳启动验证，独立原生应用收到了真实模型回复。[macOS 编译](../bench/results/integration-2026-12-02/noexp-protocol07-check.log) · [Linux 编译](../bench/results/integration-2026-12-02/noexp-linux-cargo-check.log) · [启动验证](../bench/results/integration-2026-12-02/noexp-cross-platform-smoke.log) | 按各平台构建与安装结果处理兼容问题，复用已有打包矩阵。 | Linux 本轮仅有编译证据。Windows 编译、三平台安装包、安装启动及适用的桌面和 Web/LAN 流程仍待测。 |
| GATE-01 自动化与严格基准 | 未通过 | 最近完整 Node 批次 179 项中 178 通过，队列错配一项失败后已有定向修复证据；尚未称完整重跑通过。Rust 实际执行已发现 app 三条旧模型契约失败，继续审计后续目标。构建/check 通过。最新完整严格报告仍是必过 47 PASS / 5 FAIL / 4 SKIP；其后 D/S2 定向必过 10/10，C 组必过 1/1、计分 6 通过/1 失败，C4 最差读延迟 68.7ms 超标。[完整严格旧快照](../bench/results/2026-12-01T19-36-16-terra-integration.json) · [D/S2](../bench/results/2026-12-01T20-31-49-side-responses-boundary.json) · [C 组](../bench/results/2026-12-01T20-34-51-side-compaction-observed.json) | 迁移旧测试模型/协议契约，继续修复 H2/R14c 审批与严格门禁实际问题；处理剩余合并索引。不得恢复其他模型或降低阈值换绿。 | 执行同一最终快照的完整 check/test/build/bindings 与非 quick strict。定向结果不替代完整重跑；全部门禁与真机验收完成后方可确认本地合回 main。 |


以下保留整合期间各次检查的原文、先后状态和证据来源。文中的“当前”“已完成”“未测”均指该段记录的批次。后续结论统一见[当前交付与验收状态](#current-status)。

### 基线与保护

- 主树起点为 `main@9f72cec`。
- `codex/backup-main-20261202@ad6067c` 保存主树 204 个变更路径，独立索引快照与主树逐文件一致。主树索引保持原状。
- 隔离树位于 `/Users/leon/.codex/worktrees/noexp-integration/client`，工作分支为 `codex/noexp-integration`，基于卡 2–6 的 `2aaf3b4`。
- 当前正在合并备份，合并初始有 55 个冲突路径。编译和验收尚未完成。
- 开始时通过 Security API 仅查询持久引用计数，`ai.noexp.workspace` 条目数为 0。
- 初次环境检查没有 `NOEXP_LIVE_API_KEY`、`NOEXP_LIVE_BASE_URL`、`NOEXP_ACCEPT_SSH_HOST`。真实网关验收需从应用已保存配置读取，真实远端 SSH 验收需指定变量。

### 交付矩阵

| 范围 | 当前状态 | 完成证据要求 |
| --- | --- | --- |
| 统一基线 | 合并中 | 保留卡 2–6、M7、UI、协议修复及最新规划文档，编译和回归通过 |
| A 模型网关 | HTTP/WS、工具回合、五档推理及取消真机已验证；图片与失败仍待测 | Responses SSE/WS、五档推理、仅 Terra、工具/图片/usage、通知降级、真实网关四态 |
| B 本地开发 | 现有目录及默认工作区 Web 已验证；按需模型工具接入中 | 目录选择和最近列表、Files 全操作、路径护栏、Plan 禁写、git init、完整审查提交回滚 |
| B SSH | 待收口 | 环境切换器、指纹 Ask、远端文件与终端、转发重建、取消和清理、临时 sshd 验收 |
| C M7 | 独立复审发现阻塞项 | 仅桌面、逐应用授权、敏感目标拒绝、屏幕隔离、全局停止、Plan 截图 |
| C M9 | 待整合 WIP | 配对/锁定/哈希凭据/撤销、Host 白名单、远端命令限制、Ask、轨迹、窄屏 |
| C M10 | 待整合 WIP | 迁移/RBAC/成员工作树/待确认记忆/可见事件补发/真实用量/看板 |
| D UX | 合并现有批次中 | 逐流四态审查和实际操作证据 |
| E 动效 | 待审查 | 统一 token、可中断、减弱动效、真实帧率与多尺寸主题截图 |
| 最终门禁 | check/typecheck/build 通过；全量 Rust 旧 usage 测试编译待迁移 | check/test/build/bindings/完整 strict bench、安全和结构计数 |
| 最终交付 | 未开始 | 独立复审闭环、双端真机、架构报告、README/CHANGELOG、本地合并 main |

#### 2026-12-02 当前批验证更新

- NOEXP 专用后端已集成：仅固定网关、Terra、HTTP Responses 与 WebSocket；迁移旧配置并隔离其他来源旧密钥。整包 net 16 条协议/辅助回归通过，设置页已迁移。真实目录检查成功，HTTP Responses 返回 NOEXP_HTTP_OK，网关实报输入 2270 / 输出 8 / 合计 2278，未报费用。UI 未消费 run:usage 序号导致完成状态卡住，正在修复，不将后台成功视为界面验收通过。
- 文件编辑器与模型的读取、整体写入、精确编辑已复用 `core::guard::workspace_files`。删除 app 与工具中的重复路径读写/原子保存实现，app 仅处理会话、资源锁与 Git 装配。core 文件工具 5 条、app 文件夹 6 条通过；搜索和项目提示的两个新增失败用例正在迁移同一边界。
- 同进程文件写入复用同一个工作区锁，保存校验内容摘要并原子替换。外部编辑器在最终校验与替换之间写入仍属于跨进程竞态，不宣称操作系统提供了摘要与替换的联合事务。
- Web 真机已实际执行：浏览和绑定临时目录、编辑与 Cmd+S 保存、引用到聊天、新建/重命名/删除、删除取消、外部文件修改后的冲突保留、重新加载取消与确认、Git 初始化、终端读取同一目录内容。1440px 和 390px 文件视图截图已保存；390px 的文档宽度实测为 390px。
- 终端显示和手动停止按命令所属对话控制；真实 HTTP/SSE 加两个本地进程证明 B 可在 A 运行时执行，B 不显示 A 的停止入口，A 取消小于 1 秒。等待审批时的停止仍在收口。
- 最新 TypeScript 与 `pnpm check` 的 12 项检查通过，旧重试模型选择函数已删除。NOEXP 主线前端及原生桌面构建通过；新增默认工作区契约已生成 142 个类型，后端分派仍在实现。全量 strict bench 与桌面/真实网关四态/远端 SSH 尚未通过最终门禁。
- UI-Run-Usage 已修复：用量、文本和思考事件由同一运行游标处理，删除并行用量订阅。五条状态/流式回归通过，Web 实际 WS 回复和原生实际 HTTP 回复均正常收尾。WS 工具实测读取 readme.txt，后续模型回复与实际磁盘内容相同；没有降级通知。
- 终端等待审批时停止已按真实 watch 取消链接通。实际 HTTP/SSE 证明取消清理待审批状态且不写文件；随后重新批准同一命令才实际写入。根测试已通过。

#### 工作区新验收约定（用户已确认）

打开已有目录直接复用；新增目录位于操作系统文档目录/noexp/本地日期/项目名-短ID。纯聊天不建目录，首次文件或依赖目录的本地操作按需创建，同一对话并发/重试幂等。现有对话存储是目录关联唯一权威，跨日、改名、重启不新建或移动；失效目录明确报错并允许重新定位。多对话可复用目录，普通工作区不自动建 Git worktree。复用单一工作区入口和最近目录，创建后显示位置并允许在文件管理器打开。

#### 独立桌面配置验证

显式 NOEXP_DATA_DIR 使用独立锁、SQLite、日志、0600 凭据文件和私有 WebView，不迁移原用户数据库；agent-desktop 状态也位于独立根。三个真实临时 SQLite/文件回归先两条失败，修复后三条全过；desktop check/build 通过。Orca runtime 未启动（runtime_unavailable），因此通过可用的原生应用控制接口启动独立 NOEXP Acceptance.app。真实输入、发送并收到 NOEXP_DESKTOP_OK，实报用量 2383 / 9 / 2392，界面正常恢复发送按钮；其余原生流程四态仍待验收。

### 独立复审待修复问题

以下均为备份 M7 静态代码发现，尚无真机通过证据。

- INT-M7-01，HTTP 壳与桌面共用电脑驱动和命令，须分别验证命令边界与模型工具边界。
- INT-M7-02，会话级 Computer 授权缺少逐应用 Ask，窗口/引用与实际动作目标须绑定。
- INT-M7-03，终端、系统设置、凭据和支付目标默认拒绝尚不完整。
- INT-M7-04，Plan 工具列表和执行入口未完整阻止输入。
- INT-M7-05，截图序列化后进入持久输出，模型视觉输入和内存生命周期需修复。
- INT-M7-06，缺少系统全局停止键及直接 IPC 取消传播，尚无一秒内停止证据。
- INT-M7-07，驱动把部分畸形外部数据当成空状态，须在协议边界显式解析失败。

### 架构决策

- 保留卡 2–6 的统一命令表、Run/Ask/StoredOutput 命名、集中布局状态、Review/Fanout 和模型调用入口。将备份的新行为迁入其当前拥有模块。
- 已删除的 telemetry、外部 CLI 探测和 enhancer 并行实现按现有真实调用关系处理。备份仅修改已删除行为的差异留在备份提交中。
- 一棵工作树由主代理写入，独立复审代理只读。

### 12 维巡检池

UI/设计系统、领域逻辑、API 契约、状态数据流、存储缓存、配置环境、错误重试、日志观测、身份权限、命名模块边界、公共工具基础设施、测试构建均待完成全量审查。每批记录实际发现、修改位置和运行证据，避免仅凭静态扫描判定完成。

### 当前集成验证（2026-12-02，尚未验收）

- `pnpm check` 的 12 项门禁通过，0 错误、0 警告；`pnpm typecheck` 通过。
- `cargo test --workspace --no-run` 通过，仅证明全量测试可编译。未将编译结果视为运行通过。
- 真实 HTTP 响应 CSP 与实际 `index.html` prepaint 脚本哈希测试通过（server/http_shell 1 条）。桌面配置与同一脚本的哈希由执行脚本的 Node 测试覆盖。
- UI 重设计/动效 8 条通过，UI 审计/布局 19 条通过。布局用例先复现 360px 下限失败，Ask 用例先复现协作审批理由未翻译，再修复并重跑。
- 真实 TCP 网关回归确认提示词增强会误把 HTTP 200 业务拒绝归为 NET-031，已用类型化上游错误分类修复。真实 TCP、重试、超时、工具顺序、JSON/SSE 响应及 usage 的 31 条定向回归通过。
- 旧 fetch 替身的 SSE 重连测试已迁到真实 Rust server、两个临时 SQLite 数据库和实际 fetch 客户端。先确认旧实现会丢弃重启后的低序号事件，再确认当前实现正确接收。
- M7 自动化含替代本机桌面程序的旧测试，仍需替换；尚未执行真机验收。
- 当前日志保存于 `bench/results/integration-2026-12-02/`。全量 pnpm test、非 quick strict bench、真实桌面/浏览器/网关/SSH 均未完成。

#### 首轮真实 Web 界面检查

在独立临时数据目录运行真实 Rust server 与 Vite 构建产物，用 ego-browser 完成 Web 口令解锁和系统菜单进入诊断面板，空轨迹正常展示。浏览器复现1024px旧分栏比例使聊天区仅212.8px；补充渲染层最小宽度后实测360px。未激活 Review 面板已补 inert 与 visibility，防止隐藏内容仍被访问。390px文档没有横向溢出。

尚未通过的真实界面项：360px聊天区的Composer控件仍有竖排挤压和重叠；未绑定工作区时Diff同时显示英文错误和“0个变更”，空态与失败态混淆。截图与结构化记录见 `bench/results/integration-2026-12-02/browser-ui.json`。

#### 第三轮：用户收口与独立并行补丁（进行中）

- 接入范围按用户最新要求收口为 NOEXP Responses HTTP SSE / WebSocket 和 gpt-6.1-terra。旧多供应商 A-01 候选不再采用；全部模型调用、配置和 UI 正在迁移，真实密钥不进入源码或日志。
- UI-Nav-1：TopNav 只负责工作区显隐，SplitWorkspace 唯一负责标签选择。17 条相邻渲染测试通过，真实 1440px 截图确认无重复。
- UI-Audit-10：未绑定、加载中和失败的 Diff 不再显示成功的零变更状态；真实 1024px 页面已确认绑定提示。
- B-Files-1/2：文件视图复用统一 IPC、WorkspaceBar/Store、Dialog 和三语。包括文件树、编辑器、行号、引用、CRUD、Git 初始化入口、按对话和目录隔离的草稿。已先取得缺少 Files 标签及真实 HTTP Unknown command 的红灯；相邻界面 18 条通过，完整文件读写与浏览器验收尚未完成。
- 保存使用后端 revision 检查，失败时保留草稿。新前端 store 测试穿过真实 HTTP、Rust、SQLite 和文件系统；测试端点没有替换 IPC 或文件操作。两个 Node 集成测试复用同一个 Cargo 构建辅助函数。
- SSH 已改用真实临时 OpenSSH 夹具，临时密钥、配置、known_hosts 和 ControlMaster 独立；drivers 4 条通过，app 取消测试待后端整合后重跑。
- 非 quick 严格基准基线：must 53 PASS / 1 FAIL / 1 SKIP；scored 38 PASS / 2 FAIL / 2 SKIP。S1 失败来自旧 SSH 取消测试，钥匙串计数仍为 0 到 0；M14b 缺隔离浏览器配置。B7 流内过载重试、T6 日志保留基准仍需处理。新 strict 逻辑将必过 SKIP 计为不完整。
- 既有 kernel 1541 行已超 1500，新增文件跨边界类型后该门禁仍未解决。不得压行或移动子目录规避，最终合并前需真实职责收口或明确产品决策。
- 并行子任务分别维护协议、文件后端、浏览器与编排候选补丁，主工作树由主代理单写。尚未提交或合并 main。

#### 第二轮修复与复查

- UI-Sidebar-1：根据用户要求移除左侧技能卡片区及其专属属性、图标和三语标题，保留紧凑技能入口。Sidebar 实际渲染用例先失败后通过；1440px 与 390px 真实浏览器截图已核对。
- UI-Audit-7：Composer 两组操作按整组换行，实测 360px 聊天区（输入框 312px）没有原有竖排和重叠。工作区标签根据自身宽度显示图标或完整文字；未绑定工作区的错误与空态混淆仍待修复。
- INT-M7-01：仅 Tauri 装配 ComputerDriver；HTTP 命令登记拒绝五条电脑操作命令、服务器启动拒绝注入原生上下文，模型能力申请在查询历史授权前检查壳可用性。真实 Cookie/CSRF HTTP 回归先复现 200 放行，再通过 404 拒绝；包含 LAN 和身份验证在内 4 条测试通过，前端 9 条行为测试通过。其余 M7 安全项未完成。
- GOV-008：移除基准默认的假浏览器程序；真实 server 生命周期验证覆盖正常停止、并发停止复用、崩溃和启动失败的文件描述符释放。R2 旧假浏览器仍在替换，不能据此声称严格基准通过。
- 全量 Node 156 条已通过。首次全量运行发现新 SSR 测试临时产物在 tests 目录被并行架构检查误计为产品源码，已迁入既有 `.test-cache` 并重跑通过。

#### 持久工作区与三端集成（当前）

- B-Workspace-Default：六条真实 HTTP/SQLite/文件系统回归通过。8 路并发一次创建、已绑定目录跨日/改名/重启保持、共享已有目录、缺失目录不重建、预留失败后跨日恢复、非空预留路径不覆盖、Plan 拒绝和 Ask 否决不生成目录。W1 模型用例已先跑红（未绑定聊天没有文件工具），正在接入。
- 工作区 UI：实际浏览器创建了两个默认目录，保持原有目录和聊天，自动打开 Files；真实渲染确认只有一条工作区栏。发现并修复兄弟组件 key 冲突造成的重复栏，以及打开分栏重挂造成的创建通知丢失。创建通知现在归已有工作区状态模块所有，事件订阅在稳定 App hook；真实截图显示完整保存位置和复制按钮。
- UI-Web-Session：两个真实 HTTP server 与全新临时 Chromium profile 的回归通过，A/B 登录与 A 退出不互相影响。
- 三平台：复用 release.yml 的现有 macOS/Windows/Linux 打包矩阵供 CI 调用；删除三份仅检查 banner 的启动脚本，复用 bench 启动和客户端，验证真实锁定/解锁、SQLite 与命令分派。macOS 实跑通过。pnpm test:rust 改为 Node 传环境参数，消除 Windows 不支持的 shell 变量赋值语法。Linux 容器正在安装依赖；未声称 Windows/Linux 真机 UI 或安装包验收已完成。
- 最新完整 Node 168 条中 167 通过，唯一失败为新增 Plan 终端落目录回归；修复后对应6条重跑全绿。全量 Rust 首个失败是 store 旧 TokenUsage 测试仍用必填数值，正在迁移。
