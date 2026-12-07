# 阶段 8：留存台账全量属性测试与 Kani / TLA+ 形式化证明

返回 [[plans/01-radical-overhaul/overview]]

## 目标

为全部留存 Bug 类别（含 `cua-driver` 协议解析与 `ai.noexp.net` GTM 恢复码映射）及黑盒 `pi` 契约补全通用属性测试（`proptest` 与 `fast-check`），发布诚实四分类的 269 条台账映射，并针对收敛后的留存代码执行分层形式化验证：**Kani** 证明 6 个纯同步核心不变量，**TLA+** 验证 3 个留存并发与崩溃协议并对真实运行日志执行轨迹校验（trace validation）。本阶段零运行时产品 LOC 净增（累计保持 `<= 69,100` 行）。

## 改动内容

- **补全全部留存 Bug 类别的属性测试套件（`crates/*/tests/`、`tests/props/`）：**
  - **类别 2（`crates/net`）：** 随机 HTTP/WS 状态码、响应头、响应体与 `Retry-After` -> 严格 HTTP 与 WS `NET-050..062` 等价、有界重试（`<= 120s`）、`AttemptReset` 前缀与 `WsPoolKey` 隔离。
  - **类别 6（`crates/kernel`、`crates/core`、`crates/drivers`）：** 合成密钥语料（含多层 JSON 转义 `\n`/`\uXXXX`）-> `redact_log_record` 零原值泄漏；`site_policy` 加固定 IP 连接器拦截全部私网、环回、IMDS 与 Teredo；任意超时、错误或未知工具下 `BeforeToolCallDecision` 严格 fail-closed，`Plan` 模式零写入。
  - **类别 7（`crates/store`、`crates/app`）：** 随机序列的正式/灰度槽位变更、钥匙串锁/解锁切换与 OAuth 崩溃注入 -> 单次钥匙串读取上限、槽位隔离、原子 `0600` 写入、单调 `SlotRecord` 代际合并（绝不复活已吊销或已消费 refresh token）。
  - **类别 8（`crates/drivers`、`crates/net`）：** 未知 SSH 指纹拒绝后 `known_hosts` 不变；`cua-driver` 任意响应与畸形载荷下 `ActionResult.effect` 封闭解析且异常必报 `CMP-068`、默认 `background` 投递；Qdrant 索引与分页完整无截断；浏览器 `HandedOff` 状态下零自动操作。
  - **类别 9（`tests/props/`，`fast-check`）：** GTM 网关错误码（`NET-050..059`、`ACC-006`）与内联恢复动作严格一对一映射；斜杠菜单展示谓词与发送分发谓词等价；IME 组词回车不提交；发送失败保留 `(draft, attachments)`；放弃设置重开首帧一致；非 HTTPS LAN 下 UUID v4 无冲突；三语键集与占位符完全一致。
  - **黑盒 `pi` 混合契约扩展（`crates/app/tests/kernel_contract.rs`）：** 覆盖崩溃恢复后的 JSONL 到 SQLite 投影游标续扫，验证 `rebuild_all()` 不碰第二层元数据且无损重建第一层 FTS5 索引。
- **发布诚实的 269 编号台账四分类映射（`docs/fix-ledger-property-map.md`）：**
  - 将 `docs/fix-ledger.md` 全部 269 个编号按实归入 4 桶：(a) 留存运行时属性测试、(b) 黑盒 `pi` 契约测试、(c) 静态 `pnpm check` 门禁、(d) 随旧 Rust 内核退役（注明承接其用户态保证的黑盒契约）。
- **提取纯同步核心并用 Kani 做有界模型检验（`#[cfg(kani)]`）：**
  - 将决策逻辑提取为无 `tokio`、无 `HashMap` 爆炸的纯同步有界核心函数，逐一证明 6 大不变量：
    1. `redact` 前缀、块与 JSON 转义脱敏完备性。
    2. `site_policy` IPv4/IPv6 CIDR 分类器（零私网、环回、映射与 Teredo 逃逸）。
    3. `gateway_refusal` HTTP 与 WS 等价性及 `retry_after <= 120s` 重试上界。
    4. `ModePolicy` 与 fail-closed `BeforeToolCallDecision`（异常或未知工具一律拒绝，`Plan` 绝不放行写操作）。
    5. `RunPhase` 状态机终态不可逆与单调 `seq`。
    6. `CompactSecretStore` `SlotRecord` 代际合并（高代际胜出，绝不复活低代际已吊销令牌）。
- **带真实轨迹校验的 TLA+ 协议模型（`formal/tla/`、`scripts/verify-formal.mjs`）：**
  - 对 Phase 3 后真实留存的 3 个并发与崩溃协议建模：
    1. `EventReplayDelivery.tla`：环形缓冲淘汰、SSE `Last-Event-ID`、`useRunStore` 序列校验与 Phase 6 的 **flush-before-terminal 屏障**（零静默丢失、零完成后重载读脏）。
    2. `OAuthRefreshAndKeychain.tla`：钥匙串锁/解锁、`.noexp_secret` 代际合并、OAuth 轮换任意步崩溃（零凭据丢失、零重放旧 refresh token）。
    3. `LazyCheckpointVsEdits.tla`：保守写入前快照与用户并发编辑、回滚安全性。
  - 通过 **轨迹校验（Trace Validation）** 将模型与真实代码绑定：Rust 集成测试导出结构化状态迁移日志，由 TLC 验证每条轨迹均符合 TLA+ 规约。
  - 新增 `pnpm verify:formal` 统一执行 `cargo kani` 与 `tlc`（模型检验加轨迹校验）。

## 关键数据结构

- `LedgerDispositionEntry`（`docs/fix-ledger-property-map.md`）：`{ bugId, bucket: "property" | "contract" | "static" | "retired", targetRef }`。
- `PureCoreKaniHarness`（`#[cfg(kani)]`）：固定上界数组与枚举输入，用于无堆爆炸的穷举有界证明。
- `RuntimeTraceRecord`（`formal/tla/traces/`）：真实测试输出的状态迁移 JSON 日志，供 TLC 校验实现与模型一致性。

## 验证方式

### 静态检查
- `pnpm check` 21/21 通过；`docs/fix-ledger-property-map.md` 诚实覆盖 269/269 全部编号；`node scripts/metrics.mjs` 保持 `<= 69,100` 行。

### 运行时验证
- `PROPTEST_CASES=512 pnpm test:rust` 与 `pnpm test:ts`（`fast-check` `numRuns >= 200`）全绿。
- `pnpm verify:formal` 全绿：全部 6 个 Kani 证明输出 `VERIFICATION:- SUCCESSFUL`，全部 3 个 TLA+ 规约通过穷举检验与真实日志轨迹校验。
- **按类变异实证：** 在临时校验中对 7 个活跃类别（类别 2、3/4 契约、5、6、7、8、9）各人为注入 1 个历史回归缺陷，验证属性/契约/Kani 套件 **7/7 全部捕获**后再还原。
- 本阶段完成后执行 `adversarial-review`。
