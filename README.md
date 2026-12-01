# noexp

**noexp** is a local-first AI agent workspace powered by a Rust 8-crate core and a React + TypeScript frontend. It runs natively as a **Tauri v2 desktop app** or as a **local HTTP shell**, with built-in safety guardrails, unified user confirmations, multi-agent delegation, persistent Memory Palaces, `ego lite` browser automation, Computer Use desktop automation (`agent-desktop`), OpenSSH remote execution, and MCP stdio plugins.

See [`docs/glossary.md`](docs/glossary.md) for the canonical terminology and error-code prefix reference, and [`docs/CHANGELOG.md`](docs/CHANGELOG.md) for the consolidated **`v0.1.0`** changelog and engineering milestones.

---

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
  - `agent-desktop` (`vercel-labs/agent-desktop`) for local desktop accessibility-tree automation (Computer Use)
  - `ssh` (**OpenSSH** client) for remote host operations
  - `git` for isolated Worktree, unified Diff, and turn Checkpoint rollbacks
  - `claude` / `codex` CLIs (auto-probed in Workspace Bar when installed on `PATH`)
  - **Qdrant** (optional) for external Memory Palace vector backends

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
- `--lan` — enable **Local + LAN dual-mode** (binds `0.0.0.0:<PORT>` so both `http://127.0.0.1:<PORT>` and `http://<LAN-IP>:<PORT>` are accessible while still enforcing Host/Origin checks and session auth)
- `--bind <IP>` / `--allowed-host <HOST>` — explicit bind address or additional allowed Host header (also configurable via `NOEXP_ALLOW_LAN=1`, `NOEXP_BIND_ADDR`, `NOEXP_ALLOWED_HOSTS`)
- `--db <PATH>` — custom SQLite database path
- `--dist <DIR>` — built frontend directory (defaults to `./dist`)

On startup, `server` prints the local URL, any LAN URLs (in `--lan` mode), the session `access_code`, and a one-time bootstrap URL containing a single-use token (exchanged for an `HttpOnly` session cookie with CSRF protection).

---

## Common Commands

All workspace scripts are defined in [`package.json`](package.json):

| Command | Purpose |
|---|---|
| `pnpm dev` | Start Vite frontend dev server (`http://localhost:1420`) |
| `pnpm build` | Run TypeScript typecheck (`tsc --noEmit`) and production Vite bundle (`dist/`) |
| `pnpm preview` | Serve the built `dist/` bundle locally on port `1420` |
| `pnpm typecheck` | Run TypeScript type checking without emitting files |
| `pnpm test:ts` | Run all Node/TypeScript unit & contract tests (`node --test tests`) |
| `pnpm test:rust` | Run all Rust workspace tests (`cargo test --workspace`) |
| `pnpm test` | Run full verification: `typecheck` + `test:ts` + `test:rust` |
| `pnpm check` | Run all 8 enforced architecture, isolation, and code-hygiene gates (`scripts/check.mjs`) |
| `pnpm metrics` | Print live workspace LOC, `kernel` budget, Rule 10 max file size, shared-module reuse heat, and completeness report (`node scripts/metrics.mjs`) |
| `pnpm gen:bindings` | Regenerate TypeScript bindings in `src/core/bindings/` from `crates/kernel` via `ts-rs` |
| `pnpm tauri` | Invoke Tauri CLI inside `crates/desktop` (e.g. `pnpm tauri info`) |
| `pnpm tauri:dev` | Launch the Tauri desktop app in development mode |
| `pnpm tauri:build` | Build native desktop installers (`.dmg`/`.app`, `.deb`/`.AppImage`, `.msi`/`.exe`) |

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
                       │crates/kernel│  Shared types, ports, AppError (<=1500 LOC)
                       └─────────────┘
