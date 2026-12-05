# WS-LIVE-FIX-01：WebSocket 零进展断流与 HTTP SSE 降级

## 范围与结论

按 `CODEX_WS_LIVE_FIX_PLAN.md` Track 1 执行，基线为 `4ecdfc6f97a62840e666fa87cd88fe105a310725`，工作分支为 `swarm/ws-live-fix`。

已在真实环回 TCP/WebSocket/HTTP SSE 上复现并修复客户端缺陷：握手成功后，尚无文本、推理或工具进展的连接关闭原本直接产生 NET-001，现在按关闭原因安全降级到 HTTP SSE，并通过现有可选回调发出 NET-015，同时记录日志。已有输出时不重发，保留部分正文、推理和关闭诊断。明确的策略拒绝保留脱敏原因并返回 UserFixable。

这证明客户端恢复路径已修复，不等于确认了 2026-12-05 线上那一次连接究竟由网关、上游还是本机代理关闭。旧实现丢失了关闭码和原因，现有 run_trace 只有 `Responses WebSocket closed before completion`，不能据此倒推出具体关闭方。

## 根因证据

| 核查项 | 代码证据与结论 |
| --- | --- |
| 客户端关闭路径 | 基线 `crates/net/src/responses/websocket.rs:658-689` 丢弃发送错误、CloseFrame 和读错误，直接返回 NET-001。`responses/mod.rs:402-437` 只处理 `Outcome::UseHttp`，因此升级成功后的断流不会进入 HTTP。六项修前套接字测试全部失败。 |
| 网关策略拒绝 | 只读网关 `backend/internal/handler/openai_gateway_handler.go:2657/2667/2731` 分别以 1008 拒绝模型权限、字段冲突和安全策略。`4345` 起的 failover 终结逻辑也可能以 1008 返回上游认证失败，不能盲目降级。 |
| 网关传输故障 | 同文件 `3514-3624` 处理 failover 与最终关闭；`4345-4385` 将上游暂不可用、限流等映射为 1011/1013。`openai_ws_v2_passthrough_adapter.go:1479-1499` 将读超时映射为 1001，将读上游失败映射为 1011。这些都可能发生在客户端尚无输出时。 |
| 明确禁用 WS | `openai_ws_forwarder_ingress.go:123-129` 明确返回 1008 与 `websocket mode is disabled for this account`。只对白名单中的这一完整原因允许降级并记住该通道仅用 HTTP，其他 1008 默认终止。 |
| User-Agent / OpenAI-Beta | 客户端 HTTP 与 WS 都没有自行设置默认 UA；WS 会保留额外请求头。网关 `openai_ws_forwarder_payload.go:156-180` 自行设置上游 OpenAI-Beta，按账号身份设置 UA。`identity_service.go:270-279` 对缺失或不合适的指纹 UA 采用默认身份，不是直接拒绝客户端连接。没有足够证据把缺 UA/Beta 认定为本次根因，因此未改头部。 |
| 压缩 | 网关入口启用 `CompressionContextTakeover`，本机 Go 缓存中锁定的 coder/websocket v1.8.14 `accept.go:278-293` 只有客户端提供 permessage-deflate 扩展时才协商压缩，未提供则不开启。没有证据支持强行添加压缩声明。 |
| response.create 载荷 | 客户端发送顶层 type/model/input，store=false、include=reasoning.encrypted_content、可选 prompt_cache_key 与 reasoning；网关 `openai_ws_forwarder_ingress.go:228-345` 接受 response.create 并归一化参数，`openai_ws_forwarder_payload.go:216-218` 同样默认 store=false。未查到这些固定字段导致关闭的证据，未改 request.rs。 |
| 代理 | `proxy.rs:251-270` 的 SystemProxy::read 仅读 HTTP_PROXY/HTTPS_PROXY/ALL_PROXY/NO_PROXY 系列环境变量，没有读取 macOS SystemConfiguration。本进程这些代理环境变量为空，而 `scutil --proxy` 显示 HTTP/HTTPS 代理为 127.0.0.1:1082。此差异属实，但无法解释一条已完成握手的历史连接为何关闭。本 Track 不修改 proxy.rs。现有真实 CONNECT + Basic 代理测试通过。 |

网关代码仅查阅指定 sub2api 工作树，未修改。已完整阅读 `ProxyResponsesWebSocketFromClient` 的请求归一化、HTTP bridge、连接获取、转发、续接与重试路径。网关源码是参考实现，不能代替线上部署版本和实际关闭帧证据。

## 实现与边界

