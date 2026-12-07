# 阶段 6：留存 `pi` + Rust 主链路 50x 到 100x+ 提速

返回 [[plans/01-radical-overhaul/overview]]

## 目标

清除收敛后 `pi` 混合架构在活跃对话与流式渲染热路径上的全部本地瓶颈：回合前同步 Git checkpoint（67 ms）、阻塞模型目录请求（最高 7.8 s）、60Hz React 全树重渲染、事件广播重复克隆与网关连接重建，基于真实 `pi` 加环回代理链路产出可证伪的前后实测数据（Phase 6 与 Phase 7 合计净增产品代码 `<= +400` 行）。

## 改动内容

- **保守型延迟 Git Checkpoint（`crates/app/src/pi/bridge.rs`、`crates/drivers/src/workspace_git/checkpoint.rs`）：**
  - 用 `OnceLock` 缓存 `resolve_git_binary()` 并复用单次 `inspect_workspace` 结果。
  - 将 `create_turn_checkpoint` 延迟至 `beforeToolCall` 桥接中触发，采取保守规则：任何 `edit`、`write`、`bash` 或 MCP 工具首次调用前一律先打快照（不依赖启发式 bash 读写分类），使纯问答回合 checkpoint 开销降至 **0 ms**，同时每次潜在写操作前都精准锁定写入前快照且不覆写用户并发编辑。
  - 将 9 到 10 次串行 `git` 子进程合并为单趟快速操作或进程内 `gix` 快照（触发时再提速 10x 到 30x）。
- **非阻塞 SWR 模型目录缓存（`crates/net/src/sse.rs`、`crates/app/`）：**
  - 温启动直接从 SQLite `model_directory` 与内存缓存毫秒级返回 `model_spec`，后台异步刷新 `/v1/models` 且不在网络 I/O 上持锁。
  - 首次全新安装且本地缓存为空时，启动即预拉取并显式展示加载或不可用状态，严守 `AGENTS.md` 绝不猜测上下文窗口大小。
- **前端 60Hz 流式切片隔离（`src/app/runStreamBuffer.ts`、`src/features/chat/{store,ChatStream,StreamingMessage,virtualList}.tsx`、`src/App.tsx`）：**
  - 将活跃流式增量移入按 `messageId` 索引的独立 Zustand 切片（`StreamingBufferSlice`），仅由 `<StreamingMessage>` 订阅；回合结束前保持 `treeView`/`nodes`/`activePath` 引用不变，消除 60Hz `<App>` 与 `<ChatStream>` 全树重渲染及 O(N) 高度估算。
  - 将 `StreamingMessage` 代码块切分改造为增量追加式状态机，长代码块不再每帧从第 0 行全量重扫。
- **Flush-Before-Terminal 屏障、预序列化 SSE 与作用域 WS 连接池（`crates/app/src/event_log.rs`、`crates/app/src/pi/projector.rs`、`crates/server/src/routes.rs`、`crates/net/src/pi_gateway_proxy.rs`）：**
  - 流式增量优先直发 UI 不被 SQLite 投影阻塞，同时强制保证 **flush-before-terminal 不变量**：`RunEvent::Done` 与终态 `RunPhase` 严格在最终 `pi` JSONL 落盘与 SQLite 投影游标提交之后才发出（杜绝刷新读到陈旧尾段）。
  - 将 `SequencedStreamEvent` 包装为 `Arc` 并预序列化 SSE JSON 字节，实现多客户端零拷贝广播。
  - 在 `crates/net/src/pi_gateway_proxy.rs` 复用上游网关 WS 长连接，池键严格限定为 `(origin, api_key_hash, conversation_id, lane)`（保持 `CE-11` 续传与辅助通道隔离）。

## 关键数据结构

- `LazyTurnCheckpoint`（`crates/app/src/pi/bridge.rs`）：单回合状态 `{ Unneeded | Created(CheckpointRef) }`，在首次 `edit`/`write`/`bash`/MCP 调用前保守物化。
- `StreamingBufferSlice`（Zustand）：`{ byMessageId: Record<string, { content: string; reasoning: string; seq: number }> }`，与 `treeView` 解耦。
- `WsPoolKey`（`crates/net/src/pi_gateway_proxy.rs`）：`(Origin, ApiKeyHash, ConversationId, LaneKind)`，防止跨会话或辅助通道串用 `previous_response_id`。

## 验证方式

### 静态检查
- `pnpm check` 21/21 通过；Phase 2 黑盒契约套件保持 100% 通过。

### 运行时验证
- 在 Phase 3 后的真实 `pi` 混合链路上运行 `verify-this` 同机对照：
  - 纯问答回合 checkpoint 开销：从 **67 ms 降至 0 ms**（温态 L1 总耗时由 ~79 ms 降至 ~9 到 12 ms，端到端 7x 到 8x，checkpoint 单项 >100x）。
  - 温态模型目录开销：`<1 ms`（不阻塞回合；首次空缓存显式加载状态单独实测）。
  - 前端 60Hz 流式帧剖析（`ego-browser` 在 200 条历史对话下录制）：流式期间 `<App>` 与历史 `<ChatMessageItem>` 重渲染次数为 **0**，JS 帧耗时下降 **50x 到 100x**。
  - C1 / C2 / C3 基准：C2 逐字节一致，本地对端 C1 `<15 ms` p95，C3 吞吐超过 `2,000 chunks/s`；收到 `Done` 后立即刷新页面不丢尾段输出。
- 桌面与浏览器/LAN 真机实测：纯问答、bash/edit 后回滚、流式中途取消、完成后立即重载。
