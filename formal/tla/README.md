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

## 2. 4 个 TLA+ 规约与验证来源

| 协议规约 | 配置文件 | 核心安全不变量 | 运行时轨迹来源 |
|---|---|---|---|
| `EventReplayDelivery.tla` | `EventReplayDelivery.cfg` | `InvMonotonicSeq`、`InvFlushBeforeTerminal`、`InvZeroStaleReloadAfterDone`、`InvNoSilentLoss` | `crates/app/tests/formal_trace_export.rs`（**基于真实 `app::EventReplayLog`（含 8,192 槽淘汰校验）与真实 `store::SqliteStore` 的模型驱动生产/消费轨迹**；不经 `pub(crate) PiRunSequencer` 或受嵌套沙箱限制的 `pi` 侧车） |
| `OAuthRefreshAndFile.tla` | `OAuthRefreshAndFile.cfg` | 消费持久化后才发出刷新；已消费令牌不复活；读到已提交文件 | `crates/store/tests/formal_trace_export.rs` 直接驱动真实 `SecretStore`、临时 `0600` `.noexp_secret` 与真实子进程，网关 grant/consumed 是显式环境输入 |
| `CredentialFileCommit.tla` | `CredentialFileCommit.cfg` | 锁内重读、CE-04 合并、墓碑优先、私有临时文件写入和同步、原子 rename、目录同步后确认、失败缓存失效 | 下层存储模型，无独立运行时逐步轨迹；对应同一 Rust 文件中的真实多进程锁、连续原子替换和崩溃测试，以及 `secrets_formal_tests.rs` 的生产合并核心穷举 |
| `LazyCheckpointVsEdits.tla` | `LazyCheckpointVsEdits.cfg` | `InvHeadPreserved`、`InvZeroCheckpointsOnPureQA`、`InvAtMostOneCheckpointPerTurn`、`InvMutationAlwaysCheckpointed`、`InvRollbackExactFidelity` | `crates/app/tests/formal_trace_export.rs`（**直接驱动真实 `should_materialize_turn_checkpoint`、`create_turn_checkpoint` 与 `rollback_checkpoint`** 操作真实临时 Git 仓库） |

## 3. 执行与诚实性边界（`pnpm verify:formal`）

- 总是运行全部 Rust `formal_mirror_*` 有界穷举镜像测试与 `formal_trace_export` 集成测试。
- 当宿主未安装原生 `cargo-kani` 时：`#[cfg(kani)]` 标注的 `#[kani::proof]` 包装函数**不会被 `rustc` 编译**（`#![allow(unexpected_cfgs)]` 仅静默未知 `cfg` 告警），纯核心与参考模型由共享同一验证函数的 Rust `#[test]` 镜像覆盖。
- 当宿主未安装原生 `tlc`/`tla2tools.jar`（或无健康 JVM）时：`.tla`/`.cfg` 仅做头部与算子标识符正则存在性检查（非 SANY 语法解析器），有界状态空间 BFS 与实时轨迹逐步校验由 `scripts/verify-formal.mjs` 与本目录中的 `.tla` **JavaScript 手写镜像模型**执行（含 3 组反向篡改拦截自检），并如实输出 `[SKIP-NATIVE]`，绝不伪造原生 `VERIFICATION:- SUCCESSFUL`。CI 环境可传 `--require-native` 强制要求原生 `cargo-kani` 与 `tlc` 在场。

## 4. PURGE-LEGACY-ENGINE-01-C 非空可达性门禁

每个模型同时接受两类检查。安全不变量必须在全部可达状态成立；`Witness*` 状态和关键动作必须确实可达。只有 Init 或 stutter、未发生写入或从未收到终态，都不能算通过。

| 模型 | 非空见证数 | 必达动作数 | 关键路径 |
|---|---:|---:|---|
| EventReplayDelivery | 5 | 9 | 非空终态、部分落盘、环淘汰、缺口检测、淘汰后恢复 |
| OAuthRefreshAndFile | 7 | 9 | 连续两次轮换、发送前失败恢复、消费前后及发送后崩溃、遗留临时文件、墓碑重载 |
| LazyCheckpointVsEdits | 4 | 7 | 实际只读回合、带脏索引及工作树的首次变异、重复变异复用检查点、精确回滚 |
| CredentialFileCommit | 19 | 15 | 代际和时间排序、同版本墓碑、过时盲写拒绝、设备标识继承、重定代及溢出、另一进程删除后的重读、提交各阶段崩溃及恢复 |

`verify-formal.mjs` 的 BFS 对执行过的动作计数，并保存每个见证从 Init 出发的最短动作序列。`node scripts/verify-formal.mjs --json` 输出这些路径。`tests/formal-reachability.test.mjs` 在临时副本中缩小四个模型的边界，实际运行同一探索器，验证无可达见证时必定失败。运行时轨迹集合也必须覆盖各协议的全部非 stutter 动作，不能只靠文件数通过。

存在原生 TLC 时，先运行全部安全不变量，再逐一将 `Never* == ~Witness*` 加入临时 cfg。只有退出码 12、指定 Never 不变量反例及至少一次迁移同时存在，才确认该路径可达。语法错误、JVM 崩溃、死锁及安全检查失败都不能计为见证。此处证明存在一条路径，不声称所有调度都最终到达该状态。

## 5. 凭据文件模型边界

OAuth 层的 `WriteStoreValue` 表示一次已经确认完成的存储操作。`CredentialFileCommit` 将这一步展开为锁内重读、合并、创建 `0600` 临时文件、写全、文件同步、原子替换、目录同步及确认。两个规约分层检查，没有机器验证的 refinement mapping。OAuth 刷新串行化仍以前置的 `InstanceLock` 与 `AccountService` 为界，文件锁不覆盖网络请求。

CE-04 模型对应生产 `Doc::merge_slot_from(..., false)`。按 generation、timestamp 排序；二者相同且 payload 不同时墓碑优先；保留带 payload 胜者的设备标识。`blind` 仅代表旧文件仍可能含有的元数据，较新时间的历史盲写胜出时需要重定代，越界必须报错。它不是钥匙串或降级后端。小的 `MaxGeneration` 模拟整数耗尽边界，真实 `u64` 边界另由 Rust 生产核心穷举覆盖。

模型只抽象一个网关槽及锁取得前的一次其他进程删除；没有证明多网关槽隔离、多个网络刷新并发、文件系统实现或断电恢复。进程崩溃后已 rename 的完整文件可读，但没有把未完成目录同步的操作报告为成功。真实文件权限、锁竞争及完整文档观察由 Rust 临时目录和真实进程测试负责。没有操作系统钥匙串读写。
