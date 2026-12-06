# PURGE-LEGACY-ENGINE-01-A 上下文与提示编排清理报告

日期：2026-12-06。分支：`swarm/purge-legacy-core-context`。审计基线：`4ecdfc6f`。

依据用户指定的 `CODEX_PURGE_LEGACY_ENGINE_PLAN.md` 第 2 节第 1、3 项执行。修改限于 `crates/core/src/context/`、`crates/core/src/prompt/`、`crates/app/src/pi/compaction.rs` 和本报告。

## 审计结论与保留项

本切片没有发现可整文件删除的无生产调用模块，删除文件清单为空。候选目录中的功能已由 pi 主路径复用，不能把旧目录名当成死代码证据。全仓检索同时覆盖定义、调用、转导出、`include_str!` 和测试，再沿调用者回溯到实际入口；最后用工作区编译核对接口变更。

| 保留项 | 生产调用链与理由 |
| --- | --- |
| `context/compactor.rs` | `PiRuntime::compact_conversation` → `execute_manual_compaction`；自动压缩经 `PiTurnBridgeContext` → `run_bridge_compaction`。两者调用 `compact_conversation_with_model`，持久化可恢复摘要。 |
| `context/cut_point.rs` | `compact_conversation_with_model` → `prepare_compaction` → `find_cut_point`。仍负责保留最新消息、工具结果和拆分轮次前缀；唯一生产调用的保留预算原来恒为 0。 |
| `context/summary_prompt.rs` | `prepare_compaction`、`summarize_preparation`、`generate_summary` 使用序列化、附件截断、结构化模板、重试提醒、文件清单与边界转义。历史摘要更新和轮次前缀都可达。 |
| `context/history.rs` | 压缩准备调用历史过滤，再通过真实 `Store` 读取分叉祖先。旁支继承的父对话前缀不进入本会话摘要；保留断裂或循环祖先报错。 |
| `context/aux_turn.rs` | `text_gen` 的提示润色、提交信息、分支命名与压缩摘要共用 `aux_request` → `ModelClient::stream_turn`。保留凭据检查、错误分类、超时和取消。 |
| `context/rag.rs` | pi `handle_recall_context` → `recall_mounted_memories` → `rrf_fuse`、`mmr_select`。仍参与挂载宫殿的检索融合与去重。 |
| `context/recall.rs` | `bridge_context` 召回记忆；`runner::distill_single_user_turn` 持久化纯用户记忆；`memory_router` 清洗内容；`side_chat`、`group` 使用不可信内容边界。 |
| `context/stored_output.rs` | `SshManager` 使用 `store_large_output` 截断实际 SSH 输出；`text_gen` 使用 `clip_chars` 控制提交 diff 长度。 |
| `prompt/text_gen.rs` | `AppContext::enhance_prompt`、命令注册表中的提交信息生成和分支命名都有生产调用。保持返回格式和模型路由。 |
| `prompt/skill_and_role.rs` | `scheduler::prepare_schedule_run` 调用 `compose_skill_and_role_prompt`，组装技能、角色与检查清单。 |
| `prompt/templates/roles/*_v2.md` 全部 8 份 | `core/tools/delegate.rs` 的角色定义通过 `include_str!` 引用，再供 pi 委派使用。无死模板，不删除。 |
| `app/pi/compaction.rs` 的错误后重建分支 | RPC 错误后仍执行摘要保存和 SQLite → pi JSONL 重建。它在现有手动压缩路径上可达，不是第二套模型执行循环；本次保留其行为、桥接错误优先返回和失败租约销毁规则。 |

`dispatch` 的历史模型参数、`scheduler` 传入的额外检查清单参数，以及 `core/src/lib.rs` 的根转导出不在本切片写入范围，未跨边界调整。旧用户数据、SQLite schema 和历史消息读兼容也未改动。全局 README、CHANGELOG 和台账由总计划整合阶段同步，本切片以本报告登记问题编号和结果。

## 删除与精简清单

1. 删除 `FileTools` 类型、`pi_file_tools` 包装函数及其参数传递。文件清单直接使用已有 `kernel::PiBuiltinTool`，取消为旧注册表切换工具名的接口。测试同步使用真实 pi 工具名。
2. 删除 `prepare_compaction`、`find_cut_point` 中没有生产变量来源的 `keep_recent_tokens` 参数，以及恒为 `entries.len()` 的 `end` 参数。移除累计预算分支，保持原生产调用在预算 0 下的选择行为。
3. 删除 `RunHistory` 单字段结构及其转导出，直接返回当前会话的消息切片。祖先查找与错误处理保留。
4. 删除摘要生成中 `Cancelled → None → Cancelled` 的转换链。`generate_summary` 和 `summarize_preparation` 直接传播 `AppError::Cancelled`，不再用可空成功值表示取消。
5. 删除 `aux_turn` 的可变超时和取消参数。三个生产调用者原来都传 20 秒和无取消信号，现统一封装；压缩仍通过 `aux_request` 接收真实取消信号。
6. 移除 10 个无消费者的转导出项，其中包括上述两个已删除类型的转导出。收窄 3 个模块及 14 个局部常量、类型或辅助函数的可见性。没有删除 trait。
7. 删除仅覆盖旧预算输入的两个测试：`keeps_the_newest_tokens_and_cuts_at_a_user_message`、`under_the_budget_everything_is_kept`。其余裁剪测试改为真实生产调用方式；文件清单合并测试不再自造 `workspace_*` 工具映射。
8. 删除辅助调用注释中关于旧运行层、会话标题也经此函数的过时描述。

