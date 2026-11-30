# noexp 术语表与错误码前缀参考（Glossary）

本文档与 `docs/repair-plan.md` 第 3 节（命名规范）和第 7.1 节（错误码前缀）保持单一事实来源对齐：**一个概念，代码里一个名字，界面上一个说法**。

> 界面禁止出现 `Prism`、`harness`、`HITL`、`offload` 等废弃旧名或内部术语（由 `pnpm check` 强制校验）。

---

## 1. 核心概念命名表（共 29 项：第 3 节 27 项概念 + 系统名与内置浏览器专名）

| # | 中文概念 | 代码名 | 界面说法 | 废弃的旧名 | 说明 |
|---|---|---|---|---|---|
| 1 | 系统名 | `noexp` | `noexp` | `Prism` | 产品与包名统一为 `noexp` |
| 2 | 内置浏览器 | `ego-browser` | `ego lite` | — | 界面与文档统一直称 `ego lite` |
| 3 | 运行：一次发送到终止的全过程 | `Run` | — | `harness`、`session` | 单次完整执行生命周期 |
| 4 | 轮：一次模型请求及其回复 | `Turn` | — | `step` | 单次模型调用往返 |
| 5 | 尝试：一轮的一次 HTTP 请求 | `Attempt` | — | `retry`、`self-heal` | 网络重试中的单次请求 |
| 6 | 步：一次工具调用 | `Step` | — | — | 一轮中的单次工具执行 |
| 7 | 终止状态 | `Outcome` | — | — | Run 结束时的唯一终态 |
| 8 | 智能体：模板、工具清单、限额 | `Agent` | 角色 | — | 内置 5 角色（调研/操作/构建/验收/通用）及自定义角色 |
| 9 | 委派：把一件事交给子 agent | `delegate` | — | `task`、`dispatch` | 通过 `delegate` 工具启动隔离子运行 |
| 10 | 工具 | `Tool` | 工具 | — | 内置能力、插件、检索、委派统一为 `Tool` |
| 11 | 插件 | `Plugin` | 插件 | — | 本地 MCP stdio 扩展进程 |
| 12 | 护栏 | `Guard` | 安全规则 | `guardrail`、`redline` | 执行前与执行后风险判定 |
| 13 | 问用户 | `Ask` | 需要你确认 | `HITL`、`approval`、`consent` | 统一确认关口 `AskGate` 与确认卡片 |
| 14 | 网关 | `Gateway` | 网关 | `API` | 模型与向量服务接入端点 |
| 15 | 技能 | `Skill` | 技能 | `preset`、`scenario` | 面向任务的 L3 提示模板 |
| 16 | 已保存输出 | `StoredOutput` | 已保存的完整输出 | `offload`、`ref` | 超长工具输出与证据引用落盘 |
| 17 | 浏览会话 | `BrowserSpace` | 浏览会话 | — | 对应 `ego lite` 的 `TaskSpace`（界面直称 `ego lite`） |
| 18 | 页面 | `BrowserPage` | 页面 | `Space` | 浏览会话内的单个网页/标签页 |
| 19 | 对话 | `Conversation` | 对话 | `thread`、`chat`、`session` | 独立消息树与挂载配置容器 |
| 20 | 消息 | `Message` | 消息 | `node` | 对话树中的单条消息记录 |
| 21 | 分支 | `Branch` | 版本 | `sibling` | 同一父消息下的多版本回复 |
| 22 | 排除出上下文 | `excluded` | 不发给模型 | `mute` | 标记单条消息不参与提示词编译 |
| 23 | 产物 | `Artifact` | 预览 | `Live Studio`、`stage` | 可隔离沙箱渲染的 HTML/SVG/TSX/Mermaid 产物 |
| 24 | 记忆宫殿：一个独立的记忆库 | `Palace` | 记忆宫殿 | — | 物理隔离的独立记忆库（SQLite 或 Qdrant） |
| 25 | 房间：宫殿里的一个分区 | `room` | 房间 | — | 宫殿内的主题分区标签 |
| 26 | 记忆：一条可检索的内容，带来源 | `Memory` | 记忆 | `RAG`、`rolling summary` | 带来源元数据与防注入标记的持久化条目 |
| 27 | 上下文预算 | `ContextBudget` | 上下文占用 | `token budget` | 按 L1–L7 分层分配的窗口预算 |
| 28 | 压缩 | `compaction` | 压缩 | `compact`、`offload` | 4 级自动上下文压缩机制 |
| 29 | 通知 | `Notice` | — | `event` | 广播型非关键界面刷新信号 |

---

## 2. 错误码前缀表（§7.1，共 15 个模块）

每个 `AppError` 均带固定模块前缀与编号（例如 `NET-0102`），并按 `UserFixable`（用户可修复）、`Transient`（可重试）或 `Bug`（程序缺陷）分类：

| 前缀 | 所属模块 | 典型职责 |
|---|---|---|
| `STO` | 存储、密钥 | SQLite 迁移/读写、系统钥匙串与降级密钥文件 |
| `NET` | 模型、向量化、上报 | OpenAI/Anthropic 网关流式调用、Embeddings、Qdrant HTTP、远程上报 |
| `BRW` | `ego lite` | 浏览器进程探针、`TaskSpace` 控制权状态机、动作执行与取消 |
| `SSH` | OpenSSH | 主机配置解析、指纹信任校验、远端命令执行与中断 |
| `PLG` | 插件 | MCP stdio 进程生命周期、清单与入口 SHA-256 校验、工具调用 |
| `RUN` | 运行与循环 | 状态机转移、限额守卫、取消信号、运行轨迹写入 |
| `PRM` | 提示词 | L1–L7 模板编译、不可信边界隔离、增强提示词 |
| `MEM` | 记忆宫殿 | 宫殿隔离检索、混合融合、索引重建、防注入沉淀 |
| `GRD` | 护栏与问用户 | 固定/默认/用户规则求值、SSRF 站点策略、`AskGate` 队列 |
| `TOL` | 工具与委派 | 工具参数校验、`request_capability`、`delegate` 子运行与证据核验 |
| `APP` | 装配、通知、日志 | 依赖装配、`Command` 分发、`Notice` 广播、日志安装、`diagnose` 自检 |
| `SRV` | HTTP 壳 | 本机 HTTP 服务监听、一次性令牌换 Cookie、CSRF、SSE 流 |
| `IPC` | 桌面壳 | Tauri 命令桥接与事件转发 |
| `UI` | 前端 | React 视图与前端交互错误（后接功能名） |
| `CTX` | 上下文与压缩 | 窗口预算估算、模型校准系数、四级压缩与段恢复 |
