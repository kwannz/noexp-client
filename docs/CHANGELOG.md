# Changelog

All notable changes to **noexp** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and semantic versioning (`vMAJOR.MINOR.PATCH`). Current project version is locked at **`0.1.0`**; all milestones, architectural upgrades, audit hardenings, and real-machine verifications are consolidated chronologically below.

---

## [v0.1.0] - 2026-12-01

- **Card 2.5 — Test Truthfulness, Real Terminal Permissions, Benchmark CI & Section 4.5 Alignment (Items 2.5.1–2.5.4):**
  - **2.5.1 Runtime-Only Tests & Check #11 (`scripts/check-test-truthfulness.mjs`)**: eliminated source-file regex/position assertions across `tests/` by converting tests to execute real code under test, and enforced Check #11 (`test-truthfulness`, 0 `.ts`/`.tsx`/`.rs` reads in `tests/`) in `pnpm check`.
  - **2.5.2 Real Terminal Permission Tests (`crates/core/tests/permissions_terminal.rs`)**: replaced stub terminals with the real `crates/drivers` sandboxed terminal running in temporary `git init` repositories and asserting real filesystem outcomes.
  - **2.5.3 Strict Benchmark macOS CI Job (`.github/workflows/ci.yml`)**: added macOS `benchmark` CI job executing `node bench/run.mjs --strict` with `NOEXP_TEST_MODE=1 NOEXP_SECRET_BACKEND=file`.
  - **2.5.4 Truthful Backend, Dynamic Models & Benchmark Checks (`T1`–`T6`, `M1`)**: enforced per-job schedule timeouts (`timeout_secs`, `v012_schedule_timeout.rs`, `timed_out`/`SCH-011`, `T1`), non-cancellable SSH/plugin `may_still_be_running` status (`T2`), word-bounded numeric grounding checks (`T3`), async DNS resolution in outbound address policy (`crates/net/src/dns.rs`, `T4`), zero-extra-read keychain `diagnose` + runtime log retention rollover (`T5`, `T6`), dynamic live `/v1/models` catalog with explicit unconfigured/unavailable UI states (`M1`), removal of hardcoded version milestones, and `README.md` claim alignment.

