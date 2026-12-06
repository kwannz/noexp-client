# PURGE-LEGACY-ENGINE-01-B 工具与端口清理报告

基线 `4ecdfc6f97a62840e666fa87cd88fe105a310725`；工作分支 `swarm/purge-legacy-tools-ports`。依据总计划第 2.2、2.3 项，只修改切片 B 指定的源文件与本报告。

## 删除与收拢

- 保留 7 个在用桥接工具名与权限目录，删除旧 `ToolSpec`、`ActiveToolFlags`、7 个 schema 构造器、3 个桌面 schema 函数及属性包装函数。`ToolDescriptor` 不再保存函数指针；目录读取不再分配 JSON 或 `Vec`。现行模型 schema 仍由 `sidecar/pi-extension/tools.ts` 提供。
- 删除注册表构造/调用包装方法及 7 个分散静态描述子，改为一张 `ALL_TOOLS` 表。角色校验仍执行 `lookup` 并拒绝 `Escalation`。
- 合并截图入口，删除 `AuthorizedScreenshot`、无人消费的图片 digest 与 `capture_screenshot` 中间函数。`capture_authorized_screenshot` 的公开签名、授权、窗口复核、Plan 限制、取消和日志保持原行为。用于快照 ID 重启检测的另一份哈希逻辑完整保留。
- 删除测试专用旧调度器 `execute_computer_agent_tool`、`ObserveArgs`、`ToolExecOutcome`、`computer_tool_specs`、`response_tools` 和造旧工具调用的辅助函数。桌面安全用例直接执行生产入口，保留授权、拒绝、取消、窗口替换、遮挡、隐私和轨迹断言。仅删除两个只验证废弃包装器的用例：旧 Responses schema 透传测试、旧调度器能力开关测试。
- 移除 `tools/mod.rs` 的 9 个无调用重复导出和 `guardrails.rs` 的 6 个重复导出。SSH 退避模块改为内部可见，保留原算法和测试，去掉已失实的模型重试说明。
- 整文件删除：无。各文件仍有生产入口或必要测试。合计删除 14 个生产函数/方法、3 个生产结构体及 15 个重复公开导出，另收窄 1 个公开函数和 1 个公开模块的可见性。

统计包含空行和注释，按 Git 差异中的实际增删行计数；独立测试文件、`#[cfg(test)]` 项和编译失败示例归测试。报告本身不计入。

| 文件 | 原行数 → 现行数 | 生产删除 / 新增 | 测试删除 / 新增 |
| --- | ---: | ---: | ---: |
| `crates/core/src/guard/guardrails.rs` | 420 → 429 | 2 / 6 | 0 / 5 |
| `crates/core/src/tools/backoff.rs` | 30 → 29 | 3 / 2 | 0 / 0 |
| `crates/core/src/tools/browser_ssh.rs` | 19 → 6 | 2 / 1 | 12 / 0 |
| `crates/core/src/tools/computer_control.rs` | 942 → 919 | 24 / 1 | 0 / 0 |
| `crates/core/src/tools/computer_tools.rs` | 912 → 654 | 107 / 2 | 156 / 3 |
| `crates/core/src/tools/computer_tools_occlusion_tests.rs` | 251 → 251 | 0 / 0 | 2 / 2 |
| `crates/core/src/tools/computer_tools_tests.rs` | 817 → 796 | 0 / 0 | 130 / 109 |
| `crates/core/src/tools/mod.rs` | 32 → 27 | 6 / 1 | 0 / 0 |
| `crates/core/src/tools/registry.rs` | 106 → 112 | 73 / 33 | 2 / 48 |
| `crates/core/src/tools/spec.rs` | 122 → 8 | 104 / 5 | 15 / 0 |
| 合计 | 3651 → 3231 | 321 / 51 | 317 / 167 |

净删减 420 行，其中生产 270 行、测试 150 行。新增测试代码主要是把旧调度器测试迁到生产入口，以及用真实临时 SQLite 验证完整角色目录。

## 调用链与保留决定

