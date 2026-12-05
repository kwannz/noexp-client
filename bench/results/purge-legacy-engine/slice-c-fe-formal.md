# PURGE-LEGACY-ENGINE-01-C：前端删除与形式化升级报告

日期：2026-12-06（Asia/Shanghai）。分支：`swarm/purge-legacy-fe-formal`。基线：`4ecdfc6f97a62840e666fa87cd88fe105a310725`。

本切片的实现与定向验证已完成，但全量验收没有全绿。指定五项门禁中，typecheck、verify:formal、strict check、build 通过；全量 TS 仍被 Chromium 清理失败阻塞。原生 TLC/Kani、桌面完整流程、真实模型网关与远端 SSH 的验证边界见下文，不把跳过算作通过。

## 1. 范围与调用图核查

依据总计划第 2 节第 4、5 项及用户指定的切片 C。只修改 `src/**`、允许的 `tests/**`、`formal/tla/**`、`scripts/verify-formal.mjs` 和本报告。唯一 Rust 变更是用户允许的形式化轨迹协议引用：`crates/store/tests/formal_trace_export.rs` 中的 `OAuthRefreshAndKeychain` 改为 `OAuthRefreshAndFile`，没有改 Rust 产品逻辑。

用 TypeScript 的导入预处理和模块解析，从 `src/main.tsx` 遍历生产入口：226 个 TS/TSX 模块全部可达，没有据此发现可整文件删除的死组件。静态检查第 10 项（未使用/仅测试使用的公开导出）通过。本次不虚报整文件或公开导出的删除量。

保留仍有生产消费者的手动 `/compact`、压缩运行事件、后台任务、工作流、转录/朗读引擎、设置保存及旧用户偏好读取。`keychainDegraded` 和诊断子系统的历史序列化标识仍是现有 Rust/前端契约，用户可见文本已经表示本地凭据文件，本切片没有越界改协议。绑定 `src/core/bindings.ts` 未改，`bigint` 命中数为 0。

## 2. 实际删除内容

`CompactionSection` 原本整个 fieldset 已禁用，但内部还保留旧自动压缩的编辑回调、预留值切换与夹取、模型添加/删除选择器，以及声称自动压缩会执行的说明。本次删去这些不可用路径，改成只读展示真实保存值；保留“当前版本不可用，使用 /compact”的三语说明和空状态。`SettingsDrawer` 只向该组件传入保存偏好，不再传递模型列表与编辑回调。

三语同时删除 8 个 key，并同步真实翻译输出快照中的 24 条记录：

| key | 删除依据 |
|---|---|
| `bg.pillRunning` | 生产后台任务界面已经使用 `bg.runningGroup`；旧 key 只被历史测试引用 |
| `settings.compactionAddOverride` | 删除禁用区域内的模型添加选择器 |
| `settings.compactionRemoveOverride` | 删除禁用区域内的移除按钮 |
| `settings.compactionNoModels` | 删除不再提供的模型同步/编辑引导 |
| `settings.compactionDesc` | 无生产调用，且描述已下线自动压缩行为 |
| `settings.compactionKeepRecentDesc` | 描述当前不会执行的自动保留行为 |
| `settings.compactionOffHint` | 将保存偏好误述为当前运行行为 |
| `settings.compactionReserveDesc` | 描述当前不存在的自动阈值触发行为 |

`en`、`zh-CN`、`zh-TW` 各 1811 个 key，键集合一致。目录非空翻译、占位符、命名空间与合并检查均通过，没有缺译 key。

以下 LOC 是 `git diff --numstat` 的物理行数，包含注释和空行；没有把镜像模型搬家计算成产品代码删除：

| 范围 | 删除行 | 新增行 | 净变化 |
|---|---:|---:|---:|
| 前端产品代码 `src/**` | 81 | 17 | -64 |
| 测试及翻译快照 `tests/**` | 41 | 80 | +39 |
| Rust 测试协议名称引用 | 1 | 1 | 0 |