```

| Crate | Responsibility | Exclusive External Capability |
|---|---|---|
| `kernel` | Cross-boundary DTOs, trait ports, `AppError`, `Secret`, token estimation, URL validation | None (pure) |
| `store` | SQLite conversations, message tree, settings, `run_trace`, stored outputs, embedded Memory Palaces, OS keychain secrets | Database & OS keychain |
| `net` | Model streaming (OpenAI & Anthropic), embeddings, Qdrant REST v1, model catalog, opt-in remote telemetry | Network |
| `drivers` | `ego lite` browser driver, `agent-desktop` Computer Use driver, managed local terminal/sandbox, OpenSSH executor, MCP stdio plugin host | Spawning processes |
| `core` | Run loop & state machine, L1–L7 prompt compiler, 4-level context compaction, guardrails & `AskGate`, tools & Layer 3 multi-agent orchestration | None (uses ports only) |
| `app` | Dependency wiring, unified `Command` dispatcher, `Notice` bus, logging setup, `diagnose` runner | None |
| `desktop` | Tauri v2 native desktop shell & isolated preview protocol | Tauri runtime |
| `server` | Localhost HTTP shell with one-time token auth, CSRF, and SSE stream | Local HTTP listener |

---

## Configuration Guides

### Model Gateway & Secrets

- Open **Settings → Gateway** to configure an OpenAI-compatible or Anthropic endpoint and API key.
- API keys are stored in your **OS keychain** (macOS Keychain / Windows Credential Manager / Linux Secret Service). If no keychain is available, noexp degrades explicitly to a `0600` key file and flags it in Settings.
  `pnpm test`, `pnpm test:rust`, and the CI Rust test step set `NOEXP_TEST_MODE=1` and `NOEXP_SECRET_BACKEND=file`. The file backend stores credentials beside the temporary database with `0600` permissions and reports `keychainDegraded`. Set both variables explicitly when invoking Cargo or the benchmark directly. With neither variable set, store unit tests that reach the OS keychain stop at `STO-016` before access. Tests in other crates can still access the OS keychain through the store dependency. Invalid backend settings fail at storage initialization.
- A stalled model stream terminates when its idle budget expires, preserving the partial reply instead of restarting the timeout through automatic retries (card 1.1, B8).
- First-byte waiting is capped at 60 seconds regardless of prompt size. Compatibility requests share this deadline, and a first-byte timeout ends the turn (card 1.1, B9).
- Local loopback gateways (`http://localhost:*` / `http://127.0.0.1:*`) work without requiring an API key.

### Memory Palace

- Open **Memory Palace** to create isolated knowledge stores (**Palaces**) organized into **rooms**.
- **Backends**:
  - **Embedded SQLite** (default): one physical `.db` file per palace with FTS5 full-text search + vector cosine similarity + RRF fusion, plus a **keyword-only** mode requiring zero embedding calls.
  - **External Qdrant**: REST v1 backend with one isolated collection per palace (`noexp_palace_<id>`) and API keys stored in the OS keychain.
- **Multi-read / Single-write**: Mount multiple palaces to a conversation for recall; index `0` is the sole default write target.
- **Anti-injection hardening**: Automatic memory distillation extracts only untainted user turns; tainted `remember` tool calls require explicit user confirmation; explicit remembers emit a 1-click Undo banner; deleting a conversation removes only auto-distilled entries and preserves explicit memories.

### `ego lite` Browser Automation

- Install `ego-browser` on your `PATH` (when absent, noexp hides browser tools from models and shows setup guidance in the Browser panel).
- noexp manages **BrowserSpace** ownership (`Idle` / `Agent` / `HandedOff` / `User`): login/CAPTCHA/2FA pages automatically hand off to you in `ego lite` and resume cleanly on the next turn; manual user takeover stops agent actions immediately.
- Loopback, private-network, link-local, and cloud-metadata URLs are blocked against SSRF; first-time site visits request confirmation per conversation and can be revoked at any time; you can choose an isolated signed-out browser profile.

