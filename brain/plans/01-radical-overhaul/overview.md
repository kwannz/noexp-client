# 计划 01：noexp 九阶段统一演进总规划

## 背景

`noexp`（`main` @ `39cab433`，版本锁定 `0.1.0`）当前产品代码规模为 **149,051 行**（Rust 产品代码 `89,779` 行 + 前端 `src/` `59,272` 行；含测试、基准与脚本共 `281,724` 行）。基线审计与跨模型对抗性评审暴露出四类叠加性结构问题：

1. **热路径与研发闭环拖慢。** 回合前同步 Git checkpoint 派生 12 到 15 个子进程（占 L1 温延迟 67 ms / 82%）；冷启动模型目录请求阻塞 `read_history` 最高达 7.8 s；流式阶段 React 以 60Hz 重渲染整棵 `<App>` 和全部 `<ChatMessageItem>`；全局搜索缺 FTS5 全表扫描；Qdrant 宫殿每轮 `scroll_all()` 全库拉取，嵌入式宫殿中文回退 `LIKE` 全表扫描；`pnpm test:ts` 重复触发 24 次全量 Vite 构建、86 次 SSR 构建、55 次 `cargo build` 与 37 次 Chromium 冷启；`cargo test` 链接 116 个独立集成测试二进制。（外部 LLM TTFT 与公网 RTT 受网络限制，不虚标 100x。）
2. **样板与冗余超过产品代码 50%。** 5 套并行执行循环、单实现六边形端口透传、179 个命令的 5 跳分发样板、52 个未压平的 `v0.1.0` 迁移、9.9k 行冗长 i18n 与 28 个雷同 Drawer 占据过半代码量。
3. **269 条台账全靠示例测试且存在 12 个现网反例。** `docs/fix-ledger.md` 记录 269 个唯一编号（280 次 `fix*` 提交），现有测试 0% 属性测试、0% 形式化验证；源码核验已定位 12 个现网反例 `CE-01` 到 `CE-12`。
4. **内核分裂、桌面驱动老旧且缺少 GTM 与终端入口。** `claude/pi-only-20261203` 实测冷启 46.6 ms、热 RPC 约 8.7 ms，但删掉了安全门禁、`ReviewPane` 与 checkpoint 并直连网关暴露原始密钥；Computer Use 仍依赖 `vercel-labs/agent-desktop`；首页未打通 `ai.noexp.net` 一键登录、常驻余额与对话内充值恢复闭环，也缺少与桌面端共核的 `noexp` 终端 CLI / RPC。

## 已锁定架构与产品决策（2026-12-03 拍板）

1. **决策 1（主内核锁定为 Option A-Hybrid）。** 锁定 **安全 `pi-agent` 混合内核** 为唯一实施主线：固定版本与 SHA-256 校验的 `pi --mode rpc` 跑在 `crates/drivers/src/pi/`，工具与门禁回调全走既有 stdin/stdout JSONL（零新增特权工具端口），唯一新增环回端口为 `crates/net/src/pi_gateway_proxy.rs`（绑定 `127.0.0.1`、单回合令牌且从 `bash` 子环境剥离，通过 `kernel::CredentialProvider` 注入钥匙串凭据，原始密钥永不离开 Rust 内存）。纯 Rust 统一内核（Option B）仅保留作历史对比档案；直接合并 `claude/pi-only-20261203`（Option C）保持否决。
2. **决策 2（默认 `Yolo` + 强制 fail-closed `Plan` + OS 密钥隔离）。** 默认交互模式锁定为 **`Yolo`**，降低本地桌面日常摩擦；强制保留 **fail-closed `Plan` 只读模式**（桥接超时、断连、加载失败或未知工具一律默认拒绝，默认禁用未批准工作区 `.pi/` 自动加载），并对 `pi` 子进程施加 OS 级沙箱禁读 `.noexp_secret`、`0600` 宫殿密钥与 `~/.ssh`。`AskGate` 保留用于显式高风险与远程关口（`--lan` 敏感操作、Computer Use 逐窗口审批、`noexp --rpc` 的 `ResolveAsk`），因此 Phase 2 同步修复 `CE-02` 与 `CE-03`。
3. **决策 3（九阶段一体化范围锁定）。** 将 `cua-driver` 替换（`Phase 4A`）、`ai.noexp.net` GTM 客户端全闭环（`Phase 5`）与同内核 `noexp` CLI / RPC（`Phase 9`）正式编入零返工主路线，与诚实口径 >=50% 代码瘦身、50x 到 1000x 性能提速、属性测试与 Kani / TLA+ 形式化证明共享 `<= 74,525` 行产品 LOC 硬红线。

