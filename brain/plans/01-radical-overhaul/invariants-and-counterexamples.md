# 历史 Bug 台账分类、隐式不变量与现网反例清单

返回 [[plans/01-radical-overhaul/overview]]

审计基线：`main` @ `39cab433`。`docs/fix-ledger.md` 共记录 **269 个唯一编号**（历史主表 86 条 + 集成块 20 条 + 详细 H3 163 条），Git 历史含 **280 次 `fix*` 提交**、**324 个 `[ID]` 标签**；现有 **852 个 Rust 测试 + 504 个 TS 测试**，0% 属性测试，0% 形式化验证。

## 1. 十大 Bug 类别与 `pi-agent` 收敛后的归属处置

为避免对 Phase 3 即将删除的代码编写一次性测试，每一类 Bug 均标出收敛后的测试承载层与执行阶段：

| 类别 | 代表编号 | Phase 3 后归属 | 全称属性（`∀ ...`） | 验证工具与阶段 |
|---|---|---|---|---|
| **1. 数据库 Schema 与配置隔离** | `A-09`、`D-15/16`、`PAR-02`、`CREAO-INT-04`、`SRV-ISO-01`、`SEED-SKILLS-DEL-01` | 简化（Schema 压平） | `∀` 指纹不匹配的旧库：安全归档为 `.bak` 并显式提示用户，干净重建新库；`∀` 合法数据库：绝不读写 `db_path.parent()` 之外路径，幂等打开得到一致 Schema。 | Rust `proptest`（`crates/store`，Phase 2） |
| **2. 流式传输、SSE/WS 与网关拒答** | `R-04..07`、`P1-7`、`B7..B9`、`OUT-CONT-01`、`GWA-WS-01`、`GWA-ERR-01`、`CTX-CACHE-01` | 留存（`crates/net` 代理） | `∀` 传输 `∈ {HTTP, WS}`、状态码、响应头、响应体、`Retry-After`：HTTP 与 WS 给出完全一致的 `(code, ErrorClass, retryable, retry_after)`；`retryable ⇒ 状态 ∈ {408,429,5xx} ∧ Transient ∧ retry_after <= 120s`；非法 JSON 永不重试；每次重试先发 `AttemptReset`；首字节等待 `<=` 超时上限。 | Rust `proptest` + Kani（`crates/net`，Phase 2 & 8） |
| **3. 上下文计量、压缩与附件** | `T-07`、`C-01..05`、`CTX-*`、`CREAO-02`、`CREAO-INT-03` | 黑盒 `pi` 契约 | `∀` 超窗对话与带附件回合经由 `AppContext`：压缩保留附件信息，发出 `compaction:start/end`，绝不静默按字符截断，UI 计量与规范 JSONL 记账一致。 | 黑盒契约 `proptest`（Phase 2 & 8） |
| **4. 运行生命周期、取消与资源清理** | `R-01..03`、`R-08/09`、`RUN-RECOVERY-01`、`INFRA-06/07`、`NC-CL-10-BROWSER-*`、`TEST-CLEANUP-01` | 黑盒契约 + 留存驱动 | `∀` 执行路径（正常/失败/取消/panic）：严格发出且仅发出 1 次终态 `RunPhase`，终态后再无事件，终态严格晚于最终持久化提交，无孤儿驱动/子进程（显式注册的脱离 PTY 除外），清理严格 LIFO 且遇错不中断。 | 黑盒契约 `proptest` + Kani `RunPhase`（Phase 2 & 8） |
| **5. 并发、顺序与前端竞态** | `BATCH-ORDER-01/02`、`BENCH-R13B`、`PICKER-RACE-01`、`FLAKY-*`、`UI-State-1`、`CREAO-12` | 留存（UI + 投影器 + 进程池） | `∀` 异步 UI 请求 `t_1 < t_2`：迟到的 `resp_1` 绝不覆写 `t_2` 状态；`∀` 同会话并发回合：会话级文件锁禁止并发写同一 JSONL；SSE 断线重放要么无缺口送达，要么明确返回 `resync_required`。 | TS `fast-check` + TLA+ `EventReplayDelivery`（Phase 2 & 8） |
| **6. 安全、沙箱隔离、SSRF 与脱敏** | `S-01..11`、`SEC-F4b-1`、`B-Files-1..3`、`LAN-HARDEN-01`、`NC-CL-05-CALLBACK`、`PREVIEW-CDN-01` | 留存 + `pi` 边界重加固 | `∀` 密钥（含 JSON 转义形态）：`redact_log_record` 绝不泄漏原值；`∀` `pi` 子进程：OS 沙箱禁读 `.noexp_secret`、`0600` 宫殿密钥、`~/.ssh`，子环境无令牌泄漏；桥接超时/崩溃/未知工具严格 fail-closed，`Plan` 模式零写入；`site_policy` + 固定 IP 连接器拦截全部私网/环回/IMDS/Teredo；非环回 HTTP 拒绝原生桌面控制命令。 | Rust `proptest` + Kani + LAN 红队 E2E（Phase 2、3、8） |
| **7. 密钥、系统钥匙串与 OAuth 生命周期** | `S-04`、`STO-DOC-01`、`NC-CL-01..10`、`PALACE-KEY-01`、`UX-KEY-1` | 留存（`crates/store` + `app`） | `∀` 进程：系统钥匙串主条目最多读取 `1` 次（测试模式 `0` 次）；正式版/灰度版槽位互不污染；降级文件原子 `0600` 写入；按槽位单调代际号合并防止复活已吊销或已消费的 refresh token；OAuth 仅在 `!token_sent` 时恢复本地登录态；读错绝不误报 `ACC-037`。 | Rust `proptest` + Kani + TLA+ `OAuthRefreshAndKeychain`（Phase 2 & 8） |
| **8. SSH、浏览器（Ego）、`cua-driver`、终端与 Git 驱动** | `S-06/07`、`R-09/10/13`、`UI-Browser-2`、`EGO-READY-01`、`WS-CKPT-01`、`SSH-01`、`CMP-040..068` | 留存（`crates/drivers` + `net`） | `∀` 未知 SSH 主机指纹：`StrictHostKeyChecking=yes` 且拒绝后 `known_hosts` 不变；`∀` `cua-driver` 响应：`ActionResult.effect` 封闭解析，畸形载荷必报 `CMP-068` 且默认 `background` 投递；`∀` Qdrant 数据集：索引或分页返回完整结果；浏览器处于 `HandedOff` 时零自动操作；所有 `edit`/`write`/`bash`/MCP 调用前保守触发 checkpoint。 | Rust `proptest` + TLA+ `LazyCheckpointVsEdits`（Phase 4A、6、8） |
| **9. UI 状态、GTM 恢复、斜杠命令、草稿、LAN 与三语 i18n** | `T-01..09`、`D-01..14`、`U-01..19`、`SIDE-DRAFT-01`、`SETTINGS-REOPEN-01`、`STALE-PAGE-01`、`CREAO-*` | 留存（`src/`） | `∀` 网关错误码（`NET-050..059` / `ACC-006`）：GTM 恢复按钮与真实拒答码严格一对一映射；`∀` 草稿与光标位置：斜杠菜单展示某命令当且仅当发送路径会执行该命令；IME 组词回车永不误发；发送失败保留 `(draft, attachments)`；放弃设置修改后重开首帧展示落盘配置；非 HTTPS LAN 下 UUID v4 无冲突；三语键集与占位符完全一致。 | TS `fast-check`（Phase 2、5、8） |
| **10. 架构边界与治理规则** | `A-01..13`、`CORE-02/05..07`、`CRATE-01/05`、`KERNEL-CAP-*`、`ALIAS-DEL-01` | 留存（`scripts/check.mjs`） | 与 Phase 3 ADR 同步更新的静态仓库门禁（零产品 mock、crate DAG、派生边界、错误码唯一、环境变量注册表、`ts-rs` 零漂移/零 `bigint`、诚实代码量统计）。 | `pnpm check`（Phase 1、3、4） |

