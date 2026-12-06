# 修复台账全量处置与属性测试映射表（Phase 8A + 后续整合）

> 本文档对 `docs/fix-ledger.md` 中的**全部唯一问题与工作项编号（`454 / 454`，覆盖率 `100%`，缺失 `0`，虚构 `0`）**给出诚实四分类处置映射，且每一条引用的文件路径与测试/门禁标识符均已在磁盘源码中程序化核验存在。

## 1. 提取口径与双向对账说明

- **基线演进对账（`269 -> 325`）：** 阶段 0 规划基线（`main @ 39cab433`）统计为 `269` 个编号（历史主表 `86` 条 + 历史集成块未拆分行 `20` 条 + 详细 H3 条目 `163` 条）。经阶段 2–7 落地新增 `45` 条台账（`STO-SQUASH-01` 至 `GIT-DIFF-01`），并将集成块复合单元格（`UI-Audit-1 / UI-Audit-7`、`B-Files-1/2`）、尾随集成项（`SEC-F4b-1`、`DESK-URL`）及具备独立锚点/四级标题的子编号（`CREAO-UI-01a..d`、`INFRA-01c`、`XC-07b`、`XC-07c`）全部逐一展开后，Phase 8A 交接时 `docs/fix-ledger.md` 唯一台账编号总数为 **`325` 条**（历史主表 `86` + 历史集成块 `22` + 详细 H3/H4/子条目 `217` = `325`）。文首 `GW-01..GATE-01` 共 `16` 个顶层需求分组索引号属于需求目录而非台账条目；同一编号的多轮修复小节（如 `#alias-del-01-desktop-model`、`#*-fix`、`#plat-update-01-regression`）均合并归入对应主编号并在说明列显式标注锚点。
- **四桶诚实处置定义（`bucket`）：**
  - `property`（**`98` 条**）：由 `proptest`（Rust，`PROPTEST_CASES=512`）或 `fast-check`（TS，`numRuns >= 200`）全称属性测试（`∀` 随机输入、状态机交错或崩溃点）直接守护的留存运行时不变量。
  - `contract`（**`279` 条**）：由内核无关黑盒契约测试（`crates/app/tests/kernel_contract.rs`、`crates/app/tests/p8_projection_contract.rs`、`crates/app/tests/pi_redteam_e2e.rs`）或真实双壳/驱动/UI 端到端回归测试守护的跨进程与交互边界。
  - `static`（**`42` 条**）：由 `node scripts/check.mjs --strict`（24 项阻断级静态门禁）、`scripts/metrics.mjs`、`rustfmt` 或编译期特性门禁在构建/提交前静态阻断的架构与治理约束。
  - `retired`（**`35` 条**）：随阶段 2 Schema 压平（`STO-SQUASH-01`）、阶段 3B-2 旧自研 Rust 运行引擎退役（`PI-RETIRE-01`）、阶段 4 瘦身或历史迁移清理而彻底删除的代码路径；表中指向当前磁盘上真实存在的相关契约或静态门禁，并逐项说明其覆盖范围。编号与载体映射完整不代表历史功能全部通过；当前未承接的自动压缩与超窗恢复能力见 `CTX-TRIG-01`、`CTX-OVF-01`。

Phase 8A 基线为 325 条；后续整合新增 `P8-EVENT-META`、`P8-FORMAL-DOC`、`P8-STRUCTURE` 三条；Phase 9 新增 `P9-MENTIONS`、`P9-CHROME`、`P9-CLI`、`P9-CLI-PATH`、`P9-UNDO`、`P9-PTY`、`P9-MENTIONS-HARDEN`、`P9-MENTIONS-MATCH`、`P9-REVIEW-WIRING`、`P9-HISTORY-UI`、`P9-HISTORY-OWNERSHIP`、`P9-TERMINAL-HISTORY`、`P9-FIRST-RUN-MODE`、`P9-HISTORY-PERMISSION`、`P9-PTY-STREAM`、`P9-CLI-HARDEN`、`P9-GATE-MIGRATION`、`P9-CLI-INPUT`、`P9-HISTORY-ERROR`、`P9-HISTORY-UI-WAIT`、`P9-BINDINGS-VERIFY`、`P9-MEMORY-BENCH`、`P9-ASK-SNAPSHOT`、`P9-MEMORY-ISOLATION`、`P9-CONTEXT-ROLE`、`P9-UI-NAVIGATION`、`P9-WORKFLOW-SNAPSHOT`，整合另新增 `SSH-CLOSE-01`、`SSH-OWNED-01`、`SSH-SHUTDOWN-01`，本地密钥存储新增 `STO-NO-KEYCHAIN-01`，另新增测试故障注入修复 `TEST-SQLITE-LOCK-01`，另新增工作流等待修复 `P9-WORKFLOW-RUN-WAIT`，另新增 SSH 取消与清理修复 `SSH-CANCEL-START-01`，另新增浏览器测试收尾修复 `TEST-CDP-FETCH-LIFETIME-01`，另新增取消收尾修复 `SSH-CANCEL-SETTLE-01`，另新增 S1 完整套件预算修复 `TEST-S1-SUITE-BUDGET-01`，另新增设置草稿恢复 `APP-QA-SETTINGS-DRAFT-01`，另新增委派基准协议修复 `APP-QA-DELEGATE-PROTOCOL-01`，另新增导航事件流释放 `APP-QA-NAV-STREAM-01`，另新增 Web 就绪探针修复 `APP-QA-WEB-READINESS-01`，另新增技能直接地址修复 `APP-QA-SKILLS-ROUTE-01`，另新增 PTY 输入激活修复 `APP-QA-PTY-INPUT-01`，另新增缩放观察循环修复 `APP-QA-RESIZE-01`，另新增只读审阅索引修复 `APP-QA-REVIEW-INDEX-01`，另新增应用层验收 `APP-QA-BENCH-01`，另新增设置默认兼容修复 `APP-QA-SETTINGS-COMPAT-01`，另新增应用验收夹具同步 `APP-QA-HARNESS-02`，另新增终端尺寸观测修复 `APP-QA-RESIZE-MEASURE-01`，另新增终端审批就绪修复 `APP-QA-PTY-READY-01`，另新增 SSH 退出 socket 竞态修复 `APP-QA-SSH-SOCKET-01`，另新增自动压缩状态真实性修复 `APP-QA-COMPACTION-STATUS-01`，另新增终端输入保序修复 `APP-QA-PTY-ORDER-01`，另新增侧聊故障注入锁等待 `APP-QA-SIDE-LOCK-01`，另新增终端 Stop 控件竞态修复 `APP-QA-PTY-STOP-01`，另新增设置运行端用词修复 `APP-QA-SETTINGS-COPY-01`，当前合计 454 条。

## 2. 分类汇总统计

| 统计维度 | 桶 / 类别名称 | 条目数 |
|---|---|---:|
| 处置桶 `property` | 留存运行时全称属性测试（`proptest` / `fast-check`） | 98 |
| 处置桶 `contract` | 黑盒 `pi` 契约与真实端到端回归测试 | 279 |
| 处置桶 `static` | `pnpm check` 24 项阻断规则与代码预算门禁 | 42 |
| 处置桶 `retired` | 随旧内核/旧迁移删除退役（保留现存相关验证载体） | 35 |
| **全量合计** | **`docs/fix-ledger.md` 唯一编号 100% 覆盖** | **454** |

| 类别编号 | 十大 Bug 类别 | 条目数 | Phase 8 核心属性测试套件 |
|---|---|---:|---|
| 1 | 类别 1：数据库 Schema 与配置隔离 | 18 | `crates/store/src/migrations/tests.rs`、`crates/store/tests/integration_cases/global_search.rs` |
| 2 | 类别 2：流式传输、SSE/WS 与网关拒答 | 26 | `crates/net/tests/ledger_net_props.rs` |
| 3 | 类别 3：上下文计量、压缩与附件 | 36 | `crates/app/tests/p8_projection_contract.rs`、`crates/app/tests/kernel_contract.rs` |
| 4 | 类别 4：运行生命周期、取消与资源清理 | 30 | `crates/app/tests/kernel_contract.rs`、`tests/props/run-contract.test.mjs` |
| 5 | 类别 5：并发、顺序与前端竞态 | 21 | `tests/props/run-store.prop.test.mjs`、`tests/props/gtm-and-streaming.prop.test.mjs` |
| 6 | 类别 6：安全、沙箱隔离、SSRF 与脱敏 | 44 | `crates/kernel/tests/ledger_redact_props.rs`、`crates/core/tests/ledger_security_props.rs` |
| 7 | 类别 7：密钥文件与 OAuth 生命周期 | 19 | `crates/store/tests/ledger_secrets_props.rs` |
| 8 | 类别 8：SSH、浏览器（Ego）、cua-driver、终端与 Git 驱动 | 57 | `crates/drivers/tests/ledger_drivers_props.rs`、`crates/net/tests/ledger_net_props.rs` |
| 9 | 类别 9：UI 状态、GTM 恢复、斜杠命令、草稿、LAN 与三语 i18n | 118 | `tests/props/ledger-ui-props.test.mjs`、`tests/props/gtm-and-streaming.prop.test.mjs` |
| 10 | 类别 10：架构边界与治理规则 | 85 | `scripts/check.mjs`（24/24 阻断门禁）、`scripts/metrics.mjs` |

## 3. 全量 454 条台账逐项处置映射表

