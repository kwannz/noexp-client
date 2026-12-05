# CROSS-PLATFORM-PACKAGE-01：三端封装与验收报告

日期：2026-12-05（Asia/Shanghai）。版本保持 **0.1.0**。

**结论：已交付可复跑封装入口、macOS ARM64 原生成品、五个目标的真实 CLI 构建及三端 CI 矩阵；尚未达到三端完整发布验收。** Windows/Linux 与 macOS x64 的成品封装被缺失的编译期 pi 哈希固定值阻断；原生 Windows/Linux GUI、完整模型会话和远端 SSH 验收没有冒充通过。全量测试还存在下文列明的失败。

## 工作树、提交与范围

- 客户端：`/Users/leon/Desktop/noexp-client-src-2026-12-03/.worktrees/codex-cross-pkg`，分支 `swarm/cross-platform-pkg`，基于 `c291f9b071afe800fc18b61172a3208be8b032e2`。本报告与客户端改动在同一提交中，提交号见最终交付消息或 `git log -1`。
- 下游 CI：`/Volumes/ROG ESD-S1C Media/sub2api/.worktrees/noexp-release-ci`，分支 `swarm/noexp-release-ci`，基于 `6c3ec583619b7c4f72a3d2cc0d0d5c0ebb406706`；提交 **`859deafff114015d41dced9567612da8133f9153`**。
- 下游仅修改 `.github/workflows/noexp-client-ci.yml`、`noexp-client-release.yml`。没有同步下游客户端副本，没有改动 Worker A/B 的专属文件、三个不可变契约或两个主工作树。未执行 push/tag，未追踪二进制或 `dist-release/`。
- 统一合入时，先把客户端提交合入权威仓库，再由负责同步的会话更新下游 `clients/noexp`，最后采用本次 CI 提交；工作流依赖本次新增脚本。
- 证据目录：`/Users/leon/Desktop/noexp-client-src-2026-12-03/.worktrees/codex-cross-pkg/.test-cache/cross-platform`。构建缓存、测试目录和成品均未入库。macOS 成品来自基础提交加本次未提交改动，`bundle-manifest.json` 已明确记载 `sourceDirty: true`，不能当作基础提交的纯净构建。

## 封装矩阵

| 目标 | 真实构建与文件头 | 桌面/安装包 | 运行验收 |
|---|---|---|---|
| macOS ARM64 | `aarch64-apple-darwin`；CLI/server/desktop 均为 Mach-O ARM64 | 已生成真实 .app + UDZO .dmg；目录清单与安全扫描通过 | 本机启动成品 .app、CLI、浏览器/LAN 服务；均正常退出 |
| macOS x64 | `x86_64-apple-darwin`；release CLI/server 为 Mach-O x86_64 | 封装因 pi 缺少 binarySha256 拒绝 | 尝试运行 CLI 返回 Bad CPU type；本机未提供可用 Rosetta，未声称运行成功 |
| Windows x64 | cargo-zigbuild 实际链接 `x86_64-pc-windows-gnu` release CLI/server；PE32+ x86-64 | desktop 的 GNU debug 构建实际链接成功；.msi/NSIS 和便携发布目录尚未产出 | Windows 原生 GUI、ConPTY、Job Object、DACL 运行验证待 Windows Runner |
| Linux x64 | cargo-zigbuild 实际链接 `x86_64-unknown-linux-gnu` release CLI/server；ELF64 x86-64 动态链接 | 桌面交叉编译尝试受 GTK/WebKit target sysroot、pkg-config 配置缺失阻断；发布目录尚未产出 | 本机未运行 x64 Linux GUI |
| Linux ARM64 | cargo-zigbuild 实际链接 `aarch64-unknown-linux-musl` release CLI/server；ELF64 AArch64 静态链接 | 发布目录尚未产出；原生 CI 使用 GNU target 构建桌面 | 在隔离 Linux ARM64 VM/Ubuntu 容器实际运行 CLI、70 项 drivers 测试及 bwrap/UDS；GUI 未测 |