| 审计对象 | 证据与决定 |
| --- | --- |
| `registry.rs`、`spec.rs` | `orchestrate/roles.rs::valid_child_role_tool_names` 只读取名称，`is_escalation_tool` 读取权限。删除旧 schema 构造链。`spec::all_canonical_tool_specs` 暂保留既有调用入口，返回静态目录引用；其调用方在本切片边界外，未另造兼容模块。 |
| `guardrails.rs` | `guard/mod.rs` 仍从此处导出风险规则，不能整文件删。只删无调用别名；真实 AskGate 在 `guard/ask_gate.rs`，未修改。 |
| `browser_review.rs` | `app/dispatch.rs` 使用默认页入口，`app/pi/bridge_tools.rs` 使用显式页面入口。前者还推导显式截图请求，两者均保留。SSRF、站点授权、导航后复核、移交与取消逻辑未改。 |
| `computer_control.rs` / `computer_tools.rs` | 前者维护授权、窗口与快照状态；后者执行隐私复核及动作/快照。两者职责不同，保留安全边界，仅收拢截图结果包装和旧 schema。 |
| `backoff.rs`、`ssh_*` | `SshManager` 仍使用退避进行 OpenSSH 重连。连接生命周期、端口转发、远端目录与输出保留；未因旧模型循环消失而删除 SSH 退避。 |
| `routed_task_id.rs` | 工作区终端、后台任务取消和 `pi/fanout.rs` 仍使用路由 ID，全部保留。 |
| `delegate.rs` | `command_registry.rs`、`pi/delegate.rs` 和角色解析仍消费内置角色与预算，全部保留；工作树委派代码未改。 |
| `kernel/ports.rs` | 本切片零修改。trait 方法的实现位于范围外的 `store/store_impl.rs`、`drivers/ego/driver_impl.rs`、`drivers/workspace_git/host.rs` 等；单删声明会造成 E0407。`finish_space` 仍被 pi 桥接调用，`create_worktree` 仍被手动工作区入口调用；PTY、SSH、凭据和工作区端口均保留。 |

需在允许同时迁移调用方与实现方的集成阶段继续审计：`Store::count_stored_outputs_for_conversation`、`Store::grant_conversation_capability`、`BrowserDriver::allocate_space/execute_compound_actions`、`WorkspaceHost::exec_terminal` 等候选。不能把“同名固有方法仍使用”当成“trait 方法有生产消费者”，也不能仅因只有一个实现就删除跨 crate 的依赖边界。本切片未删除这些声明或相应真实能力。

## 验证记录

编译边界回归先红后绿：新增 `guardrails::AskGate` 的 `compile_fail` 文档测试，清理前 `cargo test -p core --doc` 以 “Test compiled successfully, but it is marked compile_fail” 失败；清理后通过。角色回归经过真实 `validate_and_save_custom_role` 和临时 SQLite，验证现行工具可保存，delegate、退役工具和未知工具拒绝且不覆盖已存角色。

| 检查 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | 通过。 |
| `RUSTFLAGS="-D warnings" cargo check --workspace --tests --features net/test-gateway --locked` | 通过。首次因缺少 Tauri 所需 pi bundle 失败；运行现有 `node scripts/pi-sidecar.mjs --prepare-bundle` 校验并准备忽略的构建资源后通过，未改构建配置。 |
| `cargo test -p kernel -p core -p drivers -p app` | 通过，77 组测试结果汇总 603 passed、0 failed、2 ignored。使用 `NOEXP_TEST_MODE=1 NOEXP_SECRET_BACKEND=file`。忽略项为人工桌面窗口验收与需安装 Whisper 模型的测试。日志另有范围外 `kernel/Cargo.toml` 的未使用 tracing 依赖提示。 |
| `node scripts/check.mjs --strict` | 22/22，0 error、0 warning；pi 安装后再次运行仍通过。 |
| `pnpm test`，补充仓库级检查 | 类型检查通过；JS 586 项中 572 passed、13 failed、1 skipped，命令退出 1，后续 Rust 阶段未执行。13 项失败均报告测试 Chromium 清理需要 SIGKILL，涉及 motion-presence、endpoint-ready、fetch-lifetime、shutdown、LAN schedule、streaming-render 测试。未修改边界外代码或放宽断言。 |
| 低并发浏览器复现 | `NOEXP_TEST_CONCURRENCY=1 node scripts/test-ts.mjs tests/chromium-endpoint-ready.test.mjs tests/chromium-shutdown.test.mjs`：7 passed、1 failed；`isolated Chromium shutdown is shared...` 仍因强制关闭失败。该独立浏览器清理用例不运行本次修改的 Rust 工具代码，因此不能将完整 pnpm 门禁记为通过。 |

`pnpm` 还在脚本前自动安装时报告已有 `node_modules` 是符号链接，安装无法创建真实 hoist 目录；脚本继续运行。保留原依赖链接，未改依赖配置或锁文件。