产品/测试整文件删除：0。公开导出/trait 删除：0。删除内部旧实现 `ReserveEditor`、`reserveOfKind`、`clampReserve` 及其编辑回调，新增只读 `SavedReserve`。两个旧 OAuth 规约文件是重命名，不计作功能删除。

## 3. 形式化升级

旧 OAuth 模型主体已使用文件状态，但文件名和 README 仍写钥匙串，且文件提交被抽象成单步。将其重命名为 `OAuthRefreshAndFile.tla/.cfg`，同步真实 Rust 轨迹的协议名称，并删除 README 中过时的钥匙串实现说明。

新增存储层 `CredentialFileCommit.tla/.cfg` 及可执行 JS 镜像，展开真实 `SecretStore::update_slot/write_file` 和 `Doc::merge_slot_from(..., false)` 的关键步骤：

1. 另一进程删除后，取得文件锁并重新读取；按 CE-04 合并 generation、timestamp、payload 墓碑及设备标识。
2. 相同版本墓碑优先；拒绝较旧盲写复活；较新时间的历史盲写胜出时重定代，generation 溢出必须失败并使缓存失效。
3. 创建权限 `0600` 的临时文件、写完整文档、同步文件、原子 rename、同步目录，最后确认成功。
4. 对七个提交阶段分别探索进程崩溃；错误/崩溃使缓存失效；重载只接受完整的已提交文件，并区分 rename 前后恢复。

`blind` 只代表当前生产合并逻辑仍能读到的历史文件元数据，没有钥匙串读写、迁移或降级后端状态。凭据内容和设备标识抽象为存在位。此模型仅覆盖一个网关槽及锁前一次竞争删除，没有声称证明文件系统实现、断电恢复、多槽隔离或多网络刷新并发；两个规约之间没有机器验证的 refinement mapping。

所有模型增加“安全检查 + 必达动作 + 非空见证”门禁。BFS 保存见证的最短动作路径；运行时轨迹集合必须执行各协议全部非 stutter 动作，不能靠 Init/空转及文件数量过关。原生 TLC 可用时，先检验安全，再为每个 `Witness*` 运行相反的 `Never*` 不变量；必须同时得到指定不变量反例、退出码 12 和至少一次迁移。语法错误、死锁或 JVM 崩溃不计作覆盖。

| 模型 | 可达状态 | 迁移 | 安全不变量 | 非空见证 | 必达动作 |
|---|---:|---:|---:|---:|---:|
| EventReplayDelivery | 275 | 1531 | 5 | 5 | 9 |
| OAuthRefreshAndFile | 25007 | 72326 | 6 | 7 | 9 |
| LazyCheckpointVsEdits | 160 | 340 | 6 | 4 | 7 |
| CredentialFileCommit | 97601 | 138304 | 13 | 19 | 15 |
| 合计 | 123043 | 212501 | 30 | 35 | 40 |

真实 Rust 验证：10 个有界穷举镜像测试通过；9 份真实运行时轨迹、89 个状态通过逐步校验；3/3 反向篡改被拒绝。存储下层没有伪造逐步 Rust 轨迹，其真实文件权限、原子替换及多进程路径由既有 `formal_trace_export` 集成测试执行。

原生工具边界：本机没有 `cargo-kani`；JBR 25 和另行准备的官方 Adoptium JRE 21 均在 JVM 启动期间于 `CodeHeap::allocate` 发生 SIGBUS。原生 TLC/SANY 未执行，11 个 Kani 包装未编译。`pnpm verify:formal` 通过的是明确标注的 JS 镜像、头部正则检查与真实 Rust 测试，不是原生证明。健康的原生环境应另跑 `node scripts/verify-formal.mjs --require-native`。

## 4. 先失败、后修复的证据

