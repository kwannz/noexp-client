# Changelog

All notable changes to **noexp** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and semantic versioning (`vMAJOR.MINOR.PATCH`).

---

## [v0.4.0] - 2026-12-01

Code-first workspace execution, managed local terminal, T3 Git Worktree/Diff/Checkpoint safety, Claude Code-style 4-mode permission sandboxing, code-level anti-hallucination Grounding, Plan-First staged workflows, and a real-time Background Tasks center.

### Added
- **Managed Local Terminal & T3 Code Workspace**:
  - `LocalWorkspaceHost` in `crates/drivers` with bound working directory, live `stdout`/`stderr` streaming (`terminal:stream_chunk`), `<1s` process-group cancellation (`cancel_terminal_command`), timeout protection, and large-output storage with inline full-output viewer (`<TerminalPane />`).
  - Per-conversation project binding (`<WorkspaceBar />`), isolated Git Worktree creation (`create_git_worktree`), live unified Git Diff viewer, and non-destructive turn Git Checkpoints (`create_checkpoint` / `rollback_checkpoint` via isolated `GIT_INDEX_FILE` with mandatory two-step rollback confirmation in `<DiffCheckpointDrawer />`).
  - Automatic cross-platform probing of local `claude` and `codex` CLIs (`probe_external_clis`) with safe permission flag mapping.
- **4-Mode Permissions, Command Prefix Sandbox & Session Approvals**:
  - Four permission modes (`Plan` / `Supervised` / `Auto Edit` / `Auto`) with color-coded `<PermissionModePill />`, `Shift+Tab` cycling, per-conversation persistence, and `<PermissionsSection />` settings center for allow/deny command prefixes and strict grounding.
  - Token-aware Fixed safety baseline blocking destructive commands (`rm -rf`, `git push --force`, `git reset --hard`, `git clean -fd`, credential leaks, `.env`, `.git/hooks`), plus `AllowSessionPrefix` approval cards that automatically reject Fixed redlines, file-edit actions, shell chaining, and raw shell interpreters.
- **Code-Level Anti-Hallucination Grounding**:
  - `RunGroundingLedger` enforcing **Read-Before-Edit** on existing workspace files and recording verified `exit_code == 0` command receipts.
  - **Grounded Completion Gate** auditing completion/test/build claims against real turn receipts and surfacing unverified-claim warning badges directly below chat messages (`<ChatStream />`) and in the workflow evidence ledger.
  - Automatic project context anchoring (`CLAUDE.md` / `AGENTS.md`, branch, dirty count, changed files) wrapped inside `<untrusted_project_context>` boundaries.
- **Plan-First Staged Workflows & Live Background Tasks Center**:
  - Unified `BackgroundTaskTracker` covering all 7 activity kinds (`AgentRun`, `SubAgent`, `Schedule`, `Terminal`, `Ssh`, `Plugin`, `Workflow`) with real-time `background:task_updated` streaming, top-bar `<BackgroundTasksPill />`, and one-click real cancellation.
  - 5-stage **Plan-First Workflow** (`Plan → AwaitingApproval → Execute → Verify → Completed`) with inline `<PlanApprovalCard />` (auto-creating a Git Checkpoint upon approval) and unified `<WorkflowDrawer />`.

---

## [v0.3.0] - 2026-12-01

Full-platform readiness, independent Web hardening, source-accurate diagnostics & monitoring, curated Skills Library, persistent scheduled loops, specialist agents, and hierarchical Todo/Task workbenches.

### Added
- **Cross-Platform & Web Shell Hardening (Goal Phase 1)**:
  - Three-platform CI matrix (`ubuntu-22.04`, `macos-latest`, `windows-latest`) running locked Rust `check` & `test`.
  - Unified cross-platform `resolve_ssh_binary`, Windows `ego-browser` & MCP plugin environment baselines, and Windows `\\?\` keychain path normalization.
  - Web session unlock screen (`<WebUnlockScreen />`) with terminal access code exchange, `HttpShellAppError` structured error parity, and automatic SSE `system:lagged` + reconnect state resync.
- **Source-Accurate Error Tracking, Feedback & Monitor Dashboard**:
  - `#[track_caller]` `sourceFile:sourceLine` and `modulePath` propagation across Tauri IPC and HTTP shells.
  - One-click redacted Feedback drawer (`<FeedbackDrawer />`) with zero message-body/secret leakage and `open -> triaged -> resolved` inbox workflow.
  - Activity & Error Monitor (`<MonitorDrawer />`) with KPI cards, `file:line` error hotspots, usage trend buckets, remote telemetry controls with pre-enable confirmation/preview, live **Code & Reuse** LOC/import heat metrics (`CodeMetricsTab`), and **Version Milestones** timeline (`VersionTab`).
