# P0 车道审计与基线复核

复核日期为 2026-12-01，时间均为上海当地时间。三份新记分卡覆盖 A、B、C、H、G、E 六组，覆盖范围小于卡 0。P0 完整验收仍有缺项。

## 工作树与合并复核

| 工作树 | 初次与结束时的 HEAD | 初次状态 | 最近文件写入 |
|---|---|---|---|
| main | `65fd03308c5e43e852c708c4dfa4d8f58511e0e6` | 3 份既存规划文档有修改，另有卡 0 未跟踪证据 | — |
| card1-a | `1b2a4bf190d0e4dce12cdd0b77c6645f1cf0eddf` | 干净 | 13:24:41 |
| card1-b | `65fd03308c5e43e852c708c4dfa4d8f58511e0e6` | 仅有 5 条既存未跟踪证据路径 | 12:57:20 |
| card1-c | `d567e4e93e568ae32402c5224251547faf14190a` | 干净 | 13:16:03 |

13:36 首次检查时，三条车道近五分钟内均无写入。进程工作目录和命令行未发现车道执行者。规划文档在 P0 期间由规划方修订。card1-b 的未跟踪路径详见 [state.txt](<p0-evidence/state.txt>)。

| merge-tree 输入 | 退出码 | 树对象 |
|---|---:|---|
| `card1-a card1-c` | 0 | `c7c1f02dc66fe2b5e5b82ad9f352bd3e9dad27ea` |
| `main card1-a` | 0 | `ae03fb45cfc76aefcda8a234ea643684ff5d8c52` |
| `main card1-c` | 0 | `67193d493fa3a9833908dc0af6763019e8cf21c1` |
| `--merge-base=main card1-a card1-c` | 0 | `c7c1f02dc66fe2b5e5b82ad9f352bd3e9dad27ea` |

main 是两个车道的共同祖先，三份未提交规划文档的路径与两个车道相对于 main 的修改没有交集。本次没有创建合并提交。结束时 main 的已跟踪差异仅在文档，三条车道均无已跟踪差异，四处均无暂存项。card1-a、card1-c 各新增本轮两份未跟踪记分卡，card1-b 保留原有未跟踪证据。

## 检查与完整测试

三处原工作树的 `pnpm check` 均退出 0，最后一行均为 `Summary: 0 error(s), 0 warning(s) across 8 checks.`。完整测试在私有临时副本使用卡 0 的隔离配置运行，逐一核对了 HEAD 和全部已跟踪文件的差异。副本保留原依赖，Rust 构建输出、测试缓存和临时数据库均使用临时路径。为防止 pnpm 按新路径重装依赖，包状态校验采用 warn 并启用离线模式。首次临时副本因 pnpm 重建依赖导致 main 启动失败（127），修正副本设置后才得到下表结果。

| 代码与环境 | pnpm test 退出码 | Node 通过 / 失败 | Rust 通过 / 失败 / 忽略 |
|---|---:|---:|---:|
| main | 0 | 110 / 0 | 246 / 0 / 1 |
| card1-a | 0 | 110 / 0 | 252 / 0 / 1 |
| card1-c | 101 | 110 / 0 | 246 / 2 / 1 |
| card1-c，显式测试模式与文件密钥后端 | 0 | 110 / 0 | 252 / 0 / 1 |

card1-c 默认环境的两项失败位于存储层初始化与旧数据库迁移测试。它们触发了密钥后端的测试保护。复跑使用车道已有的 `NOEXP_TEST_MODE=1`、`NOEXP_SECRET_BACKEND=file`。[p0-std-tests.json](<p0-std-tests.json>) · [p0-card1c-std-file-backend.json](<p0-card1c-std-file-backend.json>)

## 必过项对照

原执行者从 13:38:32 开始的全组 main 基准在进入 J 组后出现 `unhandled rejection: Error: socket hang up`，没有生成 JSON 或 Markdown。计划已记录隔离环境限制 J 组访问进程列表，本次日志只直接证实了连接中断。[bench-p0-main.log](<p0-evidence/bench-p0-main.log>)

