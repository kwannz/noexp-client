# 阶段 6：聊天流行内 `ToolCallTimeline` 与流式观感收敛（轨道 B）

返回 [[plans/02-ui-agent-ergonomics/overview]]

> **前置门禁：** 依赖阶段 5 完成（`StreamingBufferSlice.toolCalls`、`ConversationTreeView.tool_calls` 与 `get_tool_call_detail` 就位）。

## 目标

对齐 Claude Code 与 Cursor 的透明执行体验，在聊天消息流内渲染可展开的工具执行时间线，同时修复多回合思考块折叠逻辑与运行期委派卡刷新触发源（台账编号 `UI-ERG-11`）。

## 改动范围

1. **新建 `src/features/chat/ToolCallTimeline.tsx` 并接入 `ChatMessageItem`。**
   - 活跃流式消息优先订阅 `StreamingBufferSlice.toolCalls[msg.id]`，已完成消息读取 `tree.toolCalls[msg.id]`，避免历史消息因工具流更新触发重渲染。
   - 单条工具卡片默认渲染紧凑单行胶囊：状态图标（排队 / 运行转圈 / 成功 / 失败 / 取消 / 中断）、工具名、脱敏参数预览与耗时；按 `turn` 分组清晰标出多回合工具批次（诚实反映当前单消息正文拼接模型，不伪造交错段落）。
   - 点击卡片展开时按需调用 `ipc.getToolCallDetail` 拉取脱敏完整参数与输出，支持加载态、错误重试与 `stored_outputs` 超大原文懒加载；不在无数据支撑下硬编码任意折叠阈值。
2. **修复 `LiveAgentTrace`、多回合 `ReasoningCard` 与委派卡刷新。**
   - `src/features/chat/ChatStream.tsx` 向 `LiveAgentTrace` 透传 `phaseDetail`，让无工具阶段也有明确状态文字。
   - 修复 `ReasoningCard` 自动折叠判断：改为按“当前思考段是否已结束且非运行中推理”触发自动收起（而非粗糙判断 `msg.content.length > 0`，防止第二回合的新思考被第一回合已有正文提前折叠），并尊重用户手动展开状态。
   - 修复委派卡运行期不可见：改为以 `run:tool` 中 `delegate` 工具完成事件作为刷新触发源（而不是仅删掉 `ChatStream.tsx:280` 的 `!streamingMessageId` 条件），确保运行中委派真正落盘后立刻出现。
   - 工具卡片展开/收起及流式转完成态时调用虚拟列表 `onMeasureHeight`，防止消息高度变化导致滚动跳偏。

## 关键数据结构

- `ToolCallTimelineProps`：`{ messageId: string; isStreaming: boolean; persistedCalls: readonly ToolCallSummary[]; onLoadDetail: (callId: string) => Promise<ToolCallDetail>; onHeightChange?: () => void }`。
- `ToolCallDetail`：`{ arguments: string; output: string | null; storedOutputRef?: string | null }`（展开时懒加载并缓存于组件局部态）。

## 验证

### 静态检查

- `pnpm check` 与 `pnpm typecheck` 通过，三语 i18n（排队/中断/展开详情/加载失败重试）与 `tests/data/i18n-catalog-snapshot.json` 同步。
- 新增真实 Chromium 测试覆盖：单回合与多回合工具实时渲染、点击展开按需请求 `get_tool_call_detail`、第二回合新思考不被首回合正文误折叠、`delegate` 工具完成后运行期内实时刷新委派卡。

### 运行时验证

- 用 `ego-browser` / `control-ui` 在桌面壳与浏览器/LAN 壳针对真实多工具会话（使用应用已保存的 `ai.noexp.net` 凭据，缺凭据则记未测并用真实环回对端验证）截图核对：工具排队/运行/成功/失败/中断五类卡片视觉对比度、点击展开大输出、刷新页面从持久化摘要完整恢复、以及无工具调用的纯问答空态无多余留白。