- **Curated Skills Library, Multi-Tagging, Specialist Agents & Persistent Scheduled Loops (Goal Phase 2)**:
  - 8 curated domain Skills (`BUILTIN_PRESETS_VERSION = 3`) spanning Research, Engineering, Operations, and General workflows, with `<SkillsDrawer />` JSON/Markdown import-export, `<Sidebar />` conversation multi-tagging, and `<Composer />` non-destructive Skill quick picker.
  - Three versioned specialist agent roles (`research_scientist`, `software_engineer`, `operations_specialist`) with single-char snapshot tests and automatic verifier review.
  - Zero-dependency 5-field Vixie Cron engine (`crates/core/src/orchestrate/cron.rs`) and persistent Tokio background scheduler loop (`<SchedulesDrawer />`) running across both desktop and HTTP shells.
- **TodoList, Hierarchical TaskList & Live Workspace Metrics (Goal Phase 3)**:
  - `<TasksDrawer />` dual-tab workbench with priority/tag-filtered **TodoList** and cycle-safe hierarchical **TaskList** (bottom-up ancestor `progressPct`, specialist role assignment, acceptance criteria, evidence refs, and 1-click split from Skill checklists).
  - Real-time pure-Rust & CLI (`node scripts/metrics.mjs` / `pnpm run metrics`) workspace LOC, shared-module reuse heat, and delivery completeness scanner.

---

## [v0.2.0] - 2026-12-01

Completed Stages 5–7, closing **86 / 86** repair-ledger items (`100%` closure).

### Added
- **Memory Palace & 4 Anti-Injection Guarantees (§6.6)**: Per-palace physical SQLite (FTS5 + vector cosine + RRF) and external Qdrant REST v1 backends with OS keychain secrets, multi-read/single-write mounting, pure-user Level 4 auto-distill, tainted `remember` `AskGate` enforcement, and 1-click Undo banner.
- **`ego lite` Browser Control & SSRF Hardening (§6.7)**: `Idle`/`Agent`/`HandedOff`/`User` TaskSpace ownership state machine, login/CAPTCHA handoff, private-network SSRF blocking, `Reviewing` post-navigation check, isolated profiles, and in-flight Stop cancellation.
- **Versioned Prompts & Multi-Agent Delegation (§6.3 / §6.4)**: L1–L7 trust isolation (`<untrusted_*>` boundaries), `request_capability` via `AskGate`, honest prompt enhancement comparison, 5 built-in versioned roles, concurrent tool batching with `KeyedResourceLocks`, and code-enforced `delegate` evidence + verifier rework loop.
- **MCP Stdio Plugins, User Rules/Roles, Telemetry & `diagnose` (§6.9 / §6.10 / §7.3 / §7.6)**: SHA-256 tamper detection, `env_clear()` allowlist, frozen run tool snapshots, runtime guard rules, two-tier opt-in telemetry, and full-crate health self-check.
- **Three-Platform Packaging & Documentation (`A-10`, `A-11`)**: Tauri v2 CLI scripts, RGBA PNG/ICNS/ICO icon suite, macOS/Linux/Windows release workflow, zero-to-running `README.md`, and 29-term `docs/glossary.md`.

---

## [v0.1.0] - 2026-11-30

Completed Stages 0–4 (**78 / 86** ledger items): production-ready 8-crate Rust architecture + thin React shell baseline.

### Added
- **8-Crate Clean Architecture**: `kernel` (≤1,500 LOC, `ts-rs` bindings, `0 bigint`), `store`, `net`, `drivers`, `core`, `app`, `desktop`, and `server`, enforced by 8/8 `pnpm check` gates (file size ≤1,000 LOC, crate allowlists, core downward layers, frontend feature isolation, zero swallowed errors, zero forbidden UI terms).
- **Reliable Run Engine & Unified `AskGate` (§6.1 / §6.2)**: H1–H5 invariants, attempt rollback (`attempt_reset`), 4-level automatic context compaction with segment restore, virtualized 1,000+ message chat stream (`C-04`), OS keychain secret migration (`S-04`), OpenSSH `~/.ssh/config` aliases, and full trilingual (`en` / `zh-CN` / `zh-TW`) localization.