- UI 回归测试先在真实组件的 SSR 输出中发现旧按钮/选择器和失实说明，断言失败；删除死路径后通过。未用源码字符串搜索代替渲染。
- 形式化回归先将实际模型配置复制到临时目录、缩小边界，再执行真实探索器。旧版本错误接受没有关键迁移的配置，出现 `Missing expected rejection`，且没有见证输出。
- 修复后，四个模型分别在边界 0 和仍符合正数假设的边界 1 下拒绝空真成功；正常边界返回非空路径。另从真实模型 successor 链取得提交状态，篡改同步证明、缓存、权限、目录同步和代际，要求不变量失败。最终形式化回归 10/10 通过。
- 组件、翻译目录、后台任务与形式化定向测试合计 22/22 通过。既有真实浏览器 `compaction-availability-real.test.mjs` 在三种语言下通过。收尾加强崩溃恢复/只读见证后，形式化 10 项及整个 `verify:formal` 再次通过。

本地证据：`/tmp/purge-c-ui-red.log`、`/tmp/purge-c-formal-red.log`、`/tmp/purge-c-targeted-final.log`、`/tmp/purge-c-formal-tests-final.log`、`/tmp/purge-c-verify-formal-final.log`。临时日志只作本机辅助证据，关键结果已写入本报告。

## 5. 门禁结果与未解决项

现有 `node_modules` 是进入任务前就存在的符号链接。pnpm 12 自动安装步骤不能将它当成 hoist 目录；独立门禁使用 `pnpm --config.verifyDepsBeforeRun=false <script>` 执行原脚本，没有改仓库配置或断言。真实固定版本 pi 侧车缺失时，用既有安装器校验缓存包并准备忽略的 `third_party/pi/dist`，随后重新运行测试。

| 门禁 | 结果 | 证据/说明 |
|---|---|---|
| `pnpm typecheck` | 通过 | `tsc --noEmit`；`/tmp/purge-c-typecheck.log` |
| `pnpm test:ts` | 未通过 | 最近完整执行 593 项：588 通过、4 失败、1 跳过；见下文 |
| `pnpm verify:formal` | 通过（原生工具未测） | 上述四模型与真实 Rust 轨迹；`/tmp/purge-c-verify-formal-final.log` |
| `node scripts/check.mjs --strict` | 通过 | 22/22，0 错误、0 警告；`/tmp/purge-c-strict-commit.log` |
| `pnpm build` | 通过 | Vite 构建完成；仍有大于 500 kB chunk 提示；`/tmp/purge-c-build-final.log` |

最近的完整 TS 执行来自基准 S1 调用的 `pnpm test`，日志为 `.test-cache/keychain/1796504244588.log`。四项均因清理真实 Chromium 时需要 SIGKILL 而失败：

- `motion-presence-browser.test.mjs`：系统 reduced-motion 变化。
- `chromium-endpoint-ready.test.mjs`：空调试端点不能视为 ready。
- `chromium-fetch-lifetime.test.mjs`：停止后不得派发排队的 Fetch 回调。
- `chromium-shutdown.test.mjs`：关闭浏览器时拒绝未完成 CDP 调用。

将未修改的基线导出到隔离临时目录，原版 `motion-presence-browser.test.mjs` 同样出现 Chromium 强制退出失败（1 通过、3 失败，`/tmp/purge-c-motion-baseline.log`）。这只证明同类清理问题在基线存在，不声称所有失败都已逐项完成基线归因。初次全量 TS 的旧 `bg.pillRunning` 测试引用已经改为验证现用 `bg.runningGroup`；其他委派/SSH 失败在最近完整执行未再出现。收尾新加强的形式化断言另有 10/10 定向结果，不能据此把全量结果改成通过。

额外运行 Rust 全套仍未通过：最后一次在 `backend_regressions::scheduler_timeout_cancels_orphan_run_and_desktop_forwarder_delivers_scheduler_events` 等待网关到达时超时（`/tmp/purge-c-test-rust-final.log`）。更早出现的真实 pipe 子进程清理失败在单项复跑通过。没有修改这些越界 Rust 路径，也没有给它们伪造通过结果。因此 `pnpm test` 未全绿。