## 黑盒基准结果

执行 `node bench/run.mjs --label=purge-legacy-engine-b`，未使用 quick、only 或跳过构建。全量结果为必过项 52 PASS / 2 FAIL / 1 SKIP，评分项 33 PASS / 8 FAIL / 3 SKIP，额外项 8 PASS / 0 FAIL / 2 SKIP。命令的非 strict 模式退出码为 0，但结果判定为 `NOT FIT FOR DAILY USE`，不能当作基准通过。

- B12 FAIL：恢复可发送状态耗时 1008.1 ms，超过 1000 ms 阈值；`sendableAfterFail=true`、`lateResponseSafe=true`。随后在独立临时目录直接复用原始 `runUiRecovery` 场景和现行 server 单独复测，得到 341.0 ms、PASS。未修改场景或阈值；保留全量运行的 FAIL 记录，不以单独复测覆盖。
- S1 FAIL：实际凭据文件前后均为普通文件且权限 0600，系统钥匙串对应条目计数保持 1 → 1；内部 4 路并发的完整 `pnpm test` 仍失败。该次 JS 为 581 passed、4 failed、1 skipped，失败为两个 motion-presence 和两个 Chromium shutdown 清理用例；仍未进入后续 Rust 阶段。原始日志 `.test-cache/keychain/1796504198679.log`。
- M14b SKIP：缺少专用 ego profile 与 HTTPS 验收环境。
- 8 个 scored FAIL 恰为总计划列出的 `C7/H1/G4/G5/T2/T3/R11/R14d`，未更改、移除或放宽任何基准断言。

原始本地结果：[JSON](../2026-12-05T20-50-00-purge-legacy-engine-b.json)、[基准报告](../latest-purge-legacy-engine-b.md)。这些运行产物保留在被忽略的 results 目录，提交只包含本删除清单报告。本次未另跑基线完整基准，不能宣称“必过项没有新增失败”。

## 不可变契约与边界

下列文件与基线逐字节相同：

| 文件 | SHA-256 |
| --- | --- |
| `crates/app/tests/kernel_contract.rs` | `0fd73b27d5a20c6b61da65a2965bba230eb45cce3532b85dec736404ff327fe6` |
| `crates/app/tests/pi_redteam_e2e.rs` | `c54f0e4b219f83326f765f9c85d6d3bf73c302db6cf6b3f81740f86cf9846b2b` |
| `tests/props/run-contract.test.mjs` | `1fe12fe5b864c132c27ce09ffce5d2eacd6c45922d0282df7616ff12d31ad8b5` |

前两份在指定 Rust 测试中通过，第三份在 JS 套件中通过。`context/**`、`prompt/**`、`src/**`、`formal/**` 无差异。未改 main、sub2api、版本或依赖；未执行 push/tag。README、CHANGELOG 和全计划台账的汇总由集成阶段处理，本切片遵守文件边界。

## 真机验收边界

- 自动化回归执行了真实临时 SQLite、Git 工作树、本机 sshd、PTY、真实 pi 子进程与本机协议连接。工作区路径隔离、OpenSSH、MCP stdio/HTTP、委派和不可变契约的相关回归通过。
- 成功、失败、取消、空状态都有既有自动化行为覆盖，包括桌面窗口授权/拒绝、全局取消、空 SSH 列表与 PTY 空输入；人工双壳验收单列如下。
- 人工桌面与浏览器/局域网双模受影响流程：未测。当前没有指定人工验收窗口，`NOEXP_CUA_DRIVER_BIN`、`NOEXP_ACCEPT_DESKTOP_APP`、`NOEXP_ACCEPT_DESKTOP_WINDOW_ID` 均未设置。浏览器回归另有上述清理失败。
- 真实模型网关：未测。本切片没有用于隔离人工验收的已登录应用配置；未将协议测试对端的结果当成 `ai.noexp.net` 真机通过。
- 真实远端 Linux SSH：未测，`NOEXP_ACCEPT_SSH_HOST` 未设置。本机 sshd 测试只证明本地协议路径。
- 专用真实 ego-browser profile：未测，`NOEXP_EGO_CONTRACT_PROFILE` 未设置。

指定的四项代码门禁通过。完整仓库 pnpm 门禁、黑盒基准与人工发布验收仍有上述缺口。

提交只包含上述 10 个源文件和本报告。工作树原有未跟踪 `third_party/pi/.cache` 符号链接保留，不加入提交；运行期间生成的其他产物不加入提交。
