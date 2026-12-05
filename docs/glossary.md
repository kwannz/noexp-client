# noexp 术语表与错误码前缀参考（Glossary）

术语用于代码与三语界面。本文解释名称。行为契约、实现和验收状态分别见[执行手册 CURRENT](repair-plan.md#current-contract)与[集成进度](integration-progress.md#current-status)。

> 界面禁止出现 `Prism`、`harness`、`HITL`、`offload` 等废弃旧名或内部术语（由 `pnpm check` 强制校验）。

---

## 1. 核心概念命名表

| # | 中文概念 | 代码名 | 界面说法 | 废弃的旧名 | 说明 |
|---|---|---|---|---|---|
| 1 | 系统名 | `noexp` | `noexp` | `Prism` | 产品与包名统一为 `noexp` |
| 2 | 内置浏览器 | `ego-browser` | `ego lite` | — | 界面与文档统一直称 `ego lite` |
| 3 | 运行：一次发送到终止的全过程 | `Run` | — | `harness`、`session` | 单次完整执行生命周期 |
| 4 | 轮：一次模型请求及其回复 | `Turn` | — | `step` | 单次模型调用往返 |
| 5 | 尝试 | `Attempt` | — | `retry`、`self-heal` | 一轮内一次生成请求，可通过 HTTP 或 WebSocket 发送 |
| 6 | 步：一次工具调用 | `Step` | — | — | 一轮中的单次工具执行 |
| 7 | 终止状态 | `Outcome` | — | — | Run 结束时的唯一终态 |
| 8 | 智能体：模板、工具清单、限额 | `Agent` | 角色 | — | 内置 8 个预设职位（研究员、构建者、操作员、审核员、通用助手、研究科学家、软件工程师、运维专家，见方案 6.1）及自定义角色 |
| 9 | 委派：把一件事交给子 agent | `delegate` | — | `task`、`dispatch` | 通过 `delegate` 工具启动隔离子运行 |
| 10 | 工具 | `Tool` | 工具 | — | 内置能力、插件、检索、委派统一为 `Tool` |
| 11 | 插件 | `Plugin` | 插件 | — | 本地 MCP stdio 扩展进程 |
| 12 | 护栏 | `Guard` | 安全规则 | `guardrail`、`redline` | 执行前与执行后风险判定 |
| 13 | 问用户 | `Ask` | 需要你确认 | `HITL`、`approval`、`consent` | 统一确认关口 `AskGate` 与确认卡片 |
| 14 | 模型网关 | `Gateway` | 网关 | `API` | 编译时固定的 NOEXP 网关（官方或灰度，[ADR-016](integration-progress.md#adr-016)）；可选模型为最近一次成功同步的模型目录中的对话模型（不含 `gpt-image*` 图像模型），默认 `gpt-6.1-terra`，见 [ADR-013](integration-progress.md#adr-013)；群成员各自从同一目录选模型（[GC-01](repair-plan.md#gc-01)）。目录查询、Responses 两种传输与凭据边界见 [GW-01](repair-plan.md#gw-01) |
| 15 | 技能 | `Skill` | 技能 | `preset`、`scenario` | 面向任务的 L3 提示模板 |
| 16 | 已保存输出 | `StoredOutput` | 已保存的完整输出 | `offload`、`ref` | 超长工具输出与证据引用落盘 |
| 17 | 浏览会话 | `BrowserSpace` | 浏览会话 | — | 对应 `ego lite` 的 `TaskSpace`（界面直称 `ego lite`） |
| 18 | 页面 | `BrowserPage` | 页面 | `Space` | 浏览会话内的单个网页/标签页 |
| 19 | 对话 | `Conversation` | 对话 | `thread`、`chat`、`session` | 独立消息树与挂载配置容器 |
| 20 | 消息 | `Message` | 消息 | `node` | 对话树中的单条消息记录 |
| 21 | 分支 | `Branch` | 版本 | `sibling` | 同一父消息下的多版本回复 |
| 22 | 排除出上下文 | `excluded` | 不发给模型 | `mute` | 标记单条消息不参与提示词编译 |
| 23 | 产物 | `Artifact` | 预览 | `Live Studio`、`stage` | 可隔离沙箱渲染的 HTML/SVG/TSX/Mermaid 产物 |
| 24 | 记忆宫殿 | `Palace` | 记忆宫殿 | — | 独立的记忆库，保有来源、分区和实际检索结果。SQLite 和 Qdrant 是存储后端 |
| 25 | 房间：宫殿里的一个分区 | `room` | 房间 | — | 宫殿内的主题分区标签 |
| 26 | 记忆：一条可检索的内容，带来源 | `Memory` | 记忆 | `RAG`、`rolling summary` | 带来源元数据与防注入标记的持久化条目 |
| 27 | 上下文预算 | `ContextBudget` | 上下文占用 | `token budget` | L1–L7 提示内容的内部预算。展示估算时标明来源，目录窗口与网关实报用量分别取其实际字段 |
| 28 | 压缩 | `compaction` | 压缩 | `compact`、`offload` | 用模型摘要替换较早的对话，原文保留、可一键恢复 |
| 29 | 通知 | `Notice` | — | `event` | 广播型非关键界面刷新信号 |
| 30 | 推理强度 | `ReasoningEffort` | 推理强度 | `thinking budget` | Terra 的五档原值为 `low`、`medium`、`high`、`xhigh`、`max`。“默认”省略推理字段。见 [GW-01](repair-plan.md#gw-01) |
| 31 | 辅助生成任务 | `ModelStreamRequest::auxiliary` | 优化提示词、压缩上下文、生成提交说明、生成分支名、生成标题 | 辅助模型、`AuxiliaryModel`、`text_gen_model` | 通过同一模型入口使用固定 Terra 和默认推理强度。界面使用相应任务名称 |
| 32 | 并行对比 | `PromptFanout` | 并行对比 | `arena` | 同一提示词发起 2–4 个独立运行，各候选可选最近一次同步目录中的不同模型，各用独立 Git 工作树，可审查与合回选中的候选。见 [GW-01](repair-plan.md#gw-01) |
| 33 | 生命周期钩子 | `LifecycleHook` | 生命周期钩子 | `git hook` | R16：在 `pre_tool`/`post_edit`/`pre_commit`/`post_turn` 触发、受 R1 沙箱与 M3 护栏约束的轻量命令 |
| 34 | 工作区 | `Workspace` | 工作区 | `project_dir` | 对话绑定的真实目录。现有目录直接使用，普通工作区可按需建立，Git 隔离工作树用于专门的并行场景。见 [WS-01](repair-plan.md#ws-01) |
| 35 | 存档点 | `Checkpoint` | 存档点 | `snapshot` | 非破坏性 git 检查点，用于计划批准前、轮次前或合并前保护工作区以支持一键退回 |
| 36 | 工作流计划 | `WorkflowPlan` | 计划 | `todo_plan` | 规划模式经 `submit_plan` 提交、审批后注入 L3 并由 `update_plan_step` 回填证据的结构化步骤表 |
| 37 | 侧面聊天 | `Conversation`、`ForkConversation` | 侧面聊天 | — | 从选定消息分出的关联对话，拥有独立输入、运行与历史，可明确回传内容。上下文与目录边界见 [SIDE-01](repair-plan.md#side-01) |
| 38 | 群成员 | `Bot` | 群成员 | `agent`、`participant` | 群聊对话里绑定一个模型、角色、推理强度和自己记忆宫殿的发言者。见 [GC-01](repair-plan.md#gc-01)、[GC-02](repair-plan.md#gc-02) |
| 39 | 灰度版 | `GATEWAY_IS_GRAY`、`gatewayGray` | Gray / 灰度版 / 灰度版 | 测试版、beta 版 | 用 `gray` 特性编译、只连灰度网关 `pro.noexp.net` 的构建，本地数据目录与正式版分开，界面始终显示标识。见 [ADR-016](integration-progress.md#adr-016) |
| 40 | 命令行与逐行协议 | `noexp`、`RpcInboundFrame`、`RpcOutboundFrame` | 命令行 | — | server crate 内的原生壳层，复用 AppContext；JSONL 即每行一个 JSON 对象，日志写 stderr，审批和取消仍走共享内核。见 [P9-CLI](fix-ledger.md#p9-cli) |

---

## 2. 错误码前缀表（§7.1，共 26 个模块：原 15 个 + 规划方修订 2026-12-01：U23 补齐 10 个代码现存前缀 + INFRA-06 新增 `PRC`）

每个 `AppError` 均带固定模块前缀与编号（例如 `NET-0102`），并按 `UserFixable`（用户可修复）、`Transient`（可重试）或 `Bug`（程序缺陷）分类：

| 前缀 | 所属模块 | 典型职责 |
|---|---|---|
| `STO` | 存储、密钥 | SQLite 迁移/读写、系统钥匙串与降级密钥文件 |
| `NET` | 网络连接 | NOEXP Responses 传输、目录发现及 Qdrant 网络访问。M9 设备配对和 HTTP 壳使用 `SRV` |
| `BRW` | `ego lite` | 浏览器进程探针、`TaskSpace` 控制权状态机、动作执行与取消 |
| `SSH` | OpenSSH | 主机配置解析、指纹信任校验、远端命令执行与中断 |
| `PLG` | 插件 | MCP stdio 进程生命周期、清单与入口 SHA-256 校验、工具调用 |
| `RUN` | 运行与循环 | 状态机转移、限额守卫、取消信号、运行轨迹写入 |
| `PRM` | 提示词 | L1–L7 模板编译、不可信边界隔离、增强提示词 |
| `MEM` | 记忆宫殿 | 宫殿隔离、真实关键词检索、存储与索引维护、防注入沉淀 |
| `GRD` | 护栏与问用户 | 固定/默认/用户规则求值、SSRF 站点策略、`AskGate` 队列 |
| `TOL` | 工具与委派 | 工具参数校验、`request_capability`、`delegate` 子运行与证据核验 |
| `APP` | 装配、通知、日志 | 依赖装配、`Command` 分发、`Notice` 广播、日志安装、`diagnose` 自检 |
| `SRV` | HTTP 壳 | 本机 HTTP 服务监听、自动签发会话 Cookie、CSRF、SSE 流（无口令，见 ADR-011） |
| `IPC` | 桌面壳 | Tauri 命令桥接与事件转发 |
| `UI` | 前端 | React 视图与前端交互错误（后接功能名） |
| `CTX` | 上下文与压缩 | 窗口预算（网关实报用量加估算）、摘要压缩与段恢复 |
| `PRC` | 子进程边界 | `crates/drivers/src/process.rs` 的子进程启停：启动失败（`PRC-001`）、超时（`PRC-002`）、取消（`PRC-003`）、等待或管道失败（`PRC-004`）、输出超过上限被截断（`PRC-005`）；超时、取消与句柄释放时整棵进程树一起终止 |
| `SPK` | 本地配音 | CREAO-09 用本机语音引擎生成 WAV：配置的引擎不存在（`SPK-001`）、找不到引擎（`SPK-002`）、平台不支持（`SPK-003`）、文稿为空/超长/含 NUL 或 `[[`、`]]`（`SPK-004`）、已有一次生成在进行（`SPK-005`）、引擎失败退出（`SPK-006`）、没有可用或可听的 16 位 PCM 音频（`SPK-007`）、音频超过 12 MiB（`SPK-008`） |
| `STT` | 离线转写 | CREAO-15 用本机 whisper.cpp 把音频转成文字：配置的程序不存在（`STT-001`）、找不到 `whisper-cli`（`STT-002`）、没有配置或找不到模型文件（`STT-003`）、音频不是 40 秒以内的 16 kHz 单声道 16 位 PCM WAV 或不是合法 base64（`STT-004`）、已有一次转写在进行（`STT-005`）、程序失败退出（`STT-006`）、程序没有写出转写结果（`STT-007`） |
| `VID` | 视频导出 | CREAO-14 用本机 FFmpeg 把视频工作室的图片编码成 MP4：配置的程序不存在（`VID-001`）、找不到 ffmpeg（`VID-002`）、列不出编码器或没有 libx264/mpeg4（`VID-003`）、图片数或时长超出范围、帧不是 1280×720 的 PNG 或不是合法 base64、导出不存在或不完整（`VID-004`）、已有一次导出在进行（`VID-005`）、FFmpeg 失败退出（`VID-006`）、没有写出 MP4 或超过 48 MiB（`VID-007`） |
| `TRM` | 本地终端与沙箱 | 终端进程启停/取消/超时、R1 操作系统级沙箱（`TRM-020` 不可用拒绝、`TRM-021` 单次豁免、`TRM-022` 临时目录、`TRM-023` 路径校验） |
| `GIT` | 工作区 Git 操作 | 仓库探测、状态/差异查询、工作树创建与清理、存档点创建与回滚（`GIT-001`–`GIT-012`） |
| `SCH` | 定时任务调度 | 5 字段 Cron 表达式解析、持久调度循环、任务超时与异常终止（`SCH-002`–`SCH-012`）；CREAO-16 配置版本恢复：读取版本后任务又被修改（`SCH-013`）、所选版本已是当前配置（`SCH-014`） |
| `WKS` | 工作区文件与工具 | 工作区绑定、路径读写、5 MiB 读上限（`WKS-011`）、局部编辑未命中/非唯一（`WKS-020`/`WKS-021`） |
| `WFL` | 工作流与计划审批 | 计划保存、批准前存档点创建门禁、阶段推进、已批准计划的执行与验证命令执行（`WFL-001`–`WFL-012`） |
| `TSK` | 待办与层次任务 | 待办/任务树持久化、环路检测与进度聚合（`TSK-001`–`TSK-011`） |
| `MON` | 活动监控与反馈 | 活动摘要统计、诊断反馈收集与脱敏工单记录（`MON-001`–`MON-004`） |
| `TRC` | 运行轨迹记录 | 运行/终端/工作流轨迹落库与回溯告警（`TRC-002`–`TRC-004`） |
| `VER` | 版本与变更记录 | 版本号校验与发布元信息检查（`VER-002`）；委派核验器结论解析失败（`VER-001`） |
| `CAP` | 能力请求 | 运行期按需申请额外能力（`request_capability`）校验与审计（`CAP-010`） |
| `MDL` | 模型目录 | 可选模型校验：目录未同步时只接受默认模型（`MDL-001`），已同步时只接受目录中的对话模型（`MDL-002`），见 ADR-013 |
| `ACC` | NOEXP 账户 | 系统启动器拒绝打开的地址（`ACC-117`：非 https、非本构建网关的主机或端口、带用户信息、测试模式）、浏览器打不开（`ACC-116`）；登录与设备 Key 的错误码随 ACCT-01 后续各项加入 |
| `CFG` | 配置值校验 | 环境变量取值非法（`CFG-001`）；API 密钥含空白或换行（`CFG-002`）、超过 256 字符（`CFG-003`），均不保存 |

> 规划方修订 2026-12-01：U23 — 严格保留原 29 项概念与 15 个错误码前缀，追加 R13–R16 / 工作区规划核心概念 7 项与 `crates/` 现存未登记错误码前缀 10 个。
