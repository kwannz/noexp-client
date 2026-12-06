# noexp

发送失败基准等待真实浏览器拦截就绪。[PURGE-MERGE-SEND-01](docs/fix-ledger.md#purge-merge-send-01)

三路旧引擎清理合入与同版验证交付。[PURGE-LEGACY-MERGE-01](docs/fix-ledger.md#purge-legacy-merge-01)

删除前端退役编辑路径并要求形式模型的非空可达性见证。[PURGE-LEGACY-ENGINE-01-C](docs/fix-ledger.md#purge-legacy-engine-01-c)

收拢在用工具目录并删除旧模式与冗余包装。[PURGE-LEGACY-ENGINE-01-B](docs/fix-ledger.md#purge-legacy-engine-01-b)

清理旧上下文与提示编排接口。[PURGE-LEGACY-ENGINE-01-A](docs/fix-ledger.md#purge-legacy-engine-01-a)

出站安全基准逐字验证带修复指引的未知命令正文。[PE10-OUTBOUND-CONTRACT-01](docs/fix-ledger.md#pe10-outbound-contract-01)

主机名复用现有系统库，移除 drivers 的 gethostname 直接依赖。[PE10-DEPENDENCY-01](docs/fix-ledger.md#pe10-dependency-01)

WS 降级代理契约逐字验证合入后的统一通知。[PE10-WS-NOTICE-CONTRACT-01](docs/fix-ledger.md#pe10-ws-notice-contract-01)

SSH 取消回归等待两个真实命令启动并验证停止回执。[PE10-SSH-READY-01](docs/fix-ledger.md#pe10-ssh-ready-01)

未知命令契约保留逐字断言并登记修复指引。[PE10-INPUT-CONTRACT-01](docs/fix-ledger.md#pe10-input-contract-01)

计划修订冲突统一显示三语恢复指引。[PE10-WORKFLOW-ERROR-01](docs/fix-ledger.md#pe10-workflow-error-01)

补齐工作流冲突提示的三语批准快照。[PE10-I18N-SNAPSHOT-01](docs/fix-ledger.md#pe10-i18n-snapshot-01)

审批状态与权限原子提交，旧审批不能提升新草稿权限。[PE10-WORKFLOW-PERMISSION-01](docs/fix-ledger.md#pe10-workflow-permission-01)

计划保存原子校验修订并保留冲突草稿。[PE10-WORKFLOW-REVISION-01](docs/fix-ledger.md#pe10-workflow-revision-01)

工作流保存期间撤回编辑仍保留用户输入。[PE10-WORKFLOW-SAVE-01](docs/fix-ledger.md#pe10-workflow-save-01)

工作流迟到刷新保留未保存计划。[PE10-WORKFLOW-DRAFT-01](docs/fix-ledger.md#pe10-workflow-draft-01)

SSH 主机密钥最终拒绝写回权威运行态且重载不丢失。[PE10-SSH-REFUSAL-01](docs/fix-ledger.md#pe10-ssh-refusal-01)

委派并发基准等待两个真实请求到达后再控制回复顺序。[PE10-DELEGATE-BARRIER-01](docs/fix-ledger.md#pe10-delegate-barrier-01)

跨平台测试辅助项遵循所属测试的编译条件。[PE10-CROSS-TEST-01](docs/fix-ledger.md#pe10-cross-test-01)

真实 PTY 大于读缓冲的 Unicode 输出逐字节往返。[PE10-PTY-EVIDENCE-01](docs/fix-ledger.md#pe10-pty-evidence-01)

宫殿 ID 在写入元数据前统一校验且失败无残留。[PE10-PALACE-INPUT-01](docs/fix-ledger.md#pe10-palace-input-01)

参数错误日志拒绝任意原始值与未验证标识。[PE10-LOG-VALUES-01](docs/fix-ledger.md#pe10-log-values-01)

令牌前缀与 PEM 私钥重叠时完整遮蔽私钥正文。[PE10-PEM-UNION-01](docs/fix-ledger.md#pe10-pem-union-01)

测试模块归入 tests 目录以准确区分产品与测试边界。[PE10-TEST-BOUNDARY-01](docs/fix-ledger.md#pe10-test-boundary-01)

命令入口与运行失败补齐结构化排障上下文。[PE10-LOG-01](docs/fix-ledger.md#pe10-log-01)

CLI 拒绝缺失参数与登录时被忽略的运行选项。[PE10-INPUT-01](docs/fix-ledger.md#pe10-input-01)

角色与技能清单用线性集合去重并保留首次顺序。[PE10-CHECKLIST-01](docs/fix-ledger.md#pe10-checklist-01)

全局搜索、审批快照和流事件在乱序回复下保持最新状态。[PE10-ORDER-01](docs/fix-ledger.md#pe10-order-01)

令牌到期边界和凭据 generation 合并增加随机参考验证。[PE10-EXPIRY-01](docs/fix-ledger.md#pe10-expiry-01)

真实 Git 多块补丁验证混合换行与行号漂移。[PE10-HUNKS-01](docs/fix-ledger.md#pe10-hunks-01)

流式 Unicode 分片与真实 PTY 分段写入保持原字节。[PE10-UTF8-01](docs/fix-ledger.md#pe10-utf8-01)

续传用量以宽整数参考值验证饱和累加与超窗聚合。[PE10-COUNTERS-01](docs/fix-ledger.md#pe10-counters-01)

单趟扫描令牌并合并已知秘密的重叠区间。[PE10-REDACT-01](docs/fix-ledger.md#pe10-redact-01)

搜索命中集留在 SQLite，消除动态参数上限和 Rust 重复拷贝。[PE10-SEARCH-01](docs/fix-ledger.md#pe10-search-01)

并发恢复队列只领取并登记首条消息。[CODE-AUDIT-01-QUEUE](docs/fix-ledger.md#code-audit-01-queue)

委派工作区隔离失败立即拒绝子回合。[CODE-AUDIT-01-DELEGATE](docs/fix-ledger.md#code-audit-01-delegate)

宫殿密钥与集合名拒绝有歧义的 ID。[CODE-AUDIT-01-PALACE](docs/fix-ledger.md#code-audit-01-palace)

合入 WS 零进展断流恢复及脱敏关闭诊断。[WS-LIVE-FIX-01](docs/fix-ledger.md#ws-live-fix-01)
并发事件按同一顺序入环和广播。[CODE-AUDIT-01-EVENT](docs/fix-ledger.md#code-audit-01-event)

回滚入口复用工作区历史互斥。[CODE-AUDIT-01-HISTORY](docs/fix-ledger.md#code-audit-01-history)

取消请求失败不会把正在执行的回合显示为已取消。停止按钮保留，后续回复继续接收。[CODE-AUDIT-01-CANCEL](docs/fix-ledger.md#code-audit-01-cancel)

pi 启动前始终校验当前二进制内容，恢复文件时间不能复用旧校验结果。[CODE-AUDIT-01-SHA](docs/fix-ledger.md#code-audit-01-sha)


侧聊回传回归等待前一条队列与浏览器主聊状态收尾。[FINAL-SIDE-IDLE-01](docs/fix-ledger.md#final-side-idle-01)

模型元数据变更同步真实渲染输入与三语翻译快照。[FINAL-SYNC-FIXTURES-01](docs/fix-ledger.md#final-sync-fixtures-01)

三路合入、下游文件树同步与最终五目标验收。[FINAL-INTEGRATION-01](docs/fix-ledger.md#final-integration-01)

合入 Worker C 的五目标打包、递归安全审计及原生 CI。[CROSS-PLATFORM-PACKAGE-01](docs/fix-ledger.md#cross-platform-package-01)

合入 Worker B 的模型上下文、别名及公开网页目录同步回归。[SUB2API-ADAPT-SYNC-01](docs/fix-ledger.md#sub2api-adapt-sync-01)

推理选择器按网关元数据过滤，主聊天采用可执行的默认强度。[SUB2API-ADAPT-SYNC-02](docs/fix-ledger.md#sub2api-adapt-sync-02)

异构 Mac 只生成 CLI/server 暂存包，原生安装包要求当前架构。[FINAL-PACKAGE-TARGET-01](docs/fix-ledger.md#final-package-target-01)

安装后的 Linux 与 AppImage 从资源目录定位 pi 及扩展。[FINAL-LINUX-RESOURCES-01](docs/fix-ledger.md#final-linux-resources-01)

Windows 测试编译只排除 Unix 可执行脚本夹具。[FINAL-WINDOWS-TEST-01](docs/fix-ledger.md#final-windows-test-01)

五个发布目标固定并校验 pi 二进制 SHA-256。[FINAL-PI-PIN-01](docs/fix-ledger.md#final-pi-pin-01)

Settings identify the browser or desktop app in all three languages without exposing internal transport names. [APP-QA-SETTINGS-COPY-01](docs/fix-ledger.md#app-qa-settings-copy-01)

Terminal Stop stays in place while a session becomes ready, preserving a click already in progress. [APP-QA-PTY-STOP-01](docs/fix-ledger.md#app-qa-pty-stop-01)

The side-chat storage failure test waits for the live SQLite writer before injecting its schema fault. [APP-QA-SIDE-LOCK-01](docs/fix-ledger.md#app-qa-side-lock-01)

Interactive terminal input is acknowledged in order per session; a failed write stops queued bytes instead of sending an incomplete command. [APP-QA-PTY-ORDER-01](docs/fix-ledger.md#app-qa-pty-order-01)

Automatic compaction is unavailable in this version. Settings show its saved preferences read-only; `/compact` remains the manual entry point. [APP-QA-COMPACTION-STATUS-01](docs/fix-ledger.md#app-qa-compaction-status-01)

SSH shutdown retains native process ownership after OpenSSH unlinks its control socket, while preserving replacement-session protection. [APP-QA-SSH-SOCKET-01](docs/fix-ledger.md#app-qa-ssh-socket-01)

Terminal resize begins after the backend confirms a live session; pending approval no longer produces a misleading stopped-session error. [APP-QA-PTY-READY-01](docs/fix-ledger.md#app-qa-pty-ready-01)

PTY benchmark measurements wait for viewport layout and terminal fitting before comparing actual shell dimensions. [APP-QA-RESIZE-MEASURE-01](docs/fix-ledger.md#app-qa-resize-measure-01)

Application regressions reuse the existing isolated browser-context pool when the test runner provides it. Standalone benchmarks still open fresh browser profiles; terminal size checks align the rendered grid with the actual PTY before comparing `stty`. [APP-QA-HARNESS-02](docs/fix-ledger.md#app-qa-harness-02)

Settings comparisons treat missing legacy reasoning effort and commit style as their established defaults. Real edits still require saving. [APP-QA-SETTINGS-COMPAT-01](docs/fix-ledger.md#app-qa-settings-compat-01)

Run `pnpm bench:app` for application interactions and the complete non-quick benchmark. Results, screenshots and the capability comparison are written to `bench/results/app-eval/`. Individual groups can be rerun with `--only=A-streaming`. Codex/Cursor references describe capabilities; this suite does not invent competitor performance results. [APP-QA-BENCH-01](docs/app-qa-execution.md)

Read-only review refreshes preserve Git index bytes, including after undo/redo replaces files. Explicit hunk acceptance still stages only that hunk. [APP-QA-REVIEW-INDEX-01](docs/fix-ledger.md#app-qa-review-index-01)

Workflow and background task refreshes retain live changes when older responses arrive late. Plan mutations return the current stored plan, and failed refreshes preserve known state with a visible error. Approvals use the same snapshot reader. [P9-WORKFLOW-SNAPSHOT](docs/fix-ledger.md#p9-workflow-snapshot)

Dynamic workspace rules stay attached to the user attachment or successful file result that loaded them. Project content keeps its original message role and cannot be promoted into system instructions. [P9-CONTEXT-ROLE](docs/fix-ledger.md#p9-context-role)

Pending approvals stay synchronized when startup responses arrive after live events. The app re-reads an outdated snapshot, retaining requests still waiting and keeping answered requests removed. Failed reads preserve known requests and show a retry. [P9-ASK-SNAPSHOT](docs/fix-ledger.md#p9-ask-snapshot)

SSH disconnect confirms actual local master exit before reporting completion. An unconfirmed shutdown retains its control socket and forwarding records for retry and reports failure. [SSH-CLOSE-01](docs/fix-ledger.md#ssh-close-01) records the real suspended-process regression and the separate unresolved intermittent test observation.

Failed SSH connections keep their Disconnect control. Deletion first cancels and awaits active commands, then confirms cleanup before removing the saved host. Application exit bounds each owned master’s control request and termination wait; native identity checks prevent stale owners from closing replacement connections. [SSH-OWNED-01](docs/fix-ledger.md#ssh-owned-01) records macOS regression evidence and untested native platforms.

CLI/RPC, HTTP and desktop exit now explicitly close owned SSH connections while their control sockets still exist, even when another context reference remains alive. HTTP shutdown cancels active SSH commands before awaiting its request handlers. Failed or cancelled first commands also register their implicit connection for cleanup. [SSH-SHUTDOWN-01](docs/fix-ledger.md#ssh-shutdown-01)

SSH cancellation also covers commands whose remote registration is still pending. Stop confirmation and temporary-file removal retain separate retry state under one bounded deadline; a lost cleanup receipt never changes a confirmed stop back into an unknown process state. Remote metadata uses private permissions without changing the user command’s original umask. [SSH-CANCEL-START-01](docs/fix-ledger.md#ssh-cancel-start-01)

New profiles persist the kernel’s YOLO default. Reopening a profile preserves the permission mode the user saved.

Type `/undo` or `/redo` alone in the composer to restore the turn and its files. Successful changes refresh chat and Review; failures retain the draft. Phase 9 adds shared-kernel undo/redo commands with a durable recovery log, plus per-hunk acceptance and rejection in Review. Accept stages the selected hunk; reject restores its content. Safety snapshots do not change the automatic review base. Existing turn filters remain available. Interrupted history operations recover before the app opens; unavailable workspaces fail visibly. Automatic undo requires a checkpoint explicitly linked to a writing turn; older turns without that link must use explicit checkpoint restoration. Read-only turns preserve the current files. [P9-UNDO](docs/fix-ledger.md#p9-undo) documents the protocol and runtime tests.
Phase 9 adds a real interactive terminal with one shared output subscription, keyboard input, automatic row/column resizing and explicit approval to keep a command running in the background. Attached commands stop when their panel or request closes; retained commands remain selectable with Stop/Kill controls. Application exit terminates their process groups. Interactive controls and their approvals require a local connection, including in `--lan` mode. [P9-PTY](docs/fix-ledger.md#p9-pty) records verification and platform limits.

Undo/redo and Git commits refuse to start while terminal commands use the same workspace, including commands awaiting approval or retained in the background. History operations also guard conversation identity during rebinding and deletion; interrupted recovery blocks queued edits. [P9-TERMINAL-HISTORY](docs/fix-ledger.md#p9-terminal-history) records real process and Git regressions.

Phase 8C shares pi launch and bridge setup, command dispatch and tool-record codecs. Bounded parallel workers retain failures, tool output preserves literal file markup, and desktop protocol parsing retains its strict object and field validation. [P8-STRUCTURE](docs/fix-ledger.md#p8-structure) records the regressions found while auditing the handoff snapshot.

Phase 8 integration restores exhaustive classification of run-event metadata. Adding an event now requires an explicit decision about its run ID and sequence. See [P8-EVENT-META](docs/fix-ledger.md#p8-event-meta) and the [Phase 8/9 execution record](docs/overhaul-execution.md) for verification status.

**noexp** is a local-first AI agent workspace powered by a Rust 8-crate core and a React + TypeScript frontend. It runs natively as a **Tauri v2 desktop app** or as a **local HTTP shell**, with built-in safety guardrails, unified user confirmations, multi-agent delegation, persistent Memory Palaces, `ego lite` browser automation, Computer Use desktop automation (`cua-driver`), OpenSSH remote execution, and MCP stdio plugins.

Isolated Chromium tests retain their five-second shutdown deadline and fail on real forced termination. POSIX cleanup now distinguishes already-exited processes from live processes and discovers the owned tree even when browser debugging is unresponsive; see [NC-CL-10-BROWSER-03](docs/fix-ledger.md#nc-cl-10-browser-03) for real regressions and platform limits.

Browser startup waits for Chrome to publish a complete debugging endpoint, within the existing ten-second limit; a newly created empty port file no longer causes an invalid-URL failure. [NC-CL-10-BROWSER-04](docs/fix-ledger.md#nc-cl-10-browser-04)

Completed replies reconcile retained chats with the persisted conversation tree, including side chats whose preview stays open after the pane closes. A delayed initial tree response cannot consume a later completion refresh; explicit preview versions remain selected while new versions are added. [FLAKY-SIDE-02](docs/fix-ledger.md#flaky-side-02)

See [`docs/glossary.md`](docs/glossary.md) for the canonical terminology and error-code prefix reference, and [`docs/CHANGELOG.md`](docs/CHANGELOG.md) for the consolidated **`v0.1.0`** changelog.

**Active integration scope:** the target gateway is now exclusively NOEXP Responses (HTTP SSE or WebSocket), offering every text model the live NOEXP model directory lists (image models such as `gpt-image-*` are not offered). `gpt-6.1-terra` is the default; Settings, each conversation and scheduled tasks may choose any model from the last successful directory sync, and before the first sync only the default is accepted (ADR-013). Auxiliary generation tasks (titles, compaction, prompt enhancement, commit messages, branch names) stay on the default model. The fixed gateway contract and folder development are being verified. Current requirements are in [`docs/repair-plan.md`](docs/repair-plan.md#current-scope), behavior in [`docs/repair-plan.md`](docs/repair-plan.md#current-contract), and the sole current evidence table in [`docs/integration-progress.md`](docs/integration-progress.md#current-status). Historical capabilities are explicitly marked in the changelog; they are not current product promises.

The integration UI has one workspace tab bar; the global header only opens or closes it. An unbound Diff, Review, Terminal or Files view asks for a folder instead of reporting zero changes or another task's error. Closing the workspace, the SSH drawer or the parallel-comparison window, or stopping a terminal command, returns keyboard focus to the control that opened it. A parallel comparison can be left while its agents run; its bar shows running, failed, read-failure, discarded and empty states, and Discard All stops the agents. Files now supports directory browsing, editing, revision-checked saves, file operations and Git initialization through the shared command registry. Workspace and browser state follows its owning conversation. HTTP(S) addresses printed by the current conversation's terminal open in that conversation's ego lite session; site approval and private-address restrictions apply. The ego integration reads framed CLI results from either output stream while retaining notices and destination restrictions. Verification evidence for these paths is maintained in the current status table.

Pre-turn Git checkpoints overlap independent reads and still complete their snapshot and HEAD/index safety checks before the model request. Latency reports measure checkpoint cost explicitly; the remaining timing residual is not presented as a measured HTTP connection. The 150 ms benchmark target is unchanged. Targeted evidence and its load sensitivity are recorded under [L1-01](docs/fix-ledger.md#l1-01); final acceptance remains in the current status table.

Embedded memory recall keeps its context deadline when the palace index is busy; cancelled queued lookups do not occupy blocking workers or register storage IDs, though a read already started inside SQLite may finish after cancellation. Saving, listing, deleting and rebuilding a palace take the same queue, so none of them waits for SQLite on the async runtime. Persisted diagnostic timelines use one atomic SQLite sequence per run; legacy trace content is retained during sequence repair. Buffered stream events are delivered before a terminal notification is recorded, preserving the recovery error if an event subscriber fails. The run-event sequence includes usage packets so completed replies can restore the send control. See the current status table for live gateway and native acceptance evidence. For isolated native acceptance, an absolute `NOEXP_DATA_DIR` keeps its database, lock, logs, file credentials, private WebView and desktop-driver state in that directory and skips legacy data migration.

---

Desktop update settings share the existing settings drawer and Save Changes action. The HTTPS source is persisted by the native application, restored on restart and checked through the signed updater. Installing an offered release requires a separate explicit confirmation; unsaved changes are protected when closing settings, and a real-browser test covers every way of closing it. Platform-specific validation and remaining environments are recorded below.

## Integration verification status

Browser acceptance waits for the new document to load after explicit navigation or reload. A delayed real HTTP regression prevents old-page controls from satisfying the next assertion. [P9-UI-NAVIGATION](docs/fix-ledger.md#p9-ui-navigation)

The user approved the concrete UI design after the implementation hold. Integration now follows that recorded design while retaining existing code, project data and the single chat/backend contracts. Approval does not replace live acceptance. See [ADR-010](docs/integration-progress.md#adr-010).

The sidebar presents conversation history and compact utility actions without the former skill preset cards. The approved workspace uses one right tool area above its related side chat; narrow screens switch between the main task, tools and side chat. File selections can be quoted into either open chat without changing the other draft. Preview selection stays with its conversation and owner when new versions arrive. Unsent drafts are saved per chat and return after a full reload or restart; live acceptance of this is still open.

Related side chats reuse the chat renderer, message database, model entry point and workspace binding. The parent and reference cutoff are persisted, and inherited messages are supplied as reference rather than instructions to execute. Stored system rows also pass through the shared untrusted-history boundary without changing saved messages. This feature is still undergoing independent UI and live acceptance; its remaining checks are tracked under SIDE-01 in the current status table.

The current isolated integration preserves the card 2–6 behavior and main's M7/UI/protocol changes. The current status table is the authority for static checks, full tests, strict benchmarks, architecture budgets and real acceptance. Historical results apply only to their recorded snapshots. Real workspace/scheduler/Git tests have been migrated to the fixed Responses contract. Official Desktop and Web App Key requests, balance changes and background side-preview updates have been checked against real gateway runs. The final `19263d93` full test suite passes (Node 403/403; Rust 857 passes, 5 ignored), and the strict benchmark has 54 required passes, no failures and M14b unobserved. Its verdict remains INCOMPLETE until isolated Ego onboarding and the real M14b check are completed. Proven Chromium shutdown/startup defects are fixed; historical single-event causes and observed production network waits remain documented. Account test results, benchmark environment gaps and live acceptance are recorded by build revision under [NC-CL-05–10](docs/integration-progress.md#nc-cl-parallel). Computer Use and related side chats have explicit implementation and acceptance entries there. See [`docs/integration-progress.md`](docs/integration-progress.md) for evidence and [`docs/integration-progress.md`](docs/integration-progress.md#adr-009) for ownership and migration decisions.

## Prerequisites

- **Node.js**: 22+
- **pnpm**: 10+
- **Rust**: stable toolchain (`rustup` + `cargo`)
- **Linux builds** (Ubuntu 22.04 / 24.04 / Debian — `libdbus-1-dev` + `pkg-config` + `libssl-dev` for `server`, plus WebKitGTK packages for desktop):
  ```bash
  sudo apt-get update && sudo apt-get install -y \
    build-essential pkg-config libssl-dev libdbus-1-dev \
    libwebkit2gtk-4.1-dev libayatana-appindicator3-dev \
    librsvg2-dev patchelf file wget libxdo-dev
  ```
- **Optional external tools**:
  - `ego-browser` (**ego lite**) for browser automation
  - `cua-driver` for local desktop accessibility-tree automation over persistent MCP stdio (Computer Use)
  - `ssh` (**OpenSSH** client) for remote host operations
  - `git` for isolated Worktree, unified Diff, and turn Checkpoint rollbacks
  - **Qdrant** (optional) for external Memory Palace storage

M14b real-browser acceptance requires an initialized, test-owned non-default `noexp-contract` profile; it must never use a personal profile. Its fixture now takes an explicit HTTPS origin and dedicated loopback port, without changing the product's private-network guard. Fixed-route HTTP tests are separate from full browser acceptance, which remains blocked until that isolated profile is ready. Setup, the named-service CLI wrapper and the exact rerun command are in [M14B-FIXTURE-01](docs/fix-ledger.md#m14b-fixture-01).

---

## Quick Start

### 1. Install dependencies

```bash
pnpm install
```

### 2. Run the Desktop Shell (Tauri v2)

```bash
pnpm tauri:dev
```

This starts the Vite frontend dev server on `http://localhost:1420` and launches the native `noexp` desktop window backed by `crates/desktop`.

### 3. Run the Local / LAN HTTP Shell (`crates/server`)

```bash
pnpm build
cargo run -p server -- --port 3210 --dist ./dist
```

Optional flags:

- `--port <PORT>` — listen port (`0` picks an ephemeral port)
- `--lan` — enable **Local + LAN dual-mode** (binds `0.0.0.0:<PORT>` so both `http://127.0.0.1:<PORT>` and `http://<LAN-IP>:<PORT>` are accessible; Host/Origin checks still apply, but sessions are issued to anyone who opens the address, see below)
- `--bind <IP>` — explicit bind address; a non-loopback address also turns on LAN mode
- `--allowed-host <HOST>` — additional allowed Host header (also configurable via `NOEXP_ALLOWED_HOSTS`, which never changes the bind address)
- `--db <PATH>` — custom SQLite database path
- `--dist <DIR>` — built frontend directory (defaults to `./dist`)

LAN mode is only turned on by typing `--lan` or a non-loopback `--bind` on the command line each time; no environment variable exposes the shell beyond `127.0.0.1`.

On startup, `server` prints the local URL and any LAN URLs (in `--lan` mode). There is no access code: opening the URL issues an `HttpOnly` session cookie with CSRF protection automatically, and Host/Origin checks still block other websites. With `--lan`, any device on the same network can operate this machine through the shell without signing in (ADR-011), and the Web UI shows a standing notice saying so for as long as the server runs in LAN mode.

---

### 4. Run the CLI (`crates/server`, P9-CLI)

```bash
cargo build -p server --bin noexp --locked
./target/debug/noexp login
./target/debug/noexp status
./target/debug/noexp diagnose
./target/debug/noexp -p "Explain this project" --cwd . --mode plan
./target/debug/noexp --rpc
```

The CLI uses the same `AppContext`, saved App Key, pi runtime, ego lite,
`cua-driver` and OpenSSH adapters as the native application. It takes the same
single-instance lock; close the other shell before opening the same data directory.
`--db PATH` selects another database; databases in the same directory share
its `.noexp_secret` file. No command reads or writes the OS keychain. `login --no-open` prints the authorization URL for a browser you choose.
Each command has `--help` with examples. Status is saved account state; diagnose
runs the existing probes and the native computer-driver status probe.

`-p` accepts `--cwd`, `--ssh`, `--model` and `--mode`. Local prompts default to the
current folder. `--ssh` selects a saved profile or configured OpenSSH alias, and
`--cwd` then selects its remote directory. Local Yolo, selected explicitly or
through the saved default, creates a managed Git worktree; the source directory must be a
Git repository. The actual conversation, workspace and mode are logged to stderr.
Existing permission and host-trust checks still apply. Interactive terminal asks
accept `y` for one-time approval; noninteractive callers use RPC to answer asks.

RPC accepts one JSON object per line. All input types are strict and reject
unknown fields:

```json
{"type":"prompt","prompt":"Explain this project","options":{"cwd":".","mode":"plan"}}
{"type":"steer","text":"Also inspect the tests"}
{"type":"follow_up","text":"Summarize the findings"}
{"type":"resolve_ask","requestId":"REQUEST_ID","decision":{"decision":"approve_once"}}
{"type":"cancel"}
```

The first prompt creates one persisted conversation; later prompts continue it.
Command-line defaults apply when creating that conversation. `steer` enters the
active reply; `follow_up` uses the existing persistent message queue. Output is
JSONL only: `event` carries an unchanged `RunEvent`, `done` carries `outcome`
(`completed`, `cancelled`, `failed`), and `error` carries `code` and `message`.
Logs go to stderr. EOF waits for accepted work; an unresolved ask after EOF
cancels the reply. Ctrl-C cancels and waits for owned run resources to close.
Input control remains responsive while stdout is blocked. Events and output each
have a 1,024-frame, 4 MiB buffer with a 1 MiB frame limit; overflow stops the reply and is
reported on stderr. After cleanup, undrained output has a two-second deadline and
causes a nonzero exit. Remote Yolo binds the SSH profile before mode checks;
queued follow-ups retain the same SSH approval and cancellation handler.
Exit codes are 0 for completion, 1 for runtime errors, 2 for invalid arguments,
and 130 for cancellation. A request error is retained in the process exit code
even if later requests succeed.

## Common Commands

All workspace scripts are defined in [`package.json`](package.json):

| Command | Purpose |
|---|---|
| `pnpm dev` | Start Vite frontend dev server (`http://localhost:1420`) |
| `pnpm build` | Run TypeScript typecheck (`tsc --noEmit`) and production Vite bundle (`dist/`) |
| `pnpm preview` | Serve the built `dist/` bundle locally on port `1420` |
| `pnpm typecheck` | Run TypeScript type checking without emitting files |
| `pnpm bench:100` | Run S001–S100 in isolated application data and browser contexts; filter with `--group G1` or `--only S001,S015`. JSON, Markdown and bug records are written to `bench/results/bench-100/`. Local contracts and missing environments are explicitly distinguished from full passes; competitor names identify capability dimensions only. |
| `pnpm test:ts` | Run all Node/TypeScript unit & contract tests (`node --test --test-concurrency=4 "tests/*.test.mjs"`; at most four test files run concurrently; Node expands the pattern itself, so it behaves the same under cmd.exe, PowerShell and POSIX shells) |
| `pnpm test:rust` | Run all Rust workspace tests (`node scripts/test-rust.mjs` → `cargo test --workspace --locked --features net/test-gateway`, then the gray net/store suite, with `NOEXP_TEST_MODE=1 NOEXP_SECRET_BACKEND=file`, no shell variable syntax) |
| `pnpm test` | Run full verification: `typecheck` + `test:ts` + `test:rust` |
| `pnpm verify:formal` | Run bounded Rust checks, JS state-space mirrors and real runtime trace validation; report absent Kani/TLC as `[SKIP-NATIVE]`. Use `pnpm verify:formal --require-native` to require native tools. |
| `pnpm check` | Run all 22 enforced architecture, isolation, terminology, export, test-truthfulness, hotpath-sleep, motion, kernel-size, UI text catalog, Rust formatting (`cargo fmt --all -- --check`), and code-hygiene gates (`scripts/check.mjs`) |
| `pnpm metrics` | Print live workspace LOC, `kernel` budget, Rule 10 max file size, shared-module reuse heat, and completeness report (`node scripts/metrics.mjs`) |
| `pnpm gen:bindings` | Regenerate TypeScript bindings in `src/core/bindings/` from `crates/kernel` via `ts-rs` |
| `pnpm tauri` | Invoke Tauri CLI inside `crates/desktop` (e.g. `pnpm tauri info`) |
| `pnpm tauri:dev` | Launch the Tauri desktop app in development mode |
| `pnpm bench:app` | Run the full application evaluation and Codex/Cursor capability scorecard in `bench/results/app-eval/` |
| `pnpm package:mac` | On macOS, package both Mac architectures; the current architecture includes `.app` and UDZO `.dmg`, the other is CLI/server staging |
| `pnpm package:win` | Package Windows x64; native Windows also builds MSI/NSIS, other hosts produce CLI/server staging |
| `pnpm package:linux` | Package Linux x64; a matching Linux host also builds deb/AppImage/rpm, other hosts produce CLI/server staging |
| `pnpm package:all` | Package host-family targets, both Mac architectures on macOS, otherwise the current host architecture |
| `pnpm tauri:build:gray` | Build the isolated gray desktop app for an explicitly configured test gateway |
| `pnpm server:build:gray` | Build the isolated gray server binary |
| `pnpm tauri:build` | Build native desktop installers (`.dmg`/`.app`, `.deb`/`.AppImage`, `.msi`/`.exe`) |

Packages are written to ignored `dist-release/<target>/`, including the CLI, server, web resources, verified pi sidecar, `bundle-manifest.json` and `SHA256SUMS.txt`. Run `node scripts/package-client.mjs --verify dist-release/<target>` to verify every file and recursively inspect archives. For all five targets, run `node scripts/package-client.mjs --target <target>` for `macos-arm64`, `macos-x64`, `windows-x64`, `linux-x64` and `linux-arm64`. A build on a different OS or architecture is CLI/server staging and does not establish native GUI acceptance. Windows pi execution remains unavailable until an OS filesystem sandbox exists; Job Objects only govern process lifetime.

Build dependencies are Rust/rustup with the selected target installed, Node, pnpm, tar and 7-Zip (`7zz` on macOS, `7z` on Linux, or the standard 7-Zip installation on Windows). Foreign targets require `cargo-zigbuild` and Zig, plus platform compiler inputs where required. Native macOS builds require Xcode command-line tools and `hdiutil`; Linux desktop builds require GTK/WebKit, pkg-config and the distribution packaging tools. Every release records its source commit and whether it was dirty. Final delivery packages must use a committed, clean tree; binaries and caches must stay out of Git.

The S1 benchmark independently runs the complete test suite with a ten-minute watchdog, then checks the real local credential file and unchanged system keychain entry count. Elapsed test time and termination details are retained as evidence; S1 does not score test duration.

Browser integration tests finish owned request-interception callbacks before disabling Chromium Fetch, and report callback or cleanup errors. Real HTTP/CDP regressions cover this lifecycle ([TEST-CDP-FETCH-LIFETIME-01](docs/fix-ledger.md#test-cdp-fetch-lifetime-01)).

UI text lives in `src/core/i18n/catalog/<namespace>.ts`, one file per key namespace (the part of the key before the first dot), with each key's `en`, `zhCN` and `zhTW` text side by side. Add a key to its namespace's file in all three languages; `tsc` and `pnpm check` rule 16 reject a missing language.

Rust code is formatted with rustfmt using the root [`rustfmt.toml`](rustfmt.toml) (stable options, defaults otherwise). Run `cargo fmt --all` before committing; `pnpm check` rule 17 fails when `cargo fmt --all -- --check` reports a difference, and also when cargo or rustfmt is not installed. The one-time workspace reformat is listed in [`.git-blame-ignore-revs`](.git-blame-ignore-revs); to keep `git blame` pointing at the real authors, run once per clone:

```bash
git config blame.ignoreRevsFile .git-blame-ignore-revs
```

---

## Architecture

noexp separates pure domain logic from external side effects across **8 Rust crates** and **4 frontend layers**:

```text
┌──────────── Frontend (React + TypeScript, view only) ────────────┐
│  src/app/        Sole composition root combining features        │
│  src/features/   Isolated feature slices (zero cross-imports)    │
│  src/core/       Transport, generated bindings, i18n, errors     │
│  src/ui/         Design-system primitives & utilities            │
└────────┬──────────────────────────────────────────┬──────────────┘
   Tauri IPC + Events                      HTTP Commands + SSE
┌────────▼────────┐                        ┌────────▼────────┐
│ crates/desktop  │                        │ crates/server   │
└────────┬────────┘                        └────────┬────────┘
         └────────────────────┬─────────────────────┘
                        ┌─────▼─────┐
                        │ crates/app│  Wiring, Command dispatch, Notice, logging
                        └─────┬─────┘
          ┌────────────┬──────┴──────┬────────────┐
          ▼            ▼             ▼            ▼
     crates/core  crates/store  crates/net  crates/drivers
          └────────────┴──────┬──────┴────────────┘
                       ┌──────▼──────┐
                       │crates/kernel│  Shared types, ports, AppError (cap: 1,500 LOC per file)
                       └─────────────┘
```

| Crate | Responsibility | Exclusive External Capability |
|---|---|---|
| `kernel` | Cross-boundary DTOs, trait ports, `AppError`, `Secret`, token estimation, URL validation | None (pure) |
| `store` | SQLite conversations, message tree, settings, `run_trace`, stored outputs, embedded Memory Palaces, local `0600` secret files (`.noexp_secret` for gateway/account credentials and one file per external Qdrant palace, see [ADR-017](docs/integration-progress.md#adr-017)) | Database & local secret files |
| `net` | NOEXP Responses HTTP/SSE and WebSocket, Qdrant REST v1, real Terra catalog metadata | Network |
| `drivers` | `ego lite` browser driver, `cua-driver` Computer Use driver, managed local terminal/sandbox, OpenSSH executor | Spawning processes |
| `core` | Run loop & state machine, L1–L7 prompt compiler, context compaction by model summary (triggered past the window minus a configurable reserve, checked before each request, after each batch of tool results and after the run), guardrails & `AskGate`, tools & Layer 3 multi-agent orchestration | None (uses ports only) |
| `app` | Dependency wiring, unified `Command` dispatcher, `Notice` bus, logging setup, `diagnose` runner | None |
| `desktop` | Tauri v2 native desktop shell & isolated preview protocol | Tauri runtime |
| `server` | HTTP shell with automatic session cookies (no access code), CSRF, Host/Origin checks, and SSE stream; loopback by default, LAN only via `--lan` or a non-loopback `--bind` | Local HTTP listener |

---

## Configuration Guides

### Model Gateway & Secrets

- **Settings → NOEXP account** supports browser sign-in on Desktop and the local Web shell. Successful device setup installs an App Key; failed setup preserves an existing manual key and can be retried. The account page shows the gateway's balance, actual monthly charges, requests, tokens and beta-credit status, with its reporting time. It refreshes on opening, foreground return, run completion and manual refresh; an unavailable summary is shown as unavailable.
- While waiting for browser authorization, Desktop's **Open sign-in page** button asks the system browser to reopen that pending login, including after closing and reopening Settings. The backend owns its URL and rejects reopening after a callback, cancellation or timeout; reopening does not restart sign-in or extend its deadline. The local Web shell retains a browser link. The returned authorization link can also be copied. [Fix record](docs/fix-ledger.md#nc-cl-09-native-open)
- Sign-out removes the local account authorization and optionally its App Key; manual keys remain. If remote revocation cannot be confirmed, the page says so and links to Connections. Key management and Top up open the gateway website. Other devices on the LAN continue to use a manual key. Account credentials are excluded from UI events and DTOs. Live OAuth, App Key and account acceptance evidence, build revisions and remaining checks are recorded in [integration progress](docs/integration-progress.md#nc-cl-parallel).
- Open **Settings → Gateway** to save the NOEXP API key and select Responses HTTP/SSE or WebSocket. Each build talks to exactly one gateway, chosen at compile time (ADR-016): the official build uses `https://ai.noexp.net/v1` (HTTP `https://ai.noexp.net/v1/responses`, WebSocket `wss://ai.noexp.net/v1/responses`); a gray build, made with `pnpm tauri:build:gray` or `pnpm server:build:gray`, uses `https://pro.noexp.net/v1` and shows a Gray marker in the top bar and in Settings. There is no runtime switch. A gray build keeps its own data directory and instance lock (`ai.noexp.workspace.gray`) and never updates itself. Each data directory has one `.noexp_secret` file with slots per gateway origin. Each build reads and changes only its own slot; a shared file retains the other origin's slot. Releases are always official: `pnpm check` rule 19 and the release smoke tests of the server and the desktop enforce it. Models come from the last successful sync of the NOEXP model directory (text models only; `gpt-6.1-terra` is the default and the only model accepted before the first sync). Group chat members each use a chat model from the same synced directory (GC-01, ADR-015). Main, delegated, group member, compaction, enhancement, title and commit-generation requests use the same model entry point; the auxiliary tasks always run on the default model.
- Explicit reasoning levels are `low`, `medium`, `high`, `xhigh` and `max`, sent without remapping. Default omits the entire `reasoning` object; a rejected level is surfaced as an error. No other provider, protocol or model is supported.
- API keys and account credentials are stored in **`.noexp_secret` inside the app data directory**, with owner-only `0600` permissions on Unix. A stable file lock serializes fresh reads and atomic replacements; writes sync the file and directory. Versioned gateway slots retain revocation tombstones. Windows file ACL protection still requires PLAT-01 verification. No runtime reads or writes the OS keychain; existing keychain-only credentials require a new sign-in or manual entry and are not migrated or deleted.
  File storage is the default with or without test variables. Automated tests use temporary data directories. `NOEXP_SECRET_BACKEND=memory` requires test mode (`NOEXP_TEST_MODE=1`); it is never a persistent fallback. Unsupported values, including `os` and `keychain`, fail with `CFG-001` before storage opens. The legacy `keychainDegraded` wire field remains false for compatibility; diagnostics report actual local file operations, including failures.
- A stalled model stream terminates when its idle budget expires, preserving the partial reply instead of restarting the timeout through automatic retries (card 1.1, B8).
- First-byte waiting is capped at 60 seconds regardless of prompt size. Compatibility requests share this deadline, and a first-byte timeout ends the turn (card 1.1, B9).
- Production gateway configuration rejects other endpoints and requires the saved key. Isolated protocol tests explicitly inject a loopback socket peer; that does not add a user-configurable gateway.
- `/v1/models` supplies actual availability and metadata. Image models (`gpt-image*`) are dropped and the text models are kept in directory order; the default model does not have to be listed, and a directory with no text model fails with NET-011 (ADR-013). An unconfigured or unreachable gateway stays unavailable. Usage comes from actual Responses packets; missing fields and prices remain unknown, and a reported zero remains zero.

### Group chat (GC-01, live-gateway acceptance open)

**Group chat** in the chat header adds members to the open conversation. Each member has a name, a model from your key's directory, an optional role and a reasoning level; a group holds up to 8. A message is answered by the members named with `@Name`; otherwise a moderator member picks who answers (the default), or you choose take turns or all at once. Each member has its own memory palace, created when it is added: it recalls only from that palace (plus palaces mounted on the conversation), `remember` and the after-turn preference distiller write only there, and other members cannot read it. Members use the normal tools with the usual approval prompts but never delegate; when answering all at once they only get read-only tools. Each sees only its own replies as its own; other members are quoted as untrusted reference. A round allows 8 turns, and one stop control ends it. The bar shows how each member ended (done, failed with code, stopped, unavailable) and why the round stopped. One round runs per conversation at a time. Group messages don't take attachments, and group conversations don't queue messages. A member whose palace was deleted is unavailable until its members are saved again. Real multi-model NOEXP acceptance is still pending.

### Related side chats (acceptance in progress)

The fork action opens a related chat beside the parent through the existing conversation store and shared chat view. It keeps separate drafts, runs and cancellation, shares the workspace, persists its relationship and returns a selected result only on an explicit action. Unconfirmed inserted messages remain recoverable, and confirmed messages enter the original history transactionally. Native and Web sessions have exercised real NOEXP replies and cancellation; final UI ownership checks and complete live acceptance remain open under `SIDE-01` in the current status table.

### Folder development

Use the existing workspace entry to open a folder, create a workspace or choose a recent directory. Opening an existing folder uses that directory and its repository directly. Pure chat does not create files. The first operation that needs a local directory creates one under the operating system Documents folder at `noexp/YYYY-MM-DD/project-shortID`, using the local creation date.

The existing conversation store owns the directory binding. Renaming a chat, continuing on another day or reopening the app preserves it; multiple chats may share one directory. A missing or inaccessible binding is reported for relocation, never silently replaced. Ordinary workspaces do not automatically create Git worktrees. The creation notice displays the saved path; desktop file-manager opening is a native capability. Automated directory and browser checks are documented separately from the remaining native acceptance in the current status table.

### Memory Palace

- Open **Memory Palace** to create isolated knowledge stores (**Palaces**) organized into **rooms**.
- **Backends**:
  - **Embedded SQLite** (default): one physical `.db` file per palace with FTS5 keyword retrieval.
  - **External Qdrant**: REST v1 backend with one isolated collection per palace (`noexp_palace_<id>`) and its API key stored in its own owner-only (`0600`) file in the app data directory, alongside the gateway credential file (ADR-017; neither uses the OS keychain). Memories are stored as points without vectors and found by keyword over their text.
- Recall is keyword search only. noexp computes no embeddings and calls no embeddings endpoint; vectors written by older versions stay on disk unused.
- **Multi-read / Single-write**: Mount multiple palaces to a conversation for recall; index `0` is the sole default write target.
- **Anti-injection hardening**: Automatic memory distillation extracts only untainted user turns; tainted `remember` tool calls require explicit user confirmation; explicit remembers emit a 1-click Undo banner; deleting a conversation removes only auto-distilled entries and preserves explicit memories.

### `ego lite` Browser Automation

Desktop and Web use the Ego Lite installation on the computer running noexp. A remote Web/LAN visitor does not run Ego on their own device. The panel shows semantic snapshots and captured images; it is not an embedded interactive browser. Login, verification and handoff continue in Ego's separate window. Install and start Ego and complete its onboarding before browsing.

Capability discovery only checks that the configured CLI exists; it does not start a process on each model turn or claim that the service is ready. Diagnostics → Self-Check verifies the connected runtime with constant JavaScript and a fresh response marker, without listing profiles or pages. The runtime probe and version command share a 10-second execution budget. An observed onboarding response has its own recovery message (`BRW-051`); a failed diagnostic runtime check is `BRW-052`. Self-Check shows localized recovery steps and keeps the original diagnostic message in expandable details. Other action failures retain their actual error instead of being labelled as a missing browser. See [EGO-READY-01](docs/fix-ledger.md#ego-ready-01).

Ego can support real Web UI acceptance and M14b once an initialized, test-owned profile is available. It cannot directly replace every isolated Chromium test: finishing a TaskSpace is not terminating a browser process, and crash/forced-shutdown/profile-destruction tests need an exclusively owned process. Never clear cookies in a shared personal profile. CDP Fetch, iframe targets and event handling require individual real API contract tests when migrating. The independent Ego instance still needs onboarding, so replacement acceptance remains unverified; replacing the browser is not evidence that isolated process-lifecycle contracts are covered. Chromium fixes and their remaining evidence limits are recorded separately.

- Install `ego-browser` on your `PATH` (when absent, noexp hides browser tools from models and shows setup guidance in the Browser panel).
- noexp manages **BrowserSpace** ownership (`Idle` / `Agent` / `HandedOff` / `User`): login/CAPTCHA/2FA pages automatically hand off to you in `ego lite` and resume cleanly on the next turn; manual user takeover stops agent actions immediately.
- Loopback, private-network, link-local, and cloud-metadata URLs are blocked against SSRF; first-time site visits request confirmation per conversation and can be revoked at any time; you can choose an isolated signed-out browser profile.

### Computer Use (`cua-driver`, acceptance incomplete)

The desktop integration exists, and HTTP rejection has executable coverage. Per-window approval, verified input targets, screenshot lifetime, Plan restrictions, the action limits and the global stop shortcut are implemented and covered by automated tests against a local `cua-driver` MCP `2025-06-18` JSON-RPC peer program; controlled native acceptance on a real desktop session (two test apps, OS permissions, physical stop-key latency, macOS/Windows/Linux) is still open. The implementation details below do not constitute the M7 safety sign-off; see the current status table before using this capability.

- Install `cua-driver` (`https://cua.ai/driver/install.sh`) on your `PATH` (e.g. `~/.local/bin/cua-driver` or `/opt/homebrew/bin/cua-driver`) or set `NOEXP_CUA_DRIVER_BIN`. In the native Tauri app, open the **Desktop** panel (`ComputerPane`) to inspect runtime availability, OS accessibility/screen-recording permissions, open windows, incremental accessibility-tree snapshots (`element_token` `s<hex8>:<idx>` + `observations` + `treeDiff`), and screenshots. HTTP sessions do not expose desktop controls or computer capability requests.
- Agents obtain `computer_observe`, `computer_act`, and `computer_screenshot` only after you approve `request_capability(computer)` for the conversation.
- **Background-first & 4 Safety/Verification Mechanisms**:
  - **Incremental `treeDiff`**: caches per-window baselines so repeat snapshots return structural diffs rather than full trees.
  - **Post-action `suspectedNoop` detection**: verifies post-action accessibility deltas and reports `suspectedNoop` if the UI did not change.
  - **Desktop privacy rules** block recognized terminal, password-manager, keychain, system-settings and payment applications, as well as windows with protected payment or credential titles (`CMP-040`). The window list omits protected entries. System quit, lock and wipe shortcuts (`CMP-041`) and forced close (`CMP-042`) have separate fixed rules.
  - **Per-window approval**: the first access to an app window asks through the **Ask** card, even in YOLO. Approval names the app, its process and the window; another app, or the same app's window after it is closed and reopened, asks again. The window is checked again after the approval wait (`CMP-046`), and a click whose receiving window cannot be proven is refused (`CMP-045`). A whole-display screenshot needs every visible window approved (`CMP-047`).
  - **Plan mode** offers only `computer_screenshot` of one approved window; input, accessibility observation and whole-display capture are refused (`PRM-015`).
  - **Screenshots** are downscaled to a long edge of at most 1568 px, attached to the next model turn only as untrusted image input, and never written to stored outputs, the run trace or logs.
  - **Limits and trajectory**: a run stops at its 31st desktop action and after 3 identical screenshots in a row; each action is written to the run trace (action, app, window, coordinates), never screenshot bytes.
  - **Visible indicator and global stop**: while noexp operates a desktop app a banner names the app and action with a Stop button; **Ctrl+Alt+Shift+Esc** stops desktop control from anywhere, including while an approval is pending.
  - **Malformed driver data** (a window list that is not a list of well-formed windows, an unknown permission state, a snapshot without an id or tree, a non-PNG screenshot) fails with `CMP-068` instead of reading as empty.
  - **Foreground escalation confirmation**: runs strictly headless in the background by default; escalating to foreground physical input (`--headed`, pointer/focus actions, or untargeted key presses), opening background context menus/dialogs, or clicking high-risk labels requires explicit confirmation through the unified **Ask** card.

### OpenSSH Remote Execution

Already-cancelled commands are not dispatched. First authentication and the requested command share the original execution deadline; a rejected first connection can be approved and retried. Normal completion keeps verifiable evidence until cleanup, preserving the command output and exit code. Failed file cleanup is logged and retained for retry; a later disconnect reports it if cleanup still fails.

- The **environment switcher** above the conversation shows where it works: the local folder, or `host` with its connection state and remote folder. Its popover has a **Local** group (open a folder, recent folders) and a **Remote servers** group (saved servers, aliases from `~/.ssh/config`, and **Connect remote server** for `user@host[:port]` or an alias, a default remote folder and read-only). Keys, `IdentityFile` and `ProxyJump` come from `~/.ssh/config`; noexp never asks for or stores a password.
- A conversation on an SSH host uses it in **Files** (browse and read the remote folder; read-only, content marked untrusted with its `ssh://` origin) and **Terminal** (commands run in the remote folder through the guarded SSH command path; risky commands always ask, in every permission mode; Stop ends the remote process group). Port forwards are listed on the host with **Open in Preview**; a busy local port is replaced by a free one with a notice; forwards are not restored after a restart. Offline, Reconnecting, Connection failed and Stopped are shown with Retry. Switching the conversation back to local disconnects a host no other conversation uses.
- If a host's key changes, the connection is refused (`SSH-032`) until you confirm the new fingerprint in the **Ask** card, which shows the stored and the new fingerprint; confirming replaces the stored key in the `known_hosts` file that alias uses.
- Host key fingerprints are presented through the unified **Ask** confirmation card on first connection; read-only mode restricts commands; cancelling an active command uses bounded local and remote cleanup, and tells you when the remote stop could not be confirmed (the command may still be running). Disconnecting stops commands still running on that host and closes its forwards; closing the app does the same.

### MCP Stdio Plugins

- Register local MCP stdio plugins with a `manifest.json` (see `examples/mcp-demo-plugin/` for a runnable reference).
- Enabling a plugin means trusting its author. noexp verifies manifest and entry-file SHA-256 hashes on load/start (tampered plugins are automatically marked tampered, stopped, and stripped of auto-approval), runs plugins with `env_clear()` + explicit `env_allowlist`, freezes the tool snapshot at run start, and applies built-in guardrails and confirmation cards to every plugin tool call.

### Diagnostics, Feedback & Activity Monitor

- **Web session & SSE Resync**: The local HTTP shell issues a session automatically and renews it if it expires; SSE lag (`system:lagged`) or reconnects automatically resync workspace state.
- **Diagnostics & Self-Check (`diagnose`)**: Open **Diagnostics** to inspect the multi-level run & delegated sub-run trace tree, copy structured `file:line` diagnostics, or run the one-click **Self-Check (`diagnose`)** across database, local credential storage, gateway, Memory Palaces, `ego lite`, `ssh`, and enabled plugins.
- **One-Click Feedback & Issue Inbox**: Submit structured local bug reports prefilled with `errorCode`, `sourceFile:sourceLine`, `modulePath`, and `runId`, inspect redacted diagnostics (zero message bodies or secrets), and triage reports (`open` → `triaged` → `resolved`).
- **Activity & Error Monitor**: Inspect run reliability KPIs, source-accurate `file:line` error hotspots, usage trend buckets, live **Code & Reuse** LOC/import heat metrics, and locally recorded version changelog entries.
- **Local-only diagnostics**: noexp does not include remote telemetry or remote reporting; diagnostics and feedback remain strictly in your local SQLite database.

### Skills Library, Specialist Agents, Scheduled Loops & Work Tasks

- **Skills Library & Multi-Tagging**: Create your own Skills (the app ships none) in Research, Engineering, Operations, Analysis, and General categories, edit or import/export them via JSON or Markdown, filter conversations by multi-tags in the sidebar, and non-destructively attach Skill checklists in the composer.
- **Specialist Agents**: Delegate complex work to built-in roles (`researcher`, `builder`, `operator`, `verifier`, `general`) or domain specialist roles (`research_scientist`, `software_engineer`, `operations_specialist`) with automatic evidence verification and single-round rework.
- **Persistent Scheduled Tasks Loop**: Create interval, standard 5-field Cron, or one-shot jobs bound to a Skill and specialist role; jobs execute automatically in the background across both Desktop and HTTP shells with persistent run history.
- **Reuse a conversation request (CREAO-04)**: In **Tasks → Schedules**, pick a request from the open conversation's current branch. The editor opens prefilled with the request, the conversation's model and skill, and the conversation itself as the target; attachments are not copied. Edit the name, instructions and trigger, then save. The job starts paused: **Run now** runs it once, and **Run automatically on this schedule** (or the job's switch) enables recurring runs while noexp is running.
- **Local slide decks (CREAO-05)**: On an assistant reply, choose **Turn this reply into slides**; a reply with a fenced `slides` block also opens in Preview. Edit the outline (each page starts with its title, `---` on its own line starts the next page), choose the Paper or Ink colours, and download editable PowerPoint, a PDF of the previewed pages, standalone HTML or the Markdown outline. **Draft in chat** puts instructions and the outline in the conversation's draft for review. Drafts stay on this device until their conversation is deleted or their message is dropped by a rollback; a deck from a reply uses only the text the reply shows.
- **Search chats and workspaces (CREAO-01)**: Choose the search button at the top of the sidebar, or press **⌘⇧F** (macOS) / **Ctrl+Shift+F** (Windows/Linux). Search matches chat titles, message text and tags, and the bound folder, worktree path and branch. The first row starts a new chat; a workspace row opens the most recent matching chat in that folder. Use the arrow keys and Enter to choose, Escape to close.
- **Skills and commands from the composer (CREAO-03)**: Type `/` at the start of a line to list the local commands and your saved skills; keep typing to filter by name, ID, tag or description, then press Enter or Tab (or click). A skill is applied to the conversation and only the typed `/word` is removed. `/slide` opens the latest reply as a slide deck in Preview and `/workflow` opens **Tasks → Workflows**; a command at the start of the line with the caret runs locally and is not sent to the model when you choose it, press Enter or press Send (a `/word` on any other line is sent as ordinary text). Press Escape to close the menu and keep typing text; paths like `/tmp/x` never open it. The menu also lists `/compact`: choosing it writes `/compact ` into the draft, any text after it says what the summary should focus on, and sending the draft compacts the conversation instead of sending a message (CREAO-INT-01). `/compact` is offered only on the draft's first line with text; on a later line it is ordinary text (CREAO-INT-02).
- **Narrate a reply (CREAO-09)**: On an assistant reply choose **Narrate this reply**, or type `/narrate` at the start of a line in the composer for the latest reply. Preview opens a script made from the reply's text (code blocks and Markdown symbols are left out); edit it (up to 1,200 characters) and choose **Render audio**. This computer's own speech engine renders it with its default voice: macOS `say`, or eSpeak NG / eSpeak on Linux (`NOEXP_SPEECH_BIN` names another engine with the same arguments). The WAV plays in Preview and **Download WAV** saves it. Nothing is sent to the model or the gateway. Windows has no supported engine, and a missing engine is shown instead of the Render button working.
- **Attach files to a message (CREAO-02)**: Choose **+** in the composer. **Files from this device** attaches images or UTF-8 text files; **Files from the workspace** lets you browse the folder bound to the chat (its worktree, when it has one), tick several text files or type a path inside the folder. Text files can be up to 32 KiB each, with at most 10 attachments per message, and the model reads their contents with the message. Protected files such as `.env` are not offered; a binary or larger file is refused with the reason. You can also drop files on the composer or paste images.
- **Files tool: attach and copy (CREAO-07)**: In the **Files** tool, open a file and choose **Attach to chat** to add its saved text to the main draft as an attachment (the same 32 KiB and 10-attachment limits as **+**). **Copy text files from this device here** copies UTF-8 text files of up to 5 MiB into the selected folder, or the folder of the selected file; a name that already exists is reported as a conflict and never overwritten, and Git metadata and protected files such as `.env` are refused. Both are unavailable in the last-commit view and on SSH hosts.
- **Mention MCP tools (CREAO-06)**: Type `@` in the composer to list the tools of enabled local MCP plugins next to roles, skills and ego lite. Each is shown by the name the model calls it (`plugin__<plugin>__<tool>`) with its plugin and description; choosing one writes that name into the draft so you can point the model at that tool. Tools of plugins that are not enabled are never offered; the menu says when none is enabled or when the list could not be read, with **Retry**.
- **Video studio (CREAO-08)**: Type `/video` at the start of a line in a conversation's composer to open the video studio in Preview. On an empty chat's home, the **Video studio** card's **Open video studio** opens the same studio (CREAO-17). **Add images** from this device (PNG, JPEG, WebP, AVIF or BMP), reorder or remove them and set each one's duration in seconds, then **Play preview** or **Export video**: the browser records a silent 1280 × 720 MP4 or WebM on this device in real time, and **Download** saves it. Keep the window visible while it encodes; if it is hidden or stops drawing, the export is refused and no file is made, and leaving the studio (another Preview item, another tab or another conversation) stops a running preview or export. Each conversation has its own studio: its images, durations and finished export stay with it and are not shown in other conversations. Deleting the conversation releases its studio. The studio is a tool, not a version of the reply's artifacts: while it is open, Preview shows its title and **View vN** opens the latest reply's artifact. Images never leave the device, and each sequence lasts while the window stays open. A window that cannot record video (such as the desktop app's WebView) exports with FFmpeg on the computer running noexp instead (CREAO-14): `ffmpeg` from `/opt/homebrew/bin`, `/usr/local/bin` or `/usr/bin`, or the program `NOEXP_FFMPEG_BIN` names; each image is sent as the canvas the preview draws, FFmpeg writes a 1280 × 720 MP4 with the same order and durations (up to 64 images and 5 minutes, at most 48 MiB), and the file comes back to the window for **Download**. The window need not stay visible for this export, and Stop kills FFmpeg without making a file. Without FFmpeg the studio says why and only offers the preview. If a window's own recording fails, FFmpeg encodes the video instead and the studio says so.
- **SVG to PNG (CREAO-13)**: Type `/image` at the start of a line in the composer to add a request for SVG artwork to your draft (your own description stays above it); edit it and send it to your configured model. When the reply contains a fenced `svg` block, open it in Preview and choose **Export PNG**: the browser draws the SVG on this device without running its scripts and saves a PNG that keeps transparent areas, at the SVG's own pixel size scaled down to at most 4096 pixels on the longer side (300 × 150 when the SVG gives no size). An invalid SVG is refused with the reason.
- **Offline transcription (CREAO-15)**: Type `/transcribe` at the start of a line in a conversation's composer to open the transcription tool in Preview. Choose an audio file from this device (any format the window can decode, up to 40 seconds and 24 MiB) and choose **Transcribe**. whisper.cpp on this computer transcribes it: `whisper-cli` from `/opt/homebrew/bin`, `/usr/local/bin` or `/usr/bin`, or the program `NOEXP_WHISPER_BIN` names, with the GGML model file `NOEXP_WHISPER_MODEL` names (noexp does not download one). The audio is not uploaded and nothing is sent to the model. Edit the transcript and choose **Add to chat draft** to append it to that conversation's draft. Without a program or model the tool says which is missing and cannot run.
- **Reloading a tab (CREAO-11)**: Reloading the same browser tab reopens the chat it showed, and Preview with the item you chose for each chat (for example an older version, a slide deck or a narration of a reply). The unsent text comes back from the database as before. Attached files are kept only in the page's memory, so after a reload the composer says how many are no longer attached; attach them again. A video studio comes back without its images. A new tab or a restart opens the newest chat with Preview closed.
- **Run an approved plan (CREAO-12)**: In **Tasks → Workflows**, start a plan from the chat draft (**Use the chat draft**) or type a summary and steps, submit it for approval and approve it. **Run approved plan** sends the summary and the unfinished steps to this chat's agent as one reply that you follow in the chat and can stop under **Background Tasks**; verification commands are not sent and stay with **Run Verification**. Typing `/workflow run` at the start of a line in the composer does the same; without an approved plan it says so and opens Workflows. If an approval response is still arriving, the run command waits and reloads the plan while preserving the originally requested revision; a failed change remains visible and prevents that waiting run (P9-WORKFLOW-RUN-WAIT). Only the revision you approved runs, and only once: editing the plan sends it back to review, and after the reply finishes choose **Review again before another run** to run it again.
- **Configuration versions (CREAO-16)**: Each scheduled job keeps its latest 20 configurations (name, prompt, skill, role, model, time limit, schedule and tags) as numbered versions in the local database; jobs that existed before the upgrade start with the configuration they had. Saving a change adds a version; switching the job on or off, running it, or saving it unchanged does not. In **Tasks → Schedules**, the history button on a job lists its versions; choosing one shows it read-only. **Restore as the current version** saves the chosen version as a new one and keeps the job's on/off switch, linked chat and run history; if the job is on and the schedule changes, its next run follows the restored schedule. A restore is refused if the job was changed after the list was loaded (the list reloads), if the version names a skill or role this app does not have, or if its model is no longer offered by the gateway.
- **Task files and one-time input (CREAO-10)**: In **Tasks → Schedules**, the download button on a job saves it as a task file (JSON with the name, prompt, skill, role, model, timeout, schedule and tags; never its conversation, switch or run history). **Import task file** opens such a file in the editor as a preview; saving it creates a new job that is paused and runs in a new conversation of its own, and Cancel creates nothing. A file that is not a valid task file is refused with the reason. A skill or role this app does not have is marked as not available, and the job is not saved until you choose another one or none; a model the gateway does not offer is refused when you save. Each job also has **Extra input for this run only**: the text is added after the prompt when you click **Run now**, the saved prompt does not change, and the box empties once that run completes (it keeps the text if the run fails). The editor has a **Model** choice (the conversation's model, or one the gateway offers). A job edited while it runs keeps the edit when the run finishes.
- **TodoList & Hierarchical TaskList**: Track quick priority/tag-filtered todos alongside parent-child work task trees with automatic bottom-up progress aggregation, acceptance criteria, evidence references, and 1-click splitting from Skill checklists.

### Local Workspace, Managed Terminal, Permissions, Grounding & Workflows (`v0.1.0`)

- **T3 Workspace Bar, Git Worktree, Diff & Checkpoints**: Bind a local project directory to any conversation, inspect branch/dirty status and detected `CLAUDE.md`/`AGENTS.md` context files, spin up isolated Git Worktrees, review colorized unified Git Diffs, and save or roll back non-destructive turn Git Checkpoints with mandatory two-step confirmation.
- **Managed Local Terminal**: Execute local commands inside the bound workspace with live `stdout`/`stderr` streaming, `<1s` process-group **Stop** cancellation, and inline full-output inspection for large outputs.
- **Three work modes & `Shift+Tab` cycle**: **Plan** is read-only, **Collaborate** asks for governed changes, and **YOLO** runs within the approved isolated workspace while fixed safety rules still apply. Legacy `supervised`/`auto_edit` settings migrate to Collaborate and `auto` to YOLO. Defaults, command rules and grounding are configured in **Settings → Permissions**.
- **Code-Level Grounding (Anti-Hallucination)**: Enforces **Read-Before-Edit** on existing workspace files, anchors prompts with real project context (`CLAUDE.md`/`AGENTS.md` and `git status` inside untrusted data tags), tracks real passing command receipts, and highlights unverified completion claims directly in the chat stream.
- **Plan-First Workflows & Live Background Tasks**: Follow structured 5-stage workflows (`Plan` → `Review` → `Execute` → `Verify` → `Done`) with one-click plan approval that automatically snapshots a Git Checkpoint, and monitor or stop live background activity across runs, sub-agents, schedules, terminal, SSH, plugins, and workflows from the top-bar activity pill and Workflow Drawer.

### Workspace Shell & Built-In Theme Presets

- **Streamlined 3-Pane Shell**: Combines a recessed navigation sidebar (with live running/workspace indicators and a quick-access footer for **Skills**, **Memory** and **Plugins**), a consolidated top bar (`Tools ▾` and `System ▾` menus covering the drawers plus inline `EN / 简 / 繁` language switching), a docked confirmation strip directly above the composer, and a single split-workspace tab bar for files, changes, preview, ego lite, terminal, review and native desktop capabilities as available.
- **3 Light/Dark Theme Presets**: Choose **Warm Paper / Carbon** (default), **Crisp / Midnight Slate**, or **Mist Orchid / Velvet** in **Settings → Appearance**, paired with instant Light/Dark switching and pre-paint CSP-hashed theme persistence.

---

### Environment variables

Every `NOEXP_*` variable the app reads is declared once in `crates/kernel/src/env.rs`. A value that does not follow its rule stops the app with `CFG-001` naming the variable; it is never replaced by the default. The table below is generated from that file (`node scripts/check-env-registry.mjs --write`), and `pnpm check` fails when they differ.

<!-- env-registry:start -->
| Variable | Value | Default | Meaning |
|---|---|---|---|
| `NOEXP_TEST_MODE` | `1`/`true` or `0`/`false` | off | Marks a test run: memory secret storage is allowed, tool binaries are not auto-discovered and the loopback test gateway is allowed. |
| `NOEXP_SECRET_BACKEND` | `file` or `memory` | file | Secret storage: an owner-only 0600 file beside the database; memory is available only in test mode. |
| `NOEXP_DATA_DIR` | path | the system app data directory | Absolute directory for an isolated desktop run: database, lock, logs, file credentials and a private WebView. |
| `NOEXP_DIST_DIR` | path | ./dist, then dist next to the server executable | Frontend build the HTTP server serves; empty means unset. |
| `NOEXP_ALLOWED_HOSTS` | comma-separated list | none | Extra Host headers the HTTP server accepts; it never changes the bind address. |
| `NOEXP_WORKSPACE_DOCUMENTS_DIR` | path | the user's Documents folder (Documents in the data directory in test mode) | Folder under which new managed workspaces are created. |
| `NOEXP_LOG` | text | RUST_LOG, then info | Log filter directives (tracing EnvFilter syntax) for the log file and console. |
| `NOEXP_LOG_CONSOLE` | `1`/`true` or `0`/`false` | off | Also print logs to the console in a release build (debug builds always do). |
| `NOEXP_LOG_RETENTION_DAYS` | whole number, 0 to 36,500 | 14 | Days a daily log file is kept. |
| `NOEXP_LOG_MAX_BYTES` | whole number, at least 1 | 209,715,200 | Total size of the log directory, in bytes, above which the oldest log files are deleted. |
| `NOEXP_HOOK_ACTIVE` | `1`/`true` or `0`/`false` | off | Set to 1 by noexp on the lifecycle hook commands it runs; while on, no further hooks fire. |
| `NOEXP_SANDBOX_EXEC_BIN` | path | /usr/bin/sandbox-exec | macOS sandbox-exec binary that confines terminal commands. |
| `NOEXP_PI_BIN` | path | noexp-pi beside the executable, then third_party/pi/dist/<platform>/package/pi | Pinned pi coding-agent binary run in confined RPC mode (ADR-018); SHA-256 verified before spawn. |
| `NOEXP_CUA_DRIVER_BIN` | path | cua-driver in ~/.local/bin, ~/.cargo/bin, PATH, /opt/homebrew/bin or /usr/local/bin | cua-driver executable run in persistent MCP stdio mode for desktop Computer Use (CUA-01). |
| `NOEXP_SPEECH_BIN` | path | /usr/bin/say on macOS; espeak-ng, then espeak, on Linux | Speech engine that renders narration (CREAO-09); it must take the same arguments as the platform's default engine. |
| `NOEXP_WHISPER_BIN` | path | whisper-cli in /opt/homebrew/bin, /usr/local/bin or /usr/bin | whisper.cpp command-line program that transcribes audio offline (CREAO-15). |
| `NOEXP_WHISPER_MODEL` | path | none; offline transcription is unavailable until it is set | whisper.cpp GGML model file used for offline transcription (CREAO-15). |
| `NOEXP_FFMPEG_BIN` | path | ffmpeg in /opt/homebrew/bin, /usr/local/bin or /usr/bin | FFmpeg program that encodes the video studio's MP4 export when the window cannot record video (CREAO-14). |
| `NOEXP_TEST_GATEWAY_ADDR` | text | the real model gateway | Numeric loopback socket address of a local test gateway; needs NOEXP_TEST_MODE=1 and a build with the test-gateway feature. |
| `NOEXP_TEST_GATEWAY_FIRST_BYTE_MS` | whole number, at least 0 | 60,000 | First-byte timeout, in milliseconds, for the loopback test gateway. |
| `NOEXP_TEST_SIGN_IN_WAIT_MS` | whole number, 1 to 300,000 | 300,000 | OAuth callback timeout in milliseconds; only used in test mode with test-gateway enabled. |
| `NOEXP_UPDATE_PUBLIC_KEY` | text, read when the app is compiled | none | Build time: updater signature public key; without it the desktop build has no updater. |
| `NOEXP_UPDATE_ENDPOINT` | text, read when the app is compiled | none | Build time: default update feed URL offered in Settings. |
<!-- env-registry:end -->

## Troubleshooting (Symptom → Module)

| What you see | Check first | Check next |
|---|---|---|
| Spinner never finishes | Diagnostics panel: which phase it stopped in | `RUN` logs |
| Gateway error | `NET-*` error code and class | Attempt HTTP status & latency |
| Off-topic or unexpected answer | Trace: capability requests & reasons, recalled memories, template version | `PRM` logs |
| Tool not called or wrong arguments | Trace: tool calls for that turn | `TOL` logs |
| Unexpected confirmation prompt | Confirmation card: matched rule & layer | `GRD` logs |
| Browser stopped responding | Diagnostics: browser ownership state & `ego lite` version | `BRW` logs |
| Desktop automation blocked or unavailable | Desktop panel status/permissions & `CMP-*` error code (`CMP-040`/`CMP-041`/`CMP-052`) | `CMP` / `GRD` logs |
| SSH connection failed | Self-check result for `ssh` | `SSH` logs (`ssh` stderr output) |
| Plugin tool disappeared | Plugins panel: disabled due to manifest/file hash change? | `PLG` logs |
| Memory missing or wrong | Mounted palaces on the conversation; trace recalled memory IDs | `MEM` logs |
| Earlier context forgotten in long chats | Context panel compaction records: which segment was summarized | `CTX` logs |
| Long conversation getting slower or costlier | Context panel budget usage; frequent compaction in trace? | `CTX` logs |
| Delegated sub-task result missing | Diagnostics delegated sub-run tree | `TOL` logs for delegation outcome |
| Conversations or settings missing | `STO-*` error code | Database migration version |
| Button click has no effect | Whether the command reached `IPC` or `SRV` logs | Otherwise check `UI` logs |

本地 CLI 的 `--cwd` 可用相对路径，按启动进程的目录解析；`--ssh` 下仍为远端路径。

### 工作区上下文提及（P9-MENTIONS）

绑定文件夹后，在输入框键入 `@` 可模糊选择文件、目录或 `@diff` / `@git`。
`@file:` 与 `@folder:` 可限定候选类型。文件附加当前内容；目录附加递归路径清单；
差异附加真实 Git 工作区改动。选择时重新读取，敏感路径、符号链接和超过 32 KiB
的上下文会明确拒绝；取消读取不会追加附件。每次索引最多遍历 10,000 项（含被过滤项），达到预算时显示提示。

文件进入 pi 上下文时，每次重新加载绑定工作区内从根目录到文件所在目录的
`AGENTS.md`，以及 `.noexp/rules/*.md` 中匹配的规则。规则可用 frontmatter
`globs: ["src/**/*.rs", "tests/**/*.rs"]`（JSON 字符串数组），也可用逗号分隔
字符串或 YAML 的逐行 `-` 列表；`paths` 是 `globs` 的同义键。无 glob 的规则
应用于所有文件，匹配区分大小写，`*` 不跨目录，`**` 匹配任意层目录。
这些文本保持不可信内容边界，不授予工具权限。模式语法复用 [glob](https://docs.rs/glob/latest/glob/struct.Pattern.html)。

P9-MENTIONS-HARDEN：文件工具只有收到同调用 ID、同工具名的成功结果后才参与
动态规则加载。越界或敏感候选不会影响其他合法文件的规则；真实规则读取和格式
错误仍明确返回。切换会话或绑定目录后，旧索引和未完成的附件结果立即失效。
文件、目录及规则读取在后台执行，不占用异步调度线程。角色、技能和 MCP 工具保持原有文字匹配。


### 应用导航（P9-CHROME）

桌面宽度下收起侧栏后保留 50px 图标栏；角色、集成和技能分别使用
`/apps`、`/integrations`、`/skills` 完整页面。浏览器前进、后退恢复页面。
设置居中打开，独立于底层页面；历史导航保留未保存草稿，关闭时仍需保存或放弃。
通知铃汇总待答复请求、最近 20 次定时任务结果和当前对话的网关实报用量；
没有用量报告时明确显示未报告，读取失败显示原因。

The memory recall benchmark runs in its own Cargo test process and warms each measured connection before timing. It retains the 20× SQL and 15× asynchronous speedup gates over the same 10,000-record baseline. See [P9-MEMORY-BENCH](docs/fix-ledger.md#p9-memory-bench).

Settings keeps unsaved non-credential preferences in the current browser tab across reloads. API Keys remain in memory until saved to the local credential file; a reload confirmation protects unsaved credential edits. Explicitly discarding the draft clears its tab copy. See [APP-QA-SETTINGS-DRAFT-01](docs/fix-ledger.md#app-qa-settings-draft-01).

Delegation benchmarks validate worker ordering separately from verifier requests and check actual accepted/rejected worktree changes. [APP-QA-DELEGATE-PROTOCOL-01](docs/fix-ledger.md#app-qa-delegate-protocol-01)

HTTP event subscriptions pause when a document leaves and resume on return, freeing connections for the next page. [APP-QA-NAV-STREAM-01](docs/fix-ledger.md#app-qa-nav-stream-01)

Web readiness uses supported probes and retains desktop setup guidance for native computer control. [APP-QA-WEB-READINESS-01](docs/fix-ledger.md#app-qa-web-readiness-01)

Direct `/skills` navigation waits for session initialization before binding its conversation, so reload keeps the skills page open. [APP-QA-SKILLS-ROUTE-01](docs/fix-ledger.md#app-qa-skills-route-01)

Interactive terminals accept input from live execution state and preserve focus across session updates. [APP-QA-PTY-INPUT-01](docs/fix-ledger.md#app-qa-pty-input-01)

Composer resizing schedules height changes outside the observer callback, preserving multiline drafts without layout-loop errors. [APP-QA-RESIZE-01](docs/fix-ledger.md#app-qa-resize-01)

Track 3 首跑发现并修复 `BENCH-100-CHROME-01`：测试浏览器使用临时配置内的凭据存储，真实 Cookie 往返及正常退出由独立回归验证。证据保存在 `bench/results/bench-100/bugs-found.json`。

`BENCH-100-CHROME-PORT-01` 修复测试浏览器重启时旧调试端点竞态；持久 Cookie 在临时配置内跨真实进程重启验证。

`BENCH-100-MCP-01` 修复受管匿名 HTTP MCP 在真实 pi 沙箱内的发现与调用；需要认证的端点仍明确拒绝，未增加 OAuth 凭据存储。

`BENCH-100-GIT-01` 为 `@git` / `@diff` 的共享附件补全真实基准 revision 与 Git 返回的说明。

`BENCH-100-MODELS-01` 修复聊天目录误收 TTS 与嵌入模型；目录过滤与同步继续共用唯一实现。

`BENCH-100-WS-01` 让 pi 的 WS → SSE 回退通过既有运行事件显示 NET-015；真实浏览器回归验证提示与完整回答，三语明确无需重发。

Track 3 的原始命令记录和逐阶段观察位于 `bench/results/bench-100/runs/`。`node bench/run.mjs --skip-system-keychain` 可在禁止盘点用户钥匙串的环境运行旧基准；S1 明确记为未测，0600 文件回归与全量测试仍需单独通过。500k 扫描、MCP 超时、SSH 转发重启和二十轮对话加十次 PTY 均执行实际代码路径。