行数口径为物理行，含注释和空行；Rust 文件首次 `#[cfg(test)]` 之前计生产行，之后计测试行。净减少按基线与工作区文件直接相减，删除与新增分别按逐行差异统计，报告本身不计入代码行数。

| 文件 | 基线行数 | 修改后行数 | 生产净减少 | 测试净减少 |
| --- | ---: | ---: | ---: | ---: |
| `crates/app/src/pi/compaction.rs` | 362 | 352 | 10 | 0 |
| `crates/core/src/context/aux_turn.rs` | 93 | 86 | 7 | 0 |
| `crates/core/src/context/compactor.rs` | 330 | 308 | 22 | 0 |
| `crates/core/src/context/cut_point.rs` | 196 | 152 | 16 | 28 |
| `crates/core/src/context/history.rs` | 64 | 56 | 8 | 0 |
| `crates/core/src/context/mod.rs` | 24 | 21 | 3 | 0 |
| `crates/core/src/context/recall.rs` | 359 | 359 | 0 | 0 |
| `crates/core/src/context/summary_prompt.rs` | 591 | 576 | 7 | 8 |
| `crates/core/src/prompt/mod.rs` | 11 | 8 | 3 | 0 |
| `crates/core/src/prompt/text_gen.rs` | 403 | 391 | 12 | 0 |
| 合计 | 2433 | 2309 | 88 | 36 |

生产删除 204 行、新增 116 行；测试删除 52 行、新增 16 行；总计净减少 124 行。整文件删除 0 个，删除旧包装类型 2 个、旧包装函数 1 个，删除 trait 0 个。

## 验证记录

先更新文件清单合并测试以调用无旧注册表参数的入口，运行该测试得到 `E0061`，旧接口仍要求 `&FileTools`。这是接口重构的编译失败记录，不把它宣称为修复前的产品行为故障。完成接口精简后，`cargo test -p core --lib context::` 的 13 项真实函数测试全部通过。

| 检查 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | 通过。 |
| `RUSTFLAGS="-D warnings" cargo check --workspace --tests --features net/test-gateway --locked` | 通过。首次因缺少桌面打包资源失败；用现有缓存归档执行仓库 `pi-sidecar.mjs --offline --archive …` 和 `--prepare-bundle` 后通过，未修改源码或清单。 |
| `cargo test -p core -p app` | 通过，359 项通过、0 失败、0 忽略。环境显式设置 `NOEXP_TEST_MODE=1 NOEXP_SECRET_BACKEND=file RUST_TEST_THREADS=2`。 |
| `node scripts/check.mjs --strict` | 22/22，通过，0 错误、0 警告。侧车资源生成后再次通过。 |
| `pnpm typecheck` | 通过。 |
| 独立执行 `pnpm test` 的过程记录 | 使用 `NOEXP_TEST_CONCURRENCY=2 RUST_TEST_THREADS=2 pnpm --config.verifyDepsBeforeRun=false test`，前端 584 通过、1 失败、1 跳过，因失败未继续 Rust 阶段。唯一失败为 `CREAO-10` 局域网表单用例结束时 Chromium 需强制退出，功能断言未报错。该文件单独复跑 1/1 通过，完整套件的最终结果见 S1。 |
| 单独执行 `pnpm test:rust` 的过程记录 | official 运行测试累计 862 通过、0 失败、3 忽略；随后 app 文档测试报 `E0463: can't find crate for store`，未进入 gray 阶段。当时基准 S1 内置的 `pnpm test` 也在使用同一构建目录，并发构建可能影响产物。停止额外构建后，S1 的完整 official + gray 套件通过，包含 app 文档测试，未重现该错误。 |
| S1 内置的完整 `pnpm test` 最终结果 | 通过，退出码 0。TS 584 通过、0 失败、2 跳过；Rust official + gray 汇总 1062 通过、0 失败、4 忽略。原始日志 `.test-cache/keychain/1796504793404.log`。 |
| `node bench/run.mjs --skip-build --strict --label=purge-a --concurrency=2` | 必过项 54 PASS、0 FAIL、1 SKIP，严格模式因 M14b 未观测而退出 1。评分项 33 PASS、8 FAIL、3 SKIP；8 个 FAIL 恰为总计划列出的 C7/H1/G4/G5/T2/T3/R11/R14d，未改动断言。 |
| `git diff --check` | 通过。 |

