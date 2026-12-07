# 阶段 1：低风险研发、检查、测试与基准闭环提速（5x 到 20x）

返回 [[plans/01-radical-overhaul/overview]]

## 目标

采用低风险且不破坏测试隔离的手段，先把 `pnpm check`、`pnpm test:ts`、增量 `cargo test` 与 `node bench/run.mjs` 提速一个数量级，让后续 8 个阶段在秒级反馈中推进。Rust 集成测试二进制合并延后至 Phase 4B（在 Phase 3 删除旧引擎测试并完成全局状态审计之后再做）。

## 改动内容

- **调优 Cargo 开发与测试配置并消除重复 `reqwest`（`Cargo.toml`、`crates/net/Cargo.toml`、`scripts/gen-bindings.mjs`）：**
  - 增加 `[profile.dev]` 与 `[profile.test]` 调优（`debug = "line-tables-only"`、macOS `split-debuginfo = "unpacked"`），将 `crates/net` 中双版本 `reqwest`（`0.12` 与 `0.13` `updater-http`）统一为单一版本，并将 `gen-bindings.mjs` 的两次串行 `cargo test -p app` 合并为一次。
- **消除 `pnpm test:ts` 重复构建与 Chromium 冷启动（`package.json`、`scripts/lib/server-binary.mjs`、`tests/helpers/ssr.mjs`、`tests/helpers/chromium.mjs`）：**
  - 在测试前置步骤一次性预构建 `crates/server` 与 `dist/`（仅经由 JS 测试辅助读取环境变量，不向 Rust 产品代码新增 `NOEXP_*` 字面量），消除 55 次 `cargo build` 与 24 次全量 Vite 构建。
  - 用原生 Node TypeScript 或缓存 esbuild 转换替代 86 次 Vite SSR 构建，同时保留 1 条显式 Vite 生产构建冒烟测试以覆盖线上打包配置。
  - 将 37 次 Chromium 冷启改为单实例池化加隔离 CDP `BrowserContext`，附带单测崩溃检测与自动重启（避免单条失败污染兄弟用例），并将 `--test-concurrency` 调优至匹配 CPU 核心数。
- **基于单次仓库快照并行化 `pnpm check`（`scripts/check.mjs`、`scripts/check-*.mjs`）：**
  - 全仓库仅遍历读取一次生成只读 `RepoSnapshot`，全部 21 项 JS 策略检查与 `cargo metadata`、`cargo fmt --all -- --check` 并行执行。
- **并行执行非时敏 `bench/run.mjs` 分组（`bench/run.mjs`）：**
  - 彼此隔离的功能组（`W, A, D, B, I, F, H, G, J, K, M, R, S2, E`）在受控并发池中用系统临时端口（`0`）并行执行；所有时敏、资源与钥匙串分组（`C`、`L`、`P`、`T`、`S`）保持严格串行独占。

## 关键数据结构

- `RepoSnapshot`（`scripts/check.mjs`）：`{ root, filesByExt, contents: Map<relPath, string> }`，只读共享给全部 21 项静态检查。
- `TestSuiteHarness`（`tests/helpers/`）：`{ serverBinPath, distDir, cdpPool }`，支持崩溃自愈与 LIFO 清理。

## 验证方式

### 静态检查
- `pnpm check` 21 项规则全部通过，零放松。

### 运行时验证
- 使用 `verify-this` 在同机对比 `main`（`39cab433`）与本阶段耗时：
  - `pnpm check`：目标 `>= 5x` 提速。
  - `pnpm test:ts`：目标 `>= 10x` 提速（全部 504+ 用例仍跑真实 SQLite、环回 server 与隔离 Chromium 上下文）。
  - `node bench/run.mjs`：目标 `>= 3x 到 5x` 提速，零端口冲突且 `C/L/P/T/S` 隔离指标无抖动。
- 故障注入验证：人为触发 1 条浏览器测试崩溃 CDP 目标，确认兄弟用例不受影响且退出后零孤儿 Chromium 进程。