| 台账编号 | 类别 | 处置桶 | 验证载体（磁盘实存文件 `::` 测试或门禁标识） | 处置与不变量说明 |
|---|---:|---|---|---|
| `NC-CL-10-BROWSER-02` | 4 | `contract` | `tests/chromium-shutdown.test.mjs::startTestChromium` | CDP 连接先行释放并在清理失败后继续回收测试服务 |
| `NC-CL-09-LAN-01` | 9 | `property` | `tests/props/ledger-ui-props.test.mjs::[Class 9.6]` | 非 HTTPS 局域网无 randomUUID 时生成零碰撞合法 UUID v4 |
| `NC-CL-10-BROWSER-01` | 4 | `contract` | `tests/chromium-shutdown.test.mjs::Browser.close` | 等待隔离 Chromium 全部子进程退出后再删配置目录 |
| `T-01` | 9 | `property` | `tests/props/gtm-and-streaming.prop.test.mjs::[PROP-GTM-ACCOUNT]` | 零伪造默认余额，6 态账户展示由真实快照唯一决定 |
| `T-02` | 9 | `contract` | `tests/ui-truthfulness.test.mjs::[T-02]` | 首次启动零示例 SSH 主机种子数据 |
| `T-03` | 9 | `contract` | `tests/ui-truthfulness.test.mjs::[T-03]` | 新建 SSH 主机表单零虚假预填主机与密钥路径 |
| `T-04` | 9 | `contract` | `tests/ui-truthfulness.test.mjs::[T-04]` | 浏览器面板移除面向用户的测试审批调试按钮 |
| `T-05` | 9 | `contract` | `tests/ui-truthfulness.test.mjs::[T-05]` | 浏览器面板空地址栏不隐式跳转写死默认网址 |
| `T-06` | 10 | `retired` | `scripts/check.mjs::handwritten-ipc-types` | 随阶段 2 删除浏览器版假后端 src/lib/tauri.ts 退役；统一走 Rust 双壳后端 |
| `T-07` | 3 | `contract` | `crates/app/tests/kernel_contract.rs::contract_c_compaction_and_attachments_proptest` | 真实模型压缩保留上下文与附件，严禁静默按字符截断 |
| `T-08` | 9 | `contract` | `crates/app/tests/integration_cases/r14b_routing_and_effort.rs::r14b_enhance_prompt_uses_terra_default_and_escapes_untrusted_draft` | 提示词增强统一走真实网关模型入口，移除本地模板伪装 |
| `T-09` | 9 | `contract` | `tests/shell-ux.test.mjs::[T-09]` | 模型目录与设置抽屉显式标注价格及上下文估算口径 |
| `D-01` | 9 | `property` | `tests/props/ledger-ui-props.test.mjs::[Class 9.3]` | 任意浏览器/WKWebView IME 组词态 Enter 绝不触发提交 |
| `D-02` | 9 | `property` | `tests/props/ledger-ui-props.test.mjs::[Class 9.4]` | 发送失败完整保留 (draft, attachments)，仅成功回执清理已发项 |
| `D-03` | 9 | `contract` | `tests/chat-models.test.mjs::[D-03]` | 非空草稿点击快捷提示先保护在写草稿并渲染一键恢复条 |
| `D-04` | 9 | `property` | `tests/props/ledger-ui-props.test.mjs::[Class 9.5]` | 设置未保存草稿拦截关闭并在取消重开时对齐落盘真值 |
| `D-05` | 9 | `contract` | `tests/chat-models.test.mjs::[D-05]` | 删除会话提供撤销窗口后再提交后端删除 IPC |
| `D-06` | 9 | `contract` | `tests/chat-models.test.mjs::[D-06]` | 搜索结果删空最后一项保持当前搜索态，不误建空会话 |
| `D-07` | 9 | `contract` | `tests/shell-ux.test.mjs::[D-07]` | 回合完成事件按当前激活状态刷新列表与分栏，不冲掉搜索过滤 |
| `D-08` | 9 | `contract` | `tests/chat-models.test.mjs::[D-08]` | 增强提示词保留增强前原文并支持一键撤销恢复 |
| `D-09` | 9 | `retired` | `tests/creao-transcription-real.test.mjs::transcribe` | 浏览器 WebSpeech 听写随阶段 4B 精简退役；录音转写统一走 CREAO-15 本机 whisper.cpp |
| `D-10` | 8 | `contract` | `crates/app/tests/integration_cases/ssh_manual_terminal.rs::ssh` | SSH 手动命令执行期间防重入连按重复派发 |
| `D-11` | 9 | `retired` | `tests/models-catalog.test.mjs::[GW-MODELS]` | 自定义模型永久登记随 GW-01 单一网关同步目录取代；面板仅列出已同步模型 |
| `D-12` | 9 | `retired` | `tests/models-catalog.test.mjs::[GW-MODELS]` | 半截自定义模型重试随 GW-01 单一同步模型目录取代；无匹配不发起请求 |
| `D-13` | 9 | `contract` | `tests/chat-models.test.mjs::[D-13]` | 附件读取强校验单文件/总体积与数量上限并内联报错 |
| `D-14` | 9 | `contract` | `tests/chat-models.test.mjs::[D-14]` | 导出文件名保留中文/CJK 字符并仅清洗非法路径字符 |
| `D-15` | 1 | `contract` | `crates/store/src/migrations/tests.rs::fresh_open_initializes_canonical_baseline_and_roundtrips_all_domain_tables` | 基线 DDL 外键绑定会话级存储清理，删会话不残留孤儿输出 |
| `D-16` | 1 | `retired` | `crates/store/src/migrations/tests.rs::fresh_open_initializes_canonical_baseline_and_roundtrips_all_domain_tables` | 随 SEED-SKILLS-DEL-01 删除内置种子技能与自动升级逻辑退役；仅存用户技能 |
| `S-01` | 6 | `contract` | `tests/artifact-sandbox.test.mjs::sandbox` | 预览 iframe 与新开视图严格同源隔离，禁止调用宿主特权命令 |
| `S-02` | 6 | `contract` | `crates/server/tests/integration_cases/http_shell.rs::preview_sandbox_and_static_dist_serving_enforce_csp_and_path_safety` | 桌面与 Web 壳强制非空 CSP 安全响应头与静态资源路径安全 |
| `S-03` | 6 | `property` | `crates/drivers/tests/ledger_drivers_props.rs::prop_browser_handed_off_zero_auto_action` | ego 驱动仅接受结构化受限动作模板，严禁向模型开放任意 eval |
| `S-04` | 7 | `property` | `crates/store/tests/ledger_secrets_props.rs::prop_slot_isolation_atomic_0600_and_monotonic_oauth_merge` | 网关密钥仅存原子 0600 本地文件，前端仅见脱敏摘要 |
| `S-05` | 6 | `retired` | `crates/server/tests/integration_cases/server_lan_and_auth.rs::lan` | 随阶段 2 整删 vite.config.ts 开放网关代理退役；默认仅绑 127.0.0.1 |
| `S-06` | 8 | `property` | `crates/drivers/tests/ledger_drivers_props.rs::prop_ssh_unknown_vs_changed_classification_and_untouched_known_hosts` | 全面切换本机 OpenSSH 受控连接态探测，禁止前端伪造已连接态 |
| `S-07` | 8 | `property` | `crates/drivers/tests/ledger_drivers_props.rs::prop_ssh_unknown_vs_changed_classification_and_untouched_known_hosts` | 恒定 StrictHostKeyChecking=yes，未知指纹未获审批绝不写入 known_hosts |
| `S-08` | 6 | `retired` | `crates/app/tests/pi_redteam_e2e.rs::redteam_hostile_workspace_confinement_env_scrubbing_plan_gate_and_lan_rejection` | 旧 Rust l1_protocol 提示词拼接随 PI-RETIRE-01 退役；由 pi 扩展边界与红队套件承接隔离 |
| `S-09` | 6 | `contract` | `crates/app/tests/integration_cases/outbound_url_policy.rs::d8a_and_d8b_outbound_policy_and_upstream_error_redaction` | 出站 URL 与重定向落地地址经站点策略复核后才放行 |
| `S-10` | 6 | `property` | `crates/core/tests/ledger_security_props.rs::prop_site_policy_blocks_all_private_loopback_imds_teredo_and_ipv6_mapped_ranges` | site_policy 拦截全量私网/环回/IMDS/Teredo/IPv6 映射地址防 SSRF 外泄 |
| `S-11` | 6 | `property` | `crates/kernel/tests/ledger_redact_props.rs::prop_redact_log_record_multilayer_json_escapes_zero_raw_leak` | 敏感字段与日志记录全路径脱敏为 [REDACTED]，零明文填表/密钥落盘 |
| `R-01` | 4 | `property` | `crates/app/tests/kernel_contract.rs::contract_a_event_lifecycle_proptest` | 任意成功/失败/取消路径必发且仅发一次终态 RunPhase |
| `R-02` | 4 | `retired` | `crates/app/tests/kernel_contract.rs::contract_a_event_lifecycle_proptest` | 旧 finalize.rs 随 PI-RETIRE-01 退役；由 pi JSONL 增量落盘与终态契约保证已生成内容不丢 |
| `R-03` | 4 | `contract` | `crates/app/tests/kernel_contract.rs::contract_a_cancel_reaps_process_tree_with_zero_orphans` | 运行取消在期限内终止子进程树且零孤儿进程残留 |
| `R-04` | 2 | `property` | `crates/net/tests/ledger_net_props.rs::prop_pi_proxy_bounded_retry_emits_attempt_reset_prefix_and_rejects_unbounded_wait` | 每次上游重试前严格先发 AttemptReset(attempt, reason_code) 清空半截增量 |
| `R-05` | 2 | `property` | `crates/net/tests/ledger_net_props.rs::prop_http_vs_ws_refusal_parity_and_retry_ceiling` | 损坏 JSON 与确定性协议/业务错一律 retryable=false，零无效重发 |
| `R-06` | 2 | `property` | `crates/net/tests/ledger_net_props.rs::prop_parse_retry_after_and_first_byte_timeout_bounds` | 严格解析 Retry-After 秒数/HTTP-date 并实施 <=120s 有界退避 |
| `R-07` | 2 | `property` | `crates/net/tests/ledger_net_props.rs::prop_parse_retry_after_and_first_byte_timeout_bounds` | 首包超时按载荷缩放至 [60s, 180s] 闭区间并配分块空闲超时 |
| `R-08` | 6 | `property` | `crates/core/tests/ledger_security_props.rs::prop_ask_gate_fixed_isolation_never_grants_approve_for_run_and_precancelled_exits` | AskGate 取消与 Drop RAII 100% 清理待审批项，零悬挂残留 |
| `R-09` | 8 | `property` | `crates/drivers/tests/ledger_drivers_props.rs::prop_browser_handed_off_zero_auto_action` | EgoLiteDriver 处于 HandedOff 用户接管态时拒绝一切自动操作与后台关闭 |
| `R-10` | 6 | `property` | `crates/core/tests/ledger_security_props.rs::prop_plan_mode_zero_writes_and_before_tool_call_fail_closed` | 三层终端护栏规则精确区分 /dev/null 只读重定向与真实破坏性写命令 |
| `R-11` | 10 | `static` | `scripts/check.mjs::swallow-or-placeholder` | pnpm check 规则 7 阻断全仓吞错、空 catch 与调试占位输出 |
| `R-12` | 10 | `retired` | `crates/app/tests/kernel_contract.rs::contract_a_event_lifecycle_proptest` | 随阶段 2 整删浏览器版 src/lib/gateway.ts 退役；由 Rust/pi 规范历史树承接 |
| `R-13` | 8 | `contract` | `crates/app/tests/ssh_cancel.rs::ssh` | 取消本地 ssh 进程返回 SSH-013 并向用户如实提示远端命令可能仍在运行 |
| `U-01` | 9 | `property` | `tests/props/gtm-and-streaming.prop.test.mjs::[PROP-GTM-ACCOUNT]` | 未配置网关时前置拦截并单次引导登录/配置，不触发双倍报错 |
| `U-02` | 9 | `contract` | `tests/chat-models.test.mjs::[U-02]` | 助手回复提供唯一一键重试入口，用户消息不渲染冗余重试按钮 |
| `U-03` | 9 | `contract` | `tests/shell-ux.test.mjs::[U-03]` | 空对话无消息时 TopNav 隐藏顶栏上下文占用数字 |
| `U-04` | 9 | `contract` | `tests/shell-ux.test.mjs::[U-04]` | 未连接态收口为单一静稳引导入口，移除脉冲闪烁与重复 CTA |
| `U-05` | 9 | `contract` | `tests/chat-models.test.mjs::[U-05]` | 流式阶段文案收敛至单一 src/ui/phase.ts 来源，零多处矛盾横幅 |
| `U-06` | 9 | `contract` | `tests/shell-ux.test.mjs::[U-06]` | SettingsDrawer 维护设置草稿脏状态并与凭据/同步动作协同 |
| `U-07` | 9 | `contract` | `tests/chat-models.test.mjs::[U-07]` | handleNewChat 复用当前已空同预设会话，避免连按堆叠空对话 |
| `U-08` | 9 | `contract` | `tests/chat-models.test.mjs::[U-08]` | 快捷键提示统一经平台感知 formatShortcut 渲染修饰键 |
| `U-09` | 9 | `contract` | `tests/web-session-csp-grounding.test.mjs::isUserApprovalDecline` | 用户主动拒绝审批（GRD-001）展示为中性取消提示而非红字异常 |
| `U-10` | 9 | `contract` | `tests/shell-ux.test.mjs::[U-10]` | 小于 1024px 窄屏生成产物时不强行展开右侧分栏遮挡对话 |
| `U-11` | 9 | `contract` | `tests/shell-ux.test.mjs::[U-11]` | 所有命令错误经三段式 describeAppError 呈现本地化说明与诊断入口 |
| `U-12` | 9 | `contract` | `tests/shell-ux.test.mjs::[U-12]` | Dialog 与 Drawer 统一 ARIA role=dialog、焦点陷阱与 Esc 行为 |
| `U-13` | 9 | `contract` | `tests/shell-ux.test.mjs::[U-13]` | 顶栏与设置抽屉展示明确计价/倍率单位说明 |
| `U-14` | 10 | `static` | `scripts/check.mjs::ui-internal-terms` | pnpm check 规则 8 阻断 Prism/harness/HITL/offload 等废弃内部术语进入界面 |
| `U-15` | 9 | `contract` | `tests/models-catalog.test.mjs::[GW-MODELS]` | 模型选择面板按同步目录过滤并标记当前会话模型 |
| `U-16` | 8 | `contract` | `tests/browser-ego.test.mjs::[U-16]` | 浏览器面板运行中切换主动停止按钮并暴露生命周期取消 IPC |
| `U-17` | 9 | `contract` | `tests/chat-models.test.mjs::[U-17]` | 深色模式危险按钮背景色采用合法逗号分隔 rgba 语法 |
| `U-18` | 9 | `contract` | `tests/chat-models.test.mjs::[U-18]` | 侧栏重命名按 Esc 取消后阻断后续 onBlur 误提交 |
| `U-19` | 9 | `property` | `tests/props/ledger-ui-props.test.mjs::[Class 9.7]` | en/zh-CN/zh-TW 三语词典键集与 {placeholder} 占位符 100% 对等 |
| `C-01` | 3 | `contract` | `tests/context-virtual-ask.test.mjs::context` | 无上下文预算时不伪造 200k 常数兜底，如实展示未获取/估算态 |
| `C-02` | 3 | `contract` | `crates/app/tests/integration_cases/models_catalog_dispatch.rs::catalog` | 模型上下文窗口以实时网关目录为准，未知模型显式标记估算 |
| `C-03` | 3 | `contract` | `crates/app/tests/kernel_contract.rs::contract_c_compaction_and_attachments_proptest` | 压缩遵守零静默截断契约，超窗与手动压缩路径显式可观测 |
| `C-04` | 9 | `property` | `tests/props/gtm-and-streaming.prop.test.mjs::[PROP-STREAM-SLICE]` | 流式增量隔离在 StreamingBufferSlice，历史消息树保持引用恒等零重排 |
| `C-05` | 3 | `contract` | `crates/store/tests/integration_cases/token_budget.rs::compaction` | 压缩段落独立记录且保留原始消息树支持恢复重纳 |
| `A-01` | 10 | `static` | `scripts/check.mjs::crate-deps` | 8-crate 单向依赖工作区与双壳架构由 pnpm check 规则 3 持续强制 |
| `A-02` | 10 | `contract` | `tests/ci-and-scripts.test.mjs::test:rust` | 统一 pnpm check / pnpm test 与 CI 工作流脚本校验 |
| `A-03` | 10 | `static` | `scripts/check.mjs::file-size` | pnpm check 规则 1 强制非 kernel 源文件 <= 1,000 行 |
| `A-04` | 10 | `static` | `scripts/check.mjs::handwritten-ipc-types` | pnpm check 规则 5 + ts-rs 绑定生成测试严禁手写 IPC 类型双写 |
| `A-05` | 10 | `static` | `scripts/check.mjs::prod-mocks` | pnpm check 规则 2 严禁模拟实现（Mock*）进入产品编译产物 |
| `A-06` | 10 | `static` | `scripts/check.mjs::test-only-exports` | pnpm check 规则 10 阻断无产品调用者的公开导出与死命令 |
| `A-07` | 6 | `property` | `crates/core/tests/ledger_security_props.rs::prop_ask_gate_fixed_isolation_never_grants_approve_for_run_and_precancelled_exits` | 审批统一收口至 AskGate，流式代理统一收口至 crates/net |
| `A-08` | 10 | `contract` | `crates/app/tests/integration_cases/models_catalog_dispatch.rs::catalog` | 模型目录与规格合成唯一收口于后端 catalog |
| `A-09` | 1 | `property` | `crates/store/src/migrations/tests.rs::property_arbitrary_schema_mutations_always_archive_within_parent_and_rebuild_canonical` | 数据库 Schema 指纹校验与自动归档重建取代散落无版本迁移 |
| `A-10` | 10 | `static` | `scripts/check.mjs::glossary-terms` | README 与 docs/glossary.md 术语及错误码前缀由规则 9/13 双向校验 |
| `A-11` | 10 | `contract` | `tests/packaging-and-docs.test.mjs::tauri` | 三平台 Tauri 打包配置、图标与发布流水线完整性校验 |
| `A-12` | 10 | `static` | `scripts/check.mjs::ui-internal-terms` | 系统标识统一为 ai.noexp.workspace，规则 8 禁止旧名 Prism 回流 |
| `A-13` | 10 | `static` | `scripts/check.mjs::test-only-exports` | 死函数与未用导入由 cargo check -D warnings 与规则 10 阻断 |
| `INT-BASE-01` | 10 | `contract` | `crates/server/tests/integration_cases/dual_shell_parity.rs::parity` | 双壳共享统一命令表、布局与运行/审批存储契约 |
| `GOV-008` | 10 | `static` | `scripts/check.mjs::test-truthfulness` | pnpm check 规则 11 严禁测试读取产品源码字符串充当假断言 |
| `UI-Audit-1` | 9 | `contract` | `tests/ui-audit-fixes.test.mjs::360` | 分栏拖拽按真实容器宽度约束聊天区最小宽度不低于 360px |
| `UI-Audit-7` | 9 | `contract` | `tests/ui-audit-fixes.test.mjs::split` | 分栏比例边界与窄屏自适应布局约束 |
| `UI-Audit-4` | 9 | `property` | `tests/props/ledger-ui-props.test.mjs::[Class 9.7]` | 审批模式与理由文案在三语词典中完整对齐 |
| `P1-7` | 2 | `property` | `crates/net/tests/ledger_net_props.rs::prop_http_vs_ws_refusal_parity_and_retry_ceiling` | HTTP 200 内嵌业务错误帧精确映射网关拒绝码，不误判为网络断连 |
| `UI-Sidebar-1` | 9 | `contract` | `tests/ui-redesign.test.mjs::Sidebar` | 左侧栏移除冗余技能卡片区并保持 1440px/390px 布局整洁 |
| `INT-M7-01` | 6 | `contract` | `crates/server/tests/computer_http_e2e.rs::computer` | 非环回/HTTP 壳严格隔离桌面原生电脑控制命令与入口 |
| `UI-Nav-1` | 9 | `contract` | `tests/tool-registry-topnav.test.mjs::TopNav` | 顶栏仅保留面板开关，消除与工作区内部标签栏重复 |
| `B-Files-1` | 8 | `contract` | `tests/files-real.test.mjs::[B-Files-2]` | 本地工作区目录树浏览与文件内容读取真实端到端契约 |
| `B-Files-2` | 8 | `contract` | `tests/files-real.test.mjs::[B-Files-2]` | 工作区文件安全保存、草稿保持与冲突检测契约 |
| `UI-State-1` | 5 | `property` | `tests/props/shared-primitives.prop.test.mjs::[PROP-RES-01]` | 异步资源加载按代数号隔离会话状态，杜绝跨会话串写与永久 loading |
| `UI-Browser-1` | 8 | `contract` | `tests/browser-workspace-state.test.mjs::browser` | 浏览器空间按会话归属隔离，关闭旧标签不误清当前绑定 |
| `B-Files-3` | 6 | `contract` | `crates/app/tests/integration_cases/local_folder_dev.rs::plan_binary_and_size_limits_are_enforced_by_the_real_dispatcher` | 工作区文件访问边界统一拒绝二进制伪装、超限与越界链接 |
| `UI-Run-Usage` | 5 | `property` | `tests/props/run-store.prop.test.mjs::[CE-07][prop]` | usage 事件消耗序号与流式游标单调对齐，不触发假缺口 |
| `UI-Terminal-Approval` | 6 | `property` | `crates/core/tests/ledger_security_props.rs::prop_ask_gate_fixed_isolation_never_grants_approve_for_run_and_precancelled_exits` | 停止信号贯穿待决 AskGate 审批与终端执行 |
| `INT-M7-Profile` | 1 | `contract` | `crates/app/tests/integration_cases/isolated_desktop_profile.rs::explicit_profile_stores_credentials_in_its_own_directory` | 显式独立 profile 隔离凭据与数据库目录，零触碰系统钥匙串 |
| `B-Workspace-Default` | 8 | `contract` | `tests/managed-workspaces.test.mjs::concurrent creation binds one dated folder` | 默认受管工作区目录幂等创建、绑定与缺失目录显式报错 |
| `UI-Web-Session` | 6 | `contract` | `tests/http-session-browser.test.mjs::cookie` | 多端口本机 Web 服务会话 Cookie 按监听端口隔离不互覆 |
| `B-Workspace-Notice` | 9 | `contract` | `tests/managed-workspaces.test.mjs::publishes one location` | 创建工作区分栏重挂期间保留工作区保存位置通知 |
| `UI-Workspace-Key` | 9 | `contract` | `tests/project-workspace-real.test.mjs::workspace` | 工作区顶栏与选择器组件命名空间隔离，消除旧栏残留 |
| `CI-Platforms` | 10 | `contract` | `tests/ci-and-scripts.test.mjs::[A-02]` | 跨平台构建工作流与统一测试入口脚本校验 |
| `RUN-RECOVERY-01` | 4 | `contract` | `tests/run-recovery-ui.test.mjs::recovery` | 订阅者异常后仍保留并呈现回合终态错误 |
| `RUN-TRACE-01` | 4 | `contract` | `crates/store/tests/integration_cases/trace_order.rs::trace` | 运行诊断轨迹序号由 SQLite 存储层单调唯一分配 |
| `GW-SCHEDULE-01` | 3 | `contract` | `crates/app/tests/scheduler_e2e.rs::schedule` | 定时任务执行严格复用统一网关模型入口 |
| `GC-MERGE-01` | 3 | `retired` | `crates/app/tests/integration_cases/group_chat.rs::group` | 旧 Rust 自动截断续写随 PI-RETIRE-01 退役；群聊成员模型由 pi 会话桥接保持 |
| `GC-DIR-01` | 9 | `contract` | `crates/app/tests/integration_cases/models_catalog_dispatch.rs::models` | 模型目录按当前网关源收敛并保留有效默认模型 |
| `GC-ROUTE-01` | 3 | `contract` | `crates/app/tests/integration_cases/group_chat.rs::group` | 群聊回合按成员配置或默认模型准确路由上游请求 |
| `GC-ROUND-01` | 4 | `contract` | `crates/app/tests/integration_cases/group_chat.rs::group` | 多 Bot 群聊成员轮询调度与中途停止契约 |
| `GC-UI-01` | 9 | `contract` | `tests/group-chat-ui.test.mjs::GroupMembersBar` | 群聊界面组件、事件流与 kernel 模块化拆分 |
| `GC-02-MEM-01` | 8 | `contract` | `crates/app/tests/integration_cases/group_chat_memory.rs::memory` | 群成员独立记忆宫殿绑定、工具范围与默认主持人路由 |
| `BATCH-ORDER-02` | 5 | `retired` | `crates/app/tests/kernel_contract.rs::contract_a_event_lifecycle_proptest` | 旧 core/run/concurrency.rs（含 CE-05）随 PI-RETIRE-01 退役；由 pi 顺序工具队列承接 |
| `BATCH-ORDER-01` | 5 | `retired` | `crates/app/tests/kernel_contract.rs::contract_a_event_lifecycle_proptest` | 旧 core/run 同批次写锁随 PI-RETIRE-01 退役；由会话级文件锁与 pi 顺序执行承接 |
| `GATE-REAL-02` | 10 | `static` | `scripts/check.mjs::test-truthfulness` | 执行与工作区测试统一接入真实双壳入口并受规则 11 监督 |
| `PROMPT-HISTORY-01` | 3 | `retired` | `crates/app/tests/kernel_contract.rs::contract_c_compaction_and_attachments_proptest` | 旧 Rust 提示词历史拼接随 PI-RETIRE-01 退役；由 pi JSONL v3 规范角色消息承接 |
| `UX-APPROVED-01` | 9 | `contract` | `tests/side-chat-ui.test.mjs::[SIDE-01]` | 主对话与关联侧聊批准布局、回执边界及预览归属隔离 |
| `SIDE-DRAFT-01` | 9 | `contract` | `tests/side-draft-reload-real.test.mjs::draft` | 关联侧聊未发送草稿跨页面刷新持久化恢复 |
| `PLAT-UPDATE-01` | 9 | `property` | `tests/props/ledger-ui-props.test.mjs::[Class 9.5]` | 全部设置关闭入口拦截未保存草稿，更新确认与草稿状态一致（含 #plat-update-01-regression） |
| `UI-Browser-2` | 8 | `property` | `crates/drivers/tests/ledger_drivers_props.rs::prop_browser_handed_off_zero_auto_action` | ego 脚本回执按 __NOEXP_EGO_RESULT__: 哨兵跨 stdout/stderr 统一解析 |
| `SEC-F4b-1` | 6 | `retired` | `crates/app/tests/pi_redteam_e2e.rs::redteam_hostile_workspace_confinement_env_scrubbing_plan_gate_and_lan_rejection` | 旧 core::run 污染追踪随 PI-RETIRE-01 退役；由 pi 沙箱与受控桥接红队契约防护 |
| `DESK-URL` | 8 | `contract` | `tests/terminal-address.test.mjs::http` | 终端输出 HTTP(S) 链接在当前会话浏览器打开并继续受私网 SSRF 策略约束 |
| `PAR-02` | 1 | `retired` | `crates/store/src/migrations/tests.rs::property_arbitrary_schema_mutations_always_archive_within_parent_and_rebuild_canonical` | 多版本迁移执行器随阶段 2 STO-SQUASH-01 压平退役；由基线指纹校验与归档重建取代 |
| `SCHED-FAIL-01` | 4 | `contract` | `crates/store/tests/integration_cases/schedule_finish.rs::schedule` | 定时任务启动前置读取失败仍写入失败运行记录并推进下次触发时间 |
| `ADR-RENUM-01` | 10 | `contract` | `tests/packaging-and-docs.test.mjs::[A-10]` | 工程文档与术语表编号唯一且与仓库对齐 |
| `KERNEL-CAP-01` | 10 | `retired` | `scripts/check.mjs::kernel-file-size` | 合计 2,500 行旧规则已由 KERNEL-CAP-02（单文件 <=1,500 行，规则 15）正式取代 |
| `DOC-02` | 10 | `contract` | `tests/packaging-and-docs.test.mjs::[A-10]` | 治理工程文档收敛并与 README 索引一致 |
| `GIT-UNION-01` | 10 | `contract` | `tests/packaging-and-docs.test.mjs::[A-11]` | 构建配置与文档消除并行合并热点冲突 |
| `ACCT-PLAN-01` | 7 | `contract` | `crates/net/tests/account_oauth.rs::oauth` | NOEXP 账户 OAuth PKCE 登录与设备凭据生命周期契约 |
| `ACCT-LIVE-01` | 7 | `contract` | `crates/net/tests/account_lifecycle.rs::account` | 现有网关 Key 与账户摘要、模型目录全链路打通 |
| `ACCT-BAL-01` | 9 | `property` | `tests/props/gtm-and-streaming.prop.test.mjs::[PROP-GTM-ACCOUNT]` | 彻底移除写死 0 美元假字段，仅从网关真实账户接口渲染余额 |
| `STO-DOC-01` | 7 | `property` | `crates/store/tests/ledger_secrets_props.rs::prop_slot_isolation_atomic_0600_and_monotonic_oauth_merge` | 本地密钥文件 v1 结构化 JSON 文档读写与旧文件纯文本升级 |
| `EXT-OPEN-01` | 8 | `contract` | `crates/drivers/tests/open_launcher.rs::open` | 外部链接启动统一收敛至 drivers 唯一安全启动器 |
| `WS-CKPT-01` | 8 | `property` | `crates/app/tests/hotpath_speed_props.rs::proptest_lazy_checkpoint_materializes_at_most_once_strictly_before_first_mutating_tool` | Git 回合检查点异常只记运行诊断轨迹，不阻断纯问答主流程 |
| `SRV-ISO-01` | 1 | `contract` | `crates/app/tests/integration_cases/isolated_desktop_profile.rs::relative_override_fails_before_selecting_a_system_profile` | 指定显式独立数据路径时严禁读取或导入真实用户旧目录 |
| `PREVIEW-CDN-01` | 6 | `contract` | `tests/preview-external-script.test.mjs::https` | 预览沙箱受控放行合法外部 HTTPS 脚本并维持宿主隔离 |
| `PROMPT-FULL-01` | 3 | `retired` | `sidecar/pi-extension/noexp.ts::before_agent_start` | 旧 Rust 系统提示词模板随 PI-RETIRE-01 退役；由首方 pi 扩展注入完整编码规范 |
| `OUT-CONT-01` | 2 | `retired` | `crates/app/tests/kernel_contract.rs::contract_a_event_lifecycle_proptest` | 旧 core::run 自动续写循环随 PI-RETIRE-01 退役；由 pi 原生多轮续写与黑盒契约承接 |
| `UX-UNLOCK-01` | 9 | `retired` | `crates/server/tests/integration_cases/server_lan_and_auth.rs::auth` | 解锁页随 AUTH-OPEN-01 取消 Web 壳口令解锁而整删退役 |
| `AUTH-OPEN-01` | 6 | `contract` | `crates/server/tests/integration_cases/server_lan_and_auth.rs::lan` | Web 壳取消口令解锁页并与局域网显式开启边界对齐 |
| `MERGE-MAIN-01` | 2 | `retired` | `crates/net/tests/pi_gateway_proxy.rs::model` | 旧自动续写模型透传随 PI-RETIRE-01 退役；由 PiGatewayProxy 保真转发上游请求模型 |
| `MERGE-MAIN-02` | 10 | `contract` | `tests/server-binary-real.test.mjs::server` | Node 测试统一通过共享 server-binary 辅助定位构建产物 |
| `INT-MAIN-01` | 10 | `static` | `scripts/check.mjs::crate-deps` | 主线与集成分支收敛后通过全量 22 项静态门禁校验 |
| `KERNEL-CAP-02` | 10 | `static` | `scripts/check.mjs::kernel-file-size` | pnpm check 规则 15 强制 crates/kernel/src 单文件 <= 1,500 行 |
| `GC-MDL-01` | 9 | `contract` | `crates/store/tests/integration_cases/group_members.rs::model` | 群聊成员模型按最近同步的网关模型目录校验 |
| `GC-CODES-01` | 10 | `static` | `scripts/check.mjs::error-code-meaning` | pnpm check 规则 13 强制全仓错误码与日志码唯一无冲突 |
| `LAN-HARDEN-01` | 6 | `contract` | `crates/app/tests/pi_redteam_e2e.rs::redteam_hostile_workspace_confinement_env_scrubbing_plan_gate_and_lan_rejection` | 局域网暴露仅由 --lan/--bind 显式开启且阻断远端高危原生控制命令 |
| `B7-01` | 2 | `property` | `crates/net/tests/ledger_net_props.rs::prop_http_vs_ws_refusal_parity_and_retry_ceiling` | HTTP 200 携带 error JSON 体时精确识别为不可重试拒绝，零盲目重发 |
| `PICKER-RACE-01` | 5 | `contract` | `tests/folder-picker-race-real.test.mjs::picker` | 文件夹选择器首次异步列表晚到时绝不覆盖用户已输入路径 |
| `SCHED-ERR-02` | 4 | `contract` | `crates/store/tests/integration_cases/schedule_finish.rs::conversation` | 定时任务读取会话瞬时失败不再误判为会话已删除 |
| `TEST-NAME-01` | 10 | `contract` | `tests/web-open-session.test.mjs::session` | Web 会话测试命名与无口令打开语义保持一致 |
| `STALE-PAGE-01` | 9 | `contract` | `tests/stale-page-build.test.mjs::stale` | 服务端升级后旧前端包检测构建版本漂移并提示刷新 |
| `MERGE-FIX-01` | 9 | `contract` | `tests/ssh-environment-real.test.mjs::390` | 390px 窄屏 SSH 界面布局与并发门禁稳定无抖动 |
| `FLAKY-FANOUT-01` | 5 | `contract` | `tests/fanout-store-real.test.mjs::fanout` | 并行对比运行中切走视图与存储状态收敛无超时竞态 |
| `HOTSPOT-CMD-01` | 10 | `contract` | `tests/transport-command-types.test.mjs::Command` | 命令声明收口至单一权威注册表并与前端传输类型同步 |
| `HOTSPOT-I18N-01` | 9 | `static` | `scripts/check.mjs::i18n-catalog` | pnpm check 规则 16 强制命名空间拆分词典三语非空且占位符一致 |
| `FLAKY-SIDE-01` | 5 | `contract` | `tests/side-queue-real.test.mjs::queue` | 关联侧聊回传排队在高负载下顺序投递无丢帧 |
| `FE-STATE-03` | 5 | `contract` | `tests/pending-asks-real.test.mjs::pending` | 待确认审批列表读取失败显式呈现错误，绝不伪装为无待办请求 |
| `DOC-E06` | 10 | `contract` | `crates/app/tests/monitor_metrics.rs::phase1b_error_location_feedback_sanitization_and_monitor_dashboard_work_end_to_end` | 应用内监控指标不再解析修复台账，移除虚假进度完整度指标 |
| `INFRA-07-WT` | 4 | `contract` | `crates/drivers/tests/card4_r2_worktrees.rs::worktree` | Git 工作树清理步骤失败逐项汇总上报，不静默丢弃残留 |
| `CORE-06` | 10 | `retired` | `scripts/check.mjs::test-only-exports` | 仅测试调用的旧 compile_prompt 已删除并随 PI-RETIRE-01 整块退役，规则 10 防复发 |
| `XC-11` | 10 | `static` | `scripts/check.mjs::port-defaults` | 删除单调用方 LogSink 端口，全仓日志统一走 tracing |
| `CORE-07` | 10 | `static` | `scripts/check-exports.mjs::checkTestOnlyPublicExports` | 规则 10 正确解析多行 pub use 续行，避免误判产品调用方 |
| `CORE-07b` | 10 | `static` | `scripts/check-exports.mjs::checkTestOnlyPublicExports` | 规则 10 排除私有 use 自引用，精确识别仅测试使用的公开项（含 #core-07b-fix） |
| `FE-STATE-03b` | 9 | `contract` | `tests/pending-asks-real.test.mjs::alert` | 待确认审批读取失败提示就近呈现在审批区 |
| `INFRA-07b` | 4 | `contract` | `tests/startup-worktree-cleanup-real.test.mjs::worktree` | 启动工作树清理失败向用户可见提示，并按 git worktree list --porcelain 核验（含 #infra-07b-fix） |
| `FLAKY-SIDE-02` | 5 | `contract` | `tests/side-live-fork-real.test.mjs::side` | 侧聊初始消息树晚到时不覆盖已完成流式产物 |
| `SIDE-RET-01` | 5 | `contract` | `tests/side-queue-real.test.mjs::side` | 父任务结束后侧聊回传队列按确定性时机派发 |
| `HOTSPOT-I18N-02` | 9 | `contract` | `tests/i18n-catalog.test.mjs::catalog` | i18n 目录测试校验结构与命名空间完整性，不写死脆弱键总数 |
| `LEGACY-DEL-01a` | 1 | `retired` | `crates/app/tests/integration_cases/isolated_desktop_profile.rs::profile` | 删除旧 Prism 应用目录自动迁移，仅认 ai.noexp.workspace 标准目录 |
| `LEGACY-DEL-01b` | 9 | `retired` | `scripts/check.mjs::ui-internal-terms` | 删除 prism-* 本地存储键双写与读取，规则 8 阻断旧前缀回流 |
| `LEGACY-DEL-01c` | 7 | `retired` | `crates/store/tests/secret_configuration.rs::separate_instances_read_current_disk_state_and_never_reuse_a_deleted_key` | 历史按路径哈希钥匙串迁移已退役；现存验证覆盖同目录共享文件与撤销读取 |
| `LEGACY-DEL-01d` | 1 | `retired` | `crates/store/src/migrations/tests.rs::fresh_open_initializes_canonical_baseline_and_roundtrips_all_domain_tables` | 删除 SQLite 明文 api_key 列迁移步骤，基线 DDL 零明文密钥列 |
| `LEGACY-DEL-01e` | 8 | `retired` | `crates/drivers/tests/checkpoint_head_state.rs::checkpoint` | 删除旧 refs/noexp-checkpoints/* 引用迁移 |
| `LEGACY-DEL-01f` | 8 | `retired` | `crates/app/tests/integration_cases/palace_key_file.rs::palace` | 删除旧版记忆宫殿散落文件自动迁移 |
| `PALACE-KEY-01` | 7 | `static` | `scripts/check.mjs::SECRET_FILE_WRITERS` | 记忆宫殿密钥按 ADR-017 存独立 0600 文件，规则 3 锁定仅两处合法秘密文件写入方 |
| `ALIAS-DEL-01` | 10 | `contract` | `tests/transport-command-types.test.mjs::GOV-021` | 删除 presetId 与桌面 create_conversation 旧 model 别名，命令只接受生成绑定规范字段名（含 #alias-del-01-desktop-model） |
| `EMBED-DEL-01` | 8 | `retired` | `crates/net/tests/integration_cases/qdrant_keyword.rs::keyword` | 删除向量嵌入死链，记忆宫殿统一走关键词/FTS5 检索 |
| `CTX-DESIGN-01` | 3 | `contract` | `crates/app/tests/kernel_contract.rs::contract_c_compaction_and_attachments_proptest` | ADR-018 上下文管理设计落地为 pi 混合内核压缩契约 |
| `FLAKY-SIDE-03` | 9 | `contract` | `tests/side-draft-reload-real.test.mjs::keepalive` | 超长侧聊草稿跨刷新恢复不依赖脆弱的页面卸载保活假设（含 #flaky-side-03-fix） |
| `BENCH-J1-01` | 4 | `contract` | `tests/benchmark-processes.test.mjs::ps` | 基准进程表采样按需过滤命令行并显式报告宿主演示环境限制（含 #bench-j1-01-fix） |
| `NC-CL-01` | 7 | `static` | `scripts/check.mjs::gray-build` | 编译期区分官方与灰度网关源，规则 21 锁定发布构建永不混入灰度特性 |
| `LINT-FMT-01` | 10 | `static` | `scripts/check.mjs::rustfmt` | pnpm check 规则 17 强制全工作区 cargo fmt --all -- --check 零差异 |
| `LINT-FMT-02` | 10 | `static` | `scripts/check.mjs::file-size` | rustfmt 后全部非 kernel 文件严守 <= 1,000 行上限 |
| `CRATE-01` | 10 | `contract` | `crates/server/tests/integration_cases/desktop_envelope_contract.rs::invoke` | 桌面壳收敛为单一 invoke_command 分发入口 |
| `CRATE-05` | 10 | `static` | `scripts/check-crate-deps.mjs::checkCrateManifests` | crate 依赖门禁通过 cargo metadata 精确校验真实包名与依赖边 |
| `BENCH-L1-RETRY-01` | 2 | `contract` | `tests/benchmark-scorecard.test.mjs::[GOV-008]` | 基准重试种子与必过计分卡真实执行校验 |
| `GOV-010` | 10 | `static` | `scripts/check.mjs::file-size` | 后台任务追踪模块按职责拆分并受规则 1 行数上限保护 |
| `CORE-05` | 3 | `retired` | `crates/net/tests/ws_pool_isolation.rs::ws_pool_reuses_across_separate_turn_leases_and_isolates_lanes_conversations_and_keys` | 旧 core::context::aux_turn 随 PI-RETIRE-01 退役；辅助请求隔离由 net 层通道与 pi 桥接承接 |
| `UI-04-REG` | 9 | `contract` | `tests/tool-registry-real.test.mjs::registry` | 前端工具注册表作为应用壳唯一工具面板入口来源 |
| `INFRA-01` | 10 | `static` | `scripts/check.mjs::port-defaults` | pnpm check 规则 18 严禁 kernel 端口 trait 编写伪造字面量默认方法体 |
| `INFRA-01c` | 10 | `static` | `scripts/check-port-defaults.mjs::checkPortDefaults` | 登记规则 18 数据流盲区并在 check-port-defaults.mjs 固化边界测试 |
| `INFRA-01d` | 8 | `property` | `crates/net/tests/ledger_net_props.rs::prop_qdrant_pagination_and_index_completeness` | Qdrant 宫殿导出循环翻页直至 next_page_offset 为空，突破 10,000 条截断 |
| `INFRA-01e` | 8 | `property` | `crates/net/tests/ledger_net_props.rs::prop_qdrant_pagination_and_index_completeness` | Qdrant 关键词检索与列表完整遍历全部分页零漏项（含 #infra-01e-fix） |
| `INFRA-01f` | 10 | `contract` | `tests/check-port-defaults.test.mjs::checkPortDefaults` | 补齐规则 18 对分支尾表达式的静态扫描测试 |
| `XC-07` | 6 | `property` | `crates/kernel/tests/ledger_redact_props.rs::prop_redact_log_record_multilayer_json_escapes_zero_raw_leak` | 全仓唯一 kernel::redact / redact_log_record 在日志落盘前彻底脱敏 |
| `XC-07b` | 6 | `property` | `crates/kernel/tests/ledger_redact_props.rs::prop_redact_prefixed_aws_bearer_and_pem_blocks_never_leak` | 明确自由文本无引号多词键值边界并验证引号/未知认证方案/结构化 JSON 全量脱敏 |
| `XC-07c` | 6 | `contract` | `crates/app/tests/log_redaction_console.rs::redact` | 控制台日志层统一经 kernel::redact 脱敏后再输出（含 #xc-07c-fix） |
| `UI-04-REG-b` | 9 | `contract` | `tests/i18n-catalog.test.mjs::catalog` | 清理已移除导航提示遗留测试引用并与现行词典同步 |
| `FLAKY-SIDE-04` | 9 | `contract` | `tests/chat-draft-real.test.mjs::[PORT-INT-WIP]` | 输入框草稿与选区状态在窗口焦点切换和重启后保持稳定（含 #flaky-side-04-fix） |
| `NC-CL-05-CALLBACK` | 6 | `contract` | `crates/net/tests/integration_cases/account_callback.rs::callback` | OAuth 环回回调严格绑定 127.0.0.1、校验 state 与请求大小上限 |
| `XC-10` | 10 | `static` | `scripts/check.mjs::env-registry` | pnpm check 规则 19 强制全仓 NOEXP_* 环境变量唯一登记于 kernel::env 并与 README 对齐 |
| `CORE-02` | 10 | `static` | `scripts/check.mjs::tool-name-literals` | pnpm check 规则 20 强制内置工具名字面量唯一收敛于 core::tools::registry |
| `FE-STATE-05` | 9 | `contract` | `tests/command-error.test.mjs::describeAppError` | 前端命令错误统一形状并经 describeAppError 呈现，返回类型全由后端生成 |
| `INFRA-06` | 10 | `static` | `scripts/check.mjs::PROCESS_BOUNDARY` | pnpm check 规则 3 强制子进程派生唯一收口于 crates/drivers/src/process.rs 并整树回收 |
| `INFRA-06b` | 4 | `contract` | `crates/drivers/tests/process_tree_tests.rs::process` | 子进程组/Job Object 生命周期与超时取消整树终止验证 |
| `INFRA-07c` | 4 | `contract` | `tests/startup-worktree-cleanup-real.test.mjs::cleanup` | 启动工作树清理失败提示保留步骤名、分支与仓库且跨重启可见（含 #infra-07c-fix） |
| `CREAO-UI-01` | 9 | `contract` | `tests/ui-redesign.test.mjs::[UI-Redesign-3]` | 左侧栏、中间栏与品牌字体按选定视觉规范渲染 |
| `CREAO-UI-01a` | 9 | `contract` | `tests/ui-redesign.test.mjs::[UI-Redesign-1]` | 纸/墨双主题切换与首帧防闪烁默认变量契约 |
| `CREAO-UI-01b` | 9 | `contract` | `tests/ui-redesign.test.mjs::[UI-Sidebar-1]` | 左侧栏导航层级与会话列表空间隔离 |
| `CREAO-UI-01c` | 9 | `contract` | `tests/creao-home-real.test.mjs::[GTM-02/GTM-04]` | 首页居中欢迎区、输入框与核心起步卡布局 |
| `CREAO-UI-01d` | 9 | `contract` | `tests/ui-redesign.test.mjs::[UI-Redesign-4]` | 工具与侧栏入口具备完整三语文案与可访问标签 |
| `CREAO-04` | 9 | `contract` | `tests/creao-schedule-lan-real.test.mjs::schedule` | 对话请求一键转为可重复运行的定时任务 |
| `CREAO-05` | 9 | `contract` | `tests/creao-slides.test.mjs::slide` | 本地幻灯片草稿编辑与导出契约 |
| `CREAO-01` | 1 | `property` | `crates/store/tests/integration_cases/global_search.rs::prop_fts5_trigram_and_short_fallback_match_naive_scan_across_ascii_cjk_and_punctuation` | 全局搜索覆盖对话标题、正文与工作区，FTS5 trigram 与精确扫描等价 |
| `CREAO-03` | 9 | `property` | `tests/props/ledger-ui-props.test.mjs::[Class 9.2]` | 输入框 / 斜杠菜单展示谓词与发送分发谓词严格等价 |
| `CREAO-02` | 3 | `contract` | `tests/creao-composer-files-real.test.mjs::attachment` | 输入框 + 菜单添加本机文件与工作区文本文件 |
| `CREAO-09` | 8 | `contract` | `crates/drivers/tests/creao_09_narration.rs::narration` | 本机离线语音引擎为助手回复配音 |
| `CREAO-07` | 8 | `contract` | `tests/creao-workspace-files-real.test.mjs::workspace` | 文件面板把工作区文件加入对话并支持从本机复制文本文件 |
| `CREAO-06` | 9 | `contract` | `tests/creao-mcp-mentions-real.test.mjs::@` | 输入框 @ 菜单提及已启用本地 MCP 工具 |
| `CREAO-08` | 9 | `contract` | `tests/creao-video.test.mjs::video` | 预览面板内置本地视频工作室编辑与播放 |
| `CREAO-13` | 9 | `contract` | `tests/creao-svg-png.test.mjs::svg` | SVG 产物导出 PNG 与 /image 斜杠指令联动 |
| `CREAO-10` | 9 | `contract` | `tests/creao-schedule-portable-real.test.mjs::schedule` | 定时任务可移植文件导入导出及立即运行附加一次性输入 |
| `CREAO-15` | 8 | `contract` | `crates/drivers/tests/creao_15_transcription.rs::whisper` | 本机 whisper.cpp 离线音频转写驱动契约 |
| `CREAO-11` | 9 | `contract` | `tests/creao-tab-restore-real.test.mjs::restore` | 同标签页刷新后恢复激活会话、预览选择与待重附文件提示 |
| `CREAO-12` | 5 | `contract` | `tests/creao-workflow-run-real.test.mjs::workflow` | 已批准计划交由会话代理执行并支持 /workflow run 启动 |
| `CREAO-16` | 1 | `contract` | `crates/store/tests/integration_cases/schedule_versions.rs::version` | 定时任务配置历史版本预览与一键恢复 |
| `CREAO-14` | 8 | `contract` | `crates/drivers/tests/creao_14_video_export.rs::ffmpeg` | 受限窗口环境下通过本机 FFmpeg 导出视频工作室 MP4 |
| `CREAO-17` | 9 | `contract` | `tests/creao-home-real.test.mjs::[GTM-02/GTM-04]` | 首页起步卡整合本地差异化能力与配方导入导出 |
| `CREAO-INT-01` | 3 | `contract` | `crates/app/tests/kernel_contract.rs::contract_c_compaction_and_attachments_proptest` | 上下文管理与 CREAO 特性合流后保持压缩契约一致 |
| `CREAO-INT-02` | 9 | `property` | `tests/props/ledger-ui-props.test.mjs::[Class 9.2]` | /compact 仅在发送路径真实触发压缩的输入上下文展示 |
| `CREAO-INT-03` | 3 | `contract` | `crates/app/tests/kernel_contract.rs::contract_c_compaction_and_attachments_proptest` | 压缩摘要完整读取并保留用户附带的文本文件内容 |
| `CREAO-INT-04` | 1 | `contract` | `crates/store/src/migrations/tests.rs::ce01_drifted_v044_v048_v049_and_wal_legacy_databases_archive_losslessly_and_rebuild_cleanly` | 历史 v044/v048/v049 漂移旧库自动无损归档为 .bak 并重建干净基线库 |
| `CREAO-INT-05` | 4 | `contract` | `tests/cleanup-resources.test.mjs::cleanupResources` | 真机测试严格先停浏览器与服务器再清理临时目录 |
| `CREAO-INT-06` | 9 | `property` | `tests/props/ledger-ui-props.test.mjs::[Class 9.1]` | NOEXP 账户与 8 类网关拒绝恢复码在主界面无缝融合 |
| `CREAO-INT-07` | 4 | `contract` | `tests/cleanup-resources.test.mjs::cleanupResources` | 浏览器停止抛错时仍继续停止测试服务器与本机模拟网关 |
| `SEED-SKILLS-DEL-01` | 1 | `contract` | `tests/skills-catalog-real.test.mjs::skills` | 彻底移除应用自带种子技能，技能库仅展示用户自建/导入项 |
| `M13-CONTEXT-01` | 8 | `contract` | `crates/app/tests/p7_startup_and_files_tests.rs::SqliteStore` | 读写分离连接池与 busy_timeout 保证记忆检索守住上下文期限 |
| `SETTINGS-REOPEN-01` | 9 | `property` | `tests/props/ledger-ui-props.test.mjs::[Class 9.5]` | 放弃未保存设置修改后重开抽屉首帧严格展示初始落盘配置，零闪现旧草稿 |
| `ADR-018-ACCEPT` | 3 | `contract` | `crates/app/tests/kernel_contract.rs::contract_c_compaction_and_attachments_proptest` | 锁定 ADR-018 上下文管理契约并在混合 pi 内核兑现 |
| `CTX-DEAD-01` | 3 | `retired` | `scripts/check.mjs::test-only-exports` | 删除 rolling_summary/DeepSummary/ToolOutputTrim 等二级裁剪死代码 |
| `CTX-DUP-01` | 3 | `retired` | `crates/store/tests/integration_cases/token_budget.rs::token_budget_with_attachments_segments_and_reported_usage_is_stable` | 旧重复上下文计算随 PI-RETIRE-01 收口为单一 token 预算视图 |
| `CTX-ACCT-01` | 3 | `contract` | `crates/net/tests/pi_gateway_proxy.rs::usage` | PiGatewayProxy 按请求旁路采集真实网关 usage，彻底移除估算校准表 |
| `CTX-TRIG-01` | 3 | `retired` | `crates/app/tests/kernel_contract.rs::contract_c_compaction_and_attachments_proptest` | 旧触发器随 PI-RETIRE-01 退役；现存契约只验证手动压缩与附件，当前自动压缩关闭，G4 评分失败，不能据此声明自动阈值触发已承接 |
| `CTX-OVF-01` | 3 | `retired` | `crates/app/tests/kernel_contract.rs::contract_c_compaction_and_attachments_proptest` | 旧 Rust 超窗重试器随 PI-RETIRE-01 退役；现存契约只验证手动压缩与附件，当前没有 HTTP 400 超窗压缩重试，G5 评分失败，恢复能力未被该契约覆盖 |
| `CTX-CACHE-01` | 2 | `property` | `crates/net/tests/ledger_net_props.rs::prop_ws_pool_key_strict_four_tuple_isolation` | 稳定 prompt_cache_key 透传并纳入上游 WebSocket 四元组隔离键 |
| `CTX-ITEMS-01` | 3 | `property` | `crates/app/tests/p8_projection_contract.rs::prop_post_crash_jsonl_cursor_resume_matches_clean_full_projection` | 运行工具调用与消息条目持久化于 pi JSONL v3 并无损投影至 SQLite |
| `CTX-SUM-01` | 3 | `retired` | `crates/app/tests/kernel_contract.rs::contract_c_compaction_and_attachments_proptest` | 旧 Rust cut_point.rs（含 CE-09）随 PI-RETIRE-01 退役；直接使用官方 pi 原生切点与摘要迭代 |
| `CTX-UX-01` | 9 | `property` | `tests/props/ledger-ui-props.test.mjs::[Class 9.2]` | /compact [说明] 斜杠指令识别、压缩事件通知与界面反馈一致 |
| `CTX-BENCH-01` | 3 | `contract` | `tests/benchmark-scorecard.test.mjs::[GOV-008]` | 基准测试压缩场景与严格计分卡真实触发校验 |
| `FLAKY-LOAD-01` | 10 | `contract` | `tests/server-binary-real.test.mjs::[FLAKY-LOAD-01]` | 并行 Node 测试共享单次预构建服务端二进制，消除运行期覆写 |
| `NC-CL-06` | 7 | `contract` | `crates/net/tests/account_bootstrap.rs::bootstrap` | OAuth 登录后自动为当前设备领取 App Key 并写入当前网关槽 |
| `NC-CL-10` | 7 | `contract` | `crates/app/tests/noexp_sign_in.rs::sign_in` | NOEXP 账户登录、刷新与退出全生命周期验收归一 |
| `NC-CL-10-BINDINGS` | 10 | `contract` | `crates/app/tests/export_bindings.rs::export_all_ts_bindings` | 账户返回结构纳入 ts-rs 单文件 bindings.ts 零漂移校验 |
| `NC-CL-07/08` | 7 | `property` | `crates/store/tests/ledger_secrets_props.rs::prop_slot_isolation_atomic_0600_and_monotonic_oauth_merge` | 账户摘要、refresh_token 单次轮换与退出清理共享单调槽位生命周期（#nc-cl-07-08） |
| `NC-CL-08-GRANT-01` | 7 | `contract` | `crates/app/tests/noexp_sign_in/refresh_failures.rs::refresh` | 瞬时网络失败保留本地登录态，仅已发送且作废授权清除本地令牌 |
| `NC-CL-08-READ-01` | 7 | `contract` | `crates/app/tests/noexp_sign_in/storage_reads.rs::read` | 安全存储读取失败精确报读错码，绝不误报为凭据无法保存（ACC-037） |
| `NC-CL-09` | 9 | `contract` | `tests/account-settings-transport.test.mjs::account` | 桌面与 Web 双壳账户设置展示及保存边界一致 |
| `NC-CL-10-LOG` | 6 | `contract` | `crates/app/tests/log_redaction_on_disk.rs::redact` | 真实落盘日志文件脱敏回归与宿主日志过滤器隔离 |
| `NC-CL-10-TEST-FEATURES` | 2 | `property` | `crates/net/tests/ledger_net_props.rs::prop_http_vs_ws_refusal_parity_and_retry_ceiling` | 官方与灰度双构建协议回归显式通过 net/test-gateway 接入本机测试网关 |
| `NC-CL-10-TEST-RESOURCES` | 4 | `contract` | `tests/chromium-pool-fault.test.mjs::pool` | 真实 Chromium 浏览器测试池化复用并执行严格并发上限 |
| `NC-CL-09-NATIVE-OPEN` | 7 | `contract` | `crates/app/tests/noexp_sign_in/reopen.rs::reopen` | 桌面端重开待完成 OAuth 授权页直连系统安全启动器 |
| `L1-01` | 8 | `property` | `crates/app/tests/hotpath_speed_props.rs::proptest_optimized_git_checkpoint_preserves_head_index_and_exact_rollback_fidelity` | 精简并行无依赖 Git 读取并保持快照精确回滚保真度 |
| `M14B-FIXTURE-01` | 6 | `contract` | `tests/m14b-fixture.test.mjs::https` | 并行浏览器基准夹具使用显式受控本地测试入口 |
| `EGO-READY-01` | 8 | `contract` | `tests/ego-diagnostics.test.mjs::ego` | 精确区分 ego 浏览器能力缺失、连接健康异常与首次引导态 |
| `NC-CL-10-BROWSER-03` | 4 | `contract` | `tests/chromium-shutdown.test.mjs::stop` | 按真实 OS 进程存活与僵尸态判定清理 Chromium，不盲信退出通知 |
| `NC-CL-10-BROWSER-04` | 4 | `contract` | `tests/chromium-endpoint-ready.test.mjs::DevToolsActivePort` | 等待 DevToolsActivePort 完整写入换行与路径后再发起 CDP 连接 |
| `GWA-WS-01` | 2 | `property` | `crates/net/tests/ledger_net_props.rs::prop_http_vs_ws_refusal_parity_and_retry_ceiling` | WebSocket 升级遭遇 408/429/5xx 时按 Retry-After 与 HTTP 完全一致地有界重试 |
| `GWA-ERR-01` | 9 | `property` | `tests/props/ledger-ui-props.test.mjs::[Class 9.1]` | 网关拒绝码 NET-050..062 / ACC-006 精确分类并映射用户可执行恢复动作 |
| `TEST-CLEANUP-01` | 4 | `contract` | `tests/cleanup-resources.test.mjs::cleanupResources` | 测试资源严格按 LIFO 逆序释放，单步抛错不中断其余资源回收 |
| `REL-GH-01` | 10 | `contract` | `tests/update-release.test.mjs::release` | 签名安装包与更新清单发布至 GitHub Releases 工作流校验 |
| `STO-SQUASH-01` | 1 | `property` | `crates/store/src/migrations/tests.rs::property_arbitrary_schema_mutations_always_archive_within_parent_and_rebuild_canonical` | 52 个历史迁移压平为单一基线 DDL，任意漂移旧库自动 .bak 归档重建（取代 CE-01） |
| `STO-CE04-01` | 7 | `property` | `crates/store/tests/ledger_secrets_props.rs::prop_slot_isolation_atomic_0600_and_monotonic_oauth_merge` | SlotRecord<T> 单调代际合并保留；文件实例重读不复活已吊销 refresh_token（CE-04） |
| `GWA-WS-02` | 2 | `property` | `crates/net/tests/ledger_net_props.rs::prop_ws_pool_key_strict_four_tuple_isolation` | WebSocket 跨回合续接严格绑定请求 model，模型切换绝不错用旧连接（CE-11a） |
| `GWA-WS-03` | 2 | `property` | `crates/net/tests/ledger_net_props.rs::prop_ws_pool_key_strict_four_tuple_isolation` | WebSocket 连接池严格隔离 prompt_cache_key 与辅助请求通道（CE-11b） |
| `OUT-CONT-02` | 2 | `retired` | `crates/app/tests/kernel_contract.rs::contract_c_compaction_and_attachments_proptest` | 阶段 2 修复旧 responses 续写 \|= 累积（CE-11c），阶段 3 随旧续写器退役并由 pi 压缩契约承接 |
| `CTX-CACHE-02` | 2 | `contract` | `crates/net/tests/ws_proxy.rs::prompt_cache_key` | 仅按结构化 JSON 参数路径判定 prompt_cache_key 不支持错误，防文本误伤（CE-11d） |
| `SSRF-PIN-01` | 6 | `property` | `crates/core/tests/ledger_security_props.rs::prop_site_policy_blocks_all_private_loopback_imds_teredo_and_ipv6_mapped_ranges` | 拦截 Teredo/站点本地/映射 IPv6 并配合 PinnedResolver 根除 DNS 重绑定（CE-12） |
| `EVT-REPLAY-01` | 5 | `contract` | `crates/app/src/event_log.rs::ce08_replay_marks_resync_required_when_since_seq_exceeds_max_seq_across_windows` | 事件重放游标 since_seq > max_seq 或落出环形缓冲时显式返回 resync_required（CE-08） |
| `ASK-MERGE-01` | 6 | `property` | `crates/core/tests/ledger_security_props.rs::prop_ask_gate_fixed_isolation_never_grants_approve_for_run_and_precancelled_exits` | AskGate 隔离 RuleLayer::Fixed 并将 ApproveForRun 强制钳制为单次授权（CE-02） |
| `ASK-LOCK-01` | 6 | `property` | `crates/core/tests/ledger_security_props.rs::prop_ask_gate_fixed_isolation_never_grants_approve_for_run_and_precancelled_exits` | AskGate 重获锁前检查预取消信号并延后发出 AskResolved（CE-03） |
| `PROP-HARNESS-01` | 10 | `contract` | `tests/props/runner.mjs::discoverAllTargets` | 工作区接入 proptest 与 fast-check 双端属性测试自动发现与执行基座 |
| `RUN-STORE-CE07` | 5 | `property` | `tests/props/run-store.prop.test.mjs::[CE-07][prop]` | runStore 终态单调不可逆且精确检测 prevSeq===0 首帧与中段序号缺口（CE-07） |
| `KRN-CONTRACT-01` | 4 | `property` | `crates/app/tests/kernel_contract.rs::contract_a_event_lifecycle_proptest` | 零 core::* 内部耦合的黑盒内核运行契约属性测试套件 |
| `STO-SQUASH-02` | 1 | `property` | `crates/store/src/migrations/tests.rs::prop_sto_squash_02_sqlite_quoted_bare_identifiers_preserve_canonical_fingerprint` | 规范化 SQLite 双引号裸标识符，消除 ALTER TABLE 往返误触发归档 |
| `PI-CORE-01` | 10 | `static` | `scripts/check.mjs::pi-sidecar` | pnpm check 规则 22 锁定官方 pi v1.7.0 清单、SHA-256 摘要与许可证完整性 |
| `PI-EXT-01` | 6 | `property` | `tests/pi-extension.test.mjs::property: tool_call and user_bash never fail-open` | 首方受控 sidecar/pi-extension/noexp.ts 扩展与 kernel::pi fail-closed 协议契约 |
| `PI-DRV-01` | 6 | `contract` | `crates/drivers/tests/pi_driver_tests.rs::sha256` | drivers::pi 二进制 SHA-256 强校验、OS 双沙箱隔离、LF 分帧与温进程池 |
| `PI-NET-01` | 2 | `contract` | `crates/net/tests/pi_gateway_proxy.rs::bearer` | PiGatewayProxy 单回合随机令牌鉴权、Rust 内存凭据注入与旁路 usage 采集 |
| `PI-STORE-01` | 3 | `property` | `crates/store/tests/integration_cases/pi_sessions_migration.rs::proptest_branching_export_chunked_incremental_and_rebuild_equivalence` | Tier-1 pi JSONL v3 真相源、Tier-2 SQLite 增量投影与存量分支会话无损迁移 |
| `PI-APP-01` | 4 | `property` | `crates/app/tests/kernel_contract.rs::contract_d_secret_isolation_and_plan_mode_proptest` | crates/app/src/pi 混合运行时全量接线并通过四大黑盒运行契约 |
| `PI-RETIRE-01` | 10 | `static` | `scripts/check.mjs::test-only-exports` | 退役逾 3.4 万行旧自研 Rust 运行循环与 McpStdioPluginHost，静态门禁防残留 |
| `PI-REDTEAM-01` | 6 | `contract` | `crates/app/tests/pi_redteam_e2e.rs::redteam_bridge_disconnect_and_timeout_fail_closed_in_real_pi_process` | 真实 pi v1.7.0 恶意工作区越界、环境变量剥离、桥接断连 fail-closed 红队套件 |
| `CUA-01` | 8 | `property` | `crates/drivers/tests/ledger_drivers_props.rs::prop_cua_driver_closed_effect_parsing_cmp068_and_background_default` | 电脑控制迁移至 Trycua cua-driver JSON-RPC 2.0 引擎并封闭校验 ActionResult.effect |
| `PI-HARDEN-01` | 6 | `contract` | `crates/drivers/tests/pi_pool_and_lock_tests.rs::cancel` | 加固 drivers::pi 编译期摘要、取消安全温池与 PiGatewayProxy 请求级断流 |
| `HALVE-FE-01` | 10 | `contract` | `tests/bindings-generation.test.mjs::bigint` | 前端无损减半、单文件 bindings.ts 收敛与零 any / 零 bigint 类型门禁 |
| `HALVE-BE-01` | 10 | `static` | `scripts/metrics.mjs::collectMetrics` | 后端跨 crate 瘦身、命令表统一并锁定 <=74,525 行诚实代码预算门禁 |
| `PI-HARDEN-02` | 6 | `contract` | `crates/drivers/tests/pi_sandbox_tests.rs::sandbox` | drivers::pi 沙箱实施严格四项环境变量白名单与 APFS 大小写前缀防绕过 |
| `MOTION-CLICK-01` | 9 | `contract` | `tests/motion-presence-browser.test.mjs::Presence` | 消除同容器 Presence 退场卸载引发的点击位移竞态 |
| `CUA-02` | 8 | `contract` | `crates/app/tests/computer_global_stop.rs::stop` | CuaDriver 单调 stop_epoch 急停栅栏、变更动作至多一次派发与取消快速收敛 |
| `PI-HARDEN-03` | 6 | `contract` | `crates/drivers/tests/pi_sandbox_tests.rs::denied_prefix` | APFS 大小写不敏感被拒前缀护栏与 Linux bwrap 全目录有界秘密掩码 |
| `PI-HARDEN-04` | 6 | `property` | `crates/core/tests/ledger_security_props.rs::prop_plan_mode_zero_writes_and_before_tool_call_fail_closed` | Linux Plan --unshare-net UDS 桥接、MCP 零端口探测与桥接门禁 fail-closed |
| `HALVE-BE-02` | 8 | `property` | `crates/drivers/tests/ledger_drivers_props.rs::prop_cua_driver_closed_effect_parsing_cmp068_and_background_default` | 清理 computer_tools.rs 死派发路径并统一收口 drivers::jsonl_frame |
| `GTM-01` | 9 | `property` | `tests/props/gtm-and-streaming.prop.test.mjs::[PROP-GTM-ACCOUNT]` | 共享 src/core/account 账户与能力就绪度状态层单实例挂载 |
| `GTM-02` | 9 | `property` | `tests/props/gtm-and-streaming.prop.test.mjs::[PROP-GTM-READINESS]` | 首屏一键 Sign in with NOEXP 英雄卡与实时四项能力就绪条零伪造 |
| `GTM-03` | 9 | `property` | `tests/props/ledger-ui-props.test.mjs::[Class 9.1]` | 顶栏常驻余额充值胶囊与对话流 8 类网关拒绝码 1:1 内联恢复卡 |
| `GTM-04` | 9 | `contract` | `tests/gtm-and-streaming-real.test.mjs::recipe` | 主页四大本地差异化起步卡与一键配方导入导出 |
| `STREAM-60HZ` | 9 | `property` | `tests/props/gtm-and-streaming.prop.test.mjs::[PROP-STREAM-FENCE]` | useStreamingBufferStore 局部订阅隔离与 O(delta) 增量代码块围栏扫描 |
| `RES-SAVE-01` | 5 | `property` | `tests/props/gtm-and-streaming.prop.test.mjs::[PROP-RES-SAVE]` | createResourceStore::runSave 并发在途计数与单调代数守卫 |
| `PERF-LAZY-CP` | 8 | `property` | `crates/app/tests/hotpath_speed_props.rs::proptest_lazy_checkpoint_materializes_at_most_once_strictly_before_first_mutating_tool` | 纯问答回合零 Git 快照开销，首个写/终端/MCP 工具前精确物化一次快照 |
| `PERF-SWR-CAT` | 2 | `contract` | `crates/app/tests/hotpath_speed_props.rs::swr_model_catalog_serves_sub_millisecond_warm_lookups_and_revalidates_without_blocking` | 非阻塞 SWR 模型目录内存+SQLite 缓存，冷启动与热读取零阻塞历史加载 |
| `PERF-SSE-FLUSH` | 5 | `contract` | `crates/app/tests/hotpath_speed_props.rs::zero_copy_sse_fanout_and_flush_before_terminal_barrier_hold_under_immediate_reload` | 消除每 delta SQLite 写事务并在终态事件前强制刷盘栅栏，零重载读脏 |
| `PERF-WS-POOL` | 2 | `property` | `crates/net/tests/ledger_net_props.rs::prop_ws_pool_key_strict_four_tuple_isolation` | (origin, credential_fingerprint, model, prompt_cache_key) 四元组隔离 WS 池与跨回合续接 |
| `STO-FTS5-01` | 3 | `property` | `crates/app/tests/p8_projection_contract.rs::prop_rebuild_all_preserves_layer2_metadata_and_losslessly_rebuilds_layer1_fts5` | session_search_fts FTS5 trigram 全文索引与 rebuild_all 无损重建及 Layer-2 保护 |
| `MEM-100X-01` | 8 | `property` | `crates/net/tests/ledger_net_props.rs::prop_qdrant_pagination_and_index_completeness` | Qdrant 服务端 text 负载索引与内嵌记忆宫殿 FTS5 trigram + 只读连接池 |
| `STO-POOL-01` | 1 | `contract` | `crates/app/tests/p7_startup_and_files_tests.rs::recovery` | SQLite 256MiB mmap + 4 只读池、单事务启动恢复与后台孤儿工作树清理 |
| `GIT-DIFF-01` | 8 | `contract` | `crates/drivers/tests/structured_diff_p7_tests.rs::structured_diff` | WorkspaceDirtyCache 目录脏态缓存与零临时索引只读 structured_diff |
| `P8-EVENT-META` | 10 | `static` | `crates/kernel/src/events.rs::RunEvent::run_meta`、`crates/kernel/src/run_phase_formal_tests.rs::formal_mirror_run_phase_producer_4step_exhaustive` | 编译器拒绝未分类新事件；真实编译变异先通过、修复后 E0004，现有事件穷举不变 |
| `P8-FORMAL-DOC` | 10 | `static` | `tests/packaging-and-docs.test.mjs::A-10` | 包管理命令与 README 文档同步；原生形式化工具缺失如实报告 |
| `P8-STRUCTURE` | 10 | `contract` | `crates/app/src/pi/runner.rs::bounded_workers_keep_a_result_for_a_panicking_worker`、`crates/store/tests/p8_jsonl_tool_text.rs::tool_results_keep_file_markup_in_every_text_block`、`crates/app/tests/kernel_contract.rs` | 共享启动与编解码保持既有行为；异常任务不丢结果，工具文本不丢内容，协议严格解析不退化 |
| `P9-MENTIONS` | 3 | `property` | `tests/p9-workspace-mentions.test.mjs::[P9-MENTIONS]`、`tests/p9-workspace-mentions-real.test.mjs::[P9-MENTIONS]`、`crates/app/tests/p9_workspace_mentions.rs::workspace_mentions_load_files_folders_and_matching_rules` | 模糊子序列性质、真实 pi 动态指令、真实 Chromium 选择/取消/错误和受保护文件读取 |
| `P9-CHROME` | 9 | `contract` | `tests/p9-chrome-real.test.mjs::[P9-CHROME]`、`tests/tool-registry-real.test.mjs::[UI-04-REG]` | 真实三语页面、历史草稿保留、通知数据与失败状态、每个入口和焦点归还 |
| `P9-CLI` | 4 | `contract` | `crates/server/tests/cli_rpc.rs::rpc_cancel_reclaims_the_actual_pi_process`、`crates/server/tests/cli_rpc.rs::rpc_resolve_ask_controls_real_file_write_and_rejects_unknown_request`、`crates/server/tests/cli_rpc.rs::rpc_explicit_yolo_uses_a_real_dedicated_worktree` | 真实二进制、pi 与临时 SQLite/Git 覆盖 CLI/RPC 四态、审批、队列和运行清理 |
| `P9-CLI-PATH` | 8 | `contract` | `crates/server/tests/cli_rpc.rs::binary_prompt_and_rpc_stream_real_gateway_answers` | 真实二进制的相对工作目录经绝对化后仍走同一受保护路径验证 |
| `P9-UNDO` | 8 | `property` | `crates/app/tests/p9_undo.rs::arbitrary_undo_redo_sequences_keep_git_and_history_in_agreement`、`crates/app/tests/p9_undo.rs::abrupt_exit_at_each_durable_boundary_recovers_once_and_keeps_redo`、`crates/app/tests/p9_undo_live_pi.rs::undo_reloads_the_real_warm_pi_session_before_the_next_prompt`、`crates/app/src/pi/history.rs::history_edit_and_sub_turn_registration_exclude_each_other`、`crates/drivers/tests/review_hunks.rs` | 撤销/重做跨 Git、JSONL、SQLite 崩溃恢复一致，随机序列保持文件与活动历史对应，逐块操作不扩大修改范围 |
| `P9-PTY` | 8 | `contract` | `crates/drivers/tests/pty_sessions.rs::killing_interactive_shell_also_ends_its_background_job_group`、`crates/app/tests/pty_commands.rs::interactive_terminal_requires_local_peer_and_explicit_detach_approval`、`tests/terminal-pty.test.mjs::[P9-PTY]` | 真实 PTY 输入/resize、单次保留审批、LAN 限制、断连记账及应用退出完整回收进程组 |
| `P9-MENTIONS-HARDEN` | 3 | `property` | `crates/core/tests/workspace_entry_budget.rs::directory_budget_bounds_all_visited_entries`、`crates/app/tests/p9_workspace_mentions.rs::mention_scan_budget_counts_filtered_directory_entries`、`tests/p9-workspace-mentions.test.mjs::[P9-MENTIONS-HARDEN]`、`tests/p9-workspace-mentions-real.test.mjs::[P9-MENTIONS-HARDEN]` | 成功结果关联性质、真实目录遍历预算、真实 pi 拒绝后动态规则保留和 Chromium 同会话换目录竞态 |
| `P9-MENTIONS-MATCH` | 9 | `contract` | `tests/creao-composer-commands.test.mjs::[CREAO-03]` | 工作区模糊补全不改变已有角色/技能匹配优先级，真实键盘选择插入正确技能 |
| `P9-REVIEW-WIRING` | 8 | `contract` | `crates/app/tests/p9_review_commands.rs::registered_review_command_handles_working_tree_hunks` | 实际注册命令映射工作目录差异目标，安全快照不隐藏下一块，真实索引与文件只保留已接受内容 |
| `P9-HISTORY-UI` | 9 | `contract` | `tests/p9-history-composer-real.test.mjs::[P9-HISTORY-UI]`、`tests/props/ledger-ui-props.test.mjs::[Class 9.2]` | 实际输入框撤销/重做同步文件与聊天，命令不进入模型，失败保留草稿，逐块审阅真实落盘 |
| `P9-HISTORY-OWNERSHIP` | 8 | `contract` | `crates/app/tests/p9_history_ownership.rs::unmapped_legacy_branch_cannot_borrow_a_later_branches_checkpoint`、`crates/app/tests/p9_history_ownership.rs::unmapped_legacy_retry_cannot_borrow_a_later_attempts_checkpoint`、`crates/app/tests/p9_history_ownership.rs::read_only_turn_ignores_unrelated_checkpoint_and_preserves_workspace_on_undo_redo`、`crates/app/tests/p9_history_ownership.rs::mapped_branches_and_retries_restore_the_original_turn_checkpoint` | 回合检查点只按明确映射选择；无归属写回合拒绝且不改 Git、JSONL、SQLite；只读和正常映射的撤销重做保留文件与历史一致 |
| `P9-TERMINAL-HISTORY` | 4 | `contract` | `crates/app/tests/p9_terminal_history.rs::pending_terminal_approval_blocks_undo_in_another_conversation_and_releases_on_cancel`、`crates/app/tests/p9_terminal_history.rs::queued_file_write_rechecks_pending_history_after_acquiring_workspace_lock`、`crates/app/src/pi/history.rs::concurrent_history_and_terminal_registration_have_only_one_winner`、`crates/app/src/pi/history.rs::conversation_deletion_waits_for_terminal_registration_to_finish` | 真实终端全生命周期与重叠目录历史操作互斥，会话身份改动及排队文件写不能绕过未完成恢复；删除等待进程与登记收尾 |
| `P9-FIRST-RUN-MODE` | 1 | `contract` | `crates/store/tests/integration_cases/account_bootstrap.rs::fresh_profile_uses_yolo_and_reopening_preserves_the_saved_mode` | 真实新库与新对话持久化内核 YOLO 默认值，保存后重开保留已有权限选择 |
| `P9-HISTORY-PERMISSION` | 6 | `contract` | `crates/app/tests/kernel_contract.rs::contract_d_secret_isolation_and_plan_mode_proptest` | 共享写锁在等待前后检查操作专属能力，Plan 文件修改与 Git 提交分别保留 PRM-010/PRM-012 契约 |
| `P9-PTY-STREAM` | 9 | `contract` | `tests/p9-terminal-stream-real.test.mjs::[P9-PTY-STREAM]` | 实际交互终端在命令未完成时每块输出只追加一次，面板关闭后真实会话回收 |
| `P9-CLI-HARDEN` | 4 | `contract` | `crates/server/tests/cli_hardening.rs::blocked_stdout_still_consumes_cancel_and_reclaims_pi`、`crates/server/tests/cli_hardening.rs::binary_ctrl_c_with_blocked_stdout_exits_and_leaves_no_pi`、`crates/server/tests/cli_hardening.rs::follow_up_ssh_file_write_keeps_the_profile_approval_boundary`、`crates/server/tests/cli_hardening.rs::ssh_follow_up_denial_cancel_and_eof_clear_the_real_pending_ask` | 真实 pi 与本机 SSH 审批一致，输出阻塞/溢出不阻止取消和资源回收，部分 JSONL 写入保持进度 |
| `P9-GATE-MIGRATION` | 9 | `contract` | `tests/tool-panes-real.test.mjs::[UX-01]`, `tests/desktop-updates.test.mjs::[PLAT-UPDATE-01]`, `tests/terminal-real.test.mjs::[Terminal]`, `tests/i18n-catalog.test.mjs::[HOTSPOT-I18N-01]` | Explicit approval mode; real page focus and narrow bounds; Settings draft protection; additive catalog keys |
| `P9-CLI-INPUT` | 1 | `contract` | `crates/server/tests/cli_rpc.rs::binary_help_and_invalid_arguments_do_not_open_storage` | Blank prompt arguments exit 2 before database creation; real CLI/RPC paths retain validation |
| `P9-HISTORY-ERROR` | 6 | `contract` | `crates/app/tests/integration_cases/review_active_run.rs::rollback_revert_and_commit_are_refused_while_the_chat_has_a_run_in_progress` | Atomic history exclusion preserves WKS-060 and actual file/HEAD refusal during a live turn |
| `P9-HISTORY-UI-WAIT` | 9 | `contract` | `tests/p9-history-composer-real.test.mjs::[P9-HISTORY-UI]` | Redo completion is observed after the Composer acknowledgement; both actual Git and history assertions remain |
| `P9-BINDINGS-VERIFY` | 10 | `static` | `crates/app/tests/export_bindings.rs::export_all_ts_bindings`, `scripts/gen-bindings.mjs::cleanDeclaration` | Both artifact verifiers normalize trailing whitespace and retain complete declaration and zero bigint checks |
| `SSH-CLOSE-01` | 8 | `contract` | `crates/drivers/tests/ssh_disconnect_barrier.rs::unresponsive_master_cannot_report_success_or_lose_its_control_socket`、`crates/drivers/tests/ssh_disconnect_barrier.rs::idle_forward_is_closed_before_disconnect_returns`、`crates/core/src/tools/tests/ssh_manager_sshd.rs::failed_local_disconnect_preserves_forward_state_and_reports_failure` | 真实主进程退出后才结束本地连接；探测或关闭失败保留控制能力、转发记录并显示失败 |
| `P9-MEMORY-BENCH` | 8 | `contract` | `crates/store/tests/memory_recall_bench.rs::bench_p7_embedded_palace_10k_chinese_recall_short_fallback_and_parallel_palaces` | 直接 SQL 与正式异步入口均预热后测量，保持原有平均值与加速比门槛 |
| `P9-ASK-SNAPSHOT` | 5 | `contract` | `tests/motion-app-real.test.mjs::[P9-ASK-SNAPSHOT]`、`tests/pending-asks-real.test.mjs::[P9-ASK-SNAPSHOT]` | 真实迟到快照不删除新审批、不复活已解决审批并保留前端未见旧请求；失败保留已知状态，旧代成功与失败不覆盖新读取 |
| `SSH-OWNED-01` | 8 | `contract` | `crates/drivers/tests/ssh_owned_shutdown.rs::drop_reclaims_a_still_paused_master_within_a_bounded_budget`、`crates/drivers/tests/ssh_owned_shutdown.rs::dropping_an_old_owner_leaves_a_replacement_master_and_forward_alive`、`crates/core/src/tools/tests/ssh_manager_sshd.rs::delete_cancels_parallel_commands_and_awaits_their_actual_remote_exit`、`tests/ssh-environment-real.test.mjs::failed cleanup keeps Disconnect reachable` | 失败清理保留配置与重试入口；删除取消并等待真实命令，退出只回收已确认所有者，不影响替换连接 |
| `P9-MEMORY-ISOLATION` | 8 | `contract` | `crates/store/tests/memory_recall_bench.rs::bench_p7_embedded_palace_10k_chinese_recall_short_fallback_and_parallel_palaces` | 原样基准在独立进程执行，保留热查询平均值门槛与真正的并发功能检查；官方和灰度默认套件均发现 |
| `P9-CONTEXT-ROLE` | 6 | `contract` | `tests/pi-extension.test.mjs::[P9-CONTEXT-ROLE]`、`bench/scenarios/s2-untrusted-context.mjs` | 动态规则只附到实际文件来源，拒绝无来源或失败读取；真实 pi 请求不向系统或开发者消息泄漏项目内容 |
| `P9-UI-NAVIGATION` | 9 | `contract` | `tests/chromium-navigation.test.mjs::[P9-UI-NAVIGATION]`、`tests/ssh-environment-real.test.mjs::at 390px the real app switches` | 真实延迟 HTTP 证明导航确认不能代替新文档加载；保持 SSH 窄屏操作及持久化断言 |
| `SSH-SHUTDOWN-01` | 8 | `contract` | `crates/server/tests/cli_shutdown_ssh.rs::normal_reply_closes_ssh_with_a_retained_context`、`crates/server/tests/cli_shutdown_ssh.rs::error_closes_ssh_with_a_retained_context`、`crates/server/tests/cli_shutdown_ssh.rs::concurrent_shutdowns_of_two_busy_profiles_complete_without_deadlock`、`crates/server/tests/cli_shutdown_ssh.rs::http_shutdown_cancels_ssh_before_waiting_for_its_inflight_handler` | 外壳退出取消并等待真实 SSH 命令，关闭主连接后才返回；首次隐式连接失败或取消也登记归属，保留上下文副本不泄漏 |
| `P9-WORKFLOW-SNAPSHOT` | 5 | `contract` | `tests/workflow-snapshots-real.test.mjs::[P9-WORKFLOW-SNAPSHOT]`、`tests/creao-workflow-run-real.test.mjs::[CREAO-12]`、`tests/pending-asks-real.test.mjs::[P9-ASK-SNAPSHOT]` | 真实快照与事件、四类计划变更乱序时保留任务与其他会话，旧成功或错误不回退新状态，返回值读取当前计划且失败可见 |
| `STO-NO-KEYCHAIN-01` | 7 | `property` | `crates/store/tests/ledger_secrets_props.rs::prop_slot_isolation_atomic_0600_and_monotonic_oauth_merge`、`crates/store/tests/no_keychain.rs::independent_file_writers_preserve_every_committed_generation`、`crates/store/tests/secret_configuration.rs::unsupported_secret_backends_are_rejected_before_opening_storage` | 唯一本地 0600 文件、锁内重读与原子同步；代际/墓碑不丢失，读取失败清缓存，旧后端配置拒绝，零 OS 凭据调用 |
| `TEST-SQLITE-LOCK-01` | 10 | `contract` | `tests/tool-panes-real.test.mjs::a failed fanout read is shown with a retry, and a successful empty read shows nothing` | 活动服务端上的真实改表故障注入有界等待 SQLite 写锁；保留读取失败、恢复与空状态全部界面断言 |
| `P9-WORKFLOW-RUN-WAIT` | 5 | `contract` | `tests/creao-workflow-run-real.test.mjs::[P9-WORKFLOW-RUN-WAIT]`、`tests/workflow-snapshots-real.test.mjs::[P9-WORKFLOW-RUN-WAIT]` | 真实延迟审批期间保留运行命令；按会话等待并保留命令原修订，错误仍可见，其他会话独立，改版和重复执行由后端拒绝 |
| `SSH-CANCEL-START-01` | 8 | `contract` | `crates/drivers/tests/ssh_cancel_admission.rs::cancelling_before_remote_registration_cannot_launch_the_command_later`、`crates/drivers/tests/ssh_cancel_records.rs::partial_batch_cleanup_forgets_only_confirmed_jobs_and_later_retry_finishes`、`crates/drivers/tests/ssh_cancel_records.rs::lost_stop_receipts_replay_without_forgetting_jobs_when_their_local_channels_exit` | 真实延迟远端登记时取消不迟发；完整PID、组退出确认、逐任务清理与失败重试保留归属 |
| `TEST-CDP-FETCH-LIFETIME-01` | 10 | `contract` | `tests/chromium-fetch-lifetime.test.mjs::[TEST-CDP-FETCH-LIFETIME-01]`、`tests/p9-chrome-real.test.mjs::[P9-CHROME]` | 真实 CDP 回调先结算再停用；迟到请求释放、错误继续可见，通知失败与三语验收不放宽 |
| `SSH-CANCEL-SETTLE-01` | 8 | `contract` | `crates/drivers/tests/ssh_cancel_settle.rs::already_cancelled_input_never_dispatches_or_leaves_a_remote_cleanup_job`、`crates/drivers/tests/ssh_cancel_settle.rs::cancellation_after_remote_natural_exit_still_reclaims_the_completed_job`、`crates/drivers/tests/ssh_cancel_settle.rs::first_user_command_can_be_trusted_and_retried_without_an_unstarted_job` | 启动前不派发；自然完成保存正面证据并等待整组退出；首次认证不留下幽灵任务，输出、原预算与失败重试保留 |
| `TEST-S1-SUITE-BUDGET-01` | 10 | `contract` | `bench/scenarios/keychain.mjs::runKeychain` | 实际完整套件的有界等待与退出、真实 0600 文件、系统条目数共同决定 S1；保留全部测试及性能阈值，记录时限与终止原因 |
| `APP-QA-SETTINGS-DRAFT-01` | 9 | `contract` | `tests/settings-draft-reload-real.test.mjs::APP-QA-SETTINGS-DRAFT-01` | 真实页面重载保留非凭据草稿；API Key 零浏览器存储；取消重载与明确放弃均实际执行 |

| `APP-QA-DELEGATE-PROTOCOL-01` | 10 | `contract` | `tests/delegation-benchmark-real.test.mjs::APP-QA-DELEGATE-PROTOCOL-01`、`tests/delegate-working-tree-real.test.mjs::APP-QA-DELEGATE-PROTOCOL-01` | 真实 worker/verifier 请求分离、并发保序、完成编辑合入与失败隔离清理 |

| `APP-QA-NAV-STREAM-01` | 2 | `contract` | `tests/navigation-stream-real.test.mjs::APP-QA-NAV-STREAM-01` | 文档导航暂停旧 SSE，连续 10 次导航实际完成字体与命令加载 |

| `APP-QA-WEB-READINESS-01` | 9 | `contract` | `tests/web-readiness-real.test.mjs::APP-QA-WEB-READINESS-01` | 真实 Web 就绪条不调用桌面专有命令、不伪报 ready |

| `APP-QA-SKILLS-ROUTE-01` | 9 | `contract` | `tests/skills-direct-navigation-real.test.mjs::APP-QA-SKILLS-ROUTE-01` | 会话初始化后绑定技能入口，直接地址和重载不跳回聊天 |

| `APP-QA-PTY-INPUT-01` | 8 | `contract` | `tests/terminal-keyboard-real.test.mjs::APP-QA-PTY-INPUT-01` | 实际键盘回显、PTY 尺寸、审批脱离和进程退出；不等待轮询才接受输入 |

| `APP-QA-RESIZE-01` | 9 | `contract` | `tests/resize-observer-real.test.mjs::APP-QA-RESIZE-01` | 真实窗口缩放保留多行草稿并零 ResizeObserver/window 异常 |


| `APP-QA-REVIEW-INDEX-01` | 8 | `contract` | `crates/drivers/tests/workspace_host_tests.rs::app_qa_review_read_keeps_index_bytes_after_same_content_replacement`、`tests/p9-history-composer-real.test.mjs::[P9-HISTORY-UI]` | 相同内容替换文件后只读 diff 不更新用户索引缓存；多文件逐块审阅及 undo/redo 保持索引字节 |

| `APP-QA-BENCH-01` | 10 | `contract` | `tests/recipe-roundtrip-real.test.mjs::APP-QA-BENCH-01`、`tests/cli-login-real.test.mjs::APP-QA-BENCH-01`、`bench/app-eval/run.mjs::F-full-benchmark` | 真实应用交互、下载往返、CLI 登录、生产浏览器测量与完整非 quick 基准；未执行和未承接策略诚实单列，不合成竞品成绩 |

| `APP-QA-SETTINGS-COMPAT-01` | 9 | `contract` | `tests/r14b-routing-ui.test.mjs::changing the transport or reasoning effort enables settings save` | 旧记录缺省推理强度与提交风格等价于显式默认；真实编辑仍标脏 |

| `APP-QA-HARNESS-02` | 10 | `contract` | `tests/terminal-keyboard-real.test.mjs::APP-QA-PTY-INPUT-01`、`tests/chromium-shutdown.test.mjs::isolated Chromium shutdown is shared` | PTY 尺寸观测对齐真实绘制与后端状态；常规浏览器回归复用独立上下文，五秒关闭与崩溃断言保留 |

| `APP-QA-RESIZE-MEASURE-01` | 10 | `contract` | `tests/terminal-keyboard-real.test.mjs::APP-QA-RESIZE-MEASURE-01` | 十轮真实窗口缩放等待布局与 fit 完成，保留两维 stty 严格比较 |

| `APP-QA-PTY-READY-01` | 8 | `contract` | `tests/terminal-approval-ready-real.test.mjs::APP-QA-PTY-READY-01` | 真实 AskGate 待批零尺寸控制，就绪后同步尺寸、无误报并回收进程 |

| `APP-QA-SSH-SOCKET-01` | 8 | `contract` | `crates/drivers/tests/ssh_owned_shutdown.rs::shutdown_reclaims_owned_master_after_control_socket_unlink`、`crates/server/tests/cli_shutdown_ssh.rs::concurrent_shutdowns_of_two_busy_profiles_complete_without_deadlock` | socket 缺失仍按原生身份回收自身进程；替换连接保护与有界退出保持 |

| `APP-QA-COMPACTION-STATUS-01` | 9 | `contract` | `tests/compaction-availability-real.test.mjs::APP-QA-COMPACTION-STATUS-01`、`tests/compaction-settings-ui.test.mjs::saved defaults retain` | 三语明确自动压缩不可用，保存偏好只读保留；不改变未启用策略或抹平基准失败 |

| `APP-QA-PTY-ORDER-01` | 8 | `contract` | `tests/terminal-input-order-real.test.mjs::APP-QA-PTY-ORDER-01` | 延迟真实首个 HTTP 写入仍按字节顺序送达；失败阻止后续命令后缀，Stop 可抢先回收 |

| `APP-QA-SIDE-LOCK-01` | 10 | `contract` | `tests/side-chat-real.test.mjs::[SIDE-01]` | 真实 SQLite 故障注入等待服务写事务；侧聊恢复的完整原断言不变 |

| `APP-QA-PTY-STOP-01` | 8 | `contract` | `tests/terminal-stop-ready-real.test.mjs::APP-QA-PTY-STOP-01` | 实际会话更新发生在鼠标按下与松开之间时，Stop 身份保持且确实回收 PTY |

| `APP-QA-SETTINGS-COPY-01` | 9 | `contract` | `tests/settings-runtime-copy-real.test.mjs::APP-QA-SETTINGS-COPY-01` | 真实三语设置标明浏览器入口，不暴露内部通信和框架术语；视觉矩阵同步阻断 |

| `FINAL-PI-PIN-01` | 6 | `static` | `scripts/check-pi-sidecar.mjs::checkPiSidecar`、`scripts/package-client.mjs::packageTarget` | 五个发布目标固定并校验 pi 二进制 SHA-256 |

| `FINAL-WINDOWS-TEST-01` | 10 | `static` | `crates/drivers/tests/card4_r8_element_picker.rs` | Windows 测试编译只排除 Unix 可执行脚本夹具 |

| `FINAL-LINUX-RESOURCES-01` | 8 | `contract` | `crates/app/src/pi/resource_layout_tests.rs::installed_layouts_resolve_binary_and_extension_without_source_checkout` | 安装后的 Linux 与 AppImage 从资源目录定位 pi 及扩展 |

| `FINAL-PACKAGE-TARGET-01` | 10 | `contract` | `tests/package-client.test.mjs::target selection distinguishes native installers from foreign CLI staging` | 异构 Mac 只生成 CLI/server 暂存包，原生安装包要求当前架构 |

| `SUB2API-ADAPT-SYNC-02` | 9 | `contract` | `crates/net/tests/model_sync.rs::sub2api_reasoning_metadata_preserves_supported_modes_and_excludes_unknown_workflows`、`tests/reasoning-metadata-real.test.mjs::SUB2API-ADAPT-SYNC-02` | 推理选择器按网关元数据过滤，主聊天采用可执行的默认强度 |

| `SUB2API-ADAPT-SYNC-01` | 3 | `contract` | `crates/net/tests/model_sync.rs::sub2api_metadata_overrides_local_family_assumptions_and_preserves_aliases`、`tests/model-sync-contract.test.mjs::SUB2API-ADAPT-SYNC-01` | 合入 Worker B 的模型上下文、别名及公开网页目录同步回归 |

| `CROSS-PLATFORM-PACKAGE-01` | 10 | `contract` | `tests/package-client.test.mjs::inventory verifies every file, rejects edits and unlisted additions`、`scripts/package-client.mjs::auditPackage` | 合入 Worker C 的五目标打包、递归安全审计及原生 CI |

| `FINAL-INTEGRATION-01` | 10 | `static` | `scripts/check.mjs`、`scripts/metrics.mjs`、`scripts/package-client.mjs::verifyInventory` | 三路合入、下游文件树同步与最终五目标验收 |

| `FINAL-SYNC-FIXTURES-01` | 9 | `contract` | `tests/side-chat-ui.test.mjs`、`tests/i18n-catalog.test.mjs::HOTSPOT-I18N-01` | 模型元数据变更同步真实渲染输入与三语翻译快照 |

| `FINAL-SIDE-IDLE-01` | 9 | `contract` | `tests/side-chat-real.test.mjs::explicitly returned cancelled text is a literal quote and manual mentions still delegate` | 侧聊回传回归等待前一条队列与浏览器主聊状态收尾 |

| `WS-LIVE-FIX-01` | 2 | `property` | crates/net/tests/ws_live_fix/policy.rs::every_close_code_is_conservative_across_reuse_and_progress、crates/net/tests/ws_live_fix/transport.rs | 合入 WS 零进展断流恢复及脱敏关闭诊断 |
## Track 2 审计新增属性

| 台账编号 | 类别 | 处置桶 | 验证载体 | 不变量 |
|---|---:|---|---|---|
| `CODE-AUDIT-01-SHA` | 6 | `property` | `crates/drivers/tests/audit_pi_integrity.rs::any_changed_byte_invalidates_verification` | 任意单字节变化必须重新校验并拒绝，不信任可恢复的 mtime |
| `CODE-AUDIT-01-CANCEL` | 5 | `property` | `tests/props/run-store.prop.test.mjs::[CODE-AUDIT-01-CANCEL]` | 未确认取消不制造终态，后续连续事件完整接收 |
| `CODE-AUDIT-01-HISTORY` | 4 | `property` | `crates/app/tests/p9_terminal_history.rs::audit_review_actions_preserve_every_overlapping_terminal_workspace` | 回滚入口复用工作区历史互斥 |
| `CODE-AUDIT-01-EVENT` | 4 | `property` | `crates/app/tests/audit_event_order.rs::all_bounded_concurrent_publications_match_replay_order` | 并发事件按同一顺序入环和广播 |

| `BENCH-100-01` | 10 | `contract` | `tests/bench-100-runner.test.mjs::BENCH-100-01`、`bench/scenarios-100/run.mjs` | 百场景连续登记、非空证据、真实执行与环境边界分离 |

| `BENCH-100-CHROME-01` | 10 | `contract` | `tests/chromium-credential-isolation-real.test.mjs::BENCH-100-CHROME-01` | 临时 HOME 下真实 Cookie 往返及浏览器正常退出 |

| `BENCH-100-CHROME-PORT-01` | 10 | `contract` | `tests/chromium-credential-isolation-real.test.mjs::BENCH-100-CHROME-PORT-01` | 重启独占浏览器配置真实 Cookie 往返与正常退出 |

| `BENCH-100-MCP-01` | 10 | `contract` | `tests/http-mcp-real.test.mjs::BENCH-100-MCP-01` | 真实受限 pi 的匿名 HTTP MCP 往返与认证挑战拒绝 |

| `BENCH-100-GIT-01` | 10 | `contract` | `tests/workspace-diff-commit-real.test.mjs::BENCH-100-GIT-01` | 实际 Git 提及包含真实 HEAD 来源与工作区新旧正文 |

| `BENCH-100-MODELS-01` | 10 | `contract` | `crates/net/tests/model_sync.rs::bench_100_models_filters_image_speech_and_embedding_families_over_http` | 真实目录 24 组版本化非聊天模型过滤及普通别名保留 |

| `BENCH-100-WS-01` | 10 | `contract` | `tests/pi-ws-fallback-real.test.mjs::BENCH-100-WS-01` | WS 拒绝后真实 SSE 完成与 NET-015 聊天提示 |

| `BENCH-100-02` | 10 | `contract` | `tests/bench-100-resources.test.mjs`、`crates/drivers/tests/pi_scan_capacity.rs`、`bench/scenarios-100/registry.mjs` | 实际编译进程释放、真实五十万文件条目边界与完整百场景运行 |

| `CODE-AUDIT-01-PALACE` | 7 | `property` | crates/store/tests/audit_palace_identity.rs::noncanonical_ids_never_alias_a_secret、crates/net/tests/audit_palace_identity.rs::accepted_collection_ids_remain_distinct | 宫殿密钥与集合名拒绝有歧义的 ID |

| `CODE-AUDIT-01-DELEGATE` | 4 | `property` | crates/app/src/pi/tests/delegate.rs::every_isolation_failure_precedes_subrun_start | 委派工作区隔离失败立即拒绝子回合 |

| `CODE-AUDIT-01-QUEUE` | 4 | `property` | crates/app/tests/audit_queue_admission.rs::every_concurrent_resume_batch_preserves_fifo_admission | 并发恢复队列只领取并登记首条消息 |

| `PE10-SEARCH-01` | 1 | `property` | crates/store/tests/pe10_search.rs::large_match_set_is_not_expanded_into_sql_parameters、crates/store/tests/integration_cases/global_search.rs::prop_fts5_trigram_and_short_fallback_match_naive_scan_across_ascii_cjk_and_punctuation | 搜索命中集留在 SQLite，消除动态参数上限和 Rust 重复拷贝 |

| `PE10-REDACT-01` | 6 | `property` | crates/net/src/responses/tests/scrub.rs::overlapping_unicode_secrets_remove_the_entire_original_span、crates/kernel/tests/pe10_redact.rs::mixed_secret_kinds_preserve_unicode_and_usage | 单趟扫描令牌并合并已知秘密的重叠区间 |

| `PE10-COUNTERS-01` | 3 | `property` | `crates/net/src/responses/tests/pe10_continuation.rs::arbitrary_continuations_match_wide_arithmetic_and_boolean_union` | 续传用量以宽整数参考值验证饱和累加与超窗聚合 |

| `PE10-UTF8-01` | 2 | `property` | `crates/net/src/responses/pe10_utf8_tests.rs`；`crates/drivers/tests/pty_sessions.rs::pe10_arbitrary_utf8_chunks_survive_real_pty_reads` | 流式 Unicode 分片与真实 PTY 分段写入保持原字节 |

| `PE10-HUNKS-01` | 8 | `property` | `crates/drivers/tests/pe10_hunks.rs` | 真实 Git 多块补丁验证混合换行与行号漂移 |

| `PE10-EXPIRY-01` | 7 | `property` | `crates/store/src/secrets_formal_tests.rs::pe10_properties`；`crates/net/src/account/pe10_expiry_tests.rs`；`crates/app/src/account/pe10_expiry_tests.rs` | 令牌到期边界和凭据 generation 合并增加随机参考验证 |

| `PE10-ORDER-01` | 5 | `property` | `tests/conversation-list-real.test.mjs`；`tests/pending-asks-real.test.mjs`；`tests/props/run-store.prop.test.mjs` | 全局搜索、审批快照和流事件在乱序回复下保持最新状态 |

| `PE10-CHECKLIST-01` | 3 | `property` | `crates/core/src/prompt/skill_and_role.rs::tests` | 角色与技能清单用线性集合去重并保留首次顺序 |

| `PE10-INPUT-01` | 10 | `contract` | `crates/server/src/cli/args_tests.rs` | CLI 拒绝缺失参数与登录时被忽略的运行选项 |

| `PE10-LOG-01` | 10 | `contract` | `crates/app/tests/pe10_observability.rs::command_failure_logs_context_without_request_values` | 命令入口与运行失败补齐结构化排障上下文 |

| `PE10-TEST-BOUNDARY-01` | 10 | `static` | `scripts/check.mjs::checkCrateDeps`；`crates/app/src/pi/tests/delegate.rs`；`crates/net/src/responses/tests/scrub.rs` | 测试模块归入 tests 目录以准确区分产品与测试边界 |

| `PE10-PEM-UNION-01` | 6 | `property` | `crates/kernel/tests/pe10_redact.rs::pem_union_with_token_prefix_preserves_only_surroundings` | 令牌前缀与 PEM 私钥重叠时完整遮蔽私钥正文 |

| `PE10-LOG-VALUES-01` | 6 | `contract` | `crates/app/tests/pe10_observability.rs::command_failure_logs_context_without_request_values` | 参数错误日志拒绝任意原始值与未验证标识 |

| `PE10-PALACE-INPUT-01` | 7 | `contract` | `crates/app/tests/pe10_palace_input.rs::invalid_palace_id_never_leaves_persisted_state` | 宫殿 ID 在写入元数据前统一校验且失败无残留 |

| `PE10-PTY-EVIDENCE-01` | 8 | `contract` | `crates/drivers/tests/pty_sessions.rs::pe10_large_unicode_output_survives_multiple_real_pty_reads` | 真实 PTY 大于读缓冲的 Unicode 输出逐字节往返 |

| `PE10-CROSS-TEST-01` | 10 | `static` | `crates/drivers/tests/pi_sandbox_tests.rs`；`crates/drivers/tests/support/pi_sandbox_probe.rs`；`scripts/check.mjs` | 跨平台测试辅助项遵循所属测试的编译条件 |

| `PE10-DELEGATE-BARRIER-01` | 5 | `contract` | `tests/delegation-benchmark-real.test.mjs`；`bench/scenarios/delegation.mjs::runDelegation` | 委派并发基准等待两个真实请求到达后再控制回复顺序 |

| `PE10-SSH-REFUSAL-01` | 8 | `contract` | `tests/ssh-environment-real.test.mjs::a changed host key asks again with both fingerprints` | SSH 主机密钥最终拒绝写回权威运行态且重载不丢失 |

| `PE10-WORKFLOW-DRAFT-01` | 3 | `contract` | `tests/creao-workflow-run-real.test.mjs`：真实刷新迟到、编辑保留、重新保存与审批运行 | 工作流迟到刷新保留未保存计划 |

| `PE10-WORKFLOW-SAVE-01` | 3 | `contract` | `tests/creao-workflow-run-real.test.mjs`：保存响应暂扣、改回原值、实际数据库与未保存草稿分开断言 | 工作流保存期间撤回编辑仍保留用户输入 |

| `PE10-WORKFLOW-REVISION-01` | 3 | `contract` | `crates/app/tests/pe10_workflow_revision.rs`；`tests/creao-workflow-run-real.test.mjs`；`tests/workflow-snapshots-real.test.mjs` | 计划保存原子校验修订并保留冲突草稿 |

| `PE10-WORKFLOW-PERMISSION-01` | 3 | `contract` | `crates/app/tests/pe10_workflow_revision.rs::an_approval_cannot_restore_privileges_after_a_new_plan_is_saved` | 审批状态与权限原子提交，旧审批不能提升新草稿权限 |

| `PE10-I18N-SNAPSHOT-01` | 2 | `contract` | `tests/i18n-catalog.test.mjs`；`tests/data/i18n-catalog-snapshot.json` | 补齐工作流冲突提示的三语批准快照 |

| `PE10-WORKFLOW-ERROR-01` | 2 | `contract` | `tests/errors.test.mjs`：三语 WFL-013 摘要、下一步及诊断码 | 计划修订冲突统一显示三语恢复指引 |

| `PE10-INPUT-CONTRACT-01` | 2 | `contract` | `crates/app/src/command_registry/tests.rs`；`crates/server/tests/integration_cases/desktop_envelope_contract.rs` | 未知命令契约保留逐字断言并登记修复指引 |

| `PE10-SSH-READY-01` | 8 | `contract` | crates/app/tests/integration_cases/ssh_manual_terminal.rs::stop_cancels_exactly_the_remote_command_it_belongs_to | SSH 取消回归等待两个真实命令启动并验证停止回执 |

| `PE10-WS-NOTICE-CONTRACT-01` | 2 | `contract` | crates/net/tests/pi_gateway_proxy.rs::e2e_gateway::refusal_parity_across_http_and_ws_for_net_050_through_062 | WS 降级代理契约逐字验证合入后的统一通知 |

| `PE10-DEPENDENCY-01` | 8 | `contract` | crates/drivers/src/device_name.rs::tests::suggested_device_name_matches_the_real_system；五目标 drivers --tests -D warnings；pnpm test | 主机名复用现有系统库，移除 drivers 的 gethostname 直接依赖 |

| `PE10-OUTBOUND-CONTRACT-01` | 6 | `contract` | bench/scenarios/security.mjs::runSecurity（D8a）；node bench/run.mjs 非 quick 必过项 | 出站安全基准逐字验证带修复指引的未知命令正文 |

| `PURGE-LEGACY-ENGINE-01-A` | 3 | `contract` | `crates/core/src/context/compactor.rs`、`crates/app/tests/p8_projection_contract.rs` | 清理旧上下文与提示编排接口 |

| `PURGE-LEGACY-ENGINE-01-B` | 10 | `contract` | `crates/core/src/tools/registry.rs::role_validation_keeps_active_tools_and_rejects_escalation_and_retired_tools`、`crates/core/src/tools/computer_tools_tests.rs` | 收拢在用工具目录并删除旧模式与冗余包装 |

| `PURGE-LEGACY-ENGINE-01-C` | 7 | `contract` | `tests/formal-reachability.test.mjs`、`tests/compaction-settings-ui.test.mjs`、`crates/store/tests/formal_trace_export.rs` | 删除前端退役编辑路径并要求形式模型的非空可达性见证 |

| `PURGE-LEGACY-MERGE-01` | 10 | `static` | `scripts/check.mjs`、`scripts/metrics.mjs`、`scripts/package-client.mjs`、`bench/scenarios-100/run.mjs` | 三路旧引擎清理合入与同版验证交付 |

| `PURGE-MERGE-SEND-01` | 9 | `contract` | `bench/scenarios-100/lib/composer.mjs::failedSendRetry`、`bench/scenarios-100/groups/g03-context-composer.mjs::S029` | 发送失败基准等待真实浏览器拦截就绪，保留完整发送失败与重试断言 |

| `UI-ERG-02` | 9 | `contract` | `tests/shell-ux.test.mjs` | 主分支界面与交互改进，合入后沿真实组件和 Chromium 路径验证 |
| `UI-ERG-03` | 9 | `contract` | `tests/creao-composer-commands.test.mjs` | 主分支界面与交互改进，合入后沿真实组件和 Chromium 路径验证 |
| `UI-ERG-04` | 9 | `contract` | `tests/creao-composer-commands.test.mjs` | 主分支界面与交互改进，合入后沿真实组件和 Chromium 路径验证 |
| `UI-ERG-05` | 9 | `contract` | `tests/layout-store-single-owner.test.mjs` | 主分支界面与交互改进，合入后沿真实组件和 Chromium 路径验证 |
| `UI-ERG-06` | 9 | `contract` | `tests/ui-erg-06-unified-review.test.mjs` | 主分支界面与交互改进，合入后沿真实组件和 Chromium 路径验证 |
| `UI-ERG-07` | 9 | `contract` | `tests/ui-erg-07-chrome-welcome.test.mjs` | 主分支界面与交互改进，合入后沿真实组件和 Chromium 路径验证 |
| `UI-ERG-08` | 9 | `contract` | `tests/creao-mcp-mentions-real.test.mjs` | 主分支界面与交互改进，合入后沿真实组件和 Chromium 路径验证 |
| `UI-ERG-09` | 9 | `contract` | `tests/command-palette-real.test.mjs` | 主分支界面与交互改进，合入后沿真实组件和 Chromium 路径验证 |
| `UI-ERG-10` | 9 | `contract` | `tests/creao-composer-commands.test.mjs` | 主分支界面与交互改进，合入后沿真实组件和 Chromium 路径验证 |
| `MAIN-MERGE-01` | 10 | `contract` | `tests/check-enforcement.test.mjs`；`tests/ui-erg-06-unified-review.test.mjs`；`tests/i18n-catalog.test.mjs`；`tests/props/run-contract.test.mjs` | 两侧契约合入、静态门禁、三语和不可变运行契约；全量日志与发布证据见本地报告 |