执行 `node bench/run.mjs --label=purge-c-fe-formal --skip-build`（使用已经构建的真实产物）：必过项 53 PASS / 1 FAIL / 1 SKIP；scored 项 33 PASS / 8 FAIL / 3 SKIP。结果为 `bench/results/2026-12-05T20-51-04-purge-c-fe-formal.json`。

- 必过失败 S1：真实文件为 `0600`，诊断为文件存储且无降级，钥匙串条目计数 1→1，但内部全量测试退出 1，故仍为 FAIL。
- 必过未测 M14b：缺少隔离 ego-browser 配置及显式公共 HTTPS fixture 参数。
- 八项 scored 失败恰为计划列出的 `C7/H1/G4/G5/T2/T3/R11/R14d`，原断言和 FAIL 状态均未改动。
- 未执行同条件的基线整套基准，不能证明“必过项没有新增失败”。

## 6. 真实应用验收

使用真实 server、构建后的前端及独立临时 SQLite/凭据目录，不写用户真实应用目录或凭据。

| 形态/状态 | 结果 |
|---|---|
| Web，`127.0.0.1:18427` | 亲自打开设置，看到真实保存的 enabled、20000 tokens 和空覆盖；没有旧编辑按钮/选择器；查看不可用提示并关闭设置，退出动画后焦点回到触发按钮 |
| LAN 模式，端口 18428 | 实际 `--lan` 服务显示 LAN 提示，设置值、只读状态、关闭与焦点返回均验证；访问来自本机回环，不等同外部局域网客户端验收 |
| 成功/空状态/取消 | 上述真实 Web/LAN 流程已看过；默认、关闭偏好与自定义 reserve 另经真实组件 SSR 验证 |
| 失败状态 | 看过当前功能不可用状态；没有完成真实网关或存储故障的人工端到端验收 |
| 桌面 | 用隔离目录启动真实 debug desktop 与 Vite；检查窗口时 CUA 超时，日志显示临时 app 的 sandbox extension 被拒绝，未完成桌面交互验收 |
| 真实模型网关 | 隔离验收配置没有已保存凭据，未请求真实网关；没有据此判断用户原有配置是否有凭据 |
| 真实远端 Linux SSH | 缺少 `NOEXP_ACCEPT_SSH_HOST`，未测；自动测试只使用本机 loopback sshd |

Web 截图位于 `/tmp/purge-c-settings-web.png`。验收用浏览器页面、两个 server、Vite 及临时 desktop 进程均已关闭。

## 7. 集成交接与不可变边界

没有修改 `main`、sub2api、三个不可变契约或产品版本，没有执行 push/tag。本切片不修改根目录 README、CHANGELOG、问题台账及映射文件，避免突破用户指定的并行文件边界；集成方应按本报告把 `PURGE-LEGACY-ENGINE-01-C` 的清理、35 条可达性见证和未过验收项录入这些总文档，版本仍为 `0.1.0`。

三个不可变文件 SHA-256 与基线一致：

| 文件 | SHA-256 |
|---|---|
| `crates/app/tests/kernel_contract.rs` | `0fd73b27d5a20c6b61da65a2965bba230eb45cce3532b85dec736404ff327fe6` |
| `crates/app/tests/pi_redteam_e2e.rs` | `c54f0e4b219f83326f765f9c85d6d3bf73c302db6cf6b3f81740f86cf9846b2b` |
| `tests/props/run-contract.test.mjs` | `1fe12fe5b864c132c27ce09ffce5d2eacd6c45922d0282df7616ff12d31ad8b5` |

进入任务时已存在的未跟踪 `third_party/pi/.cache` 符号链接保持原样，不纳入提交。构建产物、临时数据、下载的工具和基准原始日志不纳入此切片提交。