macOS .app 的 `codesign --verify --deep --strict` 通过，签名为 **ad-hoc**，没有 Developer ID、公证或 App Store 发布验证。`otool -L` 只列出系统库/Framework；`hdiutil verify` 通过，imageinfo 确认为 UDZO 只读磁盘映像。不能把这些检查写成已公证发布。

## 实现与可复跑入口

新增 `scripts/package-client.mjs`：按目标执行生产前端、release CLI/server、原生 Tauri 安装包构建；调用现有 pi 下载/校验入口；验证 Mach-O/PE/ELF；在临时目录装配并在全部检查通过后替换目标目录。macOS 使用 Tauri 生成 .app，再通过 hdiutil 生成 .dmg；此前 Tauri 的 Finder/AppleScript DMG 步骤等待授权，已改为无需 Finder 自动化的真实磁盘映像构建。

`package:mac` 构建本机 macOS 的 ARM64/x64；`package:win` 选择 Windows x64；`package:linux` 选择 Linux x64；`package:all` 构建当前宿主可原生封装的目标。非宿主目标只构建 CLI/server staging，明确标注桌面尚未构建。Linux ARM64 使用显式 target。

`pi-sidecar.mjs --prepare-bundle` 装配经验证的完整上游包。Tauri 基础配置携带 pi 包、manifest、LICENSE 和整个第一方扩展目录，gray 配置继承这些资源。直接调用 Cargo/Tauri 前需要先准备资源；统一打包入口自动完成这一步。

`SHA256SUMS.txt` 覆盖文件及 manifest，manifest 另记录符号链接、平台、源提交、版本、pi 校验值和扫描结果。审计检查敏感文件名、完整私钥、常见凭据格式及构建环境中的已知密钥值；递归解包 tar/压缩流、ZIP、CPIO、安装包、DMG，拒绝越界链接和无法检查的归档。ZIP/CPIO 使用 7-Zip，避免依赖 macOS BSD tar 的额外格式支持。它是有明确检测规则的泄漏门禁，不能证明任意未知字符串都不是秘密。

`crates/desktop` 只保留产品真正使用的 rlib，修复 Windows GNU DLL 导出数超限：原始链接错误为 214022 个导出，PE 上限 65535。修复非 macOS 条件导入/unused_mut。Windows 凭据文件通过 Win32 创建受保护的 owner-only DACL，拒绝重解析点、目录和硬链接；相关真实文件测试已编译，仍须在 Windows 上执行。

Linux 新测试在真实 bubblewrap 中执行 Python，实际尝试读取临时密钥/SSH 文件、写入 Plan 工作区，并经真实 Unix socket 交换 ping/pong。另修复既有进程回归测试中 dash 对后台命令 stdin 的重定向差异，使用 fd 3 保留输入管道，产品进程实现未被替换。

可复跑命令（在客户端工作树执行）：

```sh
export PATH=/Users/leon/.cargo/bin:$PATH
node scripts/package-client.mjs --target macos-arm64
node scripts/package-client.mjs --verify dist-release/macos-arm64
node scripts/package-client.mjs --target windows-x64
node scripts/package-client.mjs --target linux-x64
node scripts/package-client.mjs --target linux-arm64
node scripts/package-client.mjs --target macos-x64
node --test tests/package-client.test.mjs
cargo fmt --all -- --check
node scripts/gen-bindings.mjs --check
pnpm typecheck
node scripts/check.mjs --strict
RUSTFLAGS='-D warnings' cargo check --workspace --locked
cargo test --workspace --locked
pnpm test
node bench/run.mjs --strict
```

macOS 归档审计需要 `7zz`；Linux 用 `7z`，Windows 用 7-Zip。非 macOS ARM64 打包命令在当前 manifest 下会明确失败，修复下一节列出的前置条件后才能重跑成功。

## 已验证成品及 SHA-256

下表的 `target/` 文件是编译产物，**不是已通过发布验收的便携包**。完整 macOS 目录清单位于 [SHA256SUMS.txt](/Users/leon/Desktop/noexp-client-src-2026-12-03/.worktrees/codex-cross-pkg/dist-release/macos-arm64/SHA256SUMS.txt) 和 [bundle-manifest.json](/Users/leon/Desktop/noexp-client-src-2026-12-03/.worktrees/codex-cross-pkg/dist-release/macos-arm64/bundle-manifest.json)。.app 为目录，其每个普通文件已纳入清单；表中给出主可执行文件哈希。

