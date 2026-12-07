# 对抗性评审裁决（初版 10 阶段 -> 零返工 8 阶段 -> 2026-12-03 统一 9 阶段）

返回 [[plans/01-radical-overhaul/overview]]

评审工具：外部跨模型 CLI `claude -p`（`codex exec` 当时工作区额度已耗尽），并行执行 3 个独立对抗视角：**Skeptic（怀疑论者）**、**Architect（架构师）**、**Minimalist（极简主义者）**。

## 意图

制定可执行、零返工的分阶段重构计划：在本地可控热路径实现 50x 到 1000x 提速（对外部 LLM 与公网 RTT 保持诚实），诚实口径削减 >=50% 产品代码，将 269 条历史 Bug 转化为属性测试并修复 12 个现网反例，用 Kani 与 TLA+ 形式化证明核心不变量，并完成安全 `pi-agent` 内核收敛、`cua-driver` 替换、`ai.noexp.net` GTM 闭环与 Cursor / CREAO / 终端 CLI 对标。

## 裁决演变：初版 REJECT -> 修订 8 阶段闭环 -> 9 阶段主路线锁定

三位评审员对初版 10 阶段方案的 4 个高危结构缺陷达成一致共识；全部被采纳的发现先修订为 8 阶段零返工方案，随后在 2026-12-03 经用户拍板锁定三大决策，将 `cua-driver`（Phase 4A）、`ai.noexp.net` GTM 闭环（Phase 5）与同内核 `noexp` CLI / RPC（Phase 9）无返工并入现行 9 阶段总规划。

## 综合发现（按严重度排序）

1. **[高危]** 初版 Phase 2 到 8 对约 35k 行即将删除的 Rust `core/run`、`core/context`、`core/tools` 与 `store/messages` 做优化、修复与证明，Phase 9 又将其删除。
   - 视角：Skeptic #1、Architect #1、Minimalist #1/#2/#5/#9
   - 对应原则：`foundational-thinking`、`subtract-before-you-add`、`prove-it-works`
   - 改进：将 `pi-agent` 收敛提前至 Phase 3；Phase 2 先立内核无关黑盒契约；瘦身（Phase 4）、GTM（Phase 5）、提速（Phase 6 到 7）与形式化证明（Phase 8）全部落在留存架构上，零返工。

2. **[高危]** `pi_bridge`（`beforeToolCall`）默认为 fail-open，且暴露了新的特权本地环回端口；承载令牌可能泄漏进 `bash` 子进程环境；未受控工作区 `.pi/` 扩展及敏感文件读取（`.noexp_secret`、`0600` 宫殿密钥、`~/.ssh`）缺乏防护。
   - 视角：Skeptic #2/#3、Architect #2/#6/#7
   - 对应原则：`boundary-discipline`、`fix-root-causes`
   - 改进：工具与门禁回调改走 `pi` 既有 stdin/stdout JSONL 通道（零新增特权工具端口）；仅保留 `crates/net` 内的 `127.0.0.1` 网关代理并强制 Host/Origin 校验与 `bash` 环境变量剥离；强制 fail-closed 默认拒绝、工作区 `.pi/` 白名单与 OS 级敏感路径沙箱。

3. **[高危]** 初版将 `pi_bridge` 放入 `crates/net` 调用 `core`/`store`，并提议删除跨 crate 边界的 `Store`/`WorkspaceHost` trait，直接破坏 `AGENTS.md` 单向 crate 边界。
   - 视角：Architect #3/#4、Skeptic #11
   - 对应原则：`boundary-discipline`
   - 改进：保持 `net`/`store`/`drivers`/`core` 仅依赖 `kernel`，由 `app` 注入 `CredentialProvider` 与分发 stdio 桥接；保留跨 crate 边界 trait，仅在 Phase 3 删除旧调用方后裁剪死方法；为 `pi` 进程派生落盘显式 ADR。