- **Card 2 — Codebase Organization, Glossary Alignment, Single-Owner State & Telemetry Removal (Items 2.1–2.7):**
  - **2.1 Content-Based File Renames & Main-Path Docs (`M12 #1`, `M12 #3`)**: renamed stage/round/phase/v041 Rust source modules, migrations, Rust tests, and 17 JS tests via `git mv` by domain; split `goalCommands.ts` and `bridge_goal.rs` into domain modules; added top-of-file execution path maps in `crates/core/src/run/runner.rs` and `src/app/useWorkspaceActions.ts`.
  - **2.2 Glossary Terminology Alignment & `pnpm check` Enforcement (`M12 #2`)**: unified `ScenarioPreset` -> `Skill`, `OffloadedRef` -> `StoredOutput`, `ApprovalRequest`/`ApprovalDecision`/`ApprovalGate` -> `AskRequest`/`AskDecision`/`AskGate`, `HarnessEvent`/`HarnessPhase`/`HarnessRunner` -> `RunEvent`/`RunPhase`/`RunEngine`, event prefixes (`run:*`, `ask:*`), `HitlApprovalBanner` -> `AskBanner`, `useHarnessEvents` -> `useRunEvents`, and frontend 3 task kinds (`todos`, `workTasks`, `backgroundJobs`) without altering SQLite schema columns; enforced via `scripts/check-glossary.mjs` (Check #9).
  - **2.3 Single Command Dispatch Registry (`M12 #4`)**: consolidated all commands into one static `COMMAND_TABLE` in `crates/app/src/command_registry.rs` with startup duplicate-name assertion (`APP-010`) shared identically by `desktop` and `server`.
  - **2.4 Single-Owner Frontend State (`M12 #6`)**: documented single-owner boundaries on all 16 Zustand stores, removed duplicate drawer `open` fields across 7 feature stores into `useLayoutStore`, deduplicated `isGatewayConfigured`, and removed `activeRunIdRef` copies in favor of `useRunStore`.
  - **2.5 Unused / Test-Only Export Cleanup & Legacy Table Drop (`M12 #5`)**: dropped legacy `ssh_profiles` table (`v011_drop_legacy_ssh_profiles.rs`), audited/removed/wired/restricted dead and test-only Rust `pub fn` and TS exports, and enforced zero unused/test-only exports via `scripts/check-exports.mjs` (Check #10).
  - **2.6 Remote Telemetry Deletion (`M12` / `D8a`)**: deleted `crates/net/src/report.rs`, `TelemetrySection.tsx`, `Telemetry*` bindings/commands, outbound feedback forwarding, and telemetry i18n keys while keeping local Monitor routes intact.
  - **2.7 Peripheral Entry Consolidation (`M12 #7`)**: merged Diagnostics/Monitor/Feedback into `DiagnosticsHubDrawer` and Tasks/Workflows/Schedules into `TasksHubDrawer` under `src/app/` with zero cross-`features/` imports and uncluttered responsive TopNav.

- **Card 1 — Core Security, Run Lifecycle & M4 UX Hardening (Items 1.1–1.8):**
  - **1.1 Outbound Address Policy & Error Hygiene (`D8a`, `D8b`)**: enforced shared SSRF / private-network address validation (`core::guard::site_policy`) across gateway/model/telemetry/plugin paths and withheld raw upstream HTTP error bodies from user-facing responses.
  - **1.2 1-Second UI Recovery & Sequenced Event Replay (`B12`, `B13`)**: unified run state transition assertions (`runStore`), bounded ring-buffer sequenced event replay (`event_log`), and guaranteed `<1s` composer return-to-sendable after cancel/error/reconnect.
  - **1.3 Keychain Single-Read Cache & Test Isolation (`S1`)**: enforced single fixed keychain account (`ai.noexp.workspace` / `gateway_api_key`), process-lifetime single-read cache, `ego-browser` test profile isolation, and `S1` keychain entry-count benchmark check.
  - **1.4 Per-Gateway Concurrency Recovery (`P2`)**: automatically restored gateway concurrency cap toward baseline after 5 consecutive successful runs per gateway.
  - **1.5 Empty Assistant Cleanup (`P5`)**: removed empty assistant placeholder records on failed/cancelled runs and filtered historical empty replies from active conversation views.
  - **1.6 OS Terminal Sandbox (`R1`, `R1a`, `R1b`)**: added `spawn_sandboxed` in `crates/drivers` (`sandbox-exec` on macOS / `bwrap` on Linux) restricting workspace terminal execution to bound workspace paths and blocking sensitive home/SSH reads.
  - **1.7 Startup Crash Recovery (`R5`, `A5`)**: persisted run lifecycle state (`v010_run_lifecycle`), marked stale in-flight runs as interrupted on server restart, and surfaced an inline **Continue** action in the chat stream.
  - **1.8 M4 Error Wording, `UI-001` Invariant, Gateway Send Guide & Toast Polish (`K3`, `K4`)**: prioritized backend/structured error wording over generic `UI-001`, added direct **Open Settings** action for 401/403 auth errors, preserved drafts with automatic post-save send when gateway is unconfigured, and fixed `ErrorToast` entrance/hover-pause behavior across `en` / `zh-CN` / `zh-TW`.

- **Card 1.1 / B9 — bounded unresponsive gateways:** first-byte timeouts terminate the turn, prompt size no longer extends the 60-second budget, and the `stream_options` compatibility request uses the remaining deadline. The 70-second benchmark threshold is unchanged.

- **Card 1.1 / B8 — bounded stalled streams:** the SSE idle timeout is terminal for the turn, retaining the partial reply. The existing 90-second idle budget is no longer multiplied by retries; the 100-second benchmark threshold is unchanged.

- **Card 1.3 — secret backend configuration:** select the existing OS-keychain path or a real `0600` file backend through `NOEXP_SECRET_BACKEND`. `NOEXP_TEST_MODE=1` prevents OS-keychain reads, writes and deletes with a `STO-016` assertion. Invalid configuration is rejected before opening storage; temporary-file persistence and the OS-access guard have executable regression coverage.

Complete production-ready **noexp** workspace: 8-crate Rust architecture (`86 / 86` repair ledger closed), dual native Desktop (Tauri v2) & Local/LAN HTTP Web shells, Memory Palaces, `ego lite` browser automation, OpenSSH remote execution, MCP stdio plugins, curated Skills & 5-field Cron scheduler loops, hierarchical Todo/Task workbenches, T3 Local Code Workspace (Worktree/Diff/Checkpoint), managed local terminal (`<1s` cancel), 4-mode permission sandbox, code-level anti-hallucination Grounding Trio, Plan-First staged workflows, unified 7-kind Background Tasks center, and deep security & dual-OS audit hardening.

### 1. Core 8-Crate Architecture, Reliable Run Engine & `AskGate` (Stages 0–4)
- **8-Crate Clean Architecture**: `kernel` (`≤ 1,500` LOC, `ts-rs` single-source bindings with `0 bigint`), `store`, `net`, `drivers`, `core`, `app`, `desktop`, and `server`, enforced by 8/8 `pnpm check` gates (file size `≤ 1,000` LOC, crate allowlists, process spawning isolated to `drivers`, `core` downward layers, frontend `features/` zero cross-imports, zero swallowed errors, zero forbidden UI terms).
- **Reliable Run Engine & Unified `AskGate` (§6.1 / §6.2)**: H1–H5 invariants, attempt rollback (`attempt_reset`), 4-level automatic context compaction with segment restore, virtualized 1,000+ message chat stream (`C-04`), single-entry OS keychain secret storage (`ai.noexp.workspace`) with explicit `0600` file fallback on headless Linux (`S-04`), OpenSSH `~/.ssh/config` aliases, and full trilingual (`en` / `zh-CN` / `zh-TW`) localization.

### 2. Complete Agent Platform & 86/86 Ledger Closure (Stages 5–7)
- **Memory Palace & 4 Anti-Injection Guarantees (§6.6)**: Per-palace physical SQLite (FTS5 + vector cosine + RRF) and external Qdrant REST v1 backends with OS keychain secrets, multi-read/single-write mounting, pure-user Level 4 auto-distill, tainted `remember` `AskGate` enforcement, and 1-click Undo banner.
- **`ego lite` Browser Control & SSRF Hardening (§6.7)**: `Idle`/`Agent`/`HandedOff`/`User` TaskSpace ownership state machine, login/CAPTCHA handoff, private-network SSRF blocking, `Reviewing` post-navigation check, isolated profiles, and in-flight Stop cancellation.
- **Versioned Prompts & Multi-Agent Delegation (§6.3 / §6.4)**: L1–L7 trust isolation (`<untrusted_*>` boundaries), `request_capability` via `AskGate`, honest prompt enhancement comparison, 5 built-in versioned roles, concurrent tool batching with `KeyedResourceLocks`, and code-enforced `delegate` evidence + verifier rework loop.
- **MCP Stdio Plugins, User Rules/Roles, Telemetry & `diagnose` (§6.9 / §6.10 / §7.3 / §7.6)**: SHA-256 tamper detection, `env_clear()` allowlist, frozen run tool snapshots, runtime guard rules, two-tier opt-in telemetry (`Off` by default), and full-crate health self-check.
- **Three-Platform Packaging & Documentation (`A-10`, `A-11`)**: Tauri v2 CLI scripts, RGBA PNG/ICNS/ICO icon suite, macOS/Linux/Windows release workflow, zero-to-running `README.md`, and 29-term `docs/glossary.md`.

### 3. Cross-Platform Hardening, Diagnostics, Skills, Scheduler Loop & Task Metrics
- **Cross-Platform & Web Shell Hardening**:
  - Three-platform CI matrix (`ubuntu-22.04`, `macos-latest`, `windows-latest`) running locked Rust `check` & `test`.
  - Unified cross-platform `resolve_ssh_binary`, Windows `ego-browser` & MCP plugin environment baselines, and Windows `\\?\` keychain path normalization.
  - Web session unlock screen (`<WebUnlockScreen />`) with terminal access code exchange, `HttpShellAppError` structured error parity, and automatic SSE `system:lagged` + reconnect state resync.
- **Source-Accurate Error Tracking, Feedback & Monitor Dashboard**:
  - `#[track_caller]` `sourceFile:sourceLine` and `modulePath` propagation across Tauri IPC and HTTP shells.
  - One-click redacted Feedback drawer (`<FeedbackDrawer />`) with zero message-body/secret leakage and `open -> triaged -> resolved` inbox workflow.
  - Activity & Error Monitor (`<MonitorDrawer />`) with KPI cards, `file:line` error hotspots, usage trend buckets, remote telemetry controls with pre-enable confirmation/preview, live **Code & Reuse** LOC/import heat metrics (`CodeMetricsTab`), and **Version Milestones** timeline (`VersionTab`).
- **Curated Skills Library, Multi-Tagging, Specialist Agents & Persistent Scheduled Loops**:
  - 8 curated domain Skills (`BUILTIN_PRESETS_VERSION = 3`) spanning Research, Engineering, Operations, and General workflows, with `<SkillsDrawer />` JSON/Markdown import-export, `<Sidebar />` conversation multi-tagging, and `<Composer />` non-destructive Skill quick picker.
  - Three versioned specialist agent roles (`research_scientist`, `software_engineer`, `operations_specialist`) with single-char snapshot tests and automatic verifier review.
  - Zero-dependency 5-field Vixie Cron engine (`crates/core/src/orchestrate/cron.rs`) and persistent Tokio background scheduler loop (`<SchedulesDrawer />`) running across both desktop and HTTP shells.
- **TodoList, Hierarchical TaskList & Live Workspace Metrics**:
  - `<TasksDrawer />` dual-tab workbench with priority/tag-filtered **TodoList** and cycle-safe hierarchical **TaskList** (bottom-up ancestor `progressPct`, specialist role assignment, acceptance criteria, evidence refs, and 1-click split from Skill checklists).
  - Real-time pure-Rust & CLI (`node scripts/metrics.mjs` / `pnpm metrics`) workspace LOC, shared-module reuse heat, and delivery completeness scanner.

### 4. Local Code Workspace, 4-Tier Permissions, Anti-Hallucination Grounding & Plan-First Workflows
- **Managed Local Terminal & T3 Code Workspace**:
  - `LocalWorkspaceHost` in `crates/drivers` with bound working directory, live `stdout`/`stderr` streaming (`terminal:stream_chunk`), `<1s` process-group cancellation (`cancel_terminal_command`), timeout protection, and large-output storage with inline full-output viewer (`<TerminalPane />`).
  - Per-conversation project binding (`<WorkspaceBar />`), isolated Git Worktree creation (`create_git_worktree`), live unified Git Diff viewer, and non-destructive turn Git Checkpoints (`create_checkpoint` / `rollback_checkpoint` via isolated `GIT_INDEX_FILE` with mandatory two-step rollback confirmation in `<DiffCheckpointDrawer />`).
  - Automatic cross-platform probing of local `claude` and `codex` CLIs (`probe_external_clis`) with safe permission flag mapping.
- **4-Mode Permissions, Command Prefix Sandbox & Session Approvals**:
  - Four permission modes (`Plan` / `Supervised` / `Auto Edit` / `Auto`) with color-coded `<PermissionModePill />`, `Shift+Tab` cycling, per-conversation persistence, and `<PermissionsSection />` settings center for allow/deny command prefixes and strict grounding.
  - Token-aware Fixed safety baseline blocking destructive commands (`rm -rf`, `git push --force`, `git reset --hard`, `git clean -fd`, credential leaks, `.env`, `.git/config`, `.git/hooks`), plus `AllowSessionPrefix` approval cards that automatically reject Fixed redlines, file-edit actions, shell chaining, and raw shell interpreters.
- **Code-Level Anti-Hallucination Grounding**:
  - `RunGroundingLedger` enforcing **Read-Before-Edit** (`GRD-040`) on existing workspace files and recording verified post-edit `exit_code == 0` command receipts.
  - **Grounded Completion Gate** auditing full accumulated replies and loop-limit wrap-ups against real turn receipts, surfacing unverified-claim warning badges below chat messages (`<ChatStream />`) with `localStorage` persistence, and emitting `AttemptReset` on `strict_grounding` verification retries.
  - Automatic project context anchoring (`CLAUDE.md` / `AGENTS.md`, branch, dirty count, changed files) wrapped inside `<untrusted_project_context>` boundaries for both root runs and delegated sub-runs.
- **Plan-First Staged Workflows & Live Background Tasks Center**:
  - Unified `BackgroundTaskTracker` covering all 7 activity kinds (`AgentRun`, `SubAgent`, `Schedule`, `Terminal`, `Ssh`, `Plugin`, `Workflow`) with real-time `background:task_updated` streaming, top-bar `<BackgroundTasksPill />`, and one-click real `<1s` cancellation.
  - 5-stage **Plan-First Workflow** (`Plan → AwaitingApproval → Execute → Verify → Completed`) with inline `<PlanApprovalCard />` (auto-creating a Git Checkpoint upon approval), governed `Verify` execution via `AskGate`, and unified `<WorkflowDrawer />`.

### 5. Deep Security, Runtime & Frontend Audit Hardening + Local/LAN Dual-Mode
- **Sandbox & Grounding P0/P1 Hardening**:
  - Closed all 7 `workspace_sandbox.rs` escape vectors: unified shell segment & recursive `$(...)`/backtick/`sh -c`/path-prefix unpacking across deny prefixes and Fixed baseline; blocked single `&` background control operator; tightened `Plan` read-only checks (blocking external paths, mutating `git branch`, `git diff --output`, `rg --pre`); step-by-step `symlink_metadata()` enforcement blocking dangling/intermediate symlinks escaping workspace root (`GRD-030`); blocked read/write on `.git/config` (`GRD-031`); rejected arbitrary `cwd` when unbound (`GRD-034`).
  - Standardized MCP plugin tool names to OpenAI/Anthropic regex `^[a-zA-Z0-9_-]{1,64}$` (`plugin__<id>__<tool>` with deterministic FNV-1a truncation and bidirectional lookup), preserving untrusted taint guarding (`stage5_hooks.rs`).
  - Added 5 MiB metadata read cap (`WKS-011`), `<1s` `cancel_rx` `select!` cancellation + `BackgroundTaskTracker` registration for Agent `workspace_terminal_exec`, post-edit invalidation & `||`/`--help`/`--no-run` rejection in `RunGroundingLedger`, and `.worktrees/` exclusion across Git inspect/diff/checkpoint operations.
- **Runner, Sub-Agent, Scheduler, Desktop & Clippy Hardening**:
  - Retained `workspace_*` tools on `request_capability` refresh; serialized same-turn `[workspace_read_file, workspace_write_file]` FIFO via `KeyedResourceLocks`; shared parent `RunGroundingLedger` + `AGENTS.md` context + `register_run` `<1s` cancel + `BackgroundTaskKind::SubAgent` tracking in `sub_run.rs`; cancelled timed-out scheduled runs in `scheduler.rs` to eliminate orphan runs; forwarded scheduler `ApprovalRequired`/`ApprovalResolved`/`Done`/`Error` events in Desktop shell; aligned `save_workflow_plan` to read-only `Plan` mode and routed `Verify` through `AskGate`; unified unbound terminal `"terminal"` session key and cleared prefixes on `delete_conversation`.
  - Boxed `AppError` metadata (`CodedErrorMeta`) eliminating ~750 `result_large_err` Clippy warnings across the workspace (`cargo clippy --workspace --locked`: **0 warnings**).
- **Local + LAN Dual-Mode HTTP Server & Auth Hardening**:
  - Default loopback (`127.0.0.1`) safety preserved; added `--lan` / `NOEXP_ALLOW_LAN=1` / `NOEXP_BIND_ADDR=0.0.0.0` / `NOEXP_ALLOWED_HOSTS` dual-mode serving both `127.0.0.1:<port>` and discovered local LAN IPv4 URLs (pure stdlib `UdpSocket`, zero subprocesses) with strict Host/Origin 403 enforcement.
  - Replaced static `X-Noexp-Reporter` exemption with per-process random 64-hex `X-Noexp-Reporter-Token`, and added `AuthManager` session cap/TTL, `POST /api/auth/logout`, and `access_code` brute-force `429` rate limiting.
- **Frontend & Offline Reliability Hardening**:
  - Removed render-blocking Google Fonts `<link>` from `index.html` while keeping the inline theme script byte-identical for Tauri CSP SHA-256 verification; auto-flushed dirty workflow drafts on approve; narrowed `isUserApprovalDecline` strictly to `GRD-001` and fixed `401 Unauthorized` error mapping; persisted message-level `groundingWarningsByMessage`; fixed locale-switch bootstrap reset & spurious mount search request; synced tasks/workflow/workspace on SSE resync and added `hashchange` secondary `#token=` unlock.

### 6. Dual-OS Real-Machine Debug Verification & Linux Production Fixes
- **Headless Linux D-Bus Keyring Hang Prevention (`crates/store/src/secrets.rs`)**: Detected headless Linux sessions without `DISPLAY`/`WAYLAND_DISPLAY` before invoking D-Bus Secret Service so `KeyringSecretStore` immediately degrades cleanly to the explicit `0600` `.noexp_secret` file (`keychain_degraded = true`) instead of hanging indefinitely on a locked `gnome-keyring-daemon`.
- **Linux `procps-ng` Process-Group Cancellation Fix (`crates/drivers/src/terminal/mod.rs`)**: Switched Unix process-group termination to POSIX `kill -s KILL -- -<pgid>` with `pgid > 1` guard so Linux `procps-ng 4.x` never misparses `-<pgid>` without `--`, achieving `<10 ms` terminal cancellation on both macOS and Ubuntu 24.04 without collateral process signals.
- **Linux `multitask_full_e2e` Polling & Loopback Drain Hardening (`crates/server/tests/multitask_full_e2e.rs`)**: Scoped root-run completion polling strictly to `e.run_id == root_run_id` (preventing premature exit on intentional `verifier_rejected` sub-run events on Linux) and drained full HTTP/1.1 `Content-Length` bodies in the test server.
- **Dual-OS End-to-End Real-Machine Verification (Zero Mocks)**:
  - **macOS Local + LAN Dual-Mode & Live Gateway (`ai.noexp.net`)**: Verified `server --lan` (`127.0.0.1` + LAN IPv4), cross-site `Origin` `403`, `/api/auth/logout`, `<10 ms` managed terminal cancel, live `gpt-6-luna` tool calling against real MCP stdio plugin (`plugin__mcp-demo__echo_text`, zero HTTP `400`), real Workspace `read -> write -> exec` + Grounding, and `GRD-040` Read-Before-Edit enforcement.
  - **macOS `noexp` → Ubuntu 24.04 Linux OpenSSH**: Verified `~/.ssh/config` alias parsing, live remote execution (`uname -srm && hostname`), and `21 ms` remote cancellation.
  - **Ubuntu 24.04 Linux x86_64 Native Build & Live `--lan` Server**: Compiled `target/release/server` (22 MiB) on real Ubuntu 24.04 (`rustc 1.100.1`), passed all 7 Rust non-desktop workspace crates (`kernel`, `store`, `net`, `drivers`, `core`, `app`, `server`), and verified live Linux `server --lan`, headless `0600` `.noexp_secret` degradation (`keychainDegraded: true`), `/api/monitor/summary`, and `5 ms` managed terminal cancellation.