## 2. 当前 `main`（`39cab433`）上 12 个已证实的现网反例及处置清单

每个留存反例在 Phase 2 修复时严守 `AGENTS.md` 规范：一个台账编号、一条先失败的属性或回归测试、一次原子提交。

| 编号 | 位置与已证实缺陷 | 公共 API 可达性 | 锁定处置方案 |
|---|---|---|---|
| **CE-01** | `store/src/migrations/mod.rs:279-304`：`RENUMBERED` 仅映射 `(49, "schedule_versions", 52)`，漏掉 `(44, "drop_balance_usd", 51)` 与 `(48, "compaction_settings", 50)`（`docs/fix-ledger.md:1395` 已记录真实用户库受影响）。 | 公共 API（真实用户库） | **Phase 2 由 Schema 压平取代：** 指纹识别 + `.bak` 备份 + 用户通知 + 对话导出器。 |
| **CE-02** | `core/src/guard/ask_gate.rs:186-226, 438-451`：同回合合并仅按 `(run_id, kind, category)` 键合并，未将合并卡片的 `rule_layer` 提升至 `Fixed`，导致并发 `Fixed` 审批被 `ApproveForRun` 绕过。 | 公共 API | **Phase 2 必修（留存）：** 依据锁定决策 2，`AskGate` 继续服务 `--lan`、Computer Use 逐窗口审批与 `ResolveAsk`，合并时提升至最高 `Fixed` 规则层。 |
| **CE-03** | `core/src/guard/ask_gate.rs:369-420`：在重新获取锁前即发送 `AskResolved(true)`；漏检前置 `*cancel.borrow()` 导致先前已取消的等待死等锁重获取。 | 公共 API | **Phase 2 必修（留存，同 CE-02）：** 前置检查取消状态并在持锁后提交解析事件。 |
| **CE-04** | `store/src/secrets.rs:580-595, 698-722`：钥匙串解锁后 `update_slot` 未先吸收 `.noexp_secret` 就用旧钥匙串文档覆盖写回并删除降级文件，永久抹除降级期间保存的登录凭据。 | 公共 API | **Phase 2 必修（留存）：** 引入按槽位单调代际号/时间戳，安全合并且绝不复活已吊销或已消费的令牌。 |
| **CE-05** | `core/src/run/concurrency.rs:403-431`：当 `workspace_write_root` 为 `Some(root)` 时读写未进入 `OrderLane`，允许同回合读写乱序并发。 | 潜在（当前调用方传 `None`） | **Phase 3 随 `core/run` 退役**（由 `pi` 单文件变更队列 + 黑盒契约覆盖）。 |
| **CE-06** | `core/src/run/runner.rs:442`、`turn_loop.rs:44-58`：`settling_runs.enter()` 早于 `register_active_run()`，手动 `/compact` 可能漏取消启动中回合而阻塞长达 30 s。 | 公共 API | **Phase 3 随 `turn_loop` 退役**（由 `pi` RPC 压缩串行化契约替代）。 |
| **CE-07** | `src/core/runStore.ts:83-108, 262-319`：`onDoneEvent`/`onErrorEvent` 会覆写已进入终态的 phase；`checkSequence` 在 `prevSeq === 0` 时忽略首帧丢失（头部缺口不触发 replay）。 | 公共 API | **Phase 2 必修（留存）。** |
| **CE-08** | `crates/app/src/event_log.rs:182-224`：`replay(run_id, since_seq)` 未校验 `since_seq > max_seq`，越界查询误返回 `resync_required: false`。 | 纵深防御（异常客户端超前游标） | **Phase 2 必修（留存，标注为纵深防御）。** |
| **CE-09** | `core/src/context/cut_point.rs:64-80`：先跳过 `tokens == 0` 再判断 `keep_recent_tokens`，导致末尾为纯附件/0 token 消息时手动 `/compact` 切点错位或误报 `CTX-026`。 | 公共 API | **Phase 3 随 `cut_point.rs` 退役**（由黑盒 `/compact` 附件契约覆盖）。 |
| **CE-10** | `kernel/src/effective_context.rs:98-119`：未恢复的重叠压缩区间 `[0..=3]` 与 `[2..=5]` 均通过严格包含检查，导致 `saved_tokens` 与摘要重复计入。 | 纵深防御 | **若 UI 计量保留 `effective_context` 则 Phase 2 修复；否则 Phase 3 退役。** |
| **CE-11** | `net/src/responses/{websocket,mod}.rs` 含 4 项独立缺陷：(a) WS `Previous` 漏检 `model`；(b) 漏检 `prompt_cache_key` 且 `aux_request` 与主回合共用通道冲突；(c) `context_overflow` 用覆盖而非 `|=`；(d) 400 文本 `.contains("prompt_cache_key")` 误伤永久关闭缓存。 | 公共 API | **Phase 2 必修（留存于 `crates/net` 代理，按 `AGENTS.md` 拆分为 4 个独立台账编号与提交）。** |
| **CE-12** | `core/src/guard/site_policy.rs:316-431`：IPv6 拦截漏掉 Teredo（`2001::/32`）与已废弃站点本地段（`fec0::/10`）；仅做纯字符串检查未防 DNS rebinding。 | 公共 API | **Phase 2 必修（留存）：** 补齐 IPv6 网段并在出站连接器固定已校验解析 IP（同时如实记录浏览器自带 DNS 的边界）。 |