4. **[高危]** 将 SQLite 全定为派生缓存会丢失仅存于 SQLite 的产品元数据（草稿、定时任务、fanout、群聊），且缺少既有 `message_nodes -> pi JSONL v3` 历史迁移与崩溃游标。
   - 视角：Skeptic #4、Architect #8
   - 对应原则：`serialize-shared-state-mutations`
   - 改进：明确两层存储契约（JSONL v3 为对话主源 + 可重建 FTS5 索引；SQLite 为产品元数据主源）并提供一次性幂等历史导出迁移。

5. **[高危]** 把 i18n 改写成 `.json`、把 `pi` 扩展放在 `src/` 之外会导致 `scripts/metrics.mjs` 漏计代码量；末期对标阶段缺少代码预算上限。
   - 视角：Architect #9、Skeptic #18、Minimalist #11
   - 对应原则：`prove-it-works`
   - 改进：在 Phase 4B 锁定 `scripts/metrics.mjs` 诚实统计口径（计入三语 `.json` 与内置第一方 `pi` TS 扩展）；对 Phase 5 设 `<= +600` 行、Phase 6 到 7 设 `<= +400` 行、Phase 9 设 `<= +5,000` 行硬预算，确保最终诚实 LOC `<= 74,100`（严格 `<= 74,525`）。

6. **[高危]** 延迟 Git checkpoint 依赖启发式 bash 读写分类存在漏打快照风险；TTFT 并发打快照可能覆写用户同期编辑。
   - 视角：Skeptic #6、Architect #13
   - 对应原则：`serialize-shared-state-mutations`
   - 改进：改为保守规则，所有 `edit`/`write`/`bash`/MCP 调用前统一触发 checkpoint，并在 TLA+ 中对并发用户编辑与回滚建模。

7. **[中高危]** CE-04 降级文件吸收缺少按槽位代际比较；CE-12 DNS 校验存在 TOCTOU 重绑定竞态；异步持久化缺少 flush-before-terminal 屏障；按 `(origin, api_key)` 复用 WS 连接与 CE-11 通道隔离冲突。
   - 视角：Skeptic #7/#8/#9/#16
   - 对应原则：`fix-root-causes`、`serialize-shared-state-mutations`
   - 改进：为 `GatewayDocument` 槽位增加单调代际号；出站连接器固定已校验 IP；终态事件严格晚于最终持久化提交；WS 池键精确到 `(origin, api_key_hash, conversation_id, lane)`。

8. **[中危]** 过早合并 116 个测试二进制存在全局状态串扰风险；Kani 无法直接验证异步 `tokio`/`HashMap`；TLA+ 模型与代码脱钩；269/269 映射存在虚荣指标风险；缺少 `sub2api` 契约同步与 `third_party/pi` SHA-256 校验；末期阶段混入未请求的重型功能。
   - 视角：Skeptic #12 到 19、Architect #10 到 18、Minimalist #6 到 13
   - 对应原则：`prove-it-works`、`subtract-before-you-add`、`outcome-oriented-execution`
   - 改进：测试二进制合并延后至 Phase 4B 并先做全局状态审计；为 Kani 提取纯同步核心，为 TLA+ 增加真实日志轨迹校验；269 编号按四类诚实归档并按类变异测试；校验 `pi` SHA-256 并同步 `sub2api` 契约；移除未请求的 tree-sitter/webhook/文档解析。

## 主导裁决与 2026-12-03 最终锁定

- **第 1 到 8 项发现全部采纳**，均已落实到现行 9 阶段文档中。
- **2026-12-03 用户拍板终结两项前置待定项并合并范围：**
  1. 锁定 **Option A-Hybrid（安全 `pi-agent` 混合内核）** 为唯一主线，Option B 仅作历史对照。
  2. 锁定默认模式为 **`Yolo`**，强制保留 fail-closed **`Plan`** 只读模式与 OS 级密钥路径隔离；`AskGate` 继续承接 `--lan`、Computer Use 逐窗口审批与 RPC `ResolveAsk`，Phase 2 同步修复 `CE-02`/`CE-03`。
  3. 在不破坏零返工顺序与 `<= 74,525` 行硬红线的前提下，并入 `cua-driver`（Phase 4A）、`ai.noexp.net` GTM 闭环（Phase 5）与同内核 `noexp` CLI / RPC（Phase 9）。
