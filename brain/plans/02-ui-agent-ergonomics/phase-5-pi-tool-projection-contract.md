# 阶段 5：基于 `pi` 内核与流式切片的轻量工具摘要投影契约（轨道 B）

返回 [[plans/02-ui-agent-ergonomics/overview]]

> **前置门禁：** 本阶段严格排在 [[plans/01-radical-overhaul/phase-03-pi-kernel-convergence]] 与 [[plans/01-radical-overhaul/phase-06-agent-hotpath-speedup]] 之后。绝不在即将删除的旧 Rust `crates/core/src/run/*` 循环里重复实现，也不新增数据库增量迁移。

## 目标

一次性在收敛后的 `pi --mode rpc` 桥接层与前端 `StreamingBufferSlice` 上建立内核无关、轻量脱敏、低延迟的工具执行投影契约（台账编号 `UI-ERG-10`），发射端与前端消费端及重放分发在同一阶段原子交付，杜绝 `checkSequence` 断层、树刷新 MB 级膨胀与局域网明文泄密。

## 改动范围

1. **轻量脱敏摘要契约（零完整输出入树）。**
   - 在独立文件 `crates/kernel/src/tool_projection.rs`（避免撑爆已达 1,484 行的 `crates/kernel/src/types.rs`）定义面向前端的摘要模型 `ToolCallSummary` 与 `ToolCallStatus`（显式覆盖 `Queued | Running | Completed | Failed | Cancelled | Interrupted | NotRun`，严禁从输出文本前缀猜测状态）。
   - `ToolCallSummary` 只携带 `{ call_id, turn, name, status, duration_ms, error_code, arg_preview, output_preview, has_detail }`，其中 `arg_preview` 与 `output_preview` 在同一写入/投影边界经统一脱敏器截断（确保 `ssh_exec` 等含凭据参数与输出永不以明文推送至浏览器或 LAN 端，且实时预览与持久化预览逐字一致）。
   - `RunEvent::Tool(RunToolSummaryPayload)` 仅传输上述轻量摘要，防止 8,192 槽 `EventReplayLog` 膨胀。
   - 新增按需懒加载命令 `get_tool_call_detail(conversation_id, message_id, call_id)`，用户点击展开某张卡片时再读取完整脱敏参数与输出（超大输出继续衔接既有 `fetch_stored_output`）。
   - 经 `scripts/gen-bindings.mjs`（`cargo test -p app --lib`）生成 TS 绑定，保证 `HashMap` 字段显式标注非可选值类型且零 `bigint`。
2. **`pi` 桥接投影与持久化统一事实源。**
   - 直接在 `pi --mode rpc` 投影层（`crates/app/src/pi/projector.rs`）映射 `pi` 原生工具 start/end 帧到 `RunEvent::Tool`，在真正进入执行时才发 `Running`（避免并发队列等待计入耗时）。
   - `ConversationTreeView.tool_calls` 仅携带各消息的 `Vec<ToolCallSummary>`，由 `pi` JSONL v3 投影索引一次批量读出，切换分支与分叉天然继承完整字段；明确仅对主会话可见工具流发射事件，非上下文子运行按独立委派归属处理，避免“运行期出现、刷新后消失”。
   - 遇到应用崩溃或中途取消，结合 `interrupted_runs` 与运行终态显式投影为 `Interrupted` 或 `NotRun`，绝不残留永久转圈的 `Running`。
3. **前端 `StreamingBufferSlice` 同阶段原子接入。**
   - `src/app/useRunEvents.ts` 同步监听 `run:tool` 并补齐 `dispatchReplayedEvent` 的 `case "run:tool":`，`src/core/runStore.ts` 推进 `lastSeq`，确保单次交付绝不触发序列号断层。
   - 实时工具摘要写入计划 01 阶段 6 引入的独立 `StreamingBufferSlice`（不调用 `setTreeView`，保持活跃回合零 `<App>` 全树重渲染），并免疫中途 `resyncTreeForConversation` 覆盖正在进行的实时终态；仅在 `run:done`（受 flush-before-terminal 屏障保护）后统一切换至持久化树摘要。

## 关键数据结构

- `ToolCallStatus`（`crates/kernel/src/tool_projection.rs`）：`Queued | Running | Completed | Failed | Cancelled | Interrupted | NotRun`。
- `ToolCallSummary`：`{ call_id, turn, name, status, duration_ms, error_code, arg_preview, output_preview, has_detail }`。
- `StreamingBufferSlice.toolCalls`：`Record<string, ToolCallSummary[]>`（与 `treeView` 解耦）。

## 验证

### 静态检查

- `pnpm gen:bindings`、`pnpm check`（含 `crates/kernel/src` 每文件 <= 1,500 行与零 `bigint`）与 `pnpm typecheck` 通过。
- `pnpm test:rust` 新增真实 `pi` 桥接投影与环回测试：验证并发工具单调 `seq`、脱敏预览在实时事件与刷新树中逐字一致、中断/未执行调用显式投影为 `Interrupted`/`NotRun`、分叉会话继承全部摘要字段、以及 `/api/events/replay` 完整重放不触发序列号缺口。
- 借助计划 01 阶段 2 引入的 `fast-check` 补写 `StreamingBufferSlice` 工具摘要合并与 `resync` 容错属性测试。

### 运行时验证

- 真实 `crates/server` 端到端压测：在 200 条历史消息加多工具调用会话下核对 `get_tree_view` 载荷体积保持 KB 级、`run:tool` 到达时 `<App>` 重渲染次数为 0，且浏览器与 LAN 客户端抓包确认无未脱敏凭据泄露。
- 阶段完成后执行 `adversarial-review`。
