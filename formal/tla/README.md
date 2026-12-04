# Phase 8 分层形式化验证（Kani 纯核心证明桩 + TLA+ 规约与运行时轨迹校验）

本目录存放 `noexp` 并发与崩溃恢复协议的 TLA+ 形式化规约，并与统一校验脚本 `scripts/verify-formal.mjs`（`pnpm verify:formal`）及运行时轨迹导出集成测试（`crates/app/tests/formal_trace_export.rs`、`crates/store/tests/formal_trace_export.rs`）绑定。

## 1. 6 组形式化目标模块（`#[cfg(kani)]` 证明包装 + Rust `#[test]` 有界穷举镜像）

| 编号 | 模块与测试路径 | 覆盖方式与核心不变量 |
|---|---|---|
| 1 | `crates/kernel/src/redact.rs` + `redact_formal_tests.rs` | **生产纯核心抽取**：`classify_prefixed_token_span`（含奇数反斜杠 `\n`/`\t`/`\uXXXX` JSON 转义边界）、`classify_private_key_block_end`（含未闭合块）与 `classify_aws_key_span` 100% 脱敏覆盖 |
| 2 | `crates/core/src/guard/site_policy.rs` + `site_policy_formal_tests.rs` | **生产纯核心抽取**：`check_blocked_ip` / `classify_blocked_ipv{4,6}_bits` 全 32/128 位 CIDR 与隧道位级等价（零私网、环回、IMDS、CGNAT、IPv4-mapped/SIIT/NAT64/6to4 与 Teredo 逃逸） |
| 3 | `crates/net/src/gateway_refusal.rs` + `gateway_refusal_formal_tests.rs` | **生产纯核心抽取**：`classify_refusal_core` HTTP 与 WS `NET-050..062` 等价及 `retry_after <= 120s` 上界 |
| 4 | `crates/core/src/guard/mode_policy.rs` + `crates/kernel/src/pi.rs`（`pi_formal_tests.rs`） | **生产纯核心抽取**（`classify_mode_policy_core`：`Plan` 零写入放行、`Yolo` 工作区外写删拦截）+ **生产契约与测试专用桥接门控模型**（`BeforeToolCallDecision::{default,deny,new}`、`PiBridgeOp::parse_editor_title`、`PiBuiltinTool::from_str` 与测试专用 `BridgeFailClosedModel`） |
| 5 | `crates/kernel/src/events.rs` + `run_phase_formal_tests.rs` | **生产终态/序号访问器 + 测试专用定序器/消费者参考模型**（真实调用 `RunPhase::is_terminal` 与 `RunEvent::seq`，并在测试专用 `RunSequencerModel` / `RunConsumerModel` 上穷举证明终态不可逆与连续 `seq = 1..=N`） |
| 6 | `crates/store/src/secrets.rs` + `secrets_formal_tests.rs` | **生产纯核心抽取**：`merge_slot_meta_core` 单调代际合并（`CE-04`：输出代际 `>= max(lhs, rhs)`，高代际删除墓碑绝不复活低代际已吊销/已消费凭据） |

## 2. 3 个 TLA+ 协议规约与运行时轨迹来源

| 协议规约 | 配置文件 | 核心安全不变量 | 运行时轨迹来源 |
|---|---|---|---|
| `EventReplayDelivery.tla` | `EventReplayDelivery.cfg` | `InvMonotonicSeq`、`InvFlushBeforeTerminal`、`InvZeroStaleReloadAfterDone`、`InvNoSilentLoss` | `crates/app/tests/formal_trace_export.rs`（**基于真实 `app::EventReplayLog`（含 8,192 槽淘汰校验）与真实 `store::SqliteStore` 的模型驱动生产/消费轨迹**；不经 `pub(crate) PiRunSequencer` 或受嵌套沙箱限制的 `pi` 侧车） |
| `OAuthRefreshAndKeychain.tla` | `OAuthRefreshAndKeychain.cfg` | `InvZeroStaleRefreshReplay`、`InvNoRevokedTokenResurrection`、`InvActiveTokenMatchesServerOrCleared` | `crates/store/tests/formal_trace_export.rs`（**直接驱动真实 `store::KeyringSecretStore`** 锁/解锁切换、`0600` `.noexp_secret` 对账与轮换崩溃恢复） |
| `LazyCheckpointVsEdits.tla` | `LazyCheckpointVsEdits.cfg` | `InvHeadPreserved`、`InvZeroCheckpointsOnPureQA`、`InvAtMostOneCheckpointPerTurn`、`InvMutationAlwaysCheckpointed`、`InvRollbackExactFidelity` | `crates/app/tests/formal_trace_export.rs`（**直接驱动真实 `should_materialize_turn_checkpoint`、`create_turn_checkpoint` 与 `rollback_checkpoint`** 操作真实临时 Git 仓库） |

## 3. 执行与诚实性边界（`pnpm verify:formal`）

- 总是运行全部 Rust `formal_mirror_*` 有界穷举镜像测试与 `formal_trace_export` 集成测试。
- 当宿主未安装原生 `cargo-kani` 时：`#[cfg(kani)]` 标注的 `#[kani::proof]` 包装函数**不会被 `rustc` 编译**（`#![allow(unexpected_cfgs)]` 仅静默未知 `cfg` 告警），纯核心与参考模型由共享同一验证函数的 Rust `#[test]` 镜像覆盖。
- 当宿主未安装原生 `tlc`/`tla2tools.jar`（或无健康 JVM）时：`.tla`/`.cfg` 仅做头部与算子标识符正则存在性检查（非 SANY 语法解析器），有界状态空间 BFS 与实时轨迹逐步校验由 `scripts/verify-formal.mjs` 内的 `.tla` **JavaScript 手写镜像模型**执行（含 3 组反向篡改拦截自检），并如实输出 `[SKIP-NATIVE]`，绝不伪造原生 `VERIFICATION:- SUCCESSFUL`。CI 环境可传 `--require-native` 强制要求原生 `cargo-kani` 与 `tlc` 在场。