- 在 websocket.rs 定义 `WsCloseDiagnostic` 与 `WsCloseDisposition`，分类及诊断处理放入 websocket_policy.rs，避免超过 1000 行。
- 关闭诊断包含 code、reason、progress_events、reused_socket、proxy_active。先按长度降序擦除本轮已知 API Key、额外头值和代理认证值，再复用 kernel 脱敏器，并擦除 Cookie/Set-Cookie；替换控制字符后按 UTF-8 边界截断至 256 字节。结构化 warn 不输出原始错误或请求头。
- 零进展 EOF、读写断链、1001/1006/1011/1012/1013 进入 HTTP SSE。复用旧连接的 EOF/发送失败/1000/1001 选择直接 HTTP 恢复，一次重发，不额外建立 WS。
- 临时故障不永久标记 HTTP-only。损坏 socket 与 previous_response_id 清空，下一轮可重新建立 WS。
- HTTP 重建完整原始 input，保留模型、推理强度、工具、缓存键和 store=false；不携带旧 WS 的 previous_response_id。首字节 deadline 不重新计时。
- 另记实际输出进展，保留原有事件进展计数的超时语义。response.created 与空文本增量不阻止降级；已有正文、推理或工具进展均禁止透明重发。已有接受回执不会因 HTTP 重发而再次触发。
- 1008 除上述精确传输拒绝外一律返回 UserFixable。其他未列入恢复白名单的关闭码也保守终止。已输出后的关闭始终返回 NET-001 与 partial_content/partial_reasoning。
- 取消优先于降级，NET-015 通知期间发生取消也不发送 HTTP 请求。握手认证拒绝、限流、请求结构化错误及原有缓存键恢复逻辑保持原路径。

## 测试证据

修前命令：`PROPTEST_CASES=512 cargo test -p net --lib responses::tests::ws_live_fix -- --nocapture`，结果 0 通过、6 失败。失败包括零进展仍返回 Gateway 错误、1008 被归类为 Transient、部分输出错误缺少关闭诊断、旧连接无法恢复。

纯分类器属性测试在实现前写入。首次有效编译检查明确失败于缺少 `WsCloseDiagnostic::new`，这只是新接口尚未实现的证据；行为层修前失败证据来自上述六项真实套接字测试。

新增八项真实套接字测试覆盖：1011/1013/裸 EOF 降级、临时故障后池恢复、旧连接完整工具历史回放、1008 脱敏拒绝、文本/推理/工具增量后禁止重发、接受事件后单次回执、明确禁用 WS 的通道记忆、接受或降级时取消、剩余首字节时限。测试对端持续提供可用 HTTP 路由，禁止重发断言不是在无 HTTP 能力的对端上空测。

另补了带引号的 Cookie/Set-Cookie 字段回归，修前可复现泄漏测试值，修后通过。

四组 proptest 各执行 512 例，覆盖任意关闭码、UTF-8 原因、零与非零进展、复用和代理标志、重叠凭据及截断边界。另穷举全部 65,536 个 u16 关闭码，包含全部 RFC 6455 关闭码，组合两个复用状态和两个进展状态，共 262,144 次分类检查。

| 门禁 | 结果 |
| --- | --- |
| cargo fmt --check | 通过 |
| PROPTEST_CASES=512 cargo test -p net | 65 通过、0 失败；原有真实网络测试 1 项忽略，未新增忽略项 |
| cargo test -p app | 228 通过、0 失败、0 忽略，包含未修改的 kernel_contract 与 pi_redteam_e2e |
| node scripts/check.mjs --strict | 22/22，0 错误，0 警告 |
| pnpm test | 最终退出码 0。类型检查通过；前端 585 通过、0 失败、1 跳过；Rust 全工作区与 gray-gateway 两种构建合计 1094 通过、0 失败、4 忽略 |
| pnpm check | 基准 E1 实际执行，退出码 0；22 项检查，0 错误、0 警告 |
| node bench/run.mjs（下述选定组） | 必过项 52 通过、0 失败、1 未测；评分项 33 通过、8 失败、3 未测；附加项 8 通过、0 失败、2 未测；结论 INCOMPLETE |

测试使用真实环回套接字、临时 SQLite/Git/进程。app 首次执行因固定版本 pi 二进制缺失失败；随后使用仓库现有离线归档，经 scripts/pi-sidecar.mjs 校验 SHA-256 后解包到临时目录，并通过 NOEXP_PI_BIN 显式指定。红队测试另依赖仓库默认 pi 路径，全量桌面构建还依赖 bundle 资源，均通过现有 prepare-bundle 工具补齐在被忽略的 third_party/pi/dist 内。工具只读原有归档，解包缓存使用独立临时目录。没有修改固定版本清单、不可变契约测试或其他 crate。

