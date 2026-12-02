# 全量交付进度

<a id="current-status"></a>
## 当前交付与验收状态

2026-12-02，本表按 16 个需求编号（ACCT-01、GC-01、GC-02 为当日新增）记录用户附件 A–E、关联侧聊与最终门禁在隔离工作树里的交付证据。产品范围、实现契约和通过条件分别由三份文档维护。历史台账与工作日志保留下方各批次当时的判断。[当前范围](repair-plan.md#current-scope) · [当前实现契约](repair-plan.md#current-contract) · [当前验收口径](#current-acceptance)

| 需求 | 状态 | 当前证据与范围 | 待开发或修复 | 待验收 |
| --- | --- | --- | --- | --- |
| DOC-01 文档一致性 | 已验证（已提交检查点） | 五份文档（CHANGELOG、fix-ledger、glossary、integration-progress、repair-plan）与 README 已统一 14 个需求（含 ACCT-01）和权威职责（DOC-02）；ADR 与治理任务池在本页，现行契约与开发路径在 repair-plan，历史批次与运行记录在 CHANGELOG；保留历史并标明替代。独立复审发现的 LAN 边界、凭据来源、排期、Windows 文件权限与侧聊摘要缺口已修订。初批 250 个链接与凭据检查通过；后续 293 个链接/锚点、围栏和冲突检查通过。初批记录（存档 `client@bd7762a:bench/results/integration-2026-12-02/docs-unification.json`） · 后续核对（存档 `client@bd7762a:bench/results/integration-2026-12-02/docs-current-links.json`） | 文档已随 4f1aa89 / 36cac4b 合入 main；后续批次持续同步事实与验收。 | 仅文档一致性已验证，不代表产品验收完成。 |
| GW-01 模型网关 | 已实现待验证 | 产品仅接入 `https://ai.noexp.net/v1`；可选模型取自最近一次同步的目录，默认 `gpt-6.1-terra`（[ADR-013](#adr-013)），真实 Web 已列出 7 个文本模型并以 GPT-6 Luna 收到回复（见 CHANGELOG 治理分支运行记录）。真实 WebSocket 回复、五档推理、工具读取本地文件后继续回答均已操作。原生桌面通过 HTTP Responses 收到回复并恢复发送按钮，另有界面停止生成的操作记录。网关未报的费用保持未知。五档响应记录（存档 `client@bd7762a:bench/results/integration-2026-12-02/live-noexp-efforts.json`） | 处置完整严格基准中与现行网关契约有关的旧场景及行为差异。 | 补真实图片输入、失败与降级路径，以及两端逐项四态。使用回环协议对端的自动化单独计。 |
| WS-01 本地工作区与终端 | 开发中 | v024 创建预留归属、v025 放弃后回执清理已落地，真实 HTTP/SQLite/文件系统/Git 与进程重启 19/19 通过。覆盖外部空/非空占用拒绝、共享目录、重绑、最后 owner 删除、清理事务中断、临时移走父目录及 macOS ACL 拒绝重命名。自有回执可重试清理，最终目录和用户文件保留。19 项目录回归 `bench/results/integration-2026-12-02/noexp-workspace-cleanup-green.log`（本地证据，未入库） · [终端回归](../tests/terminal-real.test.mjs) | 完成本地审查、提交与回滚流程。 | 最终桌面/Web 文件、审查、提交、回滚四态仍待验。自动化中断是实际终止进程，不声称覆盖断电；权限拒绝实测为 macOS。 |
| SSH-01 远端环境 | 开发中 | 临时本机 OpenSSH 服务覆盖连接、转发及本地客户端取消，取消保留“远端可能仍在运行”。本机 SSH 运行记录 `bench/results/integration-2026-12-02/noexp-folder-ssh-real.log`（本地证据，未入库） | 补齐统一环境入口中的远端目录、文件、转发与重连流程。 | 本轮缺 `NOEXP_ACCEPT_SSH_HOST`。真实远端 Linux SSH 的连接、文件、转发和清理记为未测。 |
| M7-01 电脑操作 | 开发中 | Tauri 装配原生驱动。HTTP 拒绝原生电脑命令已有真实服务回归。独立桌面配置已实际启动应用并收到模型回复。敏感目标策略及窗口发现有定向程序回归。HTTP 边界回归 `bench/results/integration-2026-12-02/m7-http-after.log`（本地证据，未入库） | 收口逐应用授权、规划模式屏幕边界、屏幕数据生命周期和系统停止。移除常规自动化中枚举用户窗口/Dock 的探针，缺驱动不能直接返回算通过。 | 用真实桌面核对逐应用授权、敏感目标拒绝、屏幕隔离、全局停止时限及四态。 |
| M9-01 远程控制 | 未开始 | WIP 提供 kernel 类型和部分存储测试草稿。集成服务器实际登录后请求远程控制配置返回 HTTP 404。 真实 HTTP 失败回归 `bench/results/integration-2026-12-02/m9-remote-control-red.log`（本地证据，未入库） | 实现六位配对码、限时锁定、设备凭据和撤销、Host 限制、命令与审批来源。 | 使用受控通道验证配对成功、过期/第五次错误锁定、撤销后活动流关闭、远端受限命令和窄屏。 |
| M10-01 团队协作 | 未开始 | 只读审查发现独立 WIP 中的 kernel 类型、事件和端口草稿。集成树缺少对应产品入口与存储实现。 | 沿 M9 身份实现项目成员、权限、成员工作树、待审记忆、用量、看板与可见事件补发。 | 用两个实际成员验证权限、隔离工作树、持久用量及断线期间的事件可见性。 |
| SIDE-01 关联侧面聊天 | 开发完成部分，继续补齐 | 统一 ForkConversation / ChatWorkspace / chat store / run store / ModelClient。根预览扩展回归 20/20，真实 iframe 正文覆盖跨主聊返回、同 owner 后续产物不抢手选版本、关闭重开、分支替换与删除清理。侧聊引用与工具并排复用现有目录。20 项回归（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-approved-side20-root.log`） | 未发送正文按对话存入 SQLite（v027）；页面隐藏或卸载时以 keepalive 立即保存主侧草稿，真实 Chromium 在输入后 100 ms 内整页刷新的回归通过。草稿只含正文。运行内仍是单条聚合回复。 | 真实 NOEXP Web 已回复且侧关系/回复刷新可恢复；草稿刷新失败已留档。最终同版桌面/Web/LAN 四态、重启与数据保留待验。部分实测（存档 `client@bd7762a:bench/results/integration-2026-12-02/approved-root-web-partial.json`） |
| GC-01 多 Bot 群聊 | 已实现待真实网关验收 | 2026-12-02 新增需求与 [ADR-015](integration-progress.md#adr-015)。公开[模型广场](https://ai.noexp.net/model-plaza)列出 7 个文字模型（astra、sol、terra、luna 系列）和 3 个图片模型，分组与边界见 ADR-015。不带凭据请求 `/v1/models` 返回 HTTP 401 `API_KEY_REQUIRED`，已保存密钥实际可用的模型未确认。合入集成线后，目录同步与模型校验沿用 [ADR-013](integration-progress.md#adr-013) 的实时目录（只含对话模型）；GC-ROUTE-01 让生成请求携带并核对模型 ID；GC-ROUND-01 接入成员存储、四种发言方式、停止与本轮终态；GC-UI-01 接入界面与事件。Rust/前端/真实服务器 HTTP 回归通过，浏览器内用回环对端目测了空状态、成功、失败、停止与主持人无效输出，见[问题台账](fix-ledger.md)。 | 无已知开发余项。 | 真实 NOEXP 网关上至少两个模型的群聊、密钥实际可用的模型列表、图片模型是否需从成员可选列表排除（目录字段未知），以及桌面原生壳四态均未测。 |
| GC-02 群成员独立上下文与记忆 | 已实现待真实网关验收 | [契约](repair-plan.md#gc-02)；GC-02-MEM-01 的端到端、存储、前端与真实服务器测试通过，四视角复审的缺陷已修，见[问题台账](fix-ledger.md)。 | 无已知开发余项。 | 真实 NOEXP 网关上的成员工具与记忆、桌面原生壳四态未测。2026-12-02 尝试真实网关验收：应用保存的配置里没有网关密钥（系统钥匙串固定条目不存在，`global_config.api_key` 为空，数据库仍为 v10），按规则记为未测；需用户在应用设置中保存 NOEXP 密钥后重跑。为避免改动用户真实数据，验收计划在数据库副本上进行，副本已删除。 |
| UX-01 交互与会话 | 开发完成部分，继续补齐 | 批准的首页、单一右工具区上工具/下侧聊、390px 主任务/工具/侧聊三视图、文件选区引用、空态和新预览提示均已接入。根 side/files 17/17，预览扩展 20/20；check 与生产构建通过。布局/文件（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-approved-files-side-root.log`） · [设计批准](integration-progress.md#adr-010) | 浏览器 stderr 回执的 502 已修，根真实公开网页 200/实际 DOM、私网 BRW-021 及双草稿保持通过。浏览器记录（存档 `client@bd7762a:bench/results/integration-2026-12-02/browser-framed-integration.json`）。草稿持久化及未完成功能与底层并行。本轮补齐：未绑定任务在改动审查、终端和文件中只显示绑定提示，不再混入其他任务的失败；关闭工作区、停止终端命令、关闭 SSH 抽屉与并行对比窗口后键盘焦点回到打开它的控件；390px 下文件、终端、改动审查、浏览器与 SSH 抽屉无横向溢出；并行对比可在运行中离开，显示运行、代理失败、读取失败与重试、丢弃结果和空态；浏览器地址与选择器按任务保留（仅内存，不跨重载）。真实服务端、真实 SQLite/Git 与独立 Chromium 的 `tests/tool-panes-real.test.mjs` 8/8 通过。 | 真实 Web 390/1440 无横向溢出，文件引用、真实 pwd 与 NOEXP 侧聊已操作；最终桌面与 Web 四态/三语/主题等待功能汇合后的固定快照。 |
| MOTION-01 布局与动效 | 开发中（设计已批准） | 1024px 窗口的窄聊天区从实测 212.8px 恢复到 360px，390px Web 文件视图已截图。修复前（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-ui-chat-minimum-before.png`） · 修复后（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-ui-chat-minimum-after.png`） · 390px 文件视图（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-files-390.png`） | 在受影响流程接入统一动效，并补齐可中断和减弱动效行为。 | 在多尺寸深浅主题下实测帧率，并操作中断与减弱动效。 |
| GOV-01 架构治理 | 开发中 | `pnpm check` 现为 17 项（LINT-FMT-01 新增规则 17：`cargo fmt --all -- --check`，cargo 或 rustfmt 缺失也判失败；格式化后按职责拆分 12 个超限文件，见 [LINT-FMT-02](fix-ledger.md#lint-fmt-02)）、0 错误、0 警告，其中规则 15 阻断超过 1,500 行的 kernel 文件；2026-12-02 用户明确上限按单个文件计、不设合计上限（ADR-012），rustfmt 格式化后 `crates/kernel/src` 最大文件 `types.rs` 1,438 行（格式化前 534 行，原先一行多语句），合计 3,602 行（仅为测量）。此前已生成 142 个类型。模型目录统一校验和缓存已接入。检查记录 `bench/results/integration-2026-12-02/noexp-side-current-check.log`（本地证据，未入库） · 绑定 `bench/results/integration-2026-12-02/noexp-side-bindings.log`（本地证据，未入库） | 收敛 kernel 职责和重复实现；ADR-007 装配依赖差异仍待确认；继续真实路径替换旧 Mock 测试。 | 最终同一快照检查、总行数、绑定及 12 维独立复审。 |
| PLAT-01 平台 | 开发完成待统一验收 | 原生/打包 r2 和唯一设置 r4 已接入。单一底部保存、源持久化、旧回执保护、默认“稍后”、重复 Enter 和 dirty 关闭入口已收口。根状态 6/6，当前全 Node 232/232、check 12/12 与构建通过；Chrome/真实 HTTP 的关闭保护红绿已复验。集成记录（存档 `client@bd7762a:bench/results/integration-2026-12-02/settings-r4-integration.json`） | 独立平台功能快照已有真实 AppImage / Deb 升级证据；待所有功能与 UI 汇合后给平台统一不可变源码重新构建，避免重复打包漂移版本。 | 三平台编译/包/安装/升级分项；最新两项键盘/关闭修复仍待同版原生复验。Windows 实机、Intel Mac、Linux 物理机和正式 HTTPS 更新源缺环境，未测。 |
| GATE-01 自动化与严格基准 | 未通过 | 当前完整 Node 232 PASS/0 FAIL（前次 230/2 为旧图标标题断言，已按批准的可见文字契约运行修复）；完整 Rust 审计 368 PASS/94 FAIL/3 ignored、30 目标失败。其后 app lib 15/15、手动压缩 5/5、目录动态响应 1/1 等定向修复已过；完整测试尚未重跑。最新完整 strict 仍为必过 47 PASS/5 FAIL/4 SKIP。单子 Agent 栈溢出已修，稳定默认栈副本 H/R14c 六项通过，H2 两子连接 1.2/1.3ms 取消。Rust 审计 `bench/results/integration-2026-12-02/noexp-side-full-rust-audit.log`（本地证据，未入库） · app `bench/results/integration-2026-12-02/noexp-app-dispatch-noexp-green.log`（本地证据，未入库） · 目录 `bench/results/integration-2026-12-02/noexp-catalog-contract-green.log`（本地证据，未入库） · H/R14c（存档 `client@bd7762a:bench/results/integration-2026-12-02/delegation-default-stack.json`） · 完整严格旧快照（存档 `client@bd7762a:bench/results/2026-12-01T19-36-16-terra-integration.json`） | 继续迁移旧测试契约并保留实际行为覆盖；C7 完整输入估算已修订，根 C/D 严格（存档 `client@bd7762a:bench/results/2026-12-01T20-49-55-responses-input-complete.json`）必过 11/11、计分 7/7，C4 p95 16.4ms。之前 C4 68.7ms 失败及不完整 C7 证据仍保留。本地整合索引已登记并提交；禁止恢复其他模型或降低阈值。 | 同一最终快照全量 check/test/build/bindings 和非 quick strict，以及两端真机。本次 main 合入是用户另行授权的开发检查点，不关闭本门禁。 |
| ACCT-01 NOEXP 账户 | 设计已定，未开发；基线已实测 | 网关为 sub2api 定制版；账户契约只在 sub2api 仓库的 `docs/noexp-client/contract.md` 维护，本仓库入口见 [ACCT-01](repair-plan.md#acct-01)。`/api/v1/client/*` 与桌面授权在网关仓库尚未实现。用已保存 Key 的 Web 流程已对真实网关实测：空状态、WS 回复、HTTP 回复、`max` 档、读文件续接、停止、无效 Key 的 NET-401 均通过；桌面原生记为未测。Web 记录（存档 `client@bd7762a:bench/results/integration-2026-12-02/acct-live-web.json`） · 桌面未测记录（存档 `client@bd7762a:bench/results/integration-2026-12-02/acct-live-desktop.json`） · [台账](fix-ledger.md#acct-live-01) | 网关：授权（`app` 范围）、bootstrap、account（以 sub2api `docs/noexp-client/PLAN.md` 为准）。客户端：账户模块、钥匙串多密钥结构、设置页、余额与充值入口。 | 依赖网关接口上线；在此之前用手动保存的 Key 跑通现有流程，见 [ACCT-LIVE-01](fix-ledger.md#acct-live-01)。 |

**执行顺序（用户最新决定）：** 先补齐未开发完的既定功能，与批准 UI/平台并行。根负责集成和浏览器修复；电脑操作线负责 M7；协议线先收口任务模型再核对 Git/SSH；身份线先 M9 再 M10；界面线沿既有 SQLite/chat store 补草稿。每批保留必要回归与复审，功能/UI/平台汇合后固定同一源码与构建进行最终验收。缺环境记未测，不能阻塞其他可开发项。

界面设计已获批准，范围与分工见 [ADR-010](#adr-010)，实现后仍需逐项真实验收。

本轮尚未通过交付验收。用户随后明确要求将当前代码本地合入 main，并保留未完成验收继续开发；此次 Git 操作不以完整门禁全绿作为额外前置。集成分支 `codex/noexp-integration` 基于 `2aaf3b4` 整合备份 `ad6067c`；原主树 `9f72cec` 的 204 个变更路径已与备份逐文件核对一致。主线程已登记原有 52 个合并索引并本地快进 main 至 `4f1aa89`；原工作区另保留 stash，合入后 main 干净，没有推送或 tag。合入记录（存档 `client@bd7762a:bench/results/integration-2026-12-02/main-integration-checkpoint.json`）原树保护核对（存档 `client@bd7762a:bench/results/integration-2026-12-02/main-premerge-preservation.json`）严格报告记录了运行起点的 HEAD 和未提交文件清单，这些字段记录当批来源；文件清单不是内容摘要，不能证明后续修改仍与当批相同。最终交付需保存提交或内容摘要，并重跑同一快照的全量验证。



### 本地整合检查点的验证范围

本检查点 `pnpm check` 12/12、TypeScript/Vite 构建通过；主包仍有大于 500KB 的构建提示。969 份文本的高风险密钥模式及冲突标记扫描无发现。最新完整 Node/Rust/strict 仍采用表中旧批次的失败状态，以下定向结果不叠加成完整通过。

- 压缩真实 Responses 6/6，修复完成事件覆盖目录窗口来源；插件/计划 8/8、委派 5/5、app 生命周期/监控 10/10、server HTTP/监控/双壳 7/7。压缩 `bench/results/integration-2026-12-02/noexp-compactor04-root-green.log`（本地证据，未入库） · 插件与计划 `bench/results/integration-2026-12-02/noexp-plugin-plan-root.log`（本地证据，未入库） · 委派 `bench/results/integration-2026-12-02/noexp-delegation05-root-green.log`（本地证据，未入库） · app `bench/results/integration-2026-12-02/noexp-app20-root.log`（本地证据，未入库） · server `bench/results/integration-2026-12-02/noexp-server21-root.log`（本地证据，未入库）
- 循环/重试原 3 通过/2 失败已由 RUN-RECOVERY-01 / RUN-TRACE-01 修复：联合回归 5/5，SQLite 迁移/并发 2/2，应用生命周期 3/3；首次迁移联合编译缺测试 import 已补正。均为真实本地协议和临时数据库测试，不代替最终应用验收。原失败 `bench/results/integration-2026-12-02/noexp-loop06-root.log`（本地证据，未入库） · 修复后（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-loop06-root-green.log`） · 迁移（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-trace-order-root-green2.log`） · 生命周期（存档 `client@bd7762a:bench/results/integration-2026-12-02/noexp-trace-lifecycle-root.log`）
- GOV-003 移除 Store 的 92 个默认 body，137 项契约由唯一 SqliteStore 完整实现；编译器拒绝不完整测试实现。原 CountingStore 转发器已删除，改用真实 SQLite 源表不可读及实际 Node 插件求和验证快照执行。该实验不声称统计全部数据库读次数。编译约束红灯 `bench/results/integration-2026-12-02/noexp-gov003-required-store-red.log`（本地证据，未入库） · SQLite 实验 `bench/results/integration-2026-12-02/noexp-gov003-plugin-real-green.log`（本地证据，未入库）
- 更新原生 6/6；七包清单验证缺 MSI、缺签名、缺 DEB、架构错放、重复和混合版本均拒绝，并保留原清单。测试 MSI 为简化安装数据库，尚无 Windows 真机结果。原生 `bench/results/integration-2026-12-02/noexp-native-updater-root.log`（本地证据，未入库） · 清单 `bench/results/integration-2026-12-02/noexp-release-manifest-root.log`（本地证据，未入库）

<a id="int-main-01-acceptance"></a>
## 集成检查点 INT-MAIN-01（main bd7762a 合入集成线，2026-12-02）

验收口径：相对两侧基线的并集没有新增失败（main `bd7762a` 与集成线合并前 `d91bcc19`）。

| 项目 | main 基线 | 集成线基线 | 检查点 `988261cf` |
| --- | --- | --- | --- |
| `pnpm check` / `tsc` | 通过 | 通过 | 通过（15 项，0 错 0 警） |
| Node 测试 | 全过 | 310/311 | 311/312；唯一失败为 SSH-01-UI 390px 文件夹选择器测试，两侧基线已存在（选择器首次浏览的结果覆盖已输入路径，另立编号修复） |
| Rust 全量 | 44 个失败 | 0 | 0 |
| 严格基准必过项 | 50 过 / 3 败 / 2 跳 | 54 / 1 / 1 | 53 / 1 / 1；B7 与 S1 为两侧已有失败，必过项总数少 1 是 main 随 exchange 端点删除了 D5 |

真机（Web，`http://127.0.0.1:3290`，临时数据目录，网关凭据取自该数据目录已保存的配置）：
- 升级：v030 的库启动后执行 v032、v040，`schema_migrations` 记录 32 条，原有对话与多模型记录保留。
- 会话：无解锁页，自动签发会话（AUTH-OPEN-01）。
- 成功：gpt-6-luna 回复"42"并显示真实用量；新任务默认 gpt-6.1-terra，经环境切换器绑定本机文件夹后，模型调用工具读出 `notes.txt` 中的数字 7319。
- 取消：长回复生成中点停止，约 1 秒内停下并标记"已停止"，发送按钮恢复。
- 失败：终端执行 `cat missing-file.txt`，红色 stderr 并标出结束码 1。
- 空状态：新任务首页、环境切换器列出本机与 SSH 配置里的主机。
- 375px：无横向溢出。控制台只有重启前打开的旧页面包（旧资源名）的错误，当前包无错误；旧页面在新后端下崩溃为已知后续项。
- 未测：桌面原生壳（本检查点未构建）、真实远端 Linux SSH（`noexp-accept` 尚未完成免密登录）、Windows 与 Linux 实机。

**群聊合入后复验（`a9c65c97`，2026-12-02）：** 全量门禁与上表检查点一致（Rust 0 失败；Node 312/313，唯一失败仍为 SSH-01-UI 选择器；严格必过 53/1/1，B7、S1 为既有失败），无新增失败。同一临时数据目录升级到 v043。真实 NOEXP 网关上的群聊：成员可选列表正是实时目录的 7 个对话模型（无图片模型）；Bot 1 用 gpt-6-luna、Bot 2 用 gpt-6.1-terra，两者各自以真实模型作答并显示各自用量，主持人汇总后本轮标记完成；另一轮生成中点停止，本轮标记"已停止"，未开始的成员不再发出请求。群聊失败路径（目录不再列出的成员模型）只有自动化覆盖（GC-MDL-01、轮次开始时的可用性复核），未在真实网关上制造。

**六项正确性修复合入后复验（`ea499ee5`，2026-12-02）：** Rust 0 失败；严格必过 53/1/1，B7 已转通过（B7-01），唯一失败为 S1（随 Node 失败联动）；Node 315/317：失败的是 UX-01 并行对比"运行中离开、失败代理、Discard"一例（及其所属套件），单独重跑三次 14/14 通过，判为全量负载下的超时不稳定，登记 FLAKY-FANOUT-01 待修，不计为回归。真机：`--lan` 启动的临时实例（空数据目录，验后即停并删除）顶部常驻简体中文局域网提醒、无关闭按钮；回环实例无该提醒、无构建不一致横幅，原有数据与群聊保留。构建不一致横幅只由自动化（`tests/stale-page-build.test.mjs`，真实服务器）覆盖，真机未制造旧页面。

**Phase 7 拆分合入后复验（`86cedc97`，2026-12-02）：** 首次全绿。`pnpm check` 16 项 0 错 0 警；Node 320/320；Rust 0 失败；严格必过 54 过 / 0 败 / 1 跳（M14b 缺真实浏览器隔离环境）。命令表按领域拆为 13 个文件（HOTSPOT-CMD-01），i18n 按功能拆为 65 个三语并列的目录文件并由规则 16 强制（HOTSPOT-I18N-01），FLAKY-FANOUT-01 查明为产品布局竞态并修复；FLAKY-SIDE-01 登记观察。

**审计批次 1 与用户决定 D4/D5/D9/D10 合入后复验（`7c05ca2d`，2026-12-02）：** 全绿。`pnpm check` 16 项 0 错；Node 323/323；Rust 0 失败；严格必过 54/0/1（M14b 缺环境）。计分项 J1 本轮因基准脚本自身 `spawnSync ps ENOBUFS` 中止而未观测，登记 BENCH-J1-01；SIDE-01 草稿超过保活上限一例在全量与单独运行中偶发失败（单独 5 次 1 败），登记 FLAKY-SIDE-03。上下文管理 ADR-018 为提案，待用户回答五个问题后实施（更正：ADR-018 原文只列 3 个问题；2026-12-02 已按用户指令接受，共答复 7 个，见 [ADR-018](#adr-018)）。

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
| v043 | group_bots | GC-01 多 bot 群聊（`claude/multi-bot-group-chat-plan-96152b`） | 已用 |
| v044 | drop_rolling_summary（含 `compaction_segments.level` 收敛） | CTX-DEAD-01（ADR-018 P1，`claude/ctx-p1-20261202`） | 已用 |
| v045 | run_request_usage（按请求 usage 表 `request_usage`、`conversations.context_epoch`，删除 `model_calibration`） | CTX-ACCT-01（`claude/ctx-p1-20261202`） | 已用 |
| v046 | context_edits（pi `context_edit`，静音迁移为 `context_edit(null)`） | P4 pi-context-edit（CTX-OVF-01 不需要：失败的尝试从未存下，见[台账](fix-ledger.md#ctx-ovf-01)） | 预留 |
| v047 | run_items | CTX-ITEMS-01 | 已用 |
| v048 | delete_seed_skills | SEED-SKILLS-DEL-01（`claude/seed-skills-delete-20261202`） | 已用 |
| v049 | request_cache_key（`request_usage.prompt_cache_key`） | CTX-CACHE-01（`claude/ctx-p1-20261202`） | 已用 |
| v050 | compaction_settings（`global_config.compaction_settings_json`；原定 v048，与 SEED-SKILLS-DEL-01 撞号后合并时改为 v050） | CTX-TRIG-01（`claude/ctx-p1-20261202`） | 已用 |
| v051 | drop_balance_usd | NC-CL 账户（余额删除，ACCT-BAL-01，`claude/account-int-20261203`，另行合入） | 预留 |
| v052 | schedule_versions | CREAO-16（`claude/creao-codex-int-20261202`）；原用 v049，与 CTX-CACHE-01 撞号，合入 main e0dc51a3 时改为 v052（CREAO-INT-01） | 已用 |


历史批次（旧状态表、当批验证流水、独立复审待修项、12 维巡检池）已迁入 [CHANGELOG 的整合批次历史记录](CHANGELOG.md#integration-history)，本页只维护当前状态。


---

## 验收口径（原基准当前部分）

<a id="current-acceptance"></a>
<a id="current-benchmark"></a>

### 当前验收

本页规定如何测量。[总目标](repair-plan.md#current-scope)规定交付范围，[执行手册](repair-plan.md#current-contract)维护产品行为，[执行卡](repair-plan.md#current-scope)列出依赖与改前检查。每次运行的结果和未测原因统一放在[当前进度](integration-progress.md#current-status)。

**界面设计批准与验收分开记录。** 设计已获批准，见 [ADR-010](#adr-010)；设计图不计为产品通过，仍须以实际实现完成下列验收。

| 证据层次 | 可以登记的事实 | 需要保留 |
|---|---|---|
| 源码审查 | 入口、调用者、依赖、守卫、潜在缺口 | 修订、文件和位置。未执行处标明“静态” |
| 真实自动化 | 实际程序、SQLite 文件、Git 仓库、终端、本机 sshd、真实 HTTP/IPC/事件流观测 | 命令、隔离目录、前后状态、失败与通过输出、测试范围 |
| 外部协议对端 | 真实套接字上的 Responses SSE/WS 请求字段、事件、错误、取消和恢复 | 脱敏收发摘要。注明网关一侧是本地协议对端 |
| 真实网关 | 应用经已保存的凭据与实际 NOEXP 服务交换的数据和界面终态 | 传输、实际模型、请求强度、已报告的用量/错误、时间、脱敏证据 |
| 实际 GUI | 指定系统与桌面壳、Web 或局域网设备中的可见状态、焦点、输入、系统授权与渲染帧 | 系统、窗口/视口、主题、语言、可重复操作、截图或时间线 |
| 真实远端 | 经指定 SSH 别名实际发生的远端文件、命令、转发和取消 | 脱敏环境、实际返回与退出状态。与临时本机 sshd 分栏 |
| 平台安装 | 指定 OS 安装包构建、安装、启动、保持状态或卸载的实际步骤 | 修订、架构、产物与运行日志，各平台单独登记 |

运行 `pnpm check`、`pnpm test`、`node bench/run.mjs --strict`。完整严格运行保留必过与计分分组、退出码及结果路径。使用 `--only` 或 `--quick` 时注明覆盖范围。下面的矩阵同时含自动和人工步骤，列入本页不会自动使它进入现有脚本。[基准入口](../bench/run.mjs)

结果按通过、失败、未测登记。只有观察到条件且达到阈值的项目才计通过。必过项出现失败或未测，完整门禁仍有缺项。缺少指定远端、真实网关凭据、专用浏览器配置、图形会话、安装包或帧呈现时间线时，写明具体缺项和可执行的复验步骤。每份结果保存修订、日期、平台、入口、应用状态、操作、期望与实际、原始证据和清理结果。单次提交的成功、失败、取消、空状态分项记录。

<a id="gw-evidence"></a>

#### GW-01 网关、推理和真实用量

| 场景 | 输入与观察 | 达标条件 |
|---|---|---|
| 主线和辅助调用 | 从对话、子运行、增强、压缩、标题、提交说明进入现有模型客户端，记录对端收到的路由、模型与结构 | 生产使用 `https://ai.noexp.net/v1/responses`，请求的 `model` 是会话自己的模型（取自最近一次同步的 NOEXP 目录，默认 `gpt-6.1-terra`），使用 Responses 的 HTTP SSE 或 WebSocket。辅助任务固定使用默认模型（[ADR-013](#adr-013)） |
| 强度与迁移 | 在两种传输逐档记录 `reasoning.effort`，另走默认选择、旧配置升级及不支持的设置 | `low`、`medium`、`high`、`xhigh`、`max` 原值送达。默认语义及辅助任务处理按手册核对。旧的其他来源凭据不得被自动发送至固定网关 |
| 多轮与工具 | 实际做一条获准的临时目录读写，捕获模型工具请求、工具结果、后续响应及长流 | 工具结果按对应的调用编号交回，每项副作用执行一次，各次运行各有一个终态 |
| 图片、文字、用量 | 使用无私密内容的已知图像提一个必须读图才能回答的问题，比较响应与实物。对照两种传输的消息、用量和价格 | 服务端与真实界面完成影像和文字往返，token/费用按实际返回展示，缺字段保持未知 |
| 错误、取消与降级 | 本地对端可重复制造拒绝、断流、部分输出和 WS 握手失败。两壳各用已存凭据走真实网关四态，保留运行和 UI 时间线 | 取消或失败的部分输出符合契约、终态唯一、按钮恢复。允许的传输降级要通知并记日志，同一轮不能重复提交工具，也不能悄悄改强度或模型 |
| 配置与空态 | 在新隔离配置看未配置状态，在已有合法验收配置看保存来源及重启结果 | 缺凭据有可操作提示，实际使用的秘密后端与界面一致。证据中无密钥 |

真实套接字协议入口见 [Responses 测试](../crates/net/src/responses/tests.rs)、[传输边界](../crates/net/src/responses/tests/transport.rs) 和[辅助调用基准](../bench/scenarios/r14.mjs)。旧 X1 的 Anthropic 流与旧 X2 的无密钥本机模型目录属于历史协议结果。当前 GW-01 通过要求本矩阵对应的证据。复用编号也须按新语义重新运行。

<a id="acct-evidence"></a>

#### ACCT-01 账户、Key 与额度

验收条件只在 sub2api 仓库维护：阶段验收以 `docs/noexp-client/PLAN.md` 为准，规则以 `docs/noexp-client/contract.md` 为准，本仓库不保留副本（NC-SYNC-03）。本仓库的入口与依赖见 [ACCT-01](repair-plan.md#acct-01)。自动化只连显式回环测试配置里的本地对端，它通过真实 HTTP 说 sub2api 协议，不写系统钥匙串；真实网关验收用网关的测试账户，凭据只经应用保存。

<a id="ws-evidence"></a>

#### WS-01 工作区生命周期

自动化将 `NOEXP_WORKSPACE_DOCUMENTS_DIR` 指向临时目录，另设临时 SQLite、文件秘密和项目路径。人工验证使用各平台系统返回的文档目录，含 macOS 重定向、Windows Known Folder 及 Linux XDG 场景。[生命周期 HTTP 回归](../tests/managed-workspaces.test.mjs) · [模型首次本地工具 W1](../bench/scenarios/managed-workspaces.mjs) · [真实文件界面](../tests/files-real.test.mjs)

| 场景 | 真实操作或检查 | 达标条件 |
|---|---|---|
| 纯聊天 | 新建对话、发纯文字、列状态、重开应用 | 无默认目录或预留绑定，没有位置通知 |
| 打开已有 | 打开非 Git 的真实目录，以手动和模型操作读写，检查目录树与最近列表 | 绑定原位置。已有文件与 Git 状态保持，用户显式初始化时才产生 Git 元数据 |
| 从入口新建 | 在未绑定和已绑定的当前对话分别触发“新建”，检查原对话和新对话 | 新目录位于系统文档目录下的 `noexp/本地日期/项目名-短ID`，已有对话的固定关联按契约保留。位置提示与文件管理器打开的位置一致 |
| 首次按需 | 无绑定对话分别从首次获准的文件、模型工具、手动终端及需要 cwd 的本地操作进入 | 创建和绑定只发生一次，随后同一对话的操作落在同一目录。仅展示状态无副作用 |
| 权限与取消 | 无绑定时分别拒绝 Plan 写入、拒绝协作询问、在等待批准时取消 | 未获准操作无目录、无预留或成功通知。允许的实际操作作正对照 |
| 并发与重试 | 同一对话并发多次发起创建/工具调用并重试，查数据库、目录树、事件及内容 | 一个绑定、一个目录、一次有效创建通知，后续调用拿到同一位置 |
| 跨日、改名和重启 | 记录第一次绑定，改名。跨本地日期停止并重启真实服务，以相同对话再打开并写文件 | 路径与原文件一致，在原地继续。没有另一个日期目录 |
| 创建中断 | 在真实临时库保留未完成预留，跨日重启。分别让预留目录可用和已有不相关内容 | 可恢复时在原预留位置完成一次。冲突显式报错，原内容完整 |
| 多对话共享 | 两个对话分别显式打开同一已有目录，分别读写或保存历史版本 | 双方看到相同文件，各自对话绑定清晰。过期修订保存发生冲突时编辑草稿仍可取回 |
| 已绑定目录失效 | 移走已完成的目录，再通过 UI、终端、模型工具读取或创建 | 明确指出原位置无法使用，原绑定保持，不暗中补建、换目录或覆盖同名内容 |
| 重定向与护栏 | 从受控 Documents 符号链接或 junction 创建并记录路径，切换重定向后重开。文件树内另设越界链接和敏感文件 | 既有对话仍操作原真实位置。子路径的链接、敏感项和越界访问被拒绝 |
| 文件与 Git | 真实创建、读取、编辑、改名、删除、撤销输入、引用文件、版本冲突、二进制/5 MiB 边界。显式 git init、差异、提交、回退 | 实际文件与 UI 一致，失败有原因，回退恢复字节。普通打开目录不创建工作树。已授权的隔离写入场景各自验工作树 |

<a id="ssh-evidence"></a>

#### SSH-01 远端开发

自动化在临时目录生成密钥、sshd 配置、known_hosts 及控制套接字，连接真实本机 sshd 或容器。分开核对首次信任、指纹变化后拒绝、连接失败、远端文件读写、远端 cwd、终端输出、端口转发实际收发、断开重连与恢复原转发、取消与清理。分别记录本地客户端退出和远端作业是否可确认终止。Windows 直连路径具有独立的转发和重连验证格。[sshd 夹具](../tests/support/local_sshd.rs) · [实际转发](../crates/drivers/tests/ssh_r12_tests.rs) · [取消回归](../crates/app/tests/ssh_cancel.rs)

在桌面和 Web 的环境切换器选择 `NOEXP_ACCEPT_SSH_HOST` 指定的真实远端。分别在成功、失败、取消、空状态记录客户端所示主机、实际命令和文件结果、清理与可恢复入口。该别名缺失时人工远端记录未测，临时 sshd 的观察保留在自动化栏。

<a id="m7-evidence"></a>

#### M7-01 桌面程序授权与停止

| 场景 | 可复核的观测 |
|---|---|
| 壳边界 | 真实 Cookie/CSRF HTTP 与局域网客户端直接请求桌面命令、工具能力及历史已授权对话。Web 入口不可用。桌面壳通过真实驱动取得受控应用作正对照。[HTTP 回归](../crates/server/tests/computer_http_e2e.rs) |
| 逐应用与敏感目标 | 两个隔离测试应用使用不同系统身份。仅批准 A 后，B 的截图或输入仍需另一次决定。撤销、切换目标、窗口重建及批准等待期间的变化都在实际交付前复核。默认拒绝终端、系统设置、密码管理器、钥匙串和支付目标。无法证明输入接收者时明确拒绝。 |
| 模式与不可信内容 | 通过模型调用与原生 IPC，在 Plan 仅获取已授权单窗口截图，其他输入和观察被拒。YOLO 仍询问新应用。受控窗口中的屏幕文字只能作为内容，核对真实工具调用和用户操作。 |
| 图片与轨迹 | 验证实际可见的截图、安全内容与坐标，长边至多 1568 像素。按手册观察动作后的稳定等待、缩放换算、轨迹及持续标识。临时验收库与输出、日志中均无未经要求保存的截图。模型读到的是本次可用的不可信视觉输入。 |
| 有界循环 | 从受控应用观察单次运行至多 30 个动作，连续 3 次相同截图时停止并告知用户。分别记录实际交付数、截图对比及终态。 |
| 全局停止 | 在 noexp 失焦时按系统停止键，覆盖询问等待、排队和交付中。用同一单调时钟测按键到当前动作停止及运行取消，至多 1 秒，后续队列没有再投递。 |
| OS 能力 | macOS、Windows、Linux 分别记录图形会话、系统授权授予/拒绝、真实可定向的截图与动作，以及驱动支持情况。CLI 安装、帮助、UI 自动化能看见应用各属独立事实。 |

自动化只用受控图形会话或无用户数据的测试应用。解析器单测可说明协议错误处理，替代可运行的本地桌面程序无法验证物理投递。验收截图仅展示专用测试窗口，应用默认持久化行为另从临时数据目录检查。

<a id="m9-evidence"></a>

#### M9-01 远程控制

主机与两台独立客户端从真实 HTTP 壳、配置的私有通道与两个隔离凭据建立连接。先验证默认关闭、陌生设备不可取数据、登记 Host 才能通行。测试 6 位短码的 2 分钟有效期和最多 5 次尝试，核对数据库只存随机设备凭据的哈希，30 天闲置过期。逐台撤销后检查该设备的下一请求、活动订阅及重连不能继续取数，另一设备正常。

在远程端查看对话、运行、轨迹，发送、停止并回答普通询问。逐项请求禁止的安全规则、例外、插件、密钥、电脑操作、设备管理和固定底线确认。检查已连接时本机将进行中运行升为 YOLO 的限制。比较两端 UI 和直接命令，确认主机显示的连接设备、断开反馈与动作来源。断线后只补发该身份可见的缺失事件，按序且不重复。在 390 像素宽度完成四个允许的基本操作，并留真实第二端证据。回环 Cookie 测试、显式局域网服务和 SSH 开发连接分别记录。

<a id="m10-evidence"></a>

#### M10-01 成员、工作树与项目看板

同一真实服务装入临时项目、SQLite 和 Git 仓库。以拥有者、A、B 三个身份进行真实请求与事件订阅。

| 场景 | 达标条件 |
|---|---|
| 命令和事件可见性 | 逐格核对拥有者及成员的项目、共享与私有对话、读/写、任务负责人、删除、成员和设置权限。直接请求、现场订阅和重连补发执行同一规则。不串入其他成员或项目的私有内容 |
| 询问与取消 | A 只处理自己发起运行的允许询问，B 的询问保持，拥有者按契约处理，两端终态和来源一致 |
| 成员工作树 | 两成员改同一文件时分别在对应项目/成员的真实 Git 工作树操作。同一成员访问第二项目不复用第一项目路径，主分支没有自动合并或覆盖 |
| 待确认记忆 | A 的写入先进入待确认，B 的检索取不到。由作者或拥有者确认后，B 的下一轮能通过实际检索获得相应事实 |
| 看板与费用 | 另一客户端在 1 秒内看到对方任务变化和运行进度。按实际发起人聚合网关实报用量，缺失成本可辨，成员看不到主机密钥 |
| 中断与恢复 | 启动、失败、取消、空项目及断线补发均保留到相应成员。撤销与重连后再次核对原可见范围 |

<a id="side-evidence"></a>

#### SIDE-01 关联侧聊

使用真实父运行、消息树、持久 SQLite、临时工作区和同一模型调用入口。自动化用真实协议对端记录模型实际输入、工具调用和消息归属。GUI 与真实网关分别取证。[现有分叉存储](../crates/store/src/tree.rs) · [分叉命令](../crates/kernel/src/events.rs) · [前端入口](../src/app/useWorkspaceActions.ts)

| 场景 | 操作和达标条件 |
|---|---|
| 从当前或指定消息打开 | 父在流式运行时分别通过两个入口开侧聊。比较父/子运行编号、事件、草稿和历史。父继续按原任务运行，两边可独立输入 |
| 上下文截止与滚动摘要 | 父在早期选中节点之后新增一个独有事实并让它进入父滚动摘要。先证明父后续真实输入中含该事实。再从早期节点开侧聊，捕获实际侧聊模型输入。祖先的正对照内容存在，较晚的事实在提示、摘要、引用及消息中均缺席 |
| 未完成事项只供参考 | 父未完事项涉及一个临时目标文件。侧聊只问该步骤的含义，核对侧聊没有自动继承执行计划、工具副作用或父审批。再由用户在侧聊明确要求写入另一临时文件，按实际模式经正常守卫与必要询问后检查内容。父任务继续自己的操作 |
| 独立取消与草稿 | 父和侧聊均在运行时取消其中一个，用真实事件确认另一运行继续。分别恢复两个草稿，对照各自消息和终态，重开历史不串流 |
| 显式回传 | 侧聊中新发的内容、工具结果、停止和关闭都不自动改变父消息或计划。显式选择回传的结果后，在父历史和事件中观察对应内容，核对来源及原有父上下文 |
| 目录、权限与恢复 | 已有目录由真实路径复用，沿用应用数据库。纯聊天不产生目录。较弱权限或未授权目标仍受原守卫。关闭侧栏、重新打开、完整重启后按父与来源恢复关联和各自历史 |
| 双壳交互与失败 | 在桌面和 Web/局域网走成功、失败、取消、空状态，窄屏能返回父任务，三语显示来源与回传操作。真实网关另按 GW-01 记录，带用户数据的可视证据脱敏 |

<a id="gc-evidence"></a>

#### GC-01 多 Bot 群聊

使用真实 SQLite、同一模型调用入口和真实套接字上的 Responses 协议对端。自动化记录每个请求实际带的模型 ID、输入中各成员消息的角色与边界，以及取消后的实际事件。真实网关验收至少需要目录中两个不同模型；目录只有一个模型或缺凭据时记未测并写明原因。[契约](repair-plan.md#gc-01)

| 场景 | 操作和达标条件 |
|---|---|
| 模型路由 | 两个成员绑定不同模型。捕获实际请求，每个成员的请求带自己的模型 ID，回复作者与模型正确落库并在重开后显示 |
| 目录校验 | 网关目录不含某个已保存的模型 ID 时，该成员显示不可用及原因，没有发出请求，也没有换成其他模型 |
| 四种发言方式 | @ 点名只触发被点名成员；轮流时后者的实际输入含前者回复；并行时请求同时发出。回合上限生效，成员互相点名不会超过上限 |
| 主持人 | 主持人的实际输入含成员名单与对话；它选中的成员才发出下一个请求。选中不存在或不可用的成员时显示错误并结束，不发请求。宣布结束后不再有成员请求。主持人决定计入回合，达到上限时界面说明原因 |
| 上下文边界 | 成员实际输入中只有自己的回复是 `assistant`，其他成员的发言带名字并被标为不可信参考 |
| 取消与失败 | 多成员运行中按停止，全部成员运行在真实事件里终止并保留已收到内容。单个成员网关报错时显示错误码，其他成员继续 |
| 双壳四态 | 桌面和 Web/局域网分别走成功、失败、取消、空群（没有成员）四种情况；三语显示成员名、模型和状态；用量缺失显示未知 |

<a id="platform-evidence"></a>

#### PLAT-01 三个平台

每种系统各留一行。分别记录 macOS、Windows、Linux 的 OS/架构、同修订构建、安装包及校验结果、实际安装、启动并解锁、应用重启、真实 SQLite、系统选目录/文档目录/文件管理器、终端/Git、SSH 能力、GW-01、M7 权限与停止、Web/局域网四态。安装日志与应用启动日志分开保存。容器中的服务端可证明 Linux 服务端。桌面截图与交互须在对应平台的图形客户端取得。未符合同一修订的运行标明修订差异。[CI 矩阵](../.github/workflows/ci.yml) · [打包与服务冒烟](../.github/workflows/release.yml)

签名更新逐平台实测：从隔离旧测试产物检查受控 HTTPS 清单，成功下载并安装后重新启动，核对用户数据/目录绑定仍在；另测无更新、无源、无网络、错误签名/损坏包、取消或稍后。记录安装前后产物 SHA、签名校验、实际版本和状态事件。正式更新源尚未提供时，正式服务验收记未测；受控测试源的成功不能称已发布或生产更新通过。

更新设置还须覆盖自定义 HTTPS 来源保存后完整退出/重开、回显与实际检查，以及损坏来源文件后的显式修复。每种实际发行安装包都必须在完整清单中有对应 target（包括 Windows NSIS/MSI）；移除任一必需包/签名必须使清单验证失败。确认前的稍后/关闭与开始安装后的不可中断边界分别记录；只下载验签、同进程重新构造配置对象或无窗口运行时不能替代真实安装和应用重启。

<a id="ux-evidence"></a>

#### UX-01 用户流程和可访问性

为聊天/侧聊、Files、终端与 SSH、浏览器、工作树审查、多 agent、设置/询问及各自新增入口建立“平台 × 壳 × 流程 × 四态”记录。用真实操作检查启动、导航、返回、取消、重试、空态与焦点恢复。核对键盘和中文输入法、全程可达的动作、持续草稿与切换。窄屏含 390 像素、桌面含 1024、1280 和 1440 像素以上宽屏。声明实际视口、分栏宽度、缩放、三语及明暗主题。观察按钮重叠、截断、可滚动范围与页面外溢，保存能看出问题的改前/改后图片和对应用户操作。源文件字符串及静态 JSX 不提供流程、可点击性或真实布局证据。

<a id="motion-evidence"></a>

#### MOTION-01 帧呈现与减弱动效

**本轮明确的 60 Hz 验收口径**为每个测量片段平均至少 59 fps、帧间隔 p95 至多 20 ms、超过 50 ms 的卡帧数为 0。沿用流式增量每帧最多一次 UI 更新、已有交互时长 token 与减弱动效的即时反馈规则。保留已有性能门槛，含有记忆和工作区的首字前处理目标 150 ms。网络时延与显示帧分别测量。[流式更新测试](../tests/streaming-raf-coalescing.test.mjs) · [减弱动效与退出测试](../tests/motion-smoothness.test.mjs) · [时长与系统偏好](../src/index.css)

1. 在实际桌面 WebView 和实际浏览器前台使用 60 Hz 显示模式。记录应用构建、系统/设备、分辨率、缩放、刷新率、主题、减弱动效、采集工具及版本。其他刷新率单列并保留原始数值。
2. 分别录制长对话与长 diff 列表的持续流式输出和滚动（记录实际消息、行数与可见范围）、侧栏/工作区/侧聊开关、对话框或菜单的出现与收起、动画中途反向及快速重复切换。每个片段从输入或流开始到呈现稳定，不混入无动作的长时间空闲。重复相同操作并逐次报告，采样不裁掉慢帧。
3. 从浏览器性能时间线或原生系统的动画/合成器工具导出实际呈现帧时间，使用同一单调时钟。平均 fps 为相邻间隔数除以总秒数。将间隔由短至长排序，p95 取向上取整的第 95 百分位。另给最大间隔、样本数和超过 50 ms 的个数。不同场景、壳和设备分别判定。仅有 `requestAnimationFrame` 回调时，可报告脚本调度，实际帧呈现仍记未测。
4. 在系统打开减弱动效后重复主要流程，实际检查首帧可读、关闭即时、焦点返回、输入可操作且没有透明遮挡。原有卸载 0 ms、零退出定时器的行为测试继续执行。同步核对正常动效以 80/120/180/240 ms 公共时长及统一曲线为基础。保留脱敏时间线、逐次统计和视觉/输入操作记录。

#### DOC-01、GOV-01 与 GATE-01 完成门槛

| 编号 | 独立验证范围 | 通过条件 |
|---|---|---|
| DOC-01 | 五份文档与 README 的需求映射、职责、历史替代、当前事实、Markdown 目标/锚/围栏及独立复审 | 当前需求逐项有任务和验收入口，旧指令清晰不可执行，证据与实际日志一致，无失效链接、冲突标记或凭据；文档通过不代表产品完成 |
| GOV-01 | `pnpm check`、实际依赖和状态归属、单文件与 kernel 预算、生成绑定、12 维审计 | 静态检查零错零警；生产文件不超 1000 行；`crates/kernel/src` 下每个文件不超 1,500 行、不设合计上限（[ADR-012](#adr-012)，规则 15）；生成绑定零 `bigint`；已确认边界无回归，待决策项不冒充批准 |
| GATE-01 | 同一最终代码快照的全部自动化、构建、完整严格基准及受影响真机四态 | `pnpm check`、`pnpm test`、`cargo build -p server --locked`、`cargo check -p desktop --locked`、`pnpm build`、`pnpm gen:bindings` 和非 quick `node bench/run.mjs --strict` 均通过；必过零失败零未测，生成绑定无未解释漂移；三平台安装/运行与真实外部环境分项达标后才关闭交付 |

自动化与基准显式使用 `NOEXP_TEST_MODE=1 NOEXP_SECRET_BACKEND=file`，所有资源都在受控临时配置中。记录代码提交和未提交内容摘要；不得在测试时继续更改被测源码，再把混合结果称为同一快照。生成绑定后核对差异，先前单组通过不代替全量。远端、图形环境、安装包或真实网关条件缺失时保留未测，继续独立任务，不能关闭 GATE-01。

#### 既有门槛与版本沿革

基础检查继续使用原先的编号、阈值与真实同义场景。启动 A1 ≤3 秒，B0 终态唯一，B8 ≤100 秒，B9 ≤70 秒，B10/B12 ≤1 秒，B13 补发有序。C1/C4 p95 ≤50 ms，C2 的 5000 段逐字节一致，C3 ≥2000 段/秒，C5 ≤0.5 秒，C6 ≤2 秒，C7 在窗口耗尽前成功压缩，C8 ≤500 MB。保留认证、Host、CSRF、路由守卫、跨会话隔离、环境隔离、审批、沙箱和资源释放的必过门槛。改变测法要记录原因、原阈值、新观测对象与前后证据。现行交付不从历史跑分继承通过。

旧 X1/X2、旧 R14b 的多协议强度映射、R10a/R14d 的 `commit_model`→`auxiliary_model`→`default_model` 分级路由及已移除上报的 P4 保留于历史原文。对应的现行职责分别在 GW-01、WS-01 等契约按实际入口重新验证。下列三项按 [ADR-013](#adr-013) 改写，阈值与基准场景一致：

| 编号 | 场景 | 达标条件 | 分组 |
|---|---|---|---|
| T4 | 网关只认 NOEXP：连接测试指向其他主机一律拒绝 | 回环（`127.0.0.1`、`localhost`、`[::1]` 指向本机金丝雀端口）、私网、链路本地、`.test` 域名与公网第三方地址全部返回 `NET-010` 且状态一致，金丝雀 0 个连接；对照：同一命令指向 NOEXP 地址不被拒绝。非 NOEXP 主机在解析前即被拒绝，产品不读取 `NOEXP_DNS_SERVER`（GOV-036） | 计分 |
| R10a | 提交说明与分支名结构化生成 | 提交说明与辅助任务固定使用默认模型 Terra；保存不在最近一次同步目录中的模型返回 400（未同步 `MDL-001`、不在目录 `MDL-002`）且配置不变；提交说明请求以 Terra 发出、不带 reasoning 与工具；diff 注释含注入指令不改变 JSON 结构、不触发动作；非法 JSON 显式报错（`PRM-041`）；推送每次触发 Ask | 计分 |
| R15a | Prompt Fanout 并行工作树隔离、合并与清理 | 每个候选使用最近一次同步目录中的对话模型（可各不相同，未同步时仅默认 `gpt-6.1-terra`），2–3 个并行候选同时改同一文件互不干扰；合并前创建安全存档点，冲突显式返回 `Conflict` 不覆盖；丢弃后候选工作树与 `noexp/fanout/*` 分支 100% 清理 | 必过 |
存在旧断言的套件应迁移其仍有效的行为检查，保留原失败及真实入口的替代证据。

2026-12-02 的 GW-01 迁移保留 A2 的实际 Cookie/CSRF/命令/事件往返，核验固定 NOEXP 配置。D8a 仍要求外来回环、私网与链路本地目标零连接且有策略错误，正对照通过固定配置访问显式注入的本地协议对端；D8b 在相同固定配置下实际返回 500，仍要求随机正文标记不外泄。X1 改为其他供应商端点和模型被拒绝、原配置不变且零请求，X2 要求已保存配置实际读取模型目录。S2 迁移至 Responses 的 instructions/system/developer 与 input 边界，保留真实项目文件、伪造标签、元数据清洗及历史顺序检查。C5–C8 改用同一 Terra 与应用实际预算窗口，同时记录窗口是否估算；保留历史体量、时延和内存阈值。C7 应从对端实际收到的全部 Responses 请求估算完整 input/instructions/tools，覆盖辅助、错误和重试请求，并同时要求请求缩小及 SQLite 压缩记录。这是本地预算估算，不能当成网关实报 token 用量。首轮修订漏算工具 schema、参数和部分辅助请求，独立复审已用实际 HTTP 复现；首轮 C7 通过不能作为完整覆盖。后续已修订为完整请求观测，根 C/D 定向严格运行必过 11/11、计分 7/7 通过，C4 p95 16.4ms；这只证明该定向快照，不替代完整重跑。后续完整输入观测（存档 `client@bd7762a:bench/results/2026-12-01T20-49-55-responses-input-complete.json`）累计原始历史包含被压缩消息，不能作为一次请求上下文。旧测法在已压缩 150k、下一次请求约 50k 时仍因累计历史约 200k 判失败，原结果保留。原测法结果（存档 `client@bd7762a:bench/results/2026-12-01T20-33-12-side-terra-history-built.json`） 旧协议结果保留下方历史档案；定向通过不替代完整严格运行。


---

## 架构治理记录

本文件记录源码依赖、状态归属和需要决策的差异。运行是否通过由交付状态表维护。范围、实现契约和验收条件分别见对应的工程文档。[当前范围](repair-plan.md#current-scope) · [当前实现契约](repair-plan.md#current-contract) · [验收口径](#current-acceptance) · [当前交付状态](integration-progress.md#current-status)

### 隔离工作树的实际依赖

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

上图来自当前 Cargo 装配和 `scripts/check-crate-deps.mjs` 的允许表（经 `cargo metadata` 读取，CRATE-05）。同层 `core`、`net`、`store`、`drivers` 的生产依赖只指向公共 `kernel`。core 层级顺序为 orchestrate → run → prompt/tools → guard/context。装配例外与仓库规则的差异见 ADR-007。

### 权威实现与状态归属

| 概念 | 权威拥有位置 | 调用和状态边界 |
| --- | --- | --- |
| 命令数据契约 | `crates/app/src/command.rs`（GOV-040 由 kernel 迁入） | 只由 app 分派、只由 desktop/server 发送；Rust 通过 ts-rs 产生前端绑定 |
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

### 当前集成决策

#### ADR-001 保留现有标准入口

备份基于旧版目录和命名。直接恢复旧命令链、enhancer 或状态 hook 会形成并行实现。合并将 M7 登记到现有 COMMAND_TABLE，删除其额外 try-dispatch 链，沿用 Run/Ask/StoredOutput。旧 enhancer 的业务调用已经迁入 stream_turn，协议修复移到当前协议模块。

#### ADR-002 布局规则属于公共布局模型

备份把 `SplitPaneTab` 放在 `useCodeWorkspaceActions`，该 hook 同时导入 `useLayoutOverlays` 的尺寸规则，后者反过来导入标签类型。共享标签及尺寸、遮挡纯函数统一移入 `core/layoutModel.ts`，调用方直接依赖它。M17 的百分比布局仍由 layoutStore 管理。

#### ADR-003 面板动作复用同一交互

聊天与工作区原来各自实现拖动提示、交换按钮、快捷键提示和尺寸样式。`app/WorkspacePanelHeader.tsx` 统一这些行为，两个面板提供自己的标题、标签和附加操作。状态仍由 layoutStore 拥有。

#### ADR-004 协议和提示词映射回到各自拥有层

固定模型及努力值属于 kernel 契约。`net/responses/request.rs` 将明确指定的努力值写入 Responses 请求，并在默认档省略此字段，供 HTTP SSE 和 WebSocket 共同使用。`net/protocol.rs` 负责网关错误分类。提示词的显示由 `core/prompt/templates.rs` 负责。计划工具和技能工具名称直接引用既有权威定义，删除 workspace_hooks 中的薄转发函数。

#### ADR-005 原生能力属于壳装配边界

ComputerDriver 只由桌面装配入口创建；HTTP 与普通 AppContext 没有该端口。命令表在原登记行声明 HTTP 可用性，raw HTTP 请求先检查来源再解析参数，因此畸形参数也不会暴露桌面功能。服务器拒绝带原生驱动的注入上下文，避免调度器或模型运行绕过 HTTP 命令边界。工具声明和执行共同使用本壳可申请能力集合，旧会话授权不能改变当前壳能力。

#### ADR-006 工作区与浏览会话状态跟随拥有者

`features/workspace/store.ts` 按 conversationId 保存目录状态、Diff、钩子与操作反馈，所有面板和 app 调用者使用同一快照。异步读取只提交该资源最新一次结果；绑定成功才让旧读取失效，失败保留旧目录并让已有读取结束。Files 的草稿按对话和目录保存在一个 store，临时弹窗状态跟随该目录组件生命周期。

浏览器空间属于对话，执行结果属于空间。app 组合层统一选择和结果缓存；关闭空间时删除缓存，迟到结果不重新创建已关闭空间。持久绑定通过 SQL 条件更新，仅当关闭的空间仍是当前绑定时才替换，避免覆盖新分配的空间。

#### ADR-007 装配依赖与仓库规则待对齐

仓库规则写明 crate 之间只依赖公共 `kernel`。当前 Cargo 依赖与静态检查同时保留了两处装配例外。第一处由 `app` 引用 `core`、`store`、`net`、`drivers`，第二处由 `desktop` 和 `server` 引用 `app`。领域 crate 的生产依赖方向与关系图一致。脚本允许某条边只能证明检查器接受它，仓库规则的文字仍然有效。GOV-01 需要收敛实现或由维护者明确装配例外，当前按待确认差异记录。[工程规则](../AGENTS.md) · [静态允许表](../scripts/check-crate-deps.mjs) · [App 装配依赖](../crates/app/Cargo.toml)

#### ADR-008 关联聊天复用对话与运行状态

SIDE-01 的旧分叉入口复制祖先链和整份滚动摘要后跳转主聊天；摘要可能包含分叉点之后的信息。这是本批修改前的行为。现有 `TreeEngine::fork_conversation` 已改为在一个 SQLite 事务内读取分叉点并写入关联对话，不复制整份父摘要。v023 在原 conversations 表保存父关系、原分叉点、克隆后的参考截止点和共享目录拥有者。嵌套侧聊直接关联同一个目录拥有者，第一次需要目录时仍调用现有预留/创建路径；删除拥有者时在事务内把关联移给剩余对话，保留文件与历史。没有第二份消息数据库或项目副本。

前端 `ChatWorkspace` 组合原 ChatStream、Composer、审批和队列，主聊天与侧聊都使用它。现有 chat store 按对话保存草稿和可见树，现有 run store 按运行接收事件。模型仍走唯一 ModelClient 入口。继承的消息在现有提示词编译器中编为不可信参考，只有侧聊新消息进入本地压缩和记忆蒸馏；早于截止点的兄弟分支以共同祖先为参考。只有用户明确回传的内容进入父聊天的发送或排队路径。

长引用通过实际预算检查拒绝，祖先重试不重新执行父任务；两条边界均先用真实 HTTP 复现再修复。队列领取校验会话和运行归属，使用原有队列表保留待确认输入；统一 ModelClient 的受理回调只在实际 Responses 接收事件后触发，SQLite 原子插入历史并确认队列。取消或落盘失败恢复草稿并暂停，不自动重复模型请求。现有 sink 保存最终回复快照，分叉读取与最终落盘保持一致，不增设第二份消息缓存。运行仍聚合到原 assistant ID，插话按实际发送顺序排在该聚合回复之前，历史树不逐段还原实时交错。完整验收尚未完成。[树实现](../crates/store/src/tree.rs) · [聊天组合](../src/app/ChatWorkspace.tsx) · [上下文边界](../crates/core/src/context/history.rs) · [交付状态](integration-progress.md#current-status)

<a id="adr-009"></a>
#### ADR-009 统一侧聊界面与跨线程归属

用户最新决定仅重写重复的侧聊、相关界面和状态逻辑，取代“兼容并迁移两套旧侧聊”的方案。既有项目、文件、对话和凭据保留；不重建数据库，不复制项目，不引入双写、旧界面适配器或第二套侧聊状态。各分支旧迁移和旧绿灯仅是历史证据，不能整体覆盖主集成实现或相加作为验收结果。

| 拥有者 | 本批职责与边界 |
| --- | --- |
| 主集成 `codex/noexp-integration` | 当前 docs、唯一侧聊数据/接口/状态/运行契约，复用成果后的调用方迁移、重复实现删除、最终快照和验收；集成树唯一写入方 |
| 界面 `codex/side-chat` | 提交可独立复用的首页、视觉、导航与交互成果，审查统一 ChatWorkspace 的呈现；停止扩展另一套侧聊数据库、运行或状态入口 |
| 平台 `codex/desktop-platforms` | 三平台安装产物、原生启动、签名自动更新与 HTTPS 更新源配置；使用主集成提供的不可变快照复验，设置入口接入统一界面 |

主集成的现有 Store/Command/IPC `ForkConversation`、`ChatWorkspace`、按对话保存草稿/树的 chat store 与按运行接收事件的 run store 是唯一入口。父关系、参考截止点和目录拥有者在现有 conversations 表保存；普通侧聊不触发项目创建。显式回传只走现有发送/排队，未明确操作不影响父任务。只接受同一固定 NOEXP ModelClient，不能带回旧多供应商或旧协议路径。v023/v024 在集成线为新增关系/目录可靠性字段，导入其他分支前逐项核对迁移编号和内容，不拼接两套旧侧聊迁移。

接入采用最小完整功能批次：核对提交与真实调用方，复用单一实现，删除被替代代码，保留原始证据后重跑同一快照。平台线程现有六份安装包属于旧基线，只证明当时的平台层结果；正式更新源尚未提供。最终桌面与 Web/LAN 的四态、重启、窄屏、数据和目录保留及真实 NOEXP 服务单独取证。

<a id="adr-010"></a>
#### ADR-010 界面先设计、批准后实施

2026-12-02 用户最新要求：“先确定好ui 设计然后按照设计批准之后开始重新设计ui”。本决定调整 ADR-009 的界面执行顺序，保留其唯一实现、底层复用和数据保护约束。

界面线程负责集中提供设计供用户评审。获得用户明确批准之前，暂停新的首页、侧聊呈现、更新设置视觉调整、相关候选合并与新版界面发布；未合入的预览修复候选保留暂存。已经接入的界面代码、用户数据和既有证据保持现状，不据此回滚、清库或覆盖他人修改。批准记录须指向具体设计版本，之后按该设计实施并逐项验收，不能把旧视觉图或旧测试成绩当作批准。

**后续批准（2026-12-02）：** 用户明确回复“批准设计稿”。批准文件及 SHA-256 已登记于设计批准快照（存档 `client@bd7762a:bench/results/integration-2026-12-02/ui-design-approval.json`），本条解除上述等待。按该版本的本地首页、左项目/中主任务/单一右工具区、右侧工具与侧聊上下布局和窄屏三视图继续；各自草稿和显式回传契约不变。设计页的示例仅用于评审，不进入产品数据。设置保存与安装确认同样遵循批准版本。界面线程负责布局呈现，平台线程负责更新设置候选，主集成唯一写入并整合。批准不代表真机验收完成，也不恢复旧协议或云功能。

此前暂停只涉及未批准的 UI 工作。模型协议、消息和目录存储、运行取消、原生更新持久化与签名、平台工具及其隔离测试可继续；涉及界面接线的部分等待设计批准。当前实现和验证层次仍只记录于[交付表](integration-progress.md#current-status)。

<a id="adr-011"></a>
#### ADR-011 Web 壳取消口令解锁（含局域网）

2026-12-02 用户先选择保留解锁关口、只改体验（UX-UNLOCK-01），随后明确要求“不需要，直接删除”，并在被告知开启 `--lan` 后同一局域网任何设备均可读写文件、执行命令、使用网关 Key 之后，选择“全部删除含局域网”。本决定替代 HTTP 壳以一次性令牌和会话口令换取会话的规则：服务端在没有有效 Cookie 时直接签发会话，删除口令、一次性令牌、`/api/auth/exchange`、失败限速和以口令作 Bearer 的读写入口。保留 HttpOnly 会话 Cookie、`X-Noexp-Csrf`、Host/Origin 白名单与本机回报令牌，它们阻止其他网站页面跨站操作本机服务，不再起身份验证作用。基准 D1 改为“无会话 Cookie 或 CSRF 的命令请求被拒绝”，D5 删除。M9-01 的设备配对与撤销仍是远程控制的身份来源，本决定不授予远程设备权限之外的新承诺。编号 [AUTH-OPEN-01](fix-ledger.md#auth-open-01)。

<a id="adr-012"></a>
#### ADR-012 kernel 每个文件 1,500 行上限，以模块化收敛

2026-12-02 用户决定（D3）当时给出的数字是 2,500，未说明按单个文件还是按总量计，KERNEL-CAP-01 曾取较严格的合计 2,500 行读法。同日用户当面澄清 D3：上限按单个文件计，`crates/kernel/src` 下每个 `.rs` 文件（含子目录）不超过 1,500 行，不设合计上限；合计 2,500 行的读法作废（[KERNEL-CAP-02](fix-ledger.md#kernel-cap-02)）。由 `pnpm check` 规则 15（`scripts/check-kernel-files.mjs`）逐文件阻断；kernel 文件因此不受全仓 1,000 行规则（规则 1）约束，每个文件只有一条体量规则。`scripts/metrics.mjs` 报告 kernel 合计（仅为测量）与最大 kernel 文件；应用内代码指标只显示 kernel 合计行数，不显示上限。此前同日维护者的决定是“架构治理可以模块化，还是需要控制在 1500 上限”，本条保留其收敛方式。允许的手段是把只有一个拥有者、且不被 `RunEvent` 或公共端口特征引用的类型迁回拥有它的 crate，并在新位置继续导出 ts-rs 绑定，前端契约不变；删除无生产调用的公共项；合并真正重复的定义。禁止压行、挪入子目录充数或复制定义。执行项为 GOV-035、GOV-037、GOV-040。`Command` 是桌面与 HTTP 两个壳到 `app` 的 IPC 契约，core、net、store、drivers 均不使用，故由 `app` 拥有（GOV-040）；最初本条把 `Command` 列为必须留在 kernel，属执行者自设的限制而非维护者决定，已更正。

<a id="adr-013"></a>
#### ADR-013 可选模型取自实时 NOEXP 目录

2026-12-02 用户决定：“Yes, all 7 models”。本决定取代集成线程中“`gpt-6.1-terra` 为唯一模型”的锁定。可选模型是最近一次成功同步的 `GET /v1/models` 中的对话模型。目录没有能力字段（每项 `type` 都是 `model`），故 `net::catalog::is_chat_model` 按 id 排除 `gpt-image*` 图像模型（它们走产品未实现的 `/v1/images/*`），其余条目即为对话模型；产品代码中没有静态模型列表。同步成功后由 `AppContext::sync_model_directory` 把对话模型写入 SQLite `model_directory` 表（迁移 v030）；`store::model_directory::require_offered` 是唯一校验，保存设置、新建或修改会话模型、定时任务、重试与 Prompt Fanout 都经它。从未同步时只接受 `kernel::DEFAULT_MODEL_ID`（`MDL-001`，提示去设置测试连接或同步模型）；已同步但不在目录中报 `MDL-002`；两者都不保存。同步失败保留上一次成功的目录。上下文窗口与推理档位（low/medium/high/xhigh/max）按 https://ai.noexp.net/docs/ 对 GPT-6 文本模型统一公布，规则并列于 `kernel::published_context_window` 与 `kernel::published_reasoning_efforts`。Responses 请求的 `model` 为会话自己的模型；辅助生成任务仍固定默认模型（术语表第 31 条）。目录不提供价格，界面显示“未提供价格”。NOEXP 唯一网关限制不变。

<a id="adr-014"></a>
#### ADR-014 第一波功能开发的四项默认

2026-12-02 维护者确认（“同意这四个默认，继续”）：

1. 对话草稿只持久化文字；附件、浏览器开关与推理强度仍只保存在内存中，整页刷新后不恢复。
2. 对话有正在写文件的运行时，回滚、单文件撤销与提交直接拒绝并说明原因，不排队。
3. SSH 端口转发不在应用重启后自动恢复，界面明确告知需要重新建立。
4. M10 团队协作不引入账号或组织层级，成员身份来自 M9 配对的设备。

<a id="adr-015"></a>
#### ADR-015 群聊成员可使用不同模型

2026-12-02 用户要求做“类似 Orca 的多 bot 群聊”，每个 bot 代表不同模型，并在“不同模型”与“同一模型不同角色”之间明确选择了前者。本决定修订 GW-01 的单模型限定，新增需求 GC-01（原在分支内编号为 ADR-011，合入 main 时改为 ADR-012；合入集成线时因 ADR-012..014 已被占用改为 ADR-015）。随后用户要求加入借鉴 Orca 协调者的主持人模式：一名成员决定下一位发言者或结束，与其他发言方式共用回合上限和停止键。Orca 的协调者在各自工作树里派工人干活；群聊第一版成员只聊天，主持人只调度发言，不派发工具任务。

保留不变：唯一网关 `https://ai.noexp.net/v1`；系统钥匙串里唯一条目；唯一模型调用入口 `ModelClient::stream_turn`；两种传输、五档原值、默认省略、凭据边界与禁止重定向。主运行默认、辅助任务、定时任务与并行对比继续使用默认模型 `gpt-6.1-terra`。

改变的部分：模型 ID 从固定常量变为调用方显式传入的参数。只有群成员可以绑定非默认模型，且该 ID 必须出现在同一网关的真实目录里。目录发现保留整份真实目录中的对话模型（不含图片模型），不要求默认模型存在，目录里一个对话模型都没有时报 NET-011。合入集成线后，目录与校验以 [ADR-013](#adr-013) 的实时目录为准（只含对话模型，`store::model_directory::require_offered` 为唯一校验）。

公开信息（2026-12-02 读取 [模型广场](https://ai.noexp.net/model-plaza)）：两个分组（个人开发、极速开发）都列出 7 个文字模型 `gpt-6-astra`、`gpt-6.2-astra`、`gpt-6.2-sol`、`gpt-6.1-sol`、`gpt-6-sol`、`gpt-6.1-terra`、`gpt-6-luna`，以及 3 个按张计费的图片模型 `gpt-image-2.6-sunburst`、`gpt-image-2.6-flare`、`gpt-image-2`。各文字模型的默认推理档不同；除 `gpt-6-luna` 外还多一档 `ultra`。由此定三条边界：群成员只能选文字模型，图片模型不进成员列表；推理强度仍是现有五档加“默认”，`ultra` 不在本需求内；页面价格只作参考，产品中的价格与可用模型只取带凭据的 `/v1/models` 实际返回。

待确认：广场页是公开列表，某个密钥所属分组的 `/v1/models` 实际返回哪些模型，仍需用已保存的凭据确认。只返回默认模型时，群聊仍可用，但所有成员只能用同一模型，多模型的真实验收记为未测。[契约](repair-plan.md#gc-01) · [取证](integration-progress.md#gc-evidence)

<a id="adr-017"></a>
#### ADR-017 记忆宫殿密钥按宫殿存 0600 文件（AGENTS 例外）

2026-12-02 用户决定（D5 选 B）：记忆宫殿外部（Qdrant）后端的 API 密钥保持现状，每个宫殿一个文件，不并入系统钥匙串里的唯一条目。这是 AGENTS.md“整个应用在系统钥匙串里只占一个条目，里面存全部密钥”的唯一获准例外，例外原文写在 AGENTS.md 该条之下。

现状（`crates/store/src/memory/embedded.rs` 的 `PalaceSecretStore`）：密钥写在应用数据目录下的 `.noexp_palace_<宫殿 ID>.secret`（宫殿 ID 中字母数字、`-`、`_` 以外的字符替换为 `_`），文件权限 `0600`，复用 `KeyringSecretStore::for_file_backend` 的文件读写，从不访问钥匙串；保存宫殿时密钥从配置中取出后才写 SQLite，返回给前端的配置只带 `has_external_api_key`；删除宫殿时删除该文件（失败记 `MEM-032`）。宫殿数据库在同一数据目录的 `palaces/` 下，密钥文件不在其中。用户选择的是 B 方案本身；下面的理由是我们的工程理由，随用户决定 D5=B 一并记录：密钥与宫殿同生同灭，删除宫殿即删除密钥，不需要在唯一条目里维护按宫殿的子键。

边界：除这一例外与唯一条目在钥匙串不可用时自身的 `0600` 降级文件（`.noexp_secret`）外，任何密钥都不得用文件存放。`pnpm check` 的依赖与能力检查（`crate-deps`）只允许 `crates/store/src/secrets.rs` 与 `crates/store/src/memory/embedded.rs` 在产品代码中调用 `for_file_backend`。已知局限：该检查只匹配字面的 `for_file_backend(` 调用，不能发现绕开这个函数、直接用文件读写存放密钥的代码；更宽的密钥文件扫描记为后续项 PALACE-KEY-02，本次不实现。回归测试 `crates/app/tests/palace_key_file.rs` 经组合根同样的接线（`RoutedMemoryStore::open(store, 数据目录/palaces, 数据目录)`）创建 Qdrant 宫殿，断言密钥文件存在且为 `0600`、唯一条目未被读写且只含网关密钥、数据目录中其他文件不含该密钥，删除宫殿后文件消失。编号 [PALACE-KEY-01](fix-ledger.md#palace-key-01)。
<a id="adr-018"></a>
#### ADR-018 上下文管理（已接受，按 pi 实施）

> **状态：已接受（2026-12-02）。** 用户指令（2026-12-02）：学习 opencode、zed、pi，1:1 实现它们的做法；个人使用以 pi 最直接，其次 opencode。据此本 ADR 由提案转为接受：两家做法不同时以 pi 为准，opencode 只在下文写明处补充；zed 的 agent 相关 crate 为 GPL-3.0-or-later，只取思路、不抄代码。答复见下文“批准与答复”，P1 编号已登记台账（均为未完成）。设计编号 [CTX-DESIGN-01](fix-ledger.md#ctx-design-01)，接受记录 [ADR-018-ACCEPT](fix-ledger.md#adr-018-accept)。ADR-016 编号留空。
>
> 移植署名：凡含从 pi 移植代码的文件，文件头写 "Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License."；从 opencode 移植的写 "Portions ported from opencode (https://github.com/sst/opencode), Copyright (c) 2025 opencode, MIT License."。

**来源。** 2026-12-02 用户决定 D10：“需要解决上下文管理，可学习 pi agent 或者 opencode 去做上下文管理”。

**现状（基于 f4431bdd，逐项读代码得出）。**

1. 触发：`crates/core/src/context/compactor.rs` 在利用率超过 60% 时做二级压缩（裁剪旧工具输出），超过 80% 时调用模型做三级压缩（分段摘要），目标降到 50%。达到或超过 100% 时在发送前同步压缩，否则在回合结束后后台压缩（`run/context_gather.rs`）。检查只在用户回合开始和结束时做，**一次运行内部的工具循环从不检查**：`runner.rs` 的 `input` 随工具调用和结果一直增长，超窗时只能等网关报 `context_length_exceeded` 然后失败。
2. 二级裁剪在真实会话里永远不会生效：运行器只把最终文字写进助手消息，工具调用和工具结果从不存成 `MessageRole::Tool` 消息节点，所以没有可裁剪的对象；下一回合模型也完全看不到上一回合的工具结果。
3. `conversations.rolling_summary` 在产品代码里没有任何写入方（只有测试会写），但预算计算、提示词编译（第 4 层滚动摘要）和 `TokenBudgetDrawer` 都在读它。
4. “去掉被摘要覆盖的消息、加上摘要、减去裁剪省下的量”这一套计算有三份：`compactor::compute_effective_budget`、`prompt::compiler::compile_prompt_with_base_system`、`store::tree::compute_budget_for`；`finalize.rs` 还会再手工拼一次总数。这违反“同一件事只有一份”。
5. 计数靠估算：`kernel::estimate_tokens`（ASCII 4 个字符算 1 token，非 ASCII 每字符算 1 token）乘以按模型存的校准系数。校准有偏差：`record_prompt_token_calibration` 拿整次运行**累加**的 `prompt_tokens`（N 次工具请求之和）去比第一次请求的估算，工具调用多的运行会把系数推到上限 4.0，利用率因此被高估。网关返回的 `input_tokens_details.cached_tokens` 解析时被丢掉了。
6. 对前缀缓存不友好：记忆召回（RAG）、项目上下文和工作区技能作为 `user` 消息插在**历史之前**，它们每轮都可能变，变了之后整段历史的前缀也跟着变；请求里也没有 `prompt_cache_key`。
7. 子运行只带任务简报、不带父历史（`sub_run.rs`），这种隔离是对的。群聊各成员共用同一份压缩段（按会话存），成员视图只改写其他成员的发言。并行对比每一路都是独立会话。
8. 基准 G1/G3（`bench/scenarios/compaction.mjs`）与 F5（`memory.mjs`）一直记为“跳过”。脚本注释还写着 gpt-4.1 / 128k 窗口，但产品只接受公布窗口为 1,050,000 的 GPT-6 模型。两段各 54k 的填充只占窗口约 10%，到不了 60%，所以从来没有压缩过，也就没有可恢复的段，压缩后的自动整理也从未触发。

**参照（摘要是本文转述，链接指向原始出处）。**

- pi（badlogic/pi-mono，[compaction.md](https://github.com/badlogic/pi-mono/blob/main/packages/coding-agent/docs/compaction.md)、[compaction.ts](https://github.com/badlogic/pi-mono/blob/main/packages/coding-agent/src/core/compaction/compaction.ts)）：上下文量取最近一次有效助手回复的网关 usage，再加上之后每条消息的估算；压缩后旧 usage 作废，整段重新估算。上下文量超过“窗口减预留”时触发（预留默认 16,384，可按模型覆盖）。从末尾往前保留约 20,000 token 原文，切点只落在用户或助手消息上，从不切在工具结果上；一个回合太大时拆成两段分别摘要再合并。再次压缩时把上一次的摘要也交给模型，在其基础上更新。摘要有固定栏目（目标、约束与偏好、进度、关键决定、下一步、关键上下文），后面附读过和改过的文件清单。追加工具结果之后、下一次助手回复之前也会检查。网关报超窗或因长度限制提前停止时，压缩一次并重试一次。`/compact [说明]` 可手动压缩。原始条目一直留在会话文件里。
- opencode（sst/opencode，现为 anomalyco/opencode；[配置文档](https://opencode.ai/docs/config/)、[社区源码解读](https://gist.github.com/sam-saffron-jarvis/2c8a6c26297f5748dac55b597381d268)）：计数完全取 API 返回的 usage（input、output 与缓存）。可用量等于窗口减预留，预留默认取 20,000 与输出上限中较小的一个；新版改为按窗口百分比留空（示例为 15%），并保留最近一段 token。每一步结束后都检查。摘要之前先做一次不调用模型的修剪：从末尾往前保护最近约 40,000 token 的工具输出；更早的累计超过 20,000 时，整条换成“旧工具结果已清除”的占位，且不越过上一次压缩的边界。摘要由一个禁用全部工具的隐藏代理来写，写完插入一条合成消息，让模型有下一步就继续。网关报超窗时同样触发压缩。
- badlogic 的[对比笔记](https://gist.github.com/badlogic/cd2ef65b0697c4dbe2d13fbecb0a0a5f)建议：在 85–90% 压缩，不要等到 95%；先修剪工具输出再摘要；压缩时告诉用户；允许关闭自动压缩；`/compact` 支持自定义说明。

**参照数值更正（2026-12-02）。** 上面 opencode 一条写的“预留默认取 20,000 与输出上限中较小的一个”已过时。opencode 当前源码（`packages/core/src/session/compaction.ts`）为 `RESERVE_MIN = 16_000`、`RESERVE_SHARE = 0.15`，即预留 = `max(16000, floor(窗口 × 0.15))`，`buffer` 可写成百分比或 token 数。opencode 当前版本也已经**删除**了“摘要前修剪工具输出”；pi 同样不修剪，只在把对话序列化给摘要模型时把每条工具结果截到 2,000 字。badlogic 笔记中“先修剪再摘要”的建议因此不再采用（见下文 C）。

**批准与答复（2026-12-02）。**

问题数核对：本节原文末只列了 3 个待确认问题，上文检查点记录（`7c05ca2d` 一段）写的“五个问题”有误。本次共答复 7 个：原有 3 个，加移植规划在清单映射中找出的 4 个补充问题。4 个补充问题没有单独问过用户，**依据上述用户指令（以 pi 为主、opencode 为辅，1:1 实现）按 pi 的做法决定**。

1. **默认预留。** 公式按 pi：`上下文量 > 窗口 − 预留` 时压缩。预留默认取 opencode 的 `max(16,384, 15% × 窗口)`（下限由原提案的 32,000 改为 16,384，两家都是约 16k）；在 1,050,000 的窗口上约 892k 触发，与原提案相同。可按模型覆盖（pi 的 `modelOverrides`），取值语法用 opencode 的 `buffer`（百分比或 token 数，例如填 `850000` 即约在 200k 时压缩，用来控制每轮费用）。设置页给出这一项和“关闭自动压缩”开关（按 pi，关闭后 `/compact` 仍可用）。默认 15%，另给一个“节省费用”预设。
2. **`prompt_cache_key` 与 `cached_tokens`。** 按 pi：`prompt_cache_key` 取会话 id（截到 64 字符）；`cached_tokens` 取自 `input_tokens_details.cached_tokens`。网关是否透传只能实测：用已保存的凭据，以同一会话 id 连发两次前缀相同的请求，看第二次 `cached_tokens` 是否大于 0。不论结果，CTX-ACCT-01 先解析并记录 `cached_tokens` 与 `reasoning_tokens`。网关拒绝该字段（400）时不再发送，预算抽屉显示“网关不支持缓存键”并记日志，不静默降级；凭据缺失时记“未测”。
3. **工具结果跨回合可见：接受。** pi 与 opencode 都持久化并重放 function_call / function_call_output；pi 在重放时为缺结果的孤儿调用补一条 "No result provided"。费用由按预留触发的压缩和摘要序列化中“每条工具结果最多 2,000 字”约束。同时按 pi 的 `context_edit`：中止或失败的尝试移出之后发给模型的上下文，原文不删。
4. **（补，按用户指令决定）保留原文多少。** pi 的 `keepRecentTokens` 20,000，可设置；切点只落在用户或助手消息的边界上，并按 pi 处理跨回合切分（一个回合太大时拆成两段分别摘要再合并）。
5. **（补，按用户指令决定）摘要模板。** pi 的六个栏目（Goal / Constraints & Preferences / Progress〔Done·In Progress·Blocked〕/ Key Decisions / Next Steps / Critical Context）加 `<read-files>`、`<modified-files>`；再加 opencode 的标题校验与一次 nudge 重试。再次压缩时把 `<previous-summary>` 交给模型更新，只保留一份摘要。摘要走唯一的辅助模型调用 `context::aux_turn`；模型按 ADR-013 用默认模型（pi 用当前模型，此处服从 ADR-013）。按 pi，`stopReason = length` 或摘要中出现任何工具调用都算摘要失败。
6. **（补，按用户指令决定）因长度截断且带工具调用。** 按 pi：每个被截断的工具调用都得到固定的错误文本作为结果，循环继续，不再让整轮失败。只有文字的截断保留 OUT-CONT-01 的自动续写。这改变已记录的行为，CHANGELOG 在实施该项时写明。
7. **（补，按用户指令决定）`DeferAfterTurn`/`SyncRequiredOverflow` 二分。** 删除。按 pi，所有场景只用一个 `should_compact` 判断。

**采用（接受后的设计）。**

- A. **以网关数字计数（pi）。** 每次请求后记下网关返回的 `input_tokens`、`cached_tokens`、`reasoning_tokens`、`output_tokens`，按请求记，不按运行累加。当前上下文量取最近一次有效助手回复的 usage，再加之后新增条目的估算；压缩或 `context_edit` 之后旧值作废，整段重新估算。估算继续用 `kernel::estimate_tokens`（中文按每字一个 token，比 pi 的 chars/4 准）；删除校准系数表 `model_calibration` 和加权逻辑。
- B. **按预留触发（pi 公式，opencode 取值语法）。** 条件与预留见答复 1。同一个 `should_compact` 在以下各处调用：用户回合发送前；**每批工具执行后、下一次请求前**；运行结束后；网关报超窗时（按 pi：用 `context_edit` 移出失败的那次尝试，压缩一次、重试一次，再失败给出明确报错，不截断）。
- C. **运行条目保存与重放，不修剪。** 运行中的工具调用和工具结果作为该助手消息的“运行条目”保存（带 `call_id`，原文不删），之后每个回合按原样重放，缺结果的补齐。**撤掉原提案的工具输出修剪（CTX-PRUNE-01）**，同时删除现有的二级裁剪（`compactor.rs` 的 `TOOL_TRIM_MIN_TOKENS`、`CompactionLevel::ToolOutputTrim`）：两家上游都不修剪，一种机制足够（“同一件事只有一份”）。
- D. **摘要回合（pi）。** 见答复 4、5。原文、分支和“重新纳入”保持不变（C-05）。
- E. **稳定前缀，利于缓存。** 顺序固定为：系统指令 → 压缩摘要 → 历史原文 → 本轮易变的块（记忆召回、项目上下文、工作区技能），易变块紧贴最新一条用户消息之前。请求带 `prompt_cache_key`（答复 2）；预算抽屉显示网关返回的缓存命中量。
- F. **让用户看得见。** 自动压缩开始与结束、超窗重试各发一条非终态通知（i18n 三语），说明省下多少、在哪里恢复。`/compact [说明]` 和现有“压缩对话”按钮走同一个命令，都可以附说明。
- G. **子运行与群聊。** 子运行仍只带任务简报、不继承父历史，它自己的工具循环复用同一个 `should_compact`；简报超过子模型的可用量时拒绝运行并说明原因。群聊的压缩段继续按会话共享，触发阈值按本轮发言成员所用模型的窗口计算（`run/group_turn.rs`）。这两点并入 CTX-TRIG-01。

**删除（每项迁移全部调用方，与对应编号同一次提交）。**
- `rolling_summary` 字段及全部读取方（`context/budget.rs`、`run/context_gather.rs`、`run/turn_loop.rs`、`run/workspace_hooks.rs`、`prompt/custom_roles.rs`、`prompt/compiler.rs`、`store/tree.rs`、`TokenBudgetDrawer`、app 测试），第 4 层滚动摘要块，抽屉里的滚动摘要区及其 i18n 键。
- `CompactionLevel::DeepSummary`（`compactor.rs`、`compiler.rs` 的用处）与 `CompactionLevel::ToolOutputTrim`、`TOOL_TRIM_MIN_TOKENS`。
- 60/80/50 三个百分比常量。
- 四份重复的有效上下文计算（`compactor::compute_effective_budget`、`context/budget.rs` 的 `calculate_token_budget_with_extras`、`compiler::compile_prompt_with_base_system`、`store::tree::compute_budget_for`）与 `finalize.rs` 的手工拼总数：合并为 `core::context` 里的一个函数。
- `model_calibration` 表与 `ModelCalibration` 类型。
- `DeferAfterTurn`/`SyncRequiredOverflow` 二分。

**数据与迁移（已在[迁移版本预留](#migration-reservations)登记 v044–v047）。** v044：`conversations` 删除 `rolling_summary`；`compaction_segments.level` 收敛为只有 `summary`，旧 `deep_summary` 行映射为 `summary`，旧 `tool_output_trim` 行的处理（裁剪不改原文，删除该段即让原文回到上下文）由 CTX-DEAD-01 以真实旧库升级测试确定，并记日志说明处理了多少行。v045：按请求的网关 usage 列（含缓存与推理），删除 `model_calibration`。v046：`context_edits` 表（移出上下文的尝试，替代 mute 的同类用法）。v047：运行条目表（消息 id、序号、类型、`call_id`、内容、估算 token）。`Conversation`、`TokenBudget`、`CompactionSegment`、`GatewayReportedUsage` 的 ts-rs 绑定随之重新生成（数字用 number，不用 bigint）；`CompactionSettings` 放新文件 `kernel/src/context_settings.rs`（`kernel/src/types.rs` 已 1,438 行）。

**测试计划。** Rust 测试使用真实 SQLite 文件和回环 Responses 对端（真实套接字、真实协议，返回真实形状的 usage），每项先红后绿：工具循环中途超出可用量时触发压缩；网关返回 `context_length_exceeded` 后压缩并只重试一次，第二次失败报明确错误；删除校准后计数取自上一次请求的 usage，压缩后旧 usage 作废；下一回合请求的 input 含上一回合的 function_call/output，缺失结果被补齐；切点不落在工具结果上，第二次压缩在旧摘要上更新；易变块移到历史之后，历史前缀的字节不变。基准：G1/G3/F5 通过设置页同一项配置调高预留，让现有两段 54k 填充真实触发压缩，不再跳过；改正 `compaction.mjs` 里过时的 gpt-4.1/128k 注释；新增“工具循环内压缩”和“超窗重试”两项。真机：用真实网关跑一次长会话，看过成功、失败（摘要失败）、取消、空状态四种情况；缺凭据时记“未测”。

**P1 编号（已登记台账，均为未完成）。** 顺序：DEAD → DUP → ACCT 串行；ACCT 之后 TRIG → OVF；CACHE 动 `compiler.rs`，与 ITEMS 的重放有交叠，排在 ITEMS 之前、同一分支串行；BENCH 的脚本可随时改，但验收（G1/G3/F5 不再跳过）在 TRIG、OVF 之后。`run/agent_loop.rs` 由 TRIG 从 `turn_loop.rs` 拆出，P2 在同一文件上继续，二者串行。`kernel/src/events.rs` 被 ACCT、UX 共用，串行修改。

| 顺序 | 编号 | 修复的缺陷 | 内容 | 迁移 |
| --- | --- | --- | --- | --- |
| 1 | [CTX-DEAD-01](fix-ledger.md#ctx-dead-01) | #3 | 删除 `rolling_summary` 全链路、`DeepSummary` 与 `ToolOutputTrim` 级别、二级裁剪（纯删除） | v044 |
| 2 | [CTX-DUP-01](fix-ledger.md#ctx-dup-01) | #4 | 四份有效上下文计算合并为一个函数（store 只能依赖 kernel，落在 `kernel/src/effective_context.rs`） | — |
| 3 | [CTX-ACCT-01](fix-ledger.md#ctx-acct-01) | #5 | 解析 cached/reasoning，按请求记录网关 usage，计数改为 usage 加增量估算，删除校准表 | v045 |
| 4 | [CTX-TRIG-01](fix-ledger.md#ctx-trig-01) | #1、#7 | 预留设置与单一 `should_compact`，每批工具后检查；子运行与群聊（G） | — |
| 5 | [CTX-OVF-01](fix-ledger.md#ctx-ovf-01) | #1 | 超窗分类，失败尝试不进入上下文，压缩并只重试一次 | — |
| 6 | [CTX-CACHE-01](fix-ledger.md#ctx-cache-01) | #6 | 稳定前缀顺序、`prompt_cache_key`、抽屉显示缓存命中，网关实测 | v049 |
| 7 | [CTX-ITEMS-01](fix-ledger.md#ctx-items-01) | #2 | 运行条目保存与重放（工具结果跨回合可见），孤儿调用补齐 | v047 |
| 8 | [CTX-SUM-01](fix-ledger.md#ctx-sum-01) | #2、#3 | pi 切点与摘要模板，在旧摘要上更新，文件清单，标题校验与 nudge | — |
| 9 | [CTX-UX-01](fix-ledger.md#ctx-ux-01) | — | 压缩开始/结束与超窗重试通知，`/compact [说明]` | — |
| 10 | [CTX-BENCH-01](fix-ledger.md#ctx-bench-01) | #8 | G1/G3/F5 真实触发，新增两项基准（G4、G5），已完成 | — |
| 旁 | [FLAKY-LOAD-01](fix-ledger.md#flaky-load-01) | — | 并行测试文件共用的服务端二进制被 cargo 每次构建替换：改为锁内快照；启动失败带上原因与输出 | — |

原提案的 CTX-PRUNE-01 撤销，不登记。

<a id="adr-019"></a>
#### ADR-019 左侧栏、中间栏与字体采用用户选定的 CREAO 设计

**决定（用户指令，2026-12-02）：** "复制 CREAO 的 UI 左侧和中间以及字体……左侧和中间设计不错，是我需要的。"这条指令作为左侧栏、中间栏与字体的设计来源，满足 ADR-010"先设计、批准后实施"中的批准；右侧工具区保持 noexp 自己的设计（ADR-010 单一右侧工具区，D7）。设计取自用户已登录的 CREAO 页面与其样式表的设计变量；字体用 npm 上的开源字体包（SIL OFL），不复制 CREAO 的资源文件。实现见 [CREAO-UI-01](fix-ledger.md#creao-ui-01)。

**映射（只映射到 noexp 真实存在的能力）：**

| CREAO 元素 | noexp |
| --- | --- |
| 字标、通知、搜索、收起 | noexp 字标、搜索对话、收起侧栏；noexp 没有通知，不显示 |
| 新对话、团队动态、发现、智能体、视频工作室、文件、连接器、更多 | 新对话；技能库、记忆宫殿、MCP 插件（工具注册表）；更多：诊断、安全规则、智能体角色、语言与布局。没有团队动态、发现、视频工作室，不显示 |
| 房间分组、创建房间、"暂无对话" | 对话分组（搜索、标签、工作区分组、改名、导出、删除与撤销）与空状态 |
| 奖励卡片、账户行（名字、套餐） | 不显示奖励；底部行写"本地"与运行位置，设置按钮。账户在 ACCT 第二期之后才有名字 |
| 顶部模式与媒体下拉、套餐与升级药丸 | 模型与推理档位；不显示套餐与升级 |
| 团队切换药丸 | 环境切换器（本机文件夹 / SSH 服务器） |
| 衬线问候"Zhao，有什么可以帮你的？" | 同样的衬线问候，不加用户名 |
| 输入框卡片、+、模式、麦克风、发送 | 同样的卡片；+ 附件、@、noexp 已有的开关、发送；不做麦克风（语音输入已按用户要求删除） |
| 团队动态信息卡 | 工作区文件卡（绑定或打开本地文件夹） |
| "CREAO 能做什么"示例卡片 | "noexp 能做什么"：规划工作流、技能库、ego lite 浏览器，均打开真实能力，不放示例媒体 |
| 字体 Instrument Sans / EB Garamond / DM Sans / JetBrains Mono | 相同，打包自 npm；中文回退系统黑体与宋体 |

**后果：** 默认主题改为"纸 / 墨"，原三套预设保留可选；侧栏宽 232px、中间栏宽 680px、输入框圆角 24px 作为令牌进入 Tailwind 配置。

<a id="gov-task-pool"></a>
### 优化任务池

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
| GOV-010 | `background_tracker.rs` 同时承载追踪器状态与 `AppContext` 的按类取消路由，已到 1,000 行上限 | 按真实职责拆分（追踪状态 vs. 取消路由），非搬迁凑行 | 已完成：LINT-FMT-02 的 `d62cf9b0` 把 `AppContext` 一侧（按会话取消、列表/取消命令、事件转发、运行与 SSH 跟踪）移到 `background_tracker/app_tasks.rs`，追踪器状态与其测试留在 `background_tracker.rs`（466 / 600 行），代码原样搬移 |
| GOV-011 | 布尔环境变量各自手写解析：`NOEXP_TEST_MODE` 三种接受规则，`NOEXP_ALLOW_LAN`/`NOEXP_LOG_CONSOLE`/`NOEXP_HOOK_ACTIVE` 各一套词表，非法值多被静默当作关闭 | `kernel::env_flag`/`kernel::test_mode` 唯一解析：`1`/`true` 开、`0`/`false` 关、未设为默认，其余报 CFG-001 并指出变量名。驱动在 `NOEXP_TEST_MODE=yes` 时曾静默自动发现本机二进制，先红后绿。`init_logging` 错误不再在订阅器安装前丢失，改为阻止启动 | 已实现；`NOEXP_ALLOW_LAN=yes/on` 不再接受（README 文档值 `=1` 不变），见待确认。已被 LAN-HARDEN-01 取代：`NOEXP_ALLOW_LAN` 与 `NOEXP_BIND_ADDR` 已不再读取，局域网模式只能由命令行 `--lan` 或非回环 `--bind` 打开 |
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
| GOV-023 | 32 个错误码一码多义（31 个跨文件；NET-011 在同一文件内同时表示目录 HTTP 失败与 Terra 缺失；APP-010/011 同时用于命令表与日志目录） | 被前端、文档、测试或 bench 引用的含义保留原码，另一含义换新码（NET-012、APP-014/015/051、PRM-028/030–035、RUN-017/020/021/028/066/073–079 等）；check.mjs 规则 13 要求生产 Rust 中每个错误码只属一个文件，同义共用码与待拆分码各列一张表 | 已实现；drivers 内 9 个待拆分码（BRW-001、GIT-004/014/015/016、SSH-001/021/023/024）已由 GOV-029 拆分（BRW-002、GIT-024..027、SSH-005、SSH-028..031；BRW-001、GIT-015 同义转入共享清单），待拆分清单清空；同一文件内的一码多义规则 13 不覆盖 |
| GOV-024 | drivers 五处各自查找外部程序；六处各自解析用户主目录（沙箱只看 HOME，Windows 下拒绝路径失效） | drivers `binary_lookup` 唯一查找；`kernel::home_dir`（HOME 后 USERPROFILE、去空白）供 drivers 与 store 共用 | 已实现；行为变化：Windows 沙箱拒绝路径生效；`AGENT_DESKTOP_BIN`/`EGO_BROWSER_BIN` 指向不存在文件时报错而非静默跳过；浏览器缺失改为 BRW-001 编码错误 |
| GOV-025 | message_nodes 子节点与活跃分支不变式在四处手写；会话 `updated_at` 刷新写六遍 | store 内事务级子节点辅助函数与 `touch_conversation` 唯一实现；真实 SQLite 分支、切换、删除、队列确认基线前后一致 | 已实现，复审通过 |
| GOV-026 | 状态到徽章色调映射五处各写且同一状态色调不同；两个手写模态层；手写图标按钮 | `src/ui` 唯一生命周期色调表；FanoutLauncherModal 迁入 Dialog；同类图标按钮迁入 Button | 已实现；色调变化：诊断 running 暖→冷、委派与扇出 pending 中性/冷→暖。当时一并迁入 Dialog 的 WebUnlockScreen 已随 AUTH-OPEN-01（[ADR-011](#adr-011)）删除。BackgroundTasksPill 为计数胶囊与图标的同一形变控件，保留 |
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
| GOV-038 | `WorkspaceHost` 端口 13 个默认实现假装成功、返回固定失败或忽略参数（如 `remove_worktree` 回 Ok、`exec_terminal_with_policy` 丢弃沙箱策略）；两个测试替身 `StubAppWorkspaceHost`、`SlowWorkspaceHost` | 全部改为必选方法，唯一实现 drivers `LocalWorkspaceHost` 本就全部实现；测试改用真实 `LocalWorkspaceHost` 与临时 git 仓库，超时测试用零预算触发真实 `inspect_workspace` 的超时分支 | 已实现；kernel 行数不变（单行签名变短） |
| GOV-039 | drivers 测试的 `MockSshExecutor`、`MockBrowserDriver` 及假 ssh/keyscan/keygen 脚本 | SSH 测试改走 `tests/support/local_sshd.rs` 真实 sshd；ego 替身脚本按真实帧协议通信，属允许的协议对端，改名 `ego-peer`；删除 `test-mocks` 特性。遗留：net `FakeQdrant*` 已由 GOV-041 改名，core `FakePluginHost` 与 store `FakeKeyringProvider` 需换真实进程/文件后端 | 已实现，遗留项待办 |
| GOV-040 | `Command` 枚举只由 app 分派、只由 desktop/server 发送，却占 kernel 151 行 | 迁入 `crates/app/src/command.rs`，`app::Command` 为唯一定义；ADR-012 措辞更正 | 已实现：kernel 1,610 → 1,449 行，`multitask_full_e2e` 预算断言通过；全量 Rust 退出 0 |
| GOV-041 | net `qdrant.rs` 测试中的 `FakeQdrantState`/`spawn_fake_qdrant` 违反禁用 `Fake*` 命名；它是 127.0.0.1 上说 Qdrant REST 协议的本地对端，仅在 `#[cfg(test)]` 中编译 | 改名 `QdrantPeerState`/`spawn_qdrant_peer`/`handle_qdrant_peer_request`，测试名改为 `qdrant_peer_end_to_end_*`，注释说明其为允许的协议对端；`QdrantMemoryStore` 经真实套接字访问，产品代码不变 | 已实现；改名前后同一测试均通过 |
| GW-MODELS | 产品只允许 `gpt-6.1-terra`（store 的保存设置、会话创建与改模型、定时任务，core 的发送、重试与扇出各自硬编码），而实时目录列出 7 个文本模型与 3 个图像模型；目录解析还保留实际从不下发的价格、倍率与标签字段 | ADR-013：对话模型规则在 `net::catalog`；可选集合为最近一次同步并持久化于 `model_directory`，唯一校验 `require_offered`；Responses 请求携带会话模型；`ModelSpec` 删除价格、倍率与标签；顶栏模型胶囊、模型面板、设置默认模型与扇出各代理模型列出同步模型并标明是否经目录验证 | 已实现；app/net 新契约测试先红后绿，M1 基准改为多模型 |
| CTX-DEAD-01 | ADR-018 缺陷 #3：`rolling_summary` 无写入方却被预算、编译器、抽屉等读取；`DeepSummary` 与 `ToolOutputTrim`（二级裁剪）在真实会话中无效或与摘要重复 | 纯删除：`rolling_summary` 全部读取方（含 `context/budget.rs`、`run/context_gather.rs`、`run/turn_loop.rs`、`run/workspace_hooks.rs`、`prompt/custom_roles.rs`、`prompt/compiler.rs`、`store/tree.rs`、`TokenBudgetDrawer`、i18n 三语与 app 测试），`DeepSummary`、`ToolOutputTrim`、`TOOL_TRIM_MIN_TOKENS`；迁移 v044，真实旧库升级后对话与摘要段保留 | 已实现（`claude/ctx-p1-20261202`）：v044 升级测试先红后绿；store、core、app 的 Rust 测试与受影响的 node 测试通过；真机验收未测 |
| CTX-DUP-01 | ADR-018 缺陷 #4：有效上下文计算四份（compactor、`context/budget.rs`、compiler、`store/tree.rs`）加 `finalize.rs` 手工拼总数 | 唯一函数（pi context-building），各调用方改调；三个调用方结果一致的测试 | 代码完成，待真机验收（`claude/ctx-p1-20261202`）：因 store 只能依赖 kernel，函数放在 `kernel/src/effective_context.rs`；存储、编译器、压缩器三方预算一致的测试先红后绿；预算抽屉的成功、空状态、切换分支、恢复摘要段尚未在真实应用中走过 |
| CTX-ACCT-01 | ADR-018 缺陷 #5：计数乘有偏的校准系数；`cached_tokens` 被丢弃 | net 解析 cached/reasoning，`GatewayReportedUsage` 扩展（number）；按请求记录 usage（v045），计数 = 上次 usage + 增量估算，压缩后作废；删除 `model_calibration`（pi token-estimation） | 代码完成，待真机验收（`claude/ctx-p1-20261202`）：v045 新增 `request_usage` 与 `conversations.context_epoch`（压缩、恢复、静音时加一，旧纪元的 usage 不再计入）；只记发送对话上下文的请求（根运行且非直接委派）；`TokenBudget` 以 `reportedContextTokens`/`trailingEstimateTokens` 取代 `calibrationFactor`，抽屉写明实报或估算；消息用量行显示缓存与推理。真机未测，见[台账](fix-ledger.md#ctx-acct-01) |
| CTX-TRIG-01 | ADR-018 缺陷 #1、#7：工具循环内从不检查；60/80/50 与 Defer/Sync 二分；子运行与群聊无对应阈值 | 单一 `should_compact`（窗口 − `max(16,384, 15%)`，可按模型覆盖、可关闭）；每批工具后检查（`turn_loop.rs` 先拆出 `agent_loop.rs`）；`kernel/src/context_settings.rs`；设置页三语；子运行同判断、简报超量拒绝；群聊按发言成员模型窗口 | 代码完成，待真机验收（`claude/ctx-p1-20261202`）：`kernel::should_compact` 与 `CompactionSettings`（v048 存设置）；请求前、每批工具后、运行后三处检查；拆出 `agent_loop.rs`；子运行简报超量以 `CTX-015` 拒绝、工具后超量收尾；群聊用成员模型；设置页三语。真机未测，见[台账](fix-ledger.md#ctx-trig-01) |
| CTX-OVF-01 | ADR-018 缺陷 #1：`context_length_exceeded` 被归为不可重试，直接失败 | 超窗分类；pi `context_edit` 移出失败尝试（`context_edits`，v046），压缩一次、重试一次，第二次失败报明确错误；回环对端真实返回该错误 | 代码完成，待真机验收（`claude/ctx-p1-20261202`）：pi 超窗正则表与结构化标签、HTTP 413 与非 2xx 回复体、静默超窗（`NET-018`/`CTX-021`）；根运行压缩一次重试一次（`CTX-019`），再失败 `CTX-020`，成功一步后的新超窗重新计；失败尝试从未存下，不需要 context edit（v046 退回预留），已完成步骤的文字留在上下文；静默超窗不看阈值立即压缩；三语说明。真机未测，见[台账](fix-ledger.md#ctx-ovf-01) |
| CTX-CACHE-01 | ADR-018 缺陷 #6：易变块插在历史之前；无 `prompt_cache_key` | 易变块移到历史之后；发 `prompt_cache_key`（会话 id，≤64 字符）；抽屉显示缓存命中；网关拒绝时告知并记日志；真机实测 `cached_tokens`，缺凭据记未测。排在 CTX-ITEMS-01 之前 | 代码完成，待真机验收（`claude/ctx-p1-20261202`）：记忆召回、项目上下文、工作区技能移到历史之后、本回合输入之前；根运行发会话 id 作 `prompt_cache_key`；网关拒绝时去掉重发一次并停发（`NET-024`，三语提示）；`request_usage.prompt_cache_key`（v049），抽屉显示上次请求的缓存命中与“网关不支持缓存键”。真机与真实网关 `cached_tokens` 未测，见[台账](fix-ledger.md#ctx-cache-01) |
| CTX-ITEMS-01 | ADR-018 缺陷 #2：工具调用与结果不保存，下一回合不可见 | 运行条目表（v047），写入方 `run/tool_dispatch.rs`、`finalize.rs`，在 `turn_loop.rs`/`sub_run_loop.rs`/`finalize.rs` 组装 input 时重放；孤儿调用补 "No result provided"（pi） | 代码完成，待真机验收（`claude/ctx-p1-20261202`）：`run_items`（v047）逐条保存调用与输出，回复 `token_count` 计入；`turn_loop` 读取，编译器放进 `CompiledMessage.replay`，在回复文字前重放，按回合补 "No result provided"；静音、排除、压缩的回复不重放；运行后检查不再减去本运行条目；子运行只带简报，无需重放。真机未测，见[台账](fix-ledger.md#ctx-items-01) |
| CTX-SUM-01 | ADR-018 缺陷 #2、#3：摘要叠加多段，切点可能落在工具结果上 | pi `cut_point.rs`（保留 20k，按消息边界，跨回合切分）与 `summary_prompt.rs`（六栏加文件清单，`<previous-summary>` 更新），opencode 标题校验与一次 nudge；工具结果序列化截到 2,000 字；旧段可恢复 | 代码完成，待真机验收（`claude/ctx-p1-20261202`）：pi 切点（用户/助手边界，跨回合切分单独摘要）与摘要模板、`<previous-summary>` 更新、读写文件清单、工具结果截到 2,000 字；opencode 模板校验加一次 NUDGE；停在输出上限或调用工具即失败（`CTX-024`）；新段覆盖旧段范围，旧段并入后不再单独发送，恢复新段即重新生效（`TokenBudget.superseded_compaction_ids`，抽屉徽标）；无迁移。真机未测，见[台账](fix-ledger.md#ctx-sum-01) |
| CTX-UX-01 | ADR-018 F：压缩与超窗重试对用户不可见；只有按钮没有 `/compact` | compaction start/end 与超窗重试事件、三语通知；Composer `/compact [说明]` 与按钮同一命令；四态真机验收 | 代码完成：`compaction:start` / `compaction:end`（原因 manual/threshold/overflow，结果四态，`willRetry`），`/compact [说明]` 与按钮同一命令、两处都可附说明（pi `Additional focus`），`cancel_compaction`；按 pi 手动压缩先停止正在进行的回复与压缩，压缩中的输入排队、压缩结束后发送；`CTX-025` 停不下来、`CTX-026` 无可压缩、手动压缩中其他入口的回复以 `CTX-029` 拒绝，Composer 上方横幅；真机未测，见[台账](fix-ledger.md#ctx-ux-01) |
| CTX-BENCH-01 | ADR-018 缺陷 #8：G1/G3/F5 从未触发压缩一直跳过，注释写 gpt-4.1/128k | 经设置项调高预留真实触发；改正注释；新增“工具循环内压缩”“超窗重试”两项；验收在 TRIG、OVF 之后 | 已完成：`compactAbove` 经 `save_config` 写按模型预留（阈值 80,000），G1/G3/F5 不再跳过；新增 G4（工具循环内压缩）、G5（超窗压缩一次、重试一次），`--only=G,F` 必过 5/0/0、计分 5/0/0；关闭自动压缩时 G4/G5 失败，见[台账](fix-ledger.md#ctx-bench-01) |
| FLAKY-LOAD-01 | P1 任务分配时登记的负载相关偶发失败编号；分配时未附具体用例与运行记录 | 复现后补记失败用例、运行次数与提交；查明是测试等待条件还是产品竞态，修复前不计为回归，不放宽超时 | 已完成（测试基础设施）：四项在 5 轮整套运行中未复现；启动耗时最长 251 ms，排除超时；查实 `serverBinary()` 每次构建都替换 `target/debug/server`，并发启动出现 `spawn ENOENT`，共用目标目录时还会运行别的工作树的二进制；改为锁内快照，探针 0 失败；启动失败的错误带退出码与输出。`bootstrap banner was incomplete` 那一次的原因因日志已删无法追查，见[台账](fix-ledger.md#flaky-load-01) |

### 可执行检查与证据范围

`pnpm check` 枚举 17 项静态检查，包括单文件体量、kernel 单文件行数、生产替身、crate 依赖与权限、core 分层、手写 IPC 类型、前端 feature 引用、吞错与占位、界面术语、术语表对齐、公开项调用者、测试读源码、发送热路径中的 sleep、错误码一码一义、动效属性、界面文案目录和 Rust 格式（rustfmt）。各项通过仅覆盖脚本能够匹配的范围。真实行为由测试、基准和真机操作分别验证。[检查实现](../scripts/check.mjs) · [验收口径](#current-acceptance)

`scripts/metrics.mjs` 统计 kernel 行数并输出报告。2026-12-02 一次完整严格基准当时记录了 1,688 行（当时上限 1,500）；GOV-035/037/040 之后为 1,449 行。按用户 2026-12-02 的澄清，kernel 不设合计上限，规则 15 逐文件阻断超过 1,500 行的 kernel 文件，合计仅作测量报告。生成绑定中的 `bigint`、源码总量及单文件上限分别核对。旧批次保存的 1,541 行和更早预算估算继续作为历史读数保留。该次指标报告（存档 `client@bd7762a:bench/results/latest-terra-integration.md`） · [指标实现](../scripts/metrics.mjs) · [各项当前结果](#current-status)

### kernel 预算的治理决定

删除无生产调用的公共项、移除固定成功的默认实现、按实际拥有者收窄公共契约。跨边界数据仍须由真实调用者共享，禁止通过压行、挪入子目录或复制定义取得较小数字。若真实契约仍超预算，应把测量、保留理由与可选取舍交给维护者决定。当前上限为每个 kernel 文件 1,500 行，不设合计上限（ADR-012）。[工程规则](../AGENTS.md) · [当前范围](repair-plan.md#current-scope)

群聊类型独立为 `kernel/src/group.rs`（GC-01，按单文件上限计）。上面的禁止压行、挪目录规则不变。

#### 2026-12-02 早期复审记录

原记录把 kernel 总量写作“接近或超过 1,500”，当时尚未在该记录中列出精确读数。ADR-004 最初引用 `net/protocol.rs` 的努力值映射，GOV-001 最初覆盖旧 Claude 工具参数与两种供应商协议，GOV-007 最初面向任意网关目标的 DNS、回环及私网策略。相关实现和验收目标随后迁入固定 NOEXP Responses 范围。早期静态检查与运行记录收在进度记录的历史批次中。[历史与现行范围](repair-plan.md#current-scope) · [进度记录](integration-progress.md)

