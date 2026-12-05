# Phase 8 / 9 execution record

This work belongs to `swarm/overhaul-integration` in the dedicated
`codex-overhaul-p8-p9` worktree. The starting revision is
`b451319edb9131b1d47e8fd39186feef8b3ce829`. No changes are made in the main
worktree, and no push or tag is authorized.

## Work and acceptance

- [x] Read the engineering rules and the Principles section of `poteto-mode`.
- [x] Frame the work using the handoff: Phase 8 integration and five Phase 9 deliverables.
- [x] Merge the supplied Phase 8A and Phase 8B revisions without conflicts.
- [ ] Obtain the three master plan files, absent from this checkout and its Git tree.
- [x] Verify exhaustive event metadata matching with a compiler mutation.
- [x] Audit and complete the saved Phase 8C refactor, then run all Phase 8 gates.
- [x] Implement and test the same-kernel CLI and JSONL RPC protocol.
- [x] Implement and test interactive PTY sessions, approved detachment, and shared CLI/history ownership.
- [x] Implement workspace mentions and dynamic ancestor/glob context rules.
- [x] Implement per-hunk review and crash-recoverable undo/redo intents, including Composer and PTY/history concurrency guards.
- [x] Implement and inspect the sidebar rail, Settings modal, notifications and entity pages.
- [x] Update the ledger, property map, README and changelog alongside each unit.
- [x] Run the final gates, benchmarks, immutable-contract comparison and local real acceptance; retain external and native-tool limitations below.
- [x] Audit the decision trail and write the final clean-revision report to the output directory.

Implementation follows the existing kernel and command registry. Each unit has a
ledger ID, a regression or contract check, and its own commit. The Phase 8C patch
changes 28 existing files and adds one shared runner; it is treated as unverified
input until the diff and behavior have been checked.

Completion requires all requested commands to pass on the final tree, no changes
to the three immutable contracts, and observed real application behavior. Missing
gateway credentials, remote SSH configuration, native formal tools or platform
access are recorded as untested, never as successful acceptance.

The decision log is [overhaul-decisions.tsv](overhaul-decisions.tsv). Local command
logs live under ignored `bench/results/overhaul/`. Phase boundaries are verified
before starting the next unit; final integration repeats the complete gates.

## Phase 8 accepted result

The accepted refactor preserves strict computer-response parsing, restores the
256-token context boundary and fan-out error reporting, retains tool-result file
markup, and reports every bounded worker outcome including panics. Cancellation
waits for cache readers before invalidating computer targets. Regression tests
failed on the affected candidate implementations and passed after correction.

The full accepted test run passed 515 Node tests and the Rust suites. Strict
checks passed all 22 enforced rules. Formal verification passed the bounded and
runtime-trace checks; native Kani and TLC remain unavailable and are explicitly
reported as skipped. Product LOC is 107,556 (72,591 Rust + 33,674 frontend + 1,291
pi extension), 837 below the verified Phase 1–7 tip.

## Phase 9 work units

CLI/RPC, terminal lifecycle, and undo/review can be developed in isolated worker
worktrees. Context mentions and application chrome remain in the integration
worktree. Each worker owns its tree, provides runtime checks and a commit, and
its result is inspected before integration. Shared kernel exports, dependency
locks, ledgers and bindings are reconciled by the integration owner. Final
verification runs on the combined tree with no concurrent edits.


## 最终验收（2026-12-05）

完整命令验收固定在产品提交 `5d4d3e259c67d598e5aa575b178feb61e3eca71b`，
共 17 项退出码为 0。此后的交付提交只更新文档，最终 SHA 写入
`bench/results/overhaul/final-report.md`，避免在提交正文中自引用哈希。

- 格式、绑定、类型检查、22/22 严格门禁与零警告 workspace 编译通过；
  frontend、server test-gateway 与 macOS desktop 构建通过，bindings 的 bigint 为 0。
- Node 545/545，Rust 1,031 通过、0 失败、4 项环境依赖 ignored；
  `PROPTEST_CASES=512` 台账套件 21/21，CLI/RPC 专项 30/30。
- 形式验证的有界镜像与运行轨迹通过；cargo-kani、TLC 缺失，原生检查明确
  SKIP-NATIVE，`--require-native` 实测退出 1。
- quick 基准 must 为 51 PASS / 0 FAIL / 4 SKIP；原始判定为 INCOMPLETE，
  因四项必过场景没有被本轮 quick 环境观测。scored 为 30/8/6，extra 为 7/1/2
  （PASS/FAIL/SKIP）。评分失败 H1、H3、G4、G5、T2、T3、R11、R14d 与额外项
  H4 全部保留；归因及限制见输出报告，没有 b451319e 的评分基线实跑。
- S1 再次运行完整测试并退出 0，系统钥匙串条目保持 1 → 1；S2 规则角色边界通过。
  719.1 秒观察记录 2,626 个子进程身份，退出后余留 0。工作树与新增 SSH 进程扫描
  余留 0；另列三个本轮开始前已存在、PID/启动时间均匹配基线的 Codex/CUA 工具宿主。
- 三个不可变契约与 b451319e 逐字一致；358/358 台账双向完整，引用有效，
  906 个源文件无超限。Rule 17 的 100% 表示结构完整，不代表上述评分项全部通过。
- Honest Product LOC 为 112,960：Rust 76,924 + frontend 34,677 + pi extension
  1,359；测试 LOC 106,049。相对 149,051 减少 36,091（24.21%），相对 Phase 1–7
  的 108,393 增加 4,567。Phase 8C 验收为 107,556，不表述为后端减半。

实际 CLI 的 status、diagnose、缺少凭据的 prompt、空 prompt、RPC EOF、非法 JSON
与空闲 Cancel 共七项退出码符合预期。浏览器三语界面、50px 导航、居中设置与草稿保护、
通知和实体页面、真实逐块 Git 操作、PTY 输入/resize/Stop/审批保留/Kill、LAN 拒绝均已
实机观察。SSH 关闭修复后的 macOS 原生应用实际显示生产界面并 Cmd-Q 退出 0；旧验收
包装覆盖二进制后的首次启动曾退出 137，原因未确定，重新创建包装后的成功与原失败
记录均保留。cua-driver 0.73.0 的 status/doctor 通过，ego-browser 0.6.4.28 用于验收。

真实 ai.noexp.net 登录和成功模型回合未测：保存的配置存在，但系统钥匙串授权阻挡了
凭据读取。真实远端 Linux SSH 未测：`NOEXP_ACCEPT_SSH_HOST` 未配置。Linux/Windows
原生回收、原生 Kani/TLC 与签名分发包未测。三份主计划文件仍缺失于本 checkout 与其
Git 树；以上执行范围来自用户交接清单及 AGENTS.md。

主要证据为 `bench/results/overhaul/final-gates.json`、`final-test.log`、
`final-process-observer.json`、`final-process-scan.json`、`final-metrics.log`，以及
`bench/results/2026-12-05T05-42-58.json`。输出报告链接各项原始记录与审计结论。