## 范围边界

### 纳入本规划
- **零返工九阶段顺序：** 先提速研发闭环并固定黑盒契约（Phase 1 到 2） -> 尽早完成安全 `pi-agent` 混合内核收敛（Phase 3） -> 替换 `cua-driver` 并完成诚实口径 >=50% 瘦身（Phase 4A / 4B） -> 在精简底座上落 `ai.noexp.net` GTM 闭环（Phase 5） -> 对留存主链路与存储/记忆宫殿做 50x 到 1000x 提速（Phase 6 到 7） -> 完成留存台账属性测试与 Kani / TLA+ 形式化证明（Phase 8） -> 在硬预算内补齐 Cursor / CREAO 对标与同内核 `noexp` CLI / RPC（Phase 9）。
- **诚实口径 >=50% 产品代码删减（`149,051 -> <= 74,525` 行，规划目标 `<= 74,100` 行）：** `scripts/metrics.mjs` 强制计入全部 Rust 产品 `.rs`、前端 `src/` `.ts/.tsx/.css`、压缩三语 `.json` 与内置第一方 `pi` TS 扩展，零刷指标、零删现有用户功能。
- **硬性工程边界：** 进程派生仅限 `crates/drivers/src/process.rs`（Phase 3 为 `crates/drivers/src/pi/` 补记 ADR）；8-crate 单向依赖仅指向 `kernel`（`crates/server/Cargo.toml` 新增 `[[bin]] name = "noexp"` 不增第 9 个 crate）；非 `kernel` 文件 `<= 1,000` 行、`crates/kernel/src/` 单文件 `<= 1,500` 行（新增内核类型落独立文件，不往 1,484 行的 `types.rs` 堆叠）；`NOEXP_*` 仅注册于 `crates/kernel/src/env.rs` 并同步 `README.md`；`ts-rs` 零 `bigint`；前端 `src/features/*` 零互引；三语 `en`/`zhCN`/`zhTW` 同步齐备。

### 明确排除
- 不对 Phase 3 即将删除的 ~37k 行旧 Rust `core/run`、`core/context`、`core/prompt` 与 stdio MCP 代码做优化、重构或白盒形式化证明。
- 不修改 `sub2api` 多租户后端表结构或构建云端 SaaS 功能（邀请返佣、渠道归因、在线配方广场、团队 RBAC、云端媒体托管）；跨仓库网关线协议协调仅登记在 `sub2api` 的 `docs/noexp-client/`。
- 不做重型投机扩展（tree-sitter 后台监听索引、暴露局域网的本地 webhook、PDF/docx/xlsx 解析器、Mermaid/LaTeX、完整 VS Code IDE 与 Tab 预测补全）。
- 不新增远程遥测，继续严守单一系统钥匙串条目（含 ADR-017 宫殿 `0600` 文件例外）、零产品 mock、版本锁定 `0.1.0` 与禁止自行 `git tag` / 未授权 `git push`。

## 适用技能

- `how`：进入陌生子系统改造前梳理运行链路与归属层。
- `verify-this`：性能阶段（Phase 1、6、7）强制调用，产出同机可证伪前后实测裁决。
- `typescript-best-practices`：前端与 `pi` TS 扩展阶段（Phase 3、4、5、9）强制遵守。
- `ego-browser`：UI 与视觉验收阶段（Phase 4、5、6、9）用于真实桌面与 390px 窄屏实测。
- `control-cli`：Phase 9 用于 `noexp status`/`diagnose`/`-p`/`--rpc` 真实终端四态验收。
- `adversarial-review`：核心架构、安全与证明阶段（Phase 3、4、8）完成后触发跨模型评审。

## 参考文档

- [[plans/01-radical-overhaul/adversarial-review-verdict]]：外部 `claude -p` 三视角对抗性评审裁决、Lead Judgment 与 2026-12-03 九阶段融合修订记录。
- [[plans/01-radical-overhaul/invariants-and-counterexamples]]：10 大 Bug 类别（269 条台账编号）在 `pi` 收敛后的归属处置与 12 个已证实的现网反例清单。
- [[plans/01-radical-overhaul/pi-vs-rust-and-parity]]：诚实口径 >=50% 产品代码预算表、安全 `pi-agent` 混合契约与 Cursor / CREAO / 终端 CLI 对标矩阵。