### Computer Use (`agent-desktop`)

- Install `agent-desktop` (`vercel-labs/agent-desktop`) on your `PATH` (e.g. `/opt/homebrew/bin/agent-desktop`) or set `AGENT_DESKTOP_BIN`. Open the **Desktop** panel (`ComputerPane`) to inspect runtime availability, OS accessibility/screen-recording permissions, open windows, incremental accessibility-tree snapshots (`@ref` + `treeDiff`), and screenshots across both Desktop (Tauri) and HTTP shells.
- Agents obtain `computer_observe`, `computer_act`, and `computer_screenshot` only after you approve `request_capability(computer)` for the conversation.
- **Background-first & 4 Safety/Verification Mechanisms**:
  - **Incremental `treeDiff`**: caches per-window baselines so repeat snapshots return structural diffs rather than full trees.
  - **Post-action `suspectedNoop` detection**: verifies post-action accessibility deltas and reports `suspectedNoop` if the UI did not change.
  - **Hard privacy & dangerous-operation guardrails**: unconditionally refuses observation, screenshots, and actions targeting password managers, Keychain, System Settings privacy/security panes, and payment/credential windows (`CMP-040`) across English, Simplified Chinese, Traditional Chinese, and macOS bundle IDs, and hard-blocks system quit/lock/wipe shortcuts (`CMP-041`) and `close-app --force` (`CMP-042`).
  - **Foreground escalation confirmation**: runs strictly headless in the background by default; escalating to foreground physical input (`--headed`, pointer/focus actions, or untargeted key presses), opening background context menus/dialogs, or clicking high-risk labels requires explicit confirmation through the unified **Ask** card.

### OpenSSH Remote Execution

- Open **SSH** to import host aliases from `~/.ssh/config` or add custom hosts.
- Host key fingerprints are presented through the unified **Ask** confirmation card on first connection; read-only mode restricts commands; cancelling an active command stops the local `ssh` process within 1 second and notifies you if the remote process may still be running.

### MCP Stdio Plugins

- Register local MCP stdio plugins with a `manifest.json` (see `examples/mcp-demo-plugin/` for a runnable reference).
- Enabling a plugin means trusting its author. noexp verifies manifest and entry-file SHA-256 hashes on load/start (tampered plugins are automatically marked tampered, stopped, and stripped of auto-approval), runs plugins with `env_clear()` + explicit `env_allowlist`, freezes the tool snapshot at run start, and applies built-in guardrails and confirmation cards to every plugin tool call.

### Diagnostics, Feedback, Activity Monitor & Telemetry

- **Web Unlock & SSE Resync**: When using the local HTTP shell without an active cookie (`401`), the Web Unlock screen accepts the terminal access code printed at startup; SSE lag (`system:lagged`) or reconnects automatically resync workspace state.
- **Diagnostics & Self-Check (`diagnose`)**: Open **Diagnostics** to inspect the multi-level run & delegated sub-run trace tree, copy structured `file:line` diagnostics, or run the one-click **Self-Check (`diagnose`)** across database, keychain, gateway, Memory Palaces, `ego lite`, `ssh`, and enabled plugins.
- **One-Click Feedback & Issue Inbox**: Submit structured bug reports prefilled with `errorCode`, `sourceFile:sourceLine`, `modulePath`, and `runId`, preview the redacted diagnostics package (zero message bodies or secrets), and triage reports (`open` → `triaged` → `resolved`).
- **Activity & Error Monitor**: Inspect run reliability KPIs, source-accurate `file:line` error hotspots, usage trend buckets, live **Code & Reuse** LOC/import heat metrics, and **Version Milestones** (`v0.1.0`).
- **Remote reporting** is **disabled by default**. If enabled in Settings or Monitor, you choose between **Stats** (strict numeric/enum whitelist only) and **Full Logs** (redacted logs with explicit pre-enable confirmation and live payload preview); neither tier ever sends message bodies or secrets.