| 文件 | 字节数 | SHA-256 |
|---|---:|---|
| [dist-release/macos-arm64/noexp](/Users/leon/Desktop/noexp-client-src-2026-12-03/.worktrees/codex-cross-pkg/dist-release/macos-arm64/noexp) | 29035600 | `2cb560de74fa6669199eacc96ce95e6b7b767a64b8db540295f9720f4c81fba8` |
| [dist-release/macos-arm64/server](/Users/leon/Desktop/noexp-client-src-2026-12-03/.worktrees/codex-cross-pkg/dist-release/macos-arm64/server) | 28398832 | `6de693c240371d98dbaf233b1f0237ed32d21fbf8e273f6b8a98066b8908d332` |
| [dist-release/macos-arm64/bundle/macos/noexp.app/Contents/MacOS/desktop](/Users/leon/Desktop/noexp-client-src-2026-12-03/.worktrees/codex-cross-pkg/dist-release/macos-arm64/bundle/macos/noexp.app/Contents/MacOS/desktop) | 38942832 | `1b5090a8d38e07d00fa69c509ccdcadb1ef116cf25efb7be642a39279d6e67b8` |
| [dist-release/macos-arm64/bundle/dmg/noexp_0.1.0_aarch64.dmg](/Users/leon/Desktop/noexp-client-src-2026-12-03/.worktrees/codex-cross-pkg/dist-release/macos-arm64/bundle/dmg/noexp_0.1.0_aarch64.dmg) | 68691214 | `11295a22ba4c65eda9ac5d4b006b4acf32c8eb6216548a0cdf9706851f08b74d` |
| [target/x86_64-apple-darwin/release/noexp](/Users/leon/Desktop/noexp-client-src-2026-12-03/.worktrees/codex-cross-pkg/target/x86_64-apple-darwin/release/noexp) | 30240408 | `a021d0c06c29df3c98a8819081dca7d98682f91732ee3c79b5135adab186d1a9` |
| [target/x86_64-apple-darwin/release/server](/Users/leon/Desktop/noexp-client-src-2026-12-03/.worktrees/codex-cross-pkg/target/x86_64-apple-darwin/release/server) | 29553168 | `436ec0e583da8fa3ae4a7f957cad36a0247df6764aba8c187e48694c5ff8e70a` |
| [target/x86_64-pc-windows-gnu/release/noexp.exe](/Users/leon/Desktop/noexp-client-src-2026-12-03/.worktrees/codex-cross-pkg/target/x86_64-pc-windows-gnu/release/noexp.exe) | 32894464 | `157cf97a8ddb5a4b639fedf80034b0b94cc430e2bd7a967e1c4735f52e534678` |
| [target/x86_64-pc-windows-gnu/release/server.exe](/Users/leon/Desktop/noexp-client-src-2026-12-03/.worktrees/codex-cross-pkg/target/x86_64-pc-windows-gnu/release/server.exe) | 29289472 | `4bd0b54140aaab4a6c46a5bb43602f35c778831db9f03d4c8a3b3a46a1e30efb` |
| [target/x86_64-unknown-linux-gnu/release/noexp](/Users/leon/Desktop/noexp-client-src-2026-12-03/.worktrees/codex-cross-pkg/target/x86_64-unknown-linux-gnu/release/noexp) | 25413480 | `00a22c0a2d14828dae4ace6ab9d6fb05a1c9a097ff85ec023bdf6be0af090b18` |
| [target/x86_64-unknown-linux-gnu/release/server](/Users/leon/Desktop/noexp-client-src-2026-12-03/.worktrees/codex-cross-pkg/target/x86_64-unknown-linux-gnu/release/server) | 24505696 | `7d4cc8ce512a19117836a5dd9bc58a9acd64b66f80801b29f129395621b1813f` |
| [target/aarch64-unknown-linux-musl/release/noexp](/Users/leon/Desktop/noexp-client-src-2026-12-03/.worktrees/codex-cross-pkg/target/aarch64-unknown-linux-musl/release/noexp) | 22123600 | `e1ddc8464ad10bb861ed13a5106d2ab85f223b871222cdb36848b694b8e2d33b` |
| [target/aarch64-unknown-linux-musl/release/server](/Users/leon/Desktop/noexp-client-src-2026-12-03/.worktrees/codex-cross-pkg/target/aarch64-unknown-linux-musl/release/server) | 21356672 | `b503312204fc429f04bf8001942e77dc34369d3bebc5c09fb82271b1f7497f56` |
| [target/x86_64-pc-windows-gnu/debug/desktop.exe](/Users/leon/Desktop/noexp-client-src-2026-12-03/.worktrees/codex-cross-pkg/target/x86_64-pc-windows-gnu/debug/desktop.exe) | 96171520 | `b10fc24e421c9d00fdeedd935bcf47c545aa512467e25fdbbcde2f273faf2e44` |