## 九阶段实施路线

1. [[plans/01-radical-overhaul/phase-01-dev-loop-speedup]]：研发、门禁、测试与基准闭环提速 5x 到 20x（单次预构建、池化 Chromium、Cargo profile、并行 `pnpm check` 与非时敏基准并行）。
2. [[plans/01-radical-overhaul/phase-02-contracts-and-surviving-ces]]：接入 `proptest` 与 `fast-check`、压平 52 个迁移、修复全部留存现网反例（CE-02/03/04/07/08/11/12）并建立内核无关黑盒契约基线。
3. [[plans/01-radical-overhaul/phase-03-pi-kernel-convergence]]：安全 `pi-agent` 混合内核收敛（ADR、stdio JSONL 桥接、`crates/net` 环回网关代理、默认 `Yolo` + fail-closed `Plan` + OS 沙箱、两层存储与历史迁移，净删 ~31.5k 行）。
4. [[plans/01-radical-overhaul/phase-04-cua-driver-and-codebase-halving]]：Phase 4A 切换 `cua-driver` 替换 `agent-desktop`（`CUA-01..03`），Phase 4B 锁定诚实 `metrics.mjs` 并完成前后端减半（净删 ~49.4k，累计压至 ~68,100 行）。
5. [[plans/01-radical-overhaul/phase-05-gtm-closed-loop]]：`ai.noexp.net` GTM 客户端全闭环与默认首屏瘦身（共享账户状态层、首屏一键登录与能力就绪条、常驻余额胶囊与对话内充值恢复、可分享配方，硬顶 `<= +600` 行）。
6. [[plans/01-radical-overhaul/phase-06-agent-hotpath-speedup]]：留存 `pi` + Rust 主链路 50x 到 100x+ 提速（保守延迟 Git checkpoint、SWR 模型目录、隔离 React 60Hz 流式切片、flush-before-terminal 屏障、作用域 WS 连接池）。
7. [[plans/01-radical-overhaul/phase-07-storage-and-memory-100x]]：存储、投影 FTS5 与记忆宫殿 50x 到 1000x 提速（`SessionIndexProjection` 一次性 FTS5、Qdrant 服务端索引、嵌入式 trigram/PRAGMA、异步启动与只读池、轻量目录状态/diff）。
8. [[plans/01-radical-overhaul/phase-08-bug-ledger-props-and-formal]]：留存台账全量属性测试（含 `cua-driver` 与 GTM 恢复码）、269 编号四分类映射、6 项 Kani 纯同步核心证明与 3 项轨迹校验 TLA+ 协议证明。
9. [[plans/01-radical-overhaul/phase-09-cursor-creao-parity-and-cli]]：聚焦 Cursor / CREAO 对标与同内核 `noexp` CLI / RPC（`portable-pty`、`@file`/`@folder`/`@diff` + glob 规则、逐 hunk `ReviewPane` + WAL `/undo`/`/redo`、CREAO 外框、`noexp` CLI / `--rpc`，硬顶 `<= +5,000` 行）。

## 全局验收标准

每个阶段完成须同时满足以下门禁（依据 `AGENTS.md` 完成的定义）：
- **静态与自动化：** `pnpm check`（21/21）、`pnpm test`（含 `proptest`、`fast-check` 与黑盒内核契约）、`pnpm verify:formal`（Phase 8 起启用 `cargo kani` + `tlc`）。
- **诚实代码量门禁：** `node scripts/metrics.mjs` 计入 `.rs`、`.ts/.tsx/.css`、紧凑语言包 `.json` 与内置第一方 `pi` TS 扩展，最终产品代码严格 `<= 74,525` 行（规划 `<= 74,100` 行，净减 `>= 50.3%`）。
- **基准测试：** `node bench/run.mjs` 必过项零新增失败，性能阶段（Phase 1、6、7）附带 `verify-this` 同机前后实测数据。
- **双模真机验收：** 桌面端（Tauri）与浏览器/局域网端（`crates/server`）直连真实本地 Git/终端、真实模型网关（`ai.noexp.net`，仅读应用已保存凭据）、`cua-driver` 与真实远端 SSH（`NOEXP_ACCEPT_SSH_HOST`，缺失则如实记为未测），完整覆盖成功、失败、取消、空状态。
