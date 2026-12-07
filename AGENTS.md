# noexp 工程规则（领域与判断红线）

> **权威与下游**：本仓是客户端唯一权威；`sub2api/clients/noexp` 只按文件树同步，排除 `bench/results/`；共用契约仅在 `sub2api/docs/noexp-client/` 维护。

## 真实性与防虚构
- 数字、状态与文案来自真实数据源，拿不到就明说；禁止假数据、假功能、生产替身。文档宣称必须与代码一致。
- 测试执行真实代码路径、SQLite、Git、终端和插件进程；仅无法本地运行的外部对端可用测试/bench 内真实套接字协议程序替代。禁止源码字符串断言和恒真断言。自动化使用临时目录与显式配置，不写用户真实数据、钥匙串、浏览器或 SSH 主机；SSH 自动化仅连本机或容器。

## 复用、边界与错误处理
- 先找现有实现；同一能力、资源与入口只有一份（AskGate、ModelClient::stream_turn、日志、工具注册表），用完释放。crate 只依赖 kernel；features 零横向引用；共享逻辑提公共层或注入，禁止复制。
- 不吞错、不静默降级；退化须告知用户并记日志；不新增无产品调用者的公开项。

## 关键架构与凭据红线
- **ADR-011**：Web/局域网免口令解锁，保留 HttpOnly Cookie、X-Noexp-Csrf、Host/Origin 校验。
- **ADR-014**：草稿仅存纯文本；写文件运行时拒绝回滚、撤销、提交；重启不恢复 SSH 转发；M10 不引入账号/组织层级。
- **ADR-017 / STO-NO-KEYCHAIN-01**：凭据仅存应用数据目录 `.noexp_secret`，按网关源分槽，同目录数据库共用，锁内重读、原子替换并同步；Qdrant 密钥仅由 PalaceSecretStore 存 `.noexp_palace_<id>.secret`，随宫殿删除。两类文件 Unix 权限 0600，密钥不入 SQLite。零 OS Keychain 读写，旧条目不读、不迁移、不删除；测试可显式用内存后端。
- **ADR-018**：Safe pi v1.8.0 Option A-Hybrid 唯一内核，默认 Yolo；Plan 对超时、断连、加载异常、未知工具默认拒绝。网关原始凭据只在 Rust 内存，由 net 唯一 127.0.0.1 代理注入；回合 bearer 仅驻扩展闭包且从 bash 环境剥离。工具仅走既有 stdin/stdout JSONL，禁止新增特权环回端口。固定二进制须验 manifest SHA-256；仅 drivers/pi/sandbox.rs::spawn_confined 派生 pi，OS 沙箱阻断密钥文件与 ~/.ssh；其余进程统一经 drivers/process.rs。禁止抄录 GPL zed，MIT 移植保留署名。

## 开发流程、版本与验收
- 每项变更关联台账编号或阶段验收项；先失败测试再修，一问题一编号一提交；同树一个写入方。界面三语并遵循术语表。
- 机械规则由 `pnpm check` 强制：main 的 23 项门禁加 pi 校验；普通源码每文件 ≤1000 行，kernel ≤1500 行；生成绑定零 bigint。
- 版本锁定 0.1.0，变更记录在 README 与 docs/CHANGELOG.md；真实凭据/API Key 禁止入库或明文输出；Agent 禁止自行 git tag 或未经明确要求 git push。
- 完成须 check/test 全过、bench 必过项无新增失败、真实应用桌面与浏览器/局域网受影响流程 debug 实测成功/失败/取消/空态。网关凭据仅读已保存配置，远端 SSH 仅用 NOEXP_ACCEPT_SSH_HOST；缺环境明确记“未测”。测试绿不代替真机验收。