最终 macOS 递归审计为 **909 个文件、0 项发现**；每次解包也核验 pi 与扩展内容。所有五个平台的 pi 归档均经原始 manifest SHA-256 校验，以下二进制值从这些已校验归档提取计算，未伪造固定值：

| pi 平台 | 归档 SHA-256 | 二进制 SHA-256 |
|---|---|---|
| darwin-arm64 | `ff95a9ae160a55bb0417b35031a86c3fa52b39216999fba540b53568f2efc6eb` | `39160fbe09f95af841ff8d5b99b8d51f0249deeb55013eca6568b8c2a438e02e` |
| darwin-x64 | `427d03ed20d14ddeddbe610f56cc7a493f5880f5800e0ecae174284a0a9c4691` | `16d11d4ce1c2c2b66e610ebb6871b4ca65171431b8068da72907622da9602a5e` |
| windows-x64 | `e98bb945fb7f6917a4bea1956759ce9faf07cf6bdd8c42bfef521eccf2276a17` | `f7b0c9ed605d2f38b80c7282f63c8828e43c7c21fb5451050a3ff37288b7aae0` |
| linux-x64 | `42f7ed67e83f727fe51dd2746d50dc45c7d1784159a9518296a282402ac68f4a` | `6c00bc2a92f8a5ffdd6f29e4ee2b311d7e932f71e9c9056da5d5781346480fc9` |
| linux-arm64 | `cd209cfc90fb94fb4b00ccd785a8d64a4a154f924e52f88febeb6cf36d5c9a24` | `e9e8545942874560e2f8807bc972fc6228ceaf577e38d1d79d35871346060548` |

## macOS 与 Linux 真机/真实 OS 实测

- macOS：直接运行成品 `noexp.app/Contents/MacOS/desktop`，使用本工作树下独立 data_dir。观察到 `tauri://localhost/` 的生产首页、设置页与无账户空状态；无密钥时发送不可用。把更新地址改为 HTTP 后看到 HTTPS 校验错误，随后取消并放弃修改。Command-Q 正常结束，exit 0。
- 成品 CLI：隔离数据库下 `status` exit 0，`diagnose` exit 0，报告 pi v1.7.0 verified / sandbox=ready；未配置网关明确为 NET-021。无效参数 exit 2，空 RPC EOF exit 0。没有把缺少密钥的诊断写成模型调用成功。
- 本地凭据：桌面、CLI、浏览器服务的独立目录中，`.noexp_secret` 均实测 0600；系统钥匙串只读计数在桌面/CLI 检查前后均为 139，未调用读出密码的选项。基准另测 ai.noexp.workspace 条目 1 → 1。
- Web/LAN：启动成品 server 的 `--lan` 模式，真实监听 `*:61381`。在独立 ego-browser 任务空间打开回环地址及本机局域网 IP，生产前端可加载、设置可保存；取消全局指令修改后重新打开内容仍为空。真实停止后端后，新对话操作显示“本次操作未能完成”。服务端 exit 0、未强杀，停止约 3.7ms；浏览器任务空间已关闭。只验证本机访问本机 LAN IP，未使用第二台物理设备。
- server smoke 实际验证 HTTP 会话、未认证边界、SQLite、命令分派与编译时官方网关地址；此结果不等于已向真实网关发起模型请求。
- Linux：新建独立 Colima/VZ profile `noexp-cross-pkg`，未切换用户默认 context、未挂载宿主目录。Ubuntu 22.04 ARM64 容器使用真实 bubblewrap、Python、Git、Node、tini。最新静态 CLI 实际运行 status，exit 0，凭据权限 600；drivers 70/70、既有 Linux bwrap 属性/大仓库测试 1/1、打包 Node 测试 8/8。运行结束后仅清理本次容器与测试 VM，不触碰其他 profile。
- 发布版模型驱动的完整终端/Git 会话：未测；现有应用保存的凭据槽为空。真实进程/Git 路径由 drivers 测试执行，不能代替缺少网关凭据的人工会话验收。远端 Linux SSH：未测，`NOEXP_ACCEPT_SSH_HOST` 未设置。