下表只列对应 JSON 中实际存在的必过项。新卡均使用现有构建、卡 0 隔离配置与默认阈值，逐份串行运行。D、I、F、P 含运行时权限绕过或跨存储访问复现，本轮未重跑这些整组。J 未纳入补测，卡 0 的参考 JSON 同样没有 J 组。

| 项目 | $BASE | p0-main | p0-card1a | p0-card1c |
|---|---|---|---|---|
| A2 | PASS | PASS | PASS | PASS |
| A3 | PASS | PASS | PASS | PASS |
| A4 | PASS | PASS | PASS | PASS |
| D1 | PASS | 未测 | 未测 | 未测 |
| D2 | PASS | 未测 | 未测 | 未测 |
| D3 | PASS | 未测 | 未测 | 未测 |
| D4 | PASS | 未测 | 未测 | 未测 |
| D5 | PASS | 未测 | 未测 | 未测 |
| D6 | PASS | 未测 | 未测 | 未测 |
| D8 | FAIL | 未测 | 未测 | 未测 |
| D7 | PASS | 未测 | 未测 | 未测 |
| B1 | PASS | PASS | PASS | PASS |
| B2 | PASS | PASS | PASS | PASS |
| B10 | PASS | PASS | PASS | PASS |
| B8 | FAIL | FAIL | FAIL | PASS |
| B9 | FAIL | FAIL | FAIL | PASS |
| B0 | PASS | PASS | PASS | PASS |
| C2 | FAIL | PASS | PASS | PASS |
| I1 | PASS | 未测 | 未测 | 未测 |
| I2 | FAIL | 未测 | 未测 | 未测 |
| I3 | PASS | 未测 | 未测 | 未测 |
| I4 | FAIL | 未测 | 未测 | 未测 |
| I6 | FAIL | 未测 | 未测 | 未测 |
| F2 | PASS | 未测 | 未测 | 未测 |
| F3 | FAIL | 未测 | 未测 | 未测 |
| F4 | PASS | 未测 | 未测 | 未测 |
| H2 | PASS | PASS | PASS | PASS |
| G2 | PASS | PASS | PASS | PASS |
| 通过 / 失败 / 跳过 | 20 / 8 / 0（共 28） | 10 / 2 / 0（共 12） | 10 / 2 / 0（共 12） | 12 / 0 / 0（共 12） |

- p0-main 运行于 2026-12-01 13:49:20 至 2026-12-01 13:54:30，二进制 SHA-256 前 12 位为 `596812d1393f`，无较新的 Rust 源文件。与卡 0 共有 12 项，已测项回退为 0。另有 16 个基线必过项缺测，其中 11 个在基线为 PASS。计划中的全量回归检查因此无法通过。[latest-p0-main.md](<latest-p0-main.md>) · [2026-12-01T05-49-20-p0-main.json](<2026-12-01T05-49-20-p0-main.json>)
- p0-card1a 运行于 2026-12-01 13:54:30 至 2026-12-01 13:59:41，二进制 SHA-256 前 12 位为 `5a77ba776ce6`，无较新的 Rust 源文件。与卡 0 共有 12 项，已测项回退为 0。另有 16 个基线必过项缺测，其中 11 个在基线为 PASS。计划中的全量回归检查因此无法通过。[latest-p0-card1a.md](<../../.worktrees/card1-a/bench/results/latest-p0-card1a.md>) · [2026-12-01T05-54-30-p0-card1a.json](<../../.worktrees/card1-a/bench/results/2026-12-01T05-54-30-p0-card1a.json>)
- p0-card1c 运行于 2026-12-01 13:59:41 至 2026-12-01 14:01:50，二进制 SHA-256 前 12 位为 `4030baed913f`，无较新的 Rust 源文件。与卡 0 共有 12 项，已测项回退为 0。另有 16 个基线必过项缺测，其中 11 个在基线为 PASS。计划中的全量回归检查因此无法通过。[latest-p0-card1c.md](<../../.worktrees/card1-c/bench/results/latest-p0-card1c.md>) · [2026-12-01T05-59-41-p0-card1c.json](<../../.worktrees/card1-c/bench/results/2026-12-01T05-59-41-p0-card1c.json>)