### Skills Library, Specialist Agents, Scheduled Loops & Work Tasks

- **Skills Library & Multi-Tagging**: Browse curated Skills across Research, Engineering, Operations, Analysis, and General categories, customize or import/export via JSON or Markdown, filter conversations by multi-tags in the sidebar, and non-destructively attach Skill checklists in the composer.
- **Specialist Agents**: Delegate complex work to built-in roles (`researcher`, `builder`, `operator`, `verifier`, `general`) or domain specialist roles (`research_scientist`, `software_engineer`, `operations_specialist`) with automatic evidence verification and single-round rework.
- **Persistent Scheduled Tasks Loop**: Create interval, standard 5-field Cron, or one-shot jobs bound to a Skill and specialist role; jobs execute automatically in the background across both Desktop and HTTP shells with persistent run history.
- **TodoList & Hierarchical TaskList**: Track quick priority/tag-filtered todos alongside parent-child work task trees with automatic bottom-up progress aggregation, acceptance criteria, evidence references, and 1-click splitting from Skill checklists.

### Local Workspace, Managed Terminal, Permissions, Grounding & Workflows (`v0.1.0`)

- **T3 Workspace Bar, Git Worktree, Diff & Checkpoints**: Bind a local project directory to any conversation, inspect branch/dirty status and detected `CLAUDE.md`/`AGENTS.md` context files, spin up isolated Git Worktrees, review colorized unified Git Diffs, and save or roll back non-destructive turn Git Checkpoints with mandatory two-step confirmation.
- **Managed Local Terminal**: Execute local commands inside the bound workspace with live `stdout`/`stderr` streaming, `<1s` process-group **Stop** cancellation, and inline full-output inspection for large outputs.
- **4-Mode Permissions & `Shift+Tab` Cycle**: Switch seamlessly across **Plan** (read-only), **Supervised** (ask every write/command), **Auto Edit** (auto-approve workspace edits), and **Auto** (sandboxed auto-run) via the composer pill or `Shift+Tab`. Configure default mode, allow/deny command prefixes (such as `cargo test:*` or `git status:*`), and strict grounding in **Settings → Permissions**; built-in Fixed safety redlines always require explicit confirmation.
- **Code-Level Grounding (Anti-Hallucination)**: Enforces **Read-Before-Edit** on existing workspace files, anchors prompts with real project context (`CLAUDE.md`/`AGENTS.md` and `git status` inside untrusted data tags), tracks real passing command receipts, and highlights unverified completion claims directly in the chat stream.
- **Plan-First Workflows & Live Background Tasks**: Follow structured 5-stage workflows (`Plan` → `Review` → `Execute` → `Verify` → `Done`) with one-click plan approval that automatically snapshots a Git Checkpoint, and monitor or stop live background activity across runs, sub-agents, schedules, terminal, SSH, plugins, and workflows from the top-bar activity pill and Workflow Drawer.
- **External CLI Detection**: Automatically probes local `claude` and `codex` CLI availability and version info for workspace integration.

### Workspace Shell & Built-In Theme Presets

- **Streamlined 3-Pane Shell**: Combines a recessed navigation sidebar (with live running/workspace indicators and a 2×2 quick-access footer for **Skills**, **Memory**, **Plugins**, and **SSH**), a consolidated top bar (`Tools ▾` and `System ▾` menus covering all 15 drawers plus inline `EN / 简 / 繁` language switching), a docked confirmation strip directly above the composer, and a 5-tab split workspace (**Diff** | **Preview** | **ego lite** | **Terminal** | **Desktop**).
- **3 Light/Dark Theme Presets**: Choose **Warm Paper / Carbon** (default), **Crisp / Midnight Slate**, or **Mist Orchid / Velvet** in **Settings → Appearance**, paired with instant Light/Dark switching and pre-paint CSP-hashed theme persistence.

---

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
