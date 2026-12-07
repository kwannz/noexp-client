# 对抗性评审裁决（计划 02 初稿复审）

返回 [[plans/02-ui-agent-ergonomics/overview]]

## Intent

审查 `brain/plans/02-ui-agent-ergonomics/` 初版 9 阶段 UI 优化计划，核验其是否在不破坏 ADR-019、ADR-010、ADR-013、ADR-014、`AGENTS.md` 及在途 [[plans/01-radical-overhaul/overview]] 的前提下，准确、低返工地落地 Cursor / Codex / Claude Code 的关键交互机制。

## Verdict: REJECT（初稿驳回并已完成重构）

外部 `claude -p` 三个独立视角（Skeptic、Architect、Minimalist）一致检出阻断级问题：原阶段 4 到 6 建立在计划 01 即将删除的旧 Rust 运行循环与增量迁移之上，树视图全量携带工具输出会引发 MB 级载荷膨胀与局域网明文泄密，前后端拆分阶段会触发 `checkSequence` 断层，合并 `diff`/`review` 若丢弃 `working_tree` 视图会让用户盲提交改动。据此将原 9 阶段重构为双轨 6 阶段方案。

## Findings

1. **[high] 原阶段 4 到 6 在计划 01 即将删除的旧 Rust 运行循环和增量迁移上开发**
   - Lens: Skeptic, Architect, Minimalist
   - Principle: subtract-before-you-add, foundational-thinking
   - 位置：`crates/core/src/run/{tool_batch,batch_sink,events,tool_dispatch}.rs`、[[plans/01-radical-overhaul/phase-03-pi-kernel-convergence]]、[[plans/01-radical-overhaul/phase-06-agent-hotpath-speedup]]
   - Recommendation: 拆分为轨道 A（纯前端立即可做）与轨道 B（排在计划 01 阶段 3 与阶段 6 之后），在 `pi` RPC 桥接与 `StreamingBufferSlice` 上只做一次。

2. **[high] 原阶段 4 发射带 `seq` 的 `run:tool` 而阶段 5 才接入前端监听，独立交付会击穿实时流**
   - Lens: Skeptic
   - Principle: prove-it-works, serialize-shared-state-mutations
   - 位置：`src/core/runStore.ts:83-107`、`src/app/useRunEvents.ts:201-228`、`crates/core/src/run/batch_sink.rs:47-55`
   - Recommendation: 发射端与前端消费端及重放分发必须在同一阶段原子交付。

3. **[high] `ConversationTreeView` 全量带出工具完整 `arguments` 与 `output` 导致树刷新膨胀与明文泄密**
   - Lens: Skeptic, Architect
   - Principle: boundary-discipline, foundational-thinking
   - 位置：`crates/store/src/tree.rs:47-67`、`crates/store/src/run_items.rs:45`、`crates/app/src/event_log.rs:17`
   - Recommendation: 实时事件与对话树仅带脱敏摘要，完整参数与输出在展开卡片时按需懒加载，且统一脱敏边界避免 `ssh_exec` 密钥外泄。

4. **[high] 未完成调用缺乏显式终态且 `copy_run_items` 显式列清单会静默丢弃新列**
   - Lens: Skeptic, Architect
   - Principle: fix-root-causes, prove-it-works
   - 位置：`crates/core/src/run/agent_loop.rs:443-520`、`crates/store/src/run_items.rs:23-31`、`crates/core/src/run/tool_dispatch.rs:342-344`
   - Recommendation: 显式建模 `Interrupted` 与 `NotRun` 状态，严禁从输出文本前缀猜测状态；明确非上下文子运行是否发射工具卡片。

5. **[high] 合并 `diff` 与 `review` 若只留 checkpoint 相对 diff 会 silently 丢失工作区未存档改动**
   - Lens: Skeptic
   - Principle: fix-root-causes
   - 位置：`src/features/workspace/store.ts:169`、`crates/app/src/dispatch_review.rs:219-248`
   - Recommendation: `ReviewPane` 必须内置 `working_tree` 范围并与 `this_turn` / `conversation` 并列，避免 `CommitFooter` 提交用户看不见的改动，同时明确单一检查点 store 归属。

