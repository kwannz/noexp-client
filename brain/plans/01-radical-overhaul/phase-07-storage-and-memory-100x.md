# 阶段 7：存储、投影 FTS5 与记忆宫殿 50x 到 1000x 提速

返回 [[plans/01-radical-overhaul/overview]]

## 目标

优化留存的两层存储、记忆宫殿双后端、冷启动链路以及工作区文件树与 Diff 查询：直接在 `SessionIndexProjection` 内一次性构建 FTS5 搜索索引（零返工），消除 O(N) Qdrant 全库拉取与嵌入式宫殿中文 `LIKE` 全表扫描，达成 **50x 到 1000x** 检索提速，阶段末诚实产品代码累计控制在 **`<= 69,100` 行**。

## 改动内容

- **在 `SessionIndexProjection` 中一次性构建 FTS5 搜索与元数据索引（`crates/store/src/pi_sessions.rs`、`conversations.rs`）：**
  - 由 `pi` JSONL 增量游标驱动维护 SQLite FTS5 `trigram` 虚拟表（支持 `rebuild_all()` 全量无损重建），取代全库 `instr(lower(...))` 扫描以加速全局搜索（`C4`）。
  - 补建 `conversations(updated_at DESC, created_at DESC)` 覆盖索引与 `run_trace(parent_run_id)` 索引，并将 trace 查询切换至 `lock_read_conn()`。
  - 为大型 `pi` JSONL 对话增加尾部窗口分页读取（`limit`、`beforeEntryId`），对话树 DTO 仅传输 `activePathIds` 不再重复序列化完整节点数组。
- **记忆宫殿 100x 到 1000x 索引与并发改造（`crates/net/src/qdrant.rs`、`crates/store/src/memory/embedded.rs`）：**
  - **Qdrant：** 用服务端全文 payload 索引（`field_schema: "text"` 加 `match.text` 过滤）或向量检索替代每轮 `scroll_all()` 全库分页下载；`list()` 改为按需游标分页；按 `(endpoint, collection)` 缓存 `ensure_collection`。
  - **嵌入式 SQLite 宫殿：** 新增 FTS5 `trigram` 索引消除中文 `LIKE` 全表扫描，新增 `idx_memories_created_at`，显式配置 `PRAGMA synchronous = NORMAL`、`cache_size`、`mmap_size`、`busy_timeout`，并将全局单一 `admission` 互斥锁拆分为按宫殿独立读写并发。
- **冷启动加速与只读连接池（`crates/store/src/sqlite.rs`、`crates/app/src/wiring.rs`、`crates/desktop/src/lib.rs`）：**
  - 开启 `PRAGMA mmap_size`（256 MiB），用轻量只读 SQLite 连接池替代单把 `Mutex<Connection>` 读锁。
  - 将 5 条启动恢复查询合并为 1 个事务，将 `cleanup_orphaned_worktrees_sync` 移至端口绑定后的后台异步任务，避免冷启动阻塞于 `git`。
- **工作区文件树与 `structured_diff` 加速（`crates/app/src/dispatch_files.rs`、`crates/drivers/src/workspace_git/diff.rs`）：**
  - 目录展开（`list_workspace_entries`）改为局部路径 `git status` 或带失效机制的 TTL 缓存，不再每次点击文件夹都扫全仓 `git status -uall`。
  - 用直接 `git diff HEAD` 加 `ls-files --others`（或 `gix`）精简 `structured_diff`，消除多余临时索引 `read-tree`/`write-tree` 与双次 `.git/index` 哈希计算。

## 关键数据结构

- `SessionSearchFts`（SQLite FTS5 `trigram` 虚表）：由 `SessionProjectionCursor` 增量维护，与第二层元数据解耦。
- `TranscriptWindow`（线协议 DTO）：`{ sessionId, entries: Map<id, Entry>, activeBranchIds: Vec<String>, nextBeforeId?: String }`。
- `PalaceSearchRequest`（`crates/kernel/src/memory.rs`）：`{ query, limit, cursor? }`，统一服务于 Qdrant 服务端索引与嵌入式 `trigram` FTS5。

## 验证方式

### 静态检查
- `pnpm check` 21/21 通过；`pnpm gen:bindings` 零 `bigint`；`node scripts/metrics.mjs` 确认诚实产品代码 **`<= 69,100` 行**（Phase 6 与 Phase 7 合计净增 `<= +400` 行）。

### 运行时验证
- 运行 `verify-this` 同机对照：
  - C4（200+ 对话 / 10k 消息全局搜索）：**>= 50x** 提速（亚毫秒级 p95 对比 16.4 ms 基线）。
  - Qdrant 10k 条记忆召回（本地环回 Qdrant 对端）：**>= 100x** 提速（1 次服务端索引查询对比 10 页 `scroll_all`）。
  - 嵌入式宫殿 10k 条中文召回：**>= 20x 到 100x** 提速。
  - A1 冷启动与 C5/C6/C8 大历史（900k tokens）：启动耗时下降、JSON 体积减半且 RSS 稳定受控。
- 桌面与浏览器/LAN 真机实测：中英文全局搜索、超长历史加载、深层文件夹展开、记忆宫殿召回与 `ReviewPane` 差异刷新（成功、空态、错误态）。