首次前端全套有 5 项 Chromium 退出时限失败；涉及的 3 个文件单独重跑 12/12 通过，串行前端全套随后 585 通过、0 失败、1 跳过。未调整断言或时限。首次 Rust 全工作区编译失败于缺少上述桌面 bundle，补齐后重新执行原门禁，全套通过。最终命令使用 `NOEXP_TEST_CONCURRENCY=1 pnpm --config.verifyDepsBeforeRun=false test`；该 pnpm 配置仅避免对预先存在的 node_modules 链接自动重装依赖，没有关闭类型检查、测试或工程检查。Rust 测试显式使用 `NOEXP_TEST_MODE=1 NOEXP_SECRET_BACKEND=file`，pi 路径通过 `NOEXP_PI_BIN` 指定。

基准原始结果位于 `bench/results/2026-12-05T15-31-21-ws-live-fix.json`，摘要位于 `bench/results/latest-ws-live-fix.md`。唯一未测必过项为 M14b，缺少独立 ego-browser profile、浏览器可执行文件与 HTTPS fixture 所需配置。8 项评分失败为 C7、H1、G4、G5、T2、T3、R11、R14d，涉及压缩、委派验收、工作流取消、证据核验、后台唤醒和会话标题。它们均超出本 Track 的改动范围，本次没有做基线对照，不能认定为既有失败。已执行的必过项没有失败，但未满足完整基准验收。

## 真机验收与未测项

用户可见通知尚有整合缺口：`crates/net/src/pi_gateway_proxy.rs:854` 在真实主线请求中设置 `on_notice: None`，`crates/app/src/pi/runner.rs:213` 的旁路请求也没有观察者。因此本 Track 只证明传输层回调和日志发出 NET-015，不能声称真实 pi 主线界面已显示降级通知。当前 `PiProxyEvent` 没有通知变体，正确接通需要代理与事件转发层配合，超出本计划允许文件。没有冒用 TerminalError/AttemptReset 等事件来伪造通知。主控整合前需处理此项，仓库“降级必须告知用户”的完整验收仍未满足。


本工作树未配置可用的已保存网关凭据。只读检查默认应用目录的 .noexp_secret，确认没有非空凭据字符串，未打印内容。真实线上单轮验证交由主控 Neon 使用用户已登录 ego-browser 会话执行。

桌面与浏览器/局域网双模的真实 ai.noexp.net 成功、失败、取消、空状态验收均未测。原因是缺少本次运行可用的已保存网关凭据，不能以本地协议对端替代线上验收。NOEXP_ACCEPT_SSH_HOST 未设置，真实远端 Linux SSH 验收未测。本次没有改终端/Git 实现，其自动化验证只使用临时本地工作区。

Neon 验收时应运行本提交构建，使用已保存凭据发送 `Reply with exactly: OK`；确认 WS 正常完成，或只在零输出故障后出现 NET-015 并由 HTTP SSE 完成。若再次断流，收集已脱敏的 close_code、reason、progress_events、reused_socket、proxy_active，与同一轮网关日志对照。保留中途输出不得重复、取消不得重发和下一轮恢复的证据。

基准 S1 未执行。`bench/scenarios/keychain.mjs:39` 会调用 `security dump-keychain`，与本次“旧钥匙串条目不读取”的约束冲突；本次不运行该调用，也不修改基准使其假通过。其余组命令为 `node bench/run.mjs --only=A,B,C,D,E,I,F,H,G,P,J,K,T,M,L,R --label=ws-live-fix --concurrency=2`。因此不能声明未经限定的全量 `node bench/run.mjs` 已通过。

## 提交范围

仅提交 responses 内实现、net 下新增测试和本报告。七个源码/测试文件均有 3 行中文文件头，物理行数为 586、481、622、946、129、124、532，全部不超过 1000 行。request.rs、sse.rs、proxy.rs 未改；三份不可变契约测试的工作树 blob 与 HEAD 一致，sub2api 工作树保持干净，bench/scenarios-100 与其他 crate 未改。版本保持 0.1.0，未执行 git push 或 git tag。

按本 Track 的明确文件白名单，README.md 与 docs/CHANGELOG.md 未改；由主控整合时将 WS-LIVE-FIX-01 同步登记。开工即存在的未跟踪 `third_party/pi/.cache` 符号链接不属于本次变更，保留且不提交。