6. **[high] 原阶段 8 删除 `@` 菜单技能分组与计划 01 阶段 9 正面冲突**
   - Lens: Architect, Minimalist
   - Principle: boundary-discipline, outcome-oriented-execution
   - 位置：[[plans/01-radical-overhaul/phase-09-cursor-creao-parity-and-cli]] 第 18 行
   - Recommendation: 保留 `@` 菜单技能项以对齐计划 01 阶段 9 的统一 `MentionTarget` 规划。

7. **[medium] 原阶段 9 `features/models` 反向导入 `src/app/toolRegistry`，原阶段 3 `features/review` 导入 `features/workspace` 类型**
   - Lens: Skeptic, Architect
   - Principle: boundary-discipline
   - 位置：`src/features/models/ModelCommandPalette.tsx`、`src/app/SplitWorkspace.tsx`
   - Recommendation: 工具跳转动作由 `src/app/AppDrawers.tsx` 注入，Hooks 区块由 `SplitWorkspace` 以 `ReactNode` 插槽传入。

8. **[medium] 原阶段 2 提前暴露阶段 3 才用的 props，且未从根因修复 Tailwind 透明色令牌**
   - Lens: Skeptic, Architect, Minimalist
   - Principle: subtract-before-you-add, fix-root-causes
   - 位置：`tailwind.config.ts:13-14`、`src/index.css`
   - Recommendation: 合并原阶段 2 与阶段 3 消除孤儿导出，直接为 `subtle` 与 `hairline` 补齐 `<alpha-value>` RGB 通道令牌根治全仓 25 处失效用法；用可折叠区块替代 3 个二级子标签页。

9. **[medium] 交互测试误配到无 DOM 的 SSR 测试套件，且默认假设未安装的 `fast-check`**
   - Lens: Skeptic, Minimalist
   - Principle: prove-it-works
   - 位置：`tests/ui-audit-fixes.test.mjs`、`tests/r14b-routing-ui.test.mjs`、`package.json`
   - Recommendation: 点击外部、Escape、IME 与视口挤压测试放入真实 Chromium 套件（`tests/helpers/chromium.mjs`），明确属性测试等待计划 01 阶段 2 引入 `fast-check`。

10. **[medium] 缺少台账编号、一缺陷一提交拆分、绑定生成脚本路径过时与若干边界漏检**
    - Lens: Skeptic, Architect, Minimalist
    - Principle: prove-it-works, boundary-discipline
    - 位置：`scripts/gen-bindings.mjs`（`export_bindings.rs` 已删除）、`src/App.tsx:626-627`（`activeWorkflow` 全局态同样误关欢迎页）、`src/features/chat/QuickSkillPicker.tsx:14`（`dismissSignal` 为 `boolean`）、`src/app/useGlobalShortcuts.ts:111`（欧式键盘 `⌘\` 需要 Option 键）、`src/ui/primitives.tsx:456` 与 `useGlobalShortcuts.ts:121-141`（双处 Escape 需同步做 IME 检查）、`src/features/chat/ChatStream.tsx:280`（仅删条件不会在运行中重新拉取委派卡）。
    - Recommendation: 逐项按实际源码修正进修订版阶段文档，并在各阶段标明台账编号与文档更新要求。

## What Went Well

- 阶段 1 定位的 5 个前端交互 Bug 与死 `AskBanner` 挂载经三方独立源码核验 100% 属实。
- 明确守住 ADR-019 Paper & Ink 视觉边界与轻量化依赖策略，未陷入照抄重型 IDE 的误区。
- 核实 `splitTab` 不写入 `localStorage` 避免编写无意义的存储迁移。

## Lead Judgment

- **接受 Findings #1 到 #10（全部纳入本次双轨 6 阶段修订版）。** 每一条都有精确源码与计划 01 交叉证据支撑，避免了一次高成本返工、两个安全/数据一致性隐患与多处层边界违规。
- **部分驳回 Minimalist“放弃实时工具卡片只靠 `run:phase` 展示工具名、等 `run:done` 再刷卡片”的建议。** 理由：多步编码长运行中用户必须实时看到工具执行轨迹与失败位置；在轨道 B 中直接复用 `pi --mode rpc` 自带的 tool start/end 帧即可低成本获得实时卡片，无需在旧 Rust 循环里重复建设。
- **驳回“整份计划全部搁置直到计划 01 彻底结束”的建议。** 理由：轨道 A（阶段 1 到 4）为纯前端改进，零阻塞风险，且直接替计划 01 阶段 4B 提前完成 Diff/Review 合并与 Composer 瘦身。