首次高并发验证中，调度测试在 1.8 秒超时前尚未抵达网关，单独复跑及后续 `core/app` 全套均已通过。前端套件首次为 582 通过、3 失败、1 跳过；失败分别为两个 Chromium 退出清理用例和工作区提及焦点用例，这三项在第二次完整运行均通过。第二次完整运行发生上述局域网表单的退出清理失败，单项复跑通过；这些现象符合时序波动，但本切片没有证明所有波动的根因，不修改范围外测试或放宽断言。

基准覆盖全部场景，`quick=false`，未缩短等待上限。默认 server 产物曾被其他测试构建替换为不含 `test-gateway` 的版本，首次启动因此失败；随后通过 `NOEXP_SERVER_BIN` 固定使用四状态探针已经验证的独立快照。该二进制 SHA-256 为 `a316e5357e32d04ca4d1ed28e1f39996e252d55e709d081e2b29a21567d3cf11`，基准记录的 `sourcesNewerThanBinary=[]`。前端使用同一工作树完整测试预构建的 `dist/`。报告为 `bench/results/latest-purge-a.md`，原始数据为 `bench/results/2026-12-05T20-54-49-purge-a.json`。

M14b 的缺项来自运行前环境检查：缺少 `NOEXP_EGO_CONTRACT_PROFILE`、`EGO_BROWSER_BIN`，HTTPS 测试页还需要 `NOEXP_EGO_CONTRACT_PUBLIC_ORIGIN` 和 `NOEXP_EGO_CONTRACT_PORT`。这些变量均未设置，检查在调用产品浏览器之前即记录 SKIP，相关基准源码与基线一致。本切片没有新增必过项 FAIL，也没有把 M14b 写成通过；严格基准仍属未完整观测。S1 已实际确认凭据文件为 `0600`、完整测试退出 0、只读观察的系统条目数前后均为 1。

S1 的两个 TS 跳过项分别缺少网关工作树与模型广场快照，以及在外部指定 server 快照时不再执行的二进制构建稳定性测试；后者在前两轮完整 TS 运行中均已通过。四个 Rust 忽略项为人工桌面窗口验收、缺少本地 Whisper 模型，以及 official/gray 各一次未配置临时 Qdrant 容器的检索测试。没有新增忽略标记。

运行时探针使用本工作树编译的真实 server、pi 侧车、临时 SQLite、真实 HTTP/SSE，以及仓库现有套接字协议网关。四种状态实际调用 `compact_conversation`，同时核对 HTTP 返回、`CompactionEnd` 事件和数据库分段数量。

| 状态 | HTTP | 结束事件 | 错误码 | 保存分段数 |
| --- | ---: | --- | --- | ---: |
| 成功 | 200 | `compacted` | 无 | 1 |
| 网关明确拒绝 | 400 | `failed` | `NET-032` | 0 |
| 摘要请求已抵达网关后取消 | 409 | `cancelled` | `RUN-499` | 0 |
| 空会话 | 400 | `nothing_to_compact` | `CTX-026` | 0 |

探针脚本、结果及服务日志保留于 `/tmp/noexp-purge-a.yQ3q6B/`。探针结束已停止自己启动的服务，并删除 `/tmp/noexp-purge-compaction-k0YeXP/` 下的临时应用数据。协议测试网关只用于自动化测试，不替代真实网关人工验收。

人工验收状态：桌面与浏览器/局域网双模的真实网关流程未测。只读检查标准桌面配置的 `.noexp_secret`，有效凭据槽为 0，未输出凭据内容。远端 Linux SSH 未测，`NOEXP_ACCEPT_SSH_HOST` 未设置。自动化中的真实本地进程、数据库和 Git 测试使用临时目录，未冒充这些缺失的真机验收。

## 文件边界与提交

三个不可变契约文件逐字节 SHA-256 与基线一致：

| 文件 | SHA-256 |
| --- | --- |
| `crates/app/tests/kernel_contract.rs` | `0fd73b27d5a20c6b61da65a2965bba230eb45cce3532b85dec736404ff327fe6` |
| `crates/app/tests/pi_redteam_e2e.rs` | `c54f0e4b219f83326f765f9c85d6d3bf73c302db6cf6b3f81740f86cf9846b2b` |
| `tests/props/run-contract.test.mjs` | `1fe12fe5b864c132c27ce09ffce5d2eacd6c45922d0282df7616ff12d31ad8b5` |

未修改 `crates/core/src/tools/`、`crates/kernel/src/ports.rs`、`src/`、`formal/`、main 或 sub2api，未执行 push 或 tag。工作区原有未跟踪项 `third_party/pi/.cache` 为缓存符号链接，保留且不纳入提交。忽略的编译、打包和基准产物不纳入提交；本报告按用户指定路径强制纳入。提交仅包含本切片的 10 个 Rust 文件和本报告。