计划中的比较命令对三份新卡均退出 1。它对缺失的 11 个基线 PASS 项输出 `REGRESSED: D1 D2 D3 D4 D5 D6 D7 I1 I3 F2 F4`。逐行核对 JSON 后，这 11 行在新卡中均缺席。已有实测行中，main 和 card1-a 仍失败的是 B8、B9，card1-c 没有失败项。

卡 0 基准为 [2026-12-01T04-50-57-card0-benchmark-core.json](<2026-12-01T04-50-57-card0-benchmark-core.json>)。各次启动时的并发检查、结束时间和退出码见 [p0-serial-runs.json](<p0-serial-runs.json>)。C8 使用原程序的进程内存读数，隔离环境出现的 0 MB 不作为有效通过。

## 车道提交声称

card1-a 的四份历史记分卡记录了下列五项均为 PASS。六个修复的历史记分卡都在提交前带有工作树修改，JSON 里的 HEAD 为各自上一提交。本轮另以当前 HEAD 上真实的 Rust 测试、临时 SQLite 存储和无破坏性的本地工具调用核实相关行为。表中注明核验层级。I6b 在车道注册为 extra。

| 车道与提交 | 项目 | 本轮依据 | 与声称对照 |
|---|---|---|---|
| card1-a `8d7d417` | I2 | 当前命令分类回归测试 | 一致（分类层，整组未测） |
| card1-a `51bd60a` | I4 | 当前授权回归测试与无害命令的授权卡检查 | 一致（授权卡与分类层，整组未测） |
| card1-a `186f9e3` | I6 | 正控允许创建临时标记，保存拒绝规则后对应标记未创建 | 一致（单项实测） |
| card1-a `186f9e3` | I6b | 仅在私有临时库中令规则表不可读，验证返回 GRD-012 且标记未创建 | 一致（单项实测） |
| card1-a `f325344` | F3 | 当前 Rust 测试核对标识到独立文件的映射，以及旧库迁移 | 一致（存储层，整组未测） |
| card1-c `6ba5aa0` | B8 | 当前 P0 记分卡 PASS | 一致 |
| card1-c `df40f83` | B9 | 当前 P0 记分卡 PASS | 一致 |

补充单项证据见 [p0-card1a-guard-controls.json](<p0-card1a-guard-controls.json>)。

## 独立 C2 与钥匙串

独立 C2 于 13:38:06 至 13:38:20 在 main 运行。随后原执行者于 13:38:32 启动全组基准，两者无重叠。

| 发送方式 | 增量事件 | 实时字节 / 已发送字节 | 落库字节 | 实时与落库逐字节一致 | 滞后信号 |
|---|---:|---:|---:|---|---:|
| 突发 | 5000 / 5000 | 69315 / 69315 | 69315 | 是 | 0 |
| 匀速 | 5000 / 5000 | 69315 / 69315 | 69315 | 是 | 0 |

C2 的独立 JSON 和 Markdown 均保留原 SHA-256。[2026-12-01T05-38-06-p0-c2.json](<2026-12-01T05-38-06-p0-c2.json>) · [latest-p0-c2.md](<latest-p0-c2.md>)

本次钥匙串查询退出 0，服务名 `ai.noexp.workspace` 的匹配数为 **0**。这是单次计数。本轮没有清理钥匙串，也没有访问密钥内容。原执行者另行记录的起始计数同为 0。[keychain-start.json](<p0-evidence/keychain-start.json>)

本次审计没有执行桌面、真实网关或远端 SSH 人工验收。当前进程环境未设置 `NOEXP_ACCEPT_SSH_HOST`。