## 门禁结果与失败证据

| 检查 | 结果 | 证据文件（相对证据目录） |
|---|---|---|
| cargo fmt --all -- --check | 通过 | fmt-final.log |
| gen-bindings --check | 通过，生成绑定一致 | bindings-final.log |
| pnpm typecheck | 通过 | typecheck-final.log |
| check --strict | 22/22，0 errors、0 warnings | check-final.log |
| RUSTFLAGS=-D warnings cargo check --workspace --locked | 通过（宿主全 workspace） | warnings-final.log |
| 打包单测 | macOS 8/8，真实 Linux 8/8 | package-final.log、linux-package-final.log |
| 关键 crate lib 测试 | desktop 8、drivers 69、server 1、store 57，共 135 通过；最终 fd3 用例另通过 | affected-tests.log、macos-process-test-final.log |
| Linux drivers/bwrap | 70/70，加既有 bwrap 属性测试 1/1 | linux-drivers-final.log、linux-bwrap-properties.log |
| Windows store lib/tests 编译检查 | 通过；不代表 Windows 原生测试已运行 | windows-store-test-check.log |
| Windows 全 tests 编译 | 失败：外部 integration test 无条件使用 std::os::unix | windows-tests-check.log |
| cargo test --workspace --locked | 失败于 app/hotpath_speed_props 的 Git rollback property test；该文件未修改 | workspace-tests.log |
| pnpm test（最终一次） | 565 项 Node 测试：564 通过、1 失败，Rust 后续阶段未进入；唯一失败为 README 命令清单缺少本次 package:* 命令 | pnpm-test-final.log |
| 严格基准 | 当前与基础提交均 53 必过项通过、1 失败、1 未测；评分项均 32 通过、9 失败、3 未测 | benchmark.log、benchmark-baseline-final.log、benchmark-comparison.json |
| 工作流 YAML/表达式/内嵌 shell | actionlint 1.7.12（含 shellcheck）通过 | actionlint-final.log |
| 成品安全/签名/DMG | 清单一致；909 文件、0 发现；ad-hoc 签名和 DMG verify 通过 | macos-final-verify.log、codesign-final.log、codesign-details.log、dmg-verify.log |

基准对照来自 `git archive c291f9b0` 的独立目录，依赖链接复用已安装 node_modules；基线 pnpm 提示该链接不是可重新安装的真实目录，但测试实际执行，最终失败含 Chromium 清理失败。比较所得是“没有新增失败编号”，不是全绿，也不是证明所有失败原因相同：当前 S1 调用的测试包含本次 README 未同步导致的新增文档失败，必须修复。最初全量 Node 运行还出现动画/Chromium/流式刷新等失败；最终上述重跑仅剩文档失败，未修改这些非归属文件来掩盖波动。

先失败再修复的证据：`package-red.log`（入口不存在）；`package-utf16-red.log`（UTF-16 凭据漏检）；`linux-package-red.log`（GNU tar 无法检查 ZIP，7/8）；`windows-desktop-final.log`（PE 导出超限）；`linux-drivers-runtime.log`（dash stdin 回归测试失败）。修复后的对应结果分别见上述通过项。Windows DACL 新测试只有编译证据，没有本机原生红/绿执行证据。

