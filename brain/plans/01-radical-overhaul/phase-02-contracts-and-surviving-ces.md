# 阶段 2：黑盒内核契约基线、Schema 压平与留存现网反例修复

返回 [[plans/01-radical-overhaul/overview]]

## 目标

引入 Rust `proptest` 与 TypeScript `fast-check`，将 `v0.1.0` 的 52 个 SQLite 迁移压平为单基线 Schema，以“一编号、一先败测试、一提交”规范修复 Phase 3 后依然留存的全部现网反例（含锁定决策 2 保留的 `AskGate` 缺陷 `CE-02`/`CE-03`），并构建一套内核无关的黑盒契约测试基线，确保 Phase 3 切换 `pi-agent` 时一行测试代码不改也能完整验真。

## 改动内容

- **接入属性测试框架（`Cargo.toml`、`package.json`）：** 配置 `proptest`（将最小反例种子提交至 `proptest-regressions/`）与 `fast-check`（`tests/props/`）。
- **将 `v001..v052` 迁移压平为单基线 Schema（`crates/store/src/migrations/`）：**
  - 用 1 份规范基线 DDL 加 Schema 指纹校验器替代 43 个历史迁移文件（`1,854` 行产品代码；其净减量归口计入 Phase 4B 留存后端减半预算，避免重复计算）。
  - 遇到不兼容的旧开发库（包含 `CE-01` 命中的真实 `v044`/`v048`/`v049` 冲突库）时，将旧库归档为 `<db>.bak.<ts>` 并向用户发出明确通知，再干净重建，同时预留 Phase 3 对话历史导出钩子。
- **修复全部留存现网反例（逐一登记 `docs/fix-ledger.md` 编号、通过公共 API 复现或标注纵深防御、独立提交）：**
  - **`CE-02` 与 `CE-03`（`crates/core/src/guard/ask_gate.rs`）：** 依据已锁定决策 2，`AskGate` 继续承接 `--lan`、Computer Use 逐窗口审批与 `noexp --rpc` 的 `ResolveAsk`。修复同回合合并时将 `rule_layer` 提升至最高 `Fixed`（防 `ApproveForRun` 绕过），并在重新获取锁前先检查 `*cancel.borrow()`、持锁后再发 `AskResolved`（消除取消死等）。
  - **`CE-04`（`crates/store/src/secrets.rs`）：** 为 `GatewayDocument` 各槽位增加单调代际号与时间戳，钥匙串解锁后吸收 `.noexp_secret` 时按新代际合并，杜绝抹除降级期登录态或复活已吊销/已消费的 refresh token；通过显式测试专用文件后端驱动真实合并逻辑。
  - **`CE-07`（`src/core/runStore.ts`）：** 在 `onDoneEvent`/`onErrorEvent` 中保护已终态的 phase 不被覆写，并在 `prevSeq === 0 && seq > 1` 时识别头部丢序缺口触发重放。
  - **`CE-08`（`crates/app/src/event_log.rs`，纵深防御）：** 当 `since_seq > max_seq` 时明确返回 `resync_required: true`。
  - **`CE-11`（`crates/net/src/responses/{websocket,mod}.rs`，拆为 4 次独立提交）：** (a) WS `Previous` 增加 `model` 校验；(b) 增加 `prompt_cache_key` 校验并隔离 `aux_request` 通道；(c) 续传 `context_overflow` 改为按位或 `|=`；(d) 用结构化参数错误解析替代原始 `.contains("prompt_cache_key")` 子串误杀。
  - **`CE-12`（`crates/core/src/guard/site_policy.rs`、`crates/net/`）：** 补齐 IPv6 Teredo（`2001::/32`）与站点本地段（`fec0::/10`）拦截，并在出站连接器固定已校验解析 IP 以消除 DNS rebinding TOCTOU 竞态。
  - *（`CE-05`/`CE-06`/`CE-09` 随 Phase 3 旧引擎退役并由下方黑盒契约替代；若 UI 计量保留 `effective_context`，本阶段同步修复 `CE-10`。）*
- **编写内核无关的黑盒契约套件（`crates/app/tests/kernel_contract.rs`、`tests/props/run-contract.test.mjs`）：**
  - 仅通过 `AppContext` 公共命令、事件流、环回网关与真实临时工作区断言（零引用 `core/run` 内部实现）：
    1. 事件流契约：严格单次终态 `RunPhase`、终态后零事件、取消后清理全部子进程与资源。
    2. 网关线协议契约：HTTP 与 WS 的 `NET-050..062` 分类完全一致、`Retry-After <= 120s` 有界重试、重试前发 `AttemptReset`。
    3. 压缩与附件契约：超窗对话与附件压缩无静默截断。
    4. 文件、驱动与密钥隔离契约：工具无法读取 `.noexp_secret`、`0600` 宫殿密钥与 `~/.ssh`，`Plan` 模式阻断工作区写入，覆盖 `ego lite`、OpenSSH 与 `ComputerDriver` 边界。

## 关键数据结构

- `SlotRecord<T>`（`crates/store/src/secrets.rs`）：`{ value: Option<T>, generation: u64, updatedAtMs: i64 }`，支撑无冲突钥匙串与降级文件合并。
- `SchemaFingerprint`（`crates/store/src/migrations/`）：排序表、列、索引 DDL 哈希，不依赖迁移编号识别旧库漂移。
- `KernelContractFixture`（`crates/app/tests/`）：在旧 Rust 内核与 Phase 3 `pi-agent` 混合内核上原样复用的黑盒契约测试基座。

## 验证方式

### 静态检查
- `pnpm check` 21/21 全绿；每个修复的反例均有唯一台账编号且零产品 mock。

### 运行时验证
- 确认每条反例测试在修复前必失败、修复后必通过，并在 `proptest-regressions/` 沉淀最小反例。
- 运行 `PROPTEST_CASES=512 pnpm test:rust`、`pnpm test:ts` 与 `node bench/run.mjs` 全绿。
- 确认整套 `KernelContractFixture` 在现有 `main` 上 100% 通过，锁定 Phase 3 必须原样通过的基线。
