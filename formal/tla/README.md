# Phase 8 分层形式化验证（Kani 纯同步核心 + TLA+ 协议与运行时轨迹校验）

本目录存放 `noexp` 留存并发与崩溃恢复协议的 TLA+ 形式化规约，并与 `scripts/verify-formal.mjs`（`pnpm verify:formal`）及真实运行时轨迹导出集成测试（`crates/app/tests/formal_trace_export.rs`、`crates/store/tests/formal_trace_export.rs`）闭环绑定。

## 1. 6 个纯同步有界核心（`#[cfg(kani)]` + Rust 有界穷举镜像）

| 编号 | 模块路径 | 证明的核心不变量 |
|---|---|---|
| 1 | `crates/kernel/src/redact.rs` + `redact_formal_tests.rs` | 前缀令牌（含奇数反斜杠 `\n`/`\t`/`\uXXXX` JSON 转义边界）、PEM 私钥块（含未闭合块）与 AWS 密钥 100% 脱敏覆盖 |
| 2 | `crates/core/src/guard/site_policy.rs` + `site_policy_formal_tests.rs` | 全 32 位 IPv4 与 128 位 IPv6 CIDR/隧道位级等价：零私网、环回、IMDS、CGNAT、IPv4-mapped/SIIT/NAT64/6to4 与 Teredo 逃逸 |
| 3 | `crates/net/src/gateway_refusal.rs` + `gateway_refusal_formal_tests.rs` | HTTP 与 WS 网关拒绝 `NET-050..062` 严格等价，且 `rate_limit_exceeded` 重试窗口恒满足 `retry_after <= 120s` |
| 4 | `crates/core/src/guard/mode_policy.rs` + `crates/kernel/src/pi.rs` | `Plan` 模式零写入放行、`Yolo` 工作区外写删拦截、`BeforeToolCallDecision` 对异常/超时/畸形载荷/未知工具严格 fail-closed |
| 5 | `crates/kernel/src/run_phase_core.rs` + `run_phase_formal_tests.rs` | `RunPhase` 终态不可逆、终态关闭后零后续定序事件、生产/消费两侧严格单调连续 `seq` |
| 6 | `crates/store/src/secrets.rs` + `secrets_formal_tests.rs` | `SlotRecord` 单调代际合并（`CE-04`）：输出代际 `>= max(lhs, rhs)`，高代际删除墓碑绝不复活低代际已吊销/已消费凭据 |

## 2. 3 个 TLA+ 协议模型与真实轨迹校验

| 协议规约 | 配置文件 | 核心安全不变量 | 运行时轨迹来源 |
|---|---|---|---|
| `EventReplayDelivery.tla` | `EventReplayDelivery.cfg` | `InvMonotonicSeq`、`InvFlushBeforeTerminal`、`InvZeroStaleReloadAfterDone`、`InvNoSilentLoss` | `crates/app/tests/formal_trace_export.rs`（驱动真实 `EventReplayLog`、`PiRunSequencer` 与 `AppContext` 终态前刷盘栅栏） |
| `OAuthRefreshAndKeychain.tla` | `OAuthRefreshAndKeychain.cfg` | `InvZeroStaleRefreshReplay`、`InvNoRevokedTokenResurrection`、`InvActiveTokenMatchesServerOrCleared` | `crates/store/tests/formal_trace_export.rs`（驱动真实 `KeyringSecretStore` 锁/解锁切换、`0600` `.noexp_secret` 对账与轮换崩溃恢复） |
| `LazyCheckpointVsEdits.tla` | `LazyCheckpointVsEdits.cfg` | `InvHeadPreserved`、`InvZeroCheckpointsOnPureQA`、`InvAtMostOneCheckpointPerTurn`、`InvMutationAlwaysCheckpointed`、`InvRollbackExactFidelity` | `crates/app/tests/formal_trace_export.rs`（驱动真实 `should_materialize_turn_checkpoint`、`create_turn_checkpoint` 与 `rollback_checkpoint`） |

## 3. 执行与诚实性约束

运行统一入口：

```bash
pnpm verify:formal
```

- 总是真实运行全部 6 组 Rust 有界穷举镜像测试与 `formal_trace_export` 集成测试，在临时目录或 `NOEXP_FORMAL_TRACE_DIR` 生成最新 JSON 轨迹，并逐步校验每条状态迁移满足上述 TLA+ `Init`、`Next` 动作关系与全部不变量，同时对 3 个协议的有界状态空间做 BFS 穷举模型检验。
- 自动探测本机是否安装原生 `cargo-kani` 与可用 `tlc`/`tla2tools.jar`（含健康 JVM 检测）：若已安装则真实调用并严格校验返回码；若宿主未安装则如实报告跳过原生二进制，绝不伪造原生 `VERIFICATION:- SUCCESSFUL` 输出。CI 环境可传 `--require-native` 强制要求原生工具在场。