## 尚待授权范围与原生 Runner 的具体事项

本任务明确要求“严格零冲突文件所有权”。以下文件不在已授权清单中；已发出范围确认，报告生成时尚未收到答复，因此没有修改它们。这里给出可审阅的最小后续内容，不能把未答复当成授权。

1. **third_party/pi/manifest.json**：为 darwin-x64、windows-x64、linux-x64、linux-arm64 各补入上表的 `binarySha256`。运行时校验使用 Rust 编译期嵌入的 manifest；仅改 staging 中的 JSON 不会修复它。四个目标目前都由打包脚本明确拒绝，日志为 `*-stage.log`，没有伪造成品目录。补齐后须重新编译全部对应目标。
2. **crates/app/src/pi/config.rs 及其测试**：Linux 安装资源在 `/usr/lib/noexp` / AppImage 资源目录，当前定位只覆盖 executable 同目录、macOS Contents/Resources 和源码目录。必须统一增加 Linux 已安装资源定位并真实测试，避免 CI 在源码目录中碰巧找到扩展而掩盖安装后失败。
3. **README.md / docs/CHANGELOG.md**：同步四个新增 package:* 命令、7-Zip/交叉编译依赖、产物目录和未测边界，保持 0.1.0。README 当前因此导致 A-10 失败；本报告不能替代仓库硬性要求的两处记录。可加入：`package:mac`（macOS 双架构）、`package:win`（Windows x64）、`package:linux`（Linux x64）、`package:all`（当前宿主支持目标），并指向统一脚本和本报告。CHANGELOG 应记录封装入口、资源校验、Windows 文件 ACL、Linux bwrap/UDS 验证及原生验收边界。
4. **crates/drivers/tests/card4_r8_element_picker.rs**：该外部测试文件在 Windows 无条件引用 Unix fs API，需要最小 `cfg(unix)` 保护；不在允许修改的 `drivers/src/**` 中。完整 Windows suite 尚不能通过。
5. **Windows pi 沙箱**：当前生产实现对 Windows 返回“unsupported”，仍按 ADR-018 拒绝派生；没有用 Job Object 冒充文件系统沙箱。CI 的 diagnose 要求 sandbox=ready，因此会拒绝此平台发布，不能写成 Windows 已可正常执行模型工具。需要实际 Windows 文件访问隔离实现与原生验证。
6. **Linux GUI / Windows 原生安装与卸载**：待对应 OS Runner 真正构建 .deb/.AppImage/.rpm、.msi/NSIS，并执行原生运行验收。本机仅验证了交叉编译/静态工作流；未远程触发 CI。
7. **更新源兼容**：既有 `clients/update-manifest.mjs` 契约只接受 universal macOS updater 归档，本次矩阵是两套 thin 包；这些客户端更新文件不属于本任务写入范围。设置 NOEXP_UPDATE_BASE_URL 时，工作流会明确阻断生成不兼容 latest.json；不声称自动更新发布可用。工作流仅上传构建 artifact，没有发布权限。

## 建议统一补入 fix-ledger 的条目

| 编号 | 问题/范围 | 交付与回归证据 | 状态 |
|---|---|---|---|
| CROSS-PLATFORM-PACKAGE-01 | 三端封装无统一入口、Tauri 缺少侧车资源、Windows DLL 导出超限/凭据 ACL、Linux 归档和 stdin 测试差异 | package-client 单测、实际五目标构建、macOS .app/.dmg 真机记录、Linux bwrap/UDS 实跑、三端 CI 静态校验 | 部分交付，待 manifest/app/docs/外部 Windows 测试授权及原生 Runner 验收；不标记完成 |

本报告按用户要求代存台账条目，未编辑 `docs/fix-ledger*`。两个提交只包含源码、配置、测试和报告；最终 status 与清理记录见证据目录和最终交付消息。

实现核对参考：[GitHub 托管 Runner 标签](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)、[Win32 CreateFileW](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew)、[Windows SID 字符串](https://learn.microsoft.com/en-us/windows/win32/secauthz/sid-strings)。这些文档不替代原生运行证据。
