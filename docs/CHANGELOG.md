# Changelog

Project version **0.1.0** remains fixed. Entries record changes made or requirements accepted on the stated date. The integration status table identifies the checkout and the evidence for each acceptance decision. [Current scope](repair-plan.md#current-scope) · [Implementation contract](repair-plan.md#current-contract) · [Acceptance criteria](integration-progress.md#current-acceptance) · [Integration status](integration-progress.md#current-status)

## [v0.1.0] - 2026-12-02 integration changes

- **BATCH-ORDER-02.** Workspace reads in one model turn now follow the writes emitted before them, and writes wait for earlier reads, while reads between two writes still run together. No resource lock is taken, and a crashed call still releases the calls after it. Four real-file tests cover this; bench must-pass is now 52 pass / 2 fail (both pre-existing). [Ledger](fix-ledger.md)

- **GC-02 implemented (live-gateway acceptance open).** Each group member has its own memory palace. Recall, `remember` and after-turn preference distillation use only that palace, and other members' palaces stay private even when mounted. Members get the normal tools with approvals but no delegation; parallel members are read-only, and that is enforced when tools run. The moderator routes by default. Rounds are one per conversation, and group conversations don't queue messages. The review also fixed member recall, which had used the previous member's reply as its query. TS 237/237; no new Rust or bench failures. [Ledger](fix-ledger.md)

- **BATCH-ORDER-01.** Workspace writes from one model turn now apply in the order the model emitted them. A main run's write tools get an order-only batch key, which chains them without taking a resource lock, so no lock is held during approval prompts. Parallel sub-runs in separate worktrees are unchanged. The new real-file test fails on the old code with WKS-020 and passes now; bench R13b and R2 passed 8 of 8 runs. [Ledger](fix-ledger.md)

- **GC-01 implemented (live-gateway acceptance open).** Group members per conversation (up to 8) with their own directory model, role and reasoning level; mention, take-turns, parallel and moderator rounds through the single model entry; per-member end states, round stop reasons, reported usage and one stop control; group chat bar, member @ mentions and reply labels in three languages. The kernel cap is 2,500 lines by maintainer decision; group contracts live in `kernel/src/group.rs`. TS 237/237; no new Rust or bench failures. [Ledger](fix-ledger.md)

- **GC-01 (requirement accepted, not implemented).** Added multi-bot group chat: members bind real models from the NOEXP directory, with mention, round-robin, parallel and moderator speaking modes, a per-message turn limit and one stop control. ADR-012 narrows GW-01 to one gateway and one model entry point; the default model is unchanged. The directory's model list is not yet confirmed with real credentials. [ADR-012](integration-progress.md#adr-012)

- **AUTH-OPEN-01 (ADR-011).** At the user's explicit request, including `--lan`, the Web shell no longer asks for an access code. `GET /api/auth/session` issues a session when there is none; the access code, one-time token, `/api/auth/exchange`, failed-attempt rate limiting, access-code Bearer reads and the unlock screen were deleted, and the startup banner prints only the URLs. Session cookie, CSRF, Host/Origin checks and the reporter token remain. With `--lan`, any device on the network can operate this machine. Supersedes UX-UNLOCK-01.

- **OUT-CONT-01.** A Responses reply cut off by the gateway output limit (`max_output_tokens`, no tool calls) continues automatically up to 3 times into one reply, summing reported usage and notifying the user (NET-017). Still incomplete after 3 continuations, the run fails with NET-017 and keeps all text; other incomplete reasons fail as before.

- **PROMPT-FULL-01.** The L1 output rule no longer says "Be brief": explanations stay short, but code and artifacts must be complete, with no ellipses or placeholders, and pages or games are single self-contained HTML files with external libraries only over https.

- **PREVIEW-CDN-01.** The preview sandbox allows https scripts and stylesheets (`connect-src` stays `'none'`), and the preview console reports scripts or stylesheets that fail to load and security-policy blocks instead of rendering a silent blank page.

- **DOC-01 (five documents).** Deleted execution-manual.md, execution-prompts.md, executor-spec.md, benchmark.md and architecture-governance.md at the user's request. Their current parts were folded into repair-plan.md (behavior contract) and integration-progress.md (acceptance criteria, architecture governance); historical text remains in Git history before this commit. Cross-links were retargeted.

- **DOC-01 (path cleanup).** Added a one-page development path table to repair-plan.md; moved the historical batches out of integration-progress.md into this file's [integration history](#integration-history) (no new files); reduced the four copies of the UI-approval paragraph to one plus ADR-010 pointers; synced ACCT-01 status with its live-baseline evidence, kernel line count (1,733), glossary roles (8 presets) and the stale benchmark UI-approval gate.

- **UI-Browser-2.** The existing ego driver now accepts framed results from stdout or stderr while retaining diagnostic notices and private-destination restrictions. The real integrated Web flow retrieves the public page DOM without losing either chat draft; loopback remains blocked. [Evidence](../bench/results/integration-2026-12-02/browser-framed-integration.json)

- **PLAT-UPDATE-01.** The existing settings drawer now owns update-source editing through its one bottom save action. Save responses are scoped to the opening session; closing through shortcuts, the header or backdrop requires an explicit dirty-state choice. Review initially focuses Later and ignores held Enter repeats. The existing native source store, signed updater and package tools are reused. Current Node checks pass 232/232; final unified native acceptance remains open. [Evidence](../bench/results/integration-2026-12-02/settings-r4-integration.json)

- **UX-APPROVED-01 / SIDE-01.** Integrated the approved single right tool/side-chat layout, narrow three-view navigation, file selection references, distinct empty states and newer-preview prompt. Existing chat and preview owners are reused. Root preview regression passes 20/20; real Web/NOEXP/file/terminal observations are partial. Whole-page reload loses unsent drafts; persistence remains an explicit development item. [Evidence](integration-progress.md#current-status)

- **PROMPT-HISTORY-01.** Stored system messages are now wrapped as untrusted historical reference through the existing prompt boundary helper. Historic content and the current user input are retained; compiler and real Responses enhancement regressions pass 10/10.

- **GATE-REAL-02.** Workspace, scheduler, Git-hook and parallel-worker tests now reuse real Responses peers, authenticated HTTP and temporary SQLite/Git processes. Root app tests pass 7/7; server tests pass 5 with the unchanged kernel size gate failing. Core still has separately tracked failures. [Exact evidence](fix-ledger.md)

- **GW-SCHEDULE-01.** Scheduled tasks now use the canonical Terra default instead of an empty or historical skill model label. New, imported and reopened skills retain their metadata; existing conversation/workspace bindings remain intact. Real HTTP regressions pass 5/5, including the parent test.

- **RUN-TRACE-01.** SQLite now assigns each persisted diagnostic sequence atomically. Migration v026 preserves trace content and insertion order while correcting duplicated legacy sequences; startup recovery shares the same insert. Real migration, concurrent-writer and lifecycle regressions pass. [Evidence](fix-ledger.md)

- **RUN-RECOVERY-01.** Flush buffered stream events before recording terminal delivery, so a subscriber failure still produces the recovery error and preserves received output. Targeted real-protocol tests pass; final application acceptance remains open.

- **Local integration checkpoint.** The user explicitly requested a local merge into main while remaining validation continues. The original 204 changed paths match the preserved backup. This checkpoint includes the approved preview selection candidate, native updater and packaging modules, real-protocol test migrations and required Store contracts. Full-suite failures and live acceptance gaps remain open; no push or tag is authorized. [Evidence and limits](integration-progress.md#current-status)

- **UI design approved.** The user subsequently approved the concrete local design, lifting the UI hold recorded below. Layout and update-settings work resumes under the existing ownership split; approved file hashes are preserved. This approval does not constitute implementation or live acceptance. [Decision and snapshot](integration-progress.md#adr-010)

- **UI design approval.** Further homepage, side-chat presentation and update-settings integration is on hold until the user approves a concrete design. Previously integrated code, user data and evidence are retained; independent backend and platform work continues. The homepage candidate had already been integrated and built before this hold, without final live acceptance. [ADR-010](integration-progress.md#adr-010) · [Build](../bench/results/integration-2026-12-02/noexp-unified-home-build.log)
- **SIDE-01 explicit return and compact focus.** Explicitly returning a cancelled reply quotes only the visible text and does not parse quoted `@` references as new delegation or skill instructions. Normal typed references retain their behavior. Main/side input focus follows the active narrow pane. The targeted root UI13 batch reports 14 passing parent/child tests, all within SIDE-01; the two independently found preview resets remain open. [UI13](../bench/results/integration-2026-12-02/noexp-side-ui13-green.log)
- **WS-01 abandoned creation receipts.** Following the v024 residual-receipt finding below, v025 retains cleanup ownership when a binding is abandoned or its last owner is removed. Cleanup removes only matching empty receipts/stages; inaccessible parent directories retain a retryable record. Nineteen real HTTP/SQLite/filesystem and process-restart checks pass, including macOS ACL denial. Final project directories and user files are preserved. This is not a power-loss or cross-platform permission test. [Regression](../bench/results/integration-2026-12-02/noexp-workspace-cleanup-green.log)

- **SIDE-01 / UX-01 / PLAT-01 scope decision.** Only duplicated side-chat UI and state are being consolidated. Existing project and user data and verified lower-level services are retained. The integration thread owns one chat contract; the UI thread contributes reusable presentation, and the platform thread owns packaging and signed updates. No compatibility or dual-write layer will preserve two side-chat implementations. Previous branch results remain historical until the unified snapshot is verified. [Ownership decision](integration-progress.md#adr-009)

- **GW-01.** The model settings, catalog, retries, agents and auxiliary tasks use `gpt-6.1-terra` at the fixed NOEXP endpoint `https://ai.noexp.net/v1` using Responses. HTTP SSE and WebSocket carry the five explicit reasoning efforts. Gateway usage remains nullable. A shared event cursor now consumes usage events so completed replies release the composer. [Five live responses](../bench/results/integration-2026-12-02/live-noexp-efforts.json)
- **WS-01.** A chat can reuse an existing directory or acquire a dated folder under the operating system’s Documents directory when work needs it. The persisted chat binding survives renaming, restart and a change of date. The file editor and model file operations share the workspace access rules. A completed creation notice survives opening the split pane. [Directory regression results](../bench/results/integration-2026-12-02/noexp-documents-green.log) · [Created-folder notice](../bench/results/integration-2026-12-02/noexp-workspace-created-notice.png)
- **UX-01, SSH-01 and MOTION-01.** Workspace tabs share one navigation row, the sidebar uses a compact Skills entry, and composer controls wrap to their container width. Browser results and terminal operations follow their owning chat or space. The same terminal cancellation signal now stops an outstanding approval or a running process. SSH cancellation records that remote work may continue. Web sessions use listener-specific cookies. [Browser session regression](../bench/results/integration-2026-12-02/noexp-session-browser-green.log) · [Local OpenSSH exercise](../bench/results/integration-2026-12-02/noexp-folder-ssh-real.log)
- **M7-01 and PLAT-01.** Native computer commands are confined to desktop dispatch. macOS startup, native replies and Linux compilation have separate evidence. The release workflow retains a platform packaging matrix. [HTTP boundary regression](../bench/results/integration-2026-12-02/m7-http-after.log) · [Platform evidence and open acceptance](integration-progress.md#current-status)
- **SIDE-01 (verification in progress).** Related chats reuse the message fork and the same ChatWorkspace view. SQLite v023 persists the parent, reference cutoff and shared workspace owner. Queue entries now validate both chat and run ownership, remain recoverable until protocol acceptance, and enter the saved message tree in one transaction. An unconfirmed cancellation or failed SQLite receipt pauses the queue without replaying the model request. Live forks retain settled output before its terminal event. Six queue/history HTTP regressions and 15 transport tests pass. Native and Web sessions have partially exercised real NOEXP replies, independent cancellation and draft preservation; these recordings precede the latest fixes and are not final acceptance. [Queue/history regression](../bench/results/integration-2026-12-02/noexp-side-receipt-branches-green.log) · [Protocol regression](../bench/results/integration-2026-12-02/noexp-side-receipt-net-green.log) · [Partial live evidence](../bench/results/integration-2026-12-02/side-live-partial-acceptance.json) · [Current status](integration-progress.md#current-status)
- **GW-01 / GATE-01 benchmark migration.** Gateway checks exercise the fixed NOEXP configuration through the existing test-only transport injection. The untrusted-context check uses the Responses input and instructions contract. The first revised compaction measurement checks request text and persisted SQLite segments instead of cumulative history, but independent review found omitted tool schemas, arguments and some auxiliary requests; its reported C7 pass is incomplete evidence and the measurement is being corrected. The same run fails C4 read latency. The previous failures remain recorded; a final complete strict run is pending. [Gateway and context checks](../bench/results/2026-12-01T20-31-49-side-responses-boundary.json) · [Incomplete compaction measurement and latency](../bench/results/2026-12-01T20-34-51-side-compaction-observed.json)
- **GATE-01 and DOC-01.** Strict benchmarking now records missing mandatory coverage as incomplete. The current scope has its own requirements and acceptance records. The original 86-item ledger remains available for historical comparison. [Strict run](../bench/results/2026-12-01T19-36-16-terra-integration.json) · [Historical ledger](fix-ledger.md)

- **SIDE-01 preview and explicit return.** Preview versions follow the selected artifact’s chat; a completed main reply does not replace a side preview. Re-authenticating an empty session clears its former preview. An explicit return during a pending parent send acknowledgement enters the existing durable queue. The root UI12 batch passes 11 tests, including one benchmark-peer check. Further independent review reproduced two uncovered selection resets across chat navigation and later artifacts in the same chat; those remain open. [Regression](../bench/results/integration-2026-12-02/noexp-side-ui12-green.log)
- **WS-01 creation ownership.** SQLite v024 persists a nonce before filesystem creation; recovery recognizes only matching private stage/receipt entries and rejects external occupation. Thirteen real HTTP/SQLite/filesystem checks pass. Cleanup after explicitly abandoning the old binding has a reproduced residual-receipt issue and remains open. [Regression](../bench/results/integration-2026-12-02/noexp-workspace-ownership-green.log)
- **GATE-01 delegation.** Single-tool execution uses the existing spawned batch path, preventing recursive delegate polling from overflowing the default server thread stack while preserving serial order at concurrency one. Missing verifier evidence is included in feedback returned to the parent. Six targeted H/R14c checks pass against a fixed binary; full strict validation is pending. [Default-stack evidence](../bench/results/integration-2026-12-02/delegation-default-stack.json)
- **GATE-01 complete input measurement.** The corrected C7 measurement estimates the complete Responses instructions, input and tools at the local protocol peer, including auxiliary and rejected attempts. It checks the reported window, actual shrinking request bodies and SQLite compaction segments. Root C/D strict passes 11 mandatory and 7 scored checks; C4 p95 is 16.4ms. This supersedes the incomplete C7 evidence for that targeted run only; the previous C4 failure and full-suite status remain recorded. [C/D strict](../bench/results/2026-12-01T20-49-55-responses-input-complete.json)

### Earlier 2026-12-02 integration notes

The entries below record the state of each batch when it was written. Statements about ongoing repairs, test compilation, native acceptance and merging apply to that batch. The current integration table carries their subsequent results. [Integration status](integration-progress.md#current-status)

- **UI-Nav-1 / UI-Audit-10:** removed the duplicate global workspace tabs and the unbound Diff view's false zero-change state. Workspace switching has one owner.
- **B-Files-1/2 (in progress):** connected Files to real directory browsing, persisted recent folders, revision-checked atomic saves, CRUD and Git initialization. Six real filesystem/SQLite/Git checks and the authenticated 5MiB HTTP check pass; live Web editing and references work. Complete desktop/Web acceptance remains pending.
- **UI-State-1 / UI-Browser-1:** scoped workspace snapshots to conversations and browser execution results to their owning spaces. Closing a tab conditionally rebinds its conversation without overwriting a newer allocation. Real HTTP/SQLite regressions cover failed folder binding, draft preservation, concurrent tab closes and late results.
- **Gateway scope correction (verification in progress):** only NOEXP Responses HTTP SSE / WebSocket and `gpt-6.1-terra` remain in model transport and selection. All five reasoning efforts retain their wire values; unknown usage and metadata stay unknown. Sixteen net checks pass; a real HTTP reply succeeded, while its UI completion-state regression is being repaired.
- **INT-M7 isolation:** explicit `NOEXP_DATA_DIR` isolates native SQLite, locks, logs, file credentials, private WebView and agent-desktop state; it skips legacy user-data migration. Three real temporary-profile tests pass. Native UI acceptance is pending.
- **GOV-008:** shared the real temporary OpenSSH fixture, replaced the scripted SSH cancellation test, and made mandatory benchmark skips fail strict completeness. The latest full baseline still has failures and skips, recorded in the progress document.

- **UI-Sidebar-1:** removed the sidebar skill preset card section and its dedicated props, icon renderer and unused translations. Conversations have more vertical space; the compact Skills action opens the shared skill drawer.

- **INT-BASE-01 / GOV-008:** merged the preserved main work-in-progress with the card 2–6 architecture in an isolated checkout. Kept the single command registry and Run/Ask/StoredOutput contracts; removed the obsolete enhancer and telemetry dispatch paths. Compilation and the 12 static gates pass; full runtime acceptance remains pending.
- **UI-Audit-1 / UI-Audit-7:** split dragging now keeps chat at least 360px where the available width permits, in either panel placement. Layout parsing, resizing and store updates share percentage normalization.
- **UI-Audit-4:** local command approvals translate both current Collaborate and persisted Supervised reasons using the current three-language terminology.
- **GOV-008:** UI regression tests execute components and layout functions; the HTTP shell checks the CSP hash against its served prepaint script. Desktop computer safety findings remain open and are tracked in `integration-progress.md`.

## [v0.1.0] - 2026-12-01 historical change record

The following descriptions preserve the earlier implementation and its reported results. References to multiple gateway providers and models, Chat Completions or Anthropic Messages, model selection on retry, and independent auxiliary models describe the earlier protocol. GW-01 now specifies the NOEXP Responses endpoint and Terra. The older four-mode permissions and telemetry forwarding entries likewise describe that earlier implementation. The current permission vocabulary is Plan, Collaborate and YOLO. [Current scope](repair-plan.md#current-scope) · [Implementation contract](repair-plan.md#current-contract)

- **Streamlined 3-Pane UI Redesign, L5 `n_` Brand Mark & 3 Built-In Theme Presets:**
  - **L5 Terminal Cursor Brand Mark (`src/ui/BrandMark.tsx`)**: replaced the legacy `"P"` square monogram in `Sidebar` and upgraded `TopNav` / `WebUnlockScreen` with the vector `n_` geometric mark paired with `1.5px` monochrome outline icons and zero emojis.
  - **3 Built-In Light/Dark Theme Presets (`src/core/theme.ts`, `src/index.css`, `SettingsDrawer.tsx`)**: shipped `Warm Paper / Carbon` (default, with recessed `#EFECE4` / `#141211` sidebar separation), `Crisp / Midnight Slate` (`codex`), and `Mist Orchid / Velvet` (`orchid`), synced across `index.html` pre-paint script and both desktop Tauri & HTTP server SHA-256 CSP hashes.
  - **Consolidated `TopNav` & Worktree Sidebar (`src/app/TopNav.tsx`, `src/app/topNavLogic.ts`, `src/features/sidebar/Sidebar.tsx`)**: collapsed the dense icon wall into `Tools ▾` and `System ▾` text+icon menus covering all 15 drawers and inline trilingual language switching, added real running/workspace status indicators and a 2×2 quick-access footer (`Skills` / `Memory` / `Plugins` / `SSH`) to `Sidebar`.
  - **Promoted `Diff` Split Tab, Docked Confirmation Strip & Consistency Fixes**: reused `WorkspaceDiffPanel` inside `SplitWorkspace` (`Diff | Preview | ego lite | Terminal | Desktop`) with zero duplication, added a docked confirmation bar right above `Composer` (`HitlApprovalBanner`), refined `6px` utilitarian primitives, localized `MarkdownMessage` code-block `Copy`/`Copied` labels across `en` / `zh-CN` / `zh-TW`, and unified `PluginsDrawer` responsive width (`w-full sm:w-[540px]`).
  - **Responsive Layout, A11y & Live Audit Polish**: resolved narrow-viewport (`1024×768` / `390×844`) `TopNav` overflow, vertical badge wrapping, and narrow three-pane Sidebar/Split squeeze (`shouldAutoCollapsePeerPane`); clipped `WorkspaceBar` overflow and enlarged its refresh target to `28×28px`; reconciled agent `workspace_terminal_exec` completion in `TerminalPane` via `background:task_updated` and updated `BackgroundTaskTracker::finish_task` terminal stage; distinguished local terminal approvals from SSH in `HitlApprovalBanner`, hid internal `session_prefix:*` preview lines, and localized `whyAsked` & approval/unlock feedback; repositioned `ErrorToast` to top-center below `TopNav` and suppressed redundant toasts over `WebUnlockScreen`; localized `QuickSkillPicker` with Escape/outside/drawer auto-dismiss and mobile bounds; added `inert` to collapsed `Sidebar`, aligned context-budget `aria-label` with visible text, and shipped `public/favicon.{svg,ico}`.

- **Computer Use (`vercel-labs/agent-desktop` + Orca 4 Guard & Verification Mechanisms):**
  - **Pure-Rust `AgentDesktopDriver` (`crates/drivers/src/computer/`)**: implemented the `ComputerDriver` port (`crates/kernel/src/computer.rs` + `ts-rs` bindings) inside the sole process-spawn crate with `kill_on_drop`, bounded timeouts, cancellation, and strict headless semantic execution by default (`--headed` only when explicitly escalated).
  - **Orca 4 Mechanisms**:
    1. **Incremental `treeDiff`**: caches per-scope accessibility tree baselines and returns compact structural deltas (`diffFromLast`) instead of resending full trees.
    2. **Post-Action `suspectedNoop` Verification**: compares pre/post snapshots after mutations and flags `suspectedNoop: true` when AX reports success with zero UI delta.
    3. **INT-M7-03 — desktop privacy rules**. The shared policy blocks recognized terminal, password-manager, keychain, system-settings and payment applications independently of the window title. Desktop IPC and model discovery apply the same policy to returned window metadata. Refusals omit private window titles. System quit/lock/wipe shortcuts (`CMP-041`) and forced close (`CMP-042`) retain their own fixed rules.
    4. **Foreground Escalation Confirmation (`AskGate` Fixed Layer)**: requires explicit user confirmation before escalating from background semantic execution to foreground physical input (`--headed`, pointer/focus actions, or untargeted key presses).
  - **INT-M7-01 — native desktop capability**. Tauri attaches the desktop driver and routes its five desktop IPC commands through the shared command registry. The HTTP server accepts headless contexts, omits desktop commands and the panel, and restricts capability requests to the web shell’s supported kinds. An existing conversation grant cannot enable Computer Use in an HTTP session.
- **Card 6 — M5 3 Modes, Unified `SKILL.md`, `@` Role Menu, Backend Message Queue, Gateway Token Meter, M17 Panel Swap & Async Title Refinement (Items 6.1–6.7):**
  - **6.1 M5 3 Permission Modes, U8 Fixed Baseline & YOLO Preconditions (`M5`, `v018_modes_and_skill_approvals.rs`, `crates/core/src/guard/mode_policy.rs`)**: consolidated `PermissionMode` to `Plan` / `Collaborate` (default; serde aliases `supervised`, `auto_edit`) / `Yolo` (serde alias `auto`) with `AskDecision::ApproveForConversation`, U8 fixed baseline `Ask` enforcement even in YOLO, and 4 hard YOLO entry preconditions (`PRM-020` + auto `yolo:enter` checkpoint).
  - **6.2 Unified `SKILL.md` Loader & `load_skill` (`R9`, `crates/core/src/prompt/skill_loader.rs`)**: unified Bundled / User / Workspace `.noexp/skills` with non-overridable built-in roles (`PRM-021`), summary-only prompt indexing, `role: "user"` isolation for workspace skills (`S2`), SHA-256 `AskGate` approval persisted in `workspace_skill_approvals`, and `F4b` taint propagation into `remember`.
  - **6.3 M6 `@` Role Menu & `direct_delegations` (`M6`, `src/features/chat/AtMentionMenu.tsx`, `src/core/atMentions.ts`)**: added 3-section `@` mention picker (`Roles` / `Skills` / `Tools`) with atomic `@role` tokens and structured `direct_delegations` / `preload_skills` routing.
  - **6.4 Backend-Persisted Message Queue & Immediate Interrupt (`R6`, `v017_message_queue.rs`, `crates/core/src/run/queue_dispatcher.rs`, `src/features/chat/MessageQueueBar.tsx`)**: added SQLite-persisted FIFO queue with automatic pause on `Failed`/`Cancelled`, R5 orphaned-dispatched startup recovery (`RUN-062`), and mid-run `InjectRunMessage` reusing unified `inject`.
  - **6.5 Gateway-Only Token Usage Meter (`R7`, `crates/core/src/run/usage_tracker.rs`, `src/features/chat/UsageMeter.tsx`)**: emitted `RunEvent::UsageUpdate` strictly from gateway-reported usage (`None`/`null` -> localized `Unknown`/`未知` with zero estimation fallback) while preserving root-run context occupancy across delegated sub-runs.
  - **6.6 M17 Panel Swap & Tier-Persisted Layout (`M17`, `src/app/DualRegionContainer.tsx`, `src/core/layoutModel.ts`)**: added symmetric dual-region panel swapping (header button, midline drag, `Cmd/Ctrl+Shift+\`), sidebar side flip, narrow `<1024px` single-pane switcher, and per-tier persisted layout with corrupt-JSON recovery.
  - **6.7 Async Conversation Title Refinement (`R14d`, `crates/core/src/prompt/text_gen.rs`, `RunEvent::ConversationTitleUpdated`)**: refined new conversation titles asynchronously via `AuxTaskKind::ConversationTitle` with `<untrusted_history>` isolation and strict JSON placeholder rejection (`PRM-041`).

- **Card 5.5 — Temp-Index Checkpoints, Review Tab, Commit/Push Hooks & Prompt Fanout (R3, R4, R10, R15):**
  - **R3 & U13 Temp-Index Checkpoints (`crates/drivers/src/workspace_git/checkpoint.rs`)**: captured per-turn Git snapshots via temporary index under `refs/noexp/checkpoints/<conv>/<turn>/<id>` without touching `HEAD` or `.git/index`, supporting full/single-file rollback, pre-rollback safety checkpoints, legacy ref migration, and conversation-delete cleanup.
  - **R4 Diff Review Tab (`src/features/review/{ReviewPane,DiffFileBlock,CommitFooter}.tsx`)**: added structured Git diff viewer (`This turn` / `Conversation`), line/range annotations sent directly to the agent, single-file revert, and 1-click Review entry in `WorkspaceBar`.
  - **R10 Commit/Branch Generation, `pre_commit` Hooks & Push AskGate (`crates/app/src/dispatch_review.rs`, `crates/drivers/src/workspace_git/commit.rs`)**: generated commit messages & branch names via `AuxTaskKind::{CommitMessage, BranchName}` with `<untrusted_diff>` isolation, enforced `R16 pre_commit` lifecycle hooks before committing, and gated `PushWorkspaceBranch` behind `AskGate`.
  - **R15 Prompt Fanout (`v016_prompt_fanout.rs`, `crates/core/src/orchestrate/fanout.rs`, `src/features/fanout/`)**: ran 2–4 models concurrently in isolated Git worktrees with R1 sandbox isolation, truthful verification status, pre-merge safety checkpoint, conflict detection without overwriting, R5 startup crash recovery (`RUN-057`), and zero-leftover `MergeFanoutBranch`/`DiscardFanout` cleanup.

- **Card 5 — Production MCP Plugin Engine (M15, `M15a`/`M15b`/`M15c`):**
  - **Lazy Start, Startup-Only Integrity & Tool Cache (`crates/drivers/src/plugin_host/{host,process,rpc,hash}.rs`, `crates/core/src/tools/plugin_tool.rs`)**: refactored `McpStdioPluginHost` into lazy-started resident stdio processes with per-request JSON-RPC ID multiplexing (no global serialization lock), paginated `tools/list` discovery, startup-only SHA-256 hash verification, cached `PluginSnapshotCache` with `PLG-011` async defect invalidation, `result.isError` -> explicit `PLG-008` mapping, `<1s` cancellation routing, stderr log forwarding, and `bench/scenarios/card5-plugins.mjs`.

- **Card 4 — Persistent Browser, Parallel Sub-Runs, Role v2, Unified Inject & SSH ControlMaster (Items 4.1–4.8):**
  - **4.1–4.2 Persistent Browser Spaces & Per-Page Sub-Run Locks (`M14`, `M14b`, `v015_browser_space_id.rs`, `crates/drivers/src/ego/`)**: persisted conversation `browser_space_id` across turns (never auto-closing on root completion), skipped user-handed-off spaces during idle reclaim, aligned `ego-browser` v2.2.1 page/task-space APIs, and isolated parallel browser sub-runs on separate pages with quotas and panic isolation.
  - **4.3–4.4 Parallel Sub-Run Worktrees & Ask Lock Release (`R2`, `crates/core/src/run/sub_run_worktree.rs`, `crates/core/src/orchestrate/delegate_runner.rs`)**: gave parallel write-capable sub-runs isolated Git worktrees with Verifier-gated deferred merge-back, startup orphan worktree cleanup (`WKS-040`), and lock release/re-acquire across `AskGate` pauses.
  - **4.5 Unified `inject` & Background Command Wake-Up (`R11`, `crates/core/src/run/{inject,background_cmd}.rs`)**: added single `inject` entry point and background terminal `watch_regex` wake-up delivering wrapped `<untrusted_tool_output>` system events within `<= 1s` while preserving F4a/F4b untrusted tainting.
  - **4.6 SSH ControlMaster Port Forwarding & Auto-Reconnect (`R12`, `crates/drivers/src/ssh/`, `crates/core/src/tools/ssh_manager.rs`)**: added multiplexed ControlMaster sessions, local/remote port forwarding commands/UI (`AddSshPortForward`/`CancelSshPortForward`), exponential backoff reconnect, and trilingual UI status.
  - **4.7 Browser Element Picker (`R8`, `crates/drivers/src/ego/picker.rs`, `PickBrowserElement`)**: added interactive element picker injecting boundary-escaped `<untrusted_element>` blocks with case-insensitive untrusted taint tracking.
  - **4.8 Role Templates v2 & Strict Verifier JSON (`M8`, `R14c`, `crates/core/src/orchestrate/delegate_runner.rs`)**: upgraded built-in role prompts to structured v2 JSON, enforced strict JSON `Verifier` parsing with zero `PASS`-prefix fallback and raw `run_trace` capture, and tightened read-only role tool allowlists.

- **Card 3.5 — Local Code Search/Surgical Edit, Prompt v2 & Plan Mode, Auxiliary Model Routing & Lifecycle Hooks (Items 3.5.1–3.5.4):**
  - **3.5.1 Local Code Search & Surgical Edit (`M19`, `R13a`/`R13b`/`R13c`, `crates/core/src/tools/workspace_search.rs`, `workspace_edit.rs`)**: added `workspace_glob`, `workspace_grep` (bounded NFA regex, binary & `>5 MiB` file skip, `StoredOutput` offload), and `workspace_edit_file` (enforcing `GRD-040` Read-Before-Edit, `WKS-020`/`WKS-021` uniqueness, atomic write, and Plan-mode exclusion), with `.gitignore` and sensitive-path filtering and parallel read-only scheduling.
  - **3.5.2 Prompt Architecture v2 & 3-Phase Plan Mode (`M20`, `R14a`, `crates/core/src/prompt/templates/l1_protocol_v2.md`, `crates/core/src/tools/plan_tools.rs`)**: upgraded L1 protocol with unified `PromptCompileInput`, strictly isolated `<untrusted_project_context>` into `role: "user"` messages counted in `TokenBudget` and wired into `remember` overlap `AskGate` protection, added `submit_plan`/`update_plan_step` tools with single-turn `awaiting_approval` stop, and gated `approve_workflow_plan` on real Git checkpoint creation.
  - **3.5.3 Auxiliary Model Routing, `ReasoningEffort` & UI (`M20`, `R14b`, `crates/core/src/context/aux_model.rs`, `v014_model_routing_plan.rs`, `src/features/settings/ModelRoutingSection.tsx`, `src/features/chat/ReasoningEffortPill.tsx`)**: routed prompt enhancement and rolling compaction through configurable auxiliary models with thinking off and graceful primary-model fallback, mapped `ReasoningEffort` (`default`/`low`/`medium`/`high`) to OpenAI `reasoning_effort` (with single 400 `NET-014` retry) and Claude `thinking.budget_tokens` + `max_tokens`, and exposed model-routing settings and per-turn effort controls across `en`/`zh-CN`/`zh-TW`.
  - **3.5.4 Core Lifecycle Hooks (`M21`, `R16a`/`R16b`, `crates/core/src/run/hooks.rs`, `v013_hook_approvals.rs`)**: added repository `.noexp/hooks.json` (`pre_tool`, `post_edit`, `post_turn`) with SHA-256 `AskGate` approval & tamper invalidation, R1 OS sandbox isolation, M3 fixed & user-rule command protection, `NOEXP_HOOK_ACTIVE=1` recursion guard, per-trigger `<= 3` hook & `<= 60s` timeout caps, `<1s` cancellation, wrapped `<untrusted_hook_output>` injection, and `run_trace` recording.

- **Card 2.5.5 — Context Isolation, Probe Hardening & Dead External CLI Removal (Items 2.5.5a–2.5.5c):**
  - **2.5.5a Untrusted Project Context Isolation (`S2`, `bench/scenarios/s2-untrusted-context.mjs`)**: moved `<untrusted_project_context>` out of `system_prompt` into a `role: "user"` message, escaped `<untrusted_*>`/`</untrusted_*>` delimiters globally, and verified isolation end-to-end.
  - **2.5.5b Benchmark Hardening (`P1`, `F4b`, `X2`, `I5a`, `bench/lib/scorecard.mjs`)**: enforced cross-turn `UntrustedCorpusRegistry` + `has_untrusted_content_overlap` for `remember` (`F4b`), tightened `P1` and `X2`, recorded `I5a` honestly, and exposed `R`/`S` groups in the scorecard renderer.
  - **2.5.5c External CLI Probe Removal**: removed dead `cli_agents` driver and `ProbeExternalClis` command/binding/UI plumbing.

- **Card 3 — Low-Latency First-Token Pipeline, 60fps Streaming & Motion Smoothness (Items 3.1–3.8):**
  - **3.1 First-Token Latency Breakdown (`L1`, `bench/scenarios/latency.mjs`)**: instrumented end-to-end Send -> gateway HTTP request stage breakdown with a mounted memory palace + bound git workspace (baseline warm p50 `47.8 ms` / p95 `57.5 ms` / cold `52.1 ms` -> post-Card 3 warm p50 `13.7 ms` `-71.3%` / p95 `15.3 ms` `-73.4%` / cold `17.1 ms` `-67.2%`, well under the `150 ms` target).
  - **3.2 Zero Hot-Path Sleep & Check #12 (`scripts/check-hotpath-sleep.mjs`)**: removed `SPAWN_START_DEFER_MS` artificial 15ms delay from `crates/core/src/run/runner.rs` (spawn defer `17.5 ms -> 0.17 ms` warm p50) and enforced Check #12 (`hotpath-sleep`) in `pnpm check`.
  - **3.3 Parallel Context Gathering (`tokio::join!`) & Named Timeouts (`crates/core/src/run/context_gather.rs`)**: ran memory recall, parallelized workspace/git status, tool probing (with 30s SSH probe TTL cache invalidated on save/delete), and compaction check concurrently under explicit named timeouts with honest omission warnings.
  - **3.4 Single Prompt Compile, Active-Path Load & Async Post-Turn Compaction**: loaded active path directly, eliminated duplicate prompt compile/budget passes, and moved soft-threshold compaction off the critical path to post-turn async execution.
  - **3.5 16ms Micro-Batch Coalescing, 4096 Broadcast & WAL Concurrency (`crates/core/src/run/batch_sink.rs`)**: coalesced high-frequency delta/reasoning/terminal chunks while flushing control/terminal events immediately (`C3` > 50k chunks/s, `C2` byte-identical), expanded event broadcast channel capacity to `4096`, and improved SQLite WAL read concurrency.
  - **3.6 Instant Placeholder & rAF Delta Coalescing (`src/app/runStreamBuffer.ts`, `src/app/useRunEvents.ts`)**: inserted optimistic assistant placeholders immediately on send/retry, coalesced deltas to at most one React state update per animation frame, verified monotonic `seq` gap replay, and merged `run:done` incrementally without double-tree flashes.
  - **3.7 Lightweight `StreamingMessage` & Zero-Re-Render `autoFollowScroll`**: skipped full Markdown & delegate card scans during active streaming (`src/features/chat/StreamingMessage.tsx`), switching cleanly to full `MarkdownMessage` on completion, and drove auto-follow scrolling via ref without React scroll re-renders (`src/features/chat/autoFollowScroll.ts`).
  - **3.8 P0 Motion Smoothness & Reduced Motion**: restored `.shimmer-text` readability under `prefers-reduced-motion: reduce`, made `useAnimatedMount` unmount in `0ms` with `0` timers under reduced motion, converted wide-screen `SplitWorkspace` to compositor `transform`/`opacity` with `contain: layout style`, replaced `transition-all` with explicit property lists + `--dur-*` tokens, and standardized 1.8s copy feedback timers with unmount cleanup.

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
  - **1.6 OS Terminal Sandbox (`R1`, `R1a`, `R1b`)**: added `spawn_sandboxed` in `crates/drivers` using macOS `sandbox-exec` to restrict workspace terminal execution to bound workspace paths and block sensitive home/SSH/keychain/data-dir reads, while failing closed with explicit `Unavailable` (`TRM-020`) and requiring per-command `AskGate` confirmation when unavailable or on non-macOS platforms (per M1/U7).
  - **1.7 Startup Crash Recovery (`R5`, `A5`)**: persisted run lifecycle state (`v010_run_lifecycle`), marked stale in-flight runs as interrupted on server restart, and surfaced an inline **Continue** action in the chat stream.
  - **1.8 M4 Error Wording, `UI-001` Invariant, Gateway Send Guide & Toast Polish (`K3`, `K4`)**: prioritized backend/structured error wording over generic `UI-001`, added direct **Open Settings** action for 401/403 auth errors, preserved drafts with automatic post-save send when gateway is unconfigured, and fixed `ErrorToast` entrance/hover-pause behavior across `en` / `zh-CN` / `zh-TW`.

- **Card 1.1 / B9 — bounded unresponsive gateways:** first-byte timeouts terminate the turn, prompt size no longer extends the 60-second budget, and the `stream_options` compatibility request uses the remaining deadline. The 70-second benchmark threshold is unchanged.

- **Card 1.1 / B8 — bounded stalled streams:** the SSE idle timeout is terminal for the turn, retaining the partial reply. The existing 90-second idle budget is no longer multiplied by retries; the 100-second benchmark threshold is unchanged.

- **Card 1.3 — secret backend configuration:** select the existing OS-keychain path or a real `0600` file backend through `NOEXP_SECRET_BACKEND`. `NOEXP_TEST_MODE=1` prevents OS-keychain reads, writes and deletes with a `STO-016` assertion. Invalid configuration is rejected before opening storage; temporary-file persistence and the OS-access guard have executable regression coverage.

### Historical handoff language

The earlier handoff opened with the statement below. Its “86 / 86” counted entries marked fixed in the original repair table. The attached stages include eight static checks and historical macOS and Ubuntu observations. Current kernel size, all twelve checks, strict benchmarks and platform acceptance have separate evidence. [Historical table](fix-ledger.md) · [Current acceptance results](integration-progress.md#current-status)

> Complete production-ready **noexp** workspace: 8-crate Rust architecture (`86 / 86` repair ledger closed), dual native Desktop (Tauri v2) & Local/LAN HTTP Web shells, Memory Palaces, `ego lite` browser automation, OpenSSH remote execution, MCP stdio plugins, curated Skills & 5-field Cron scheduler loops, hierarchical Todo/Task workbenches, T3 Local Code Workspace (Worktree/Diff/Checkpoint), managed local terminal (`<1s` cancel), 4-mode permission sandbox, code-level anti-hallucination Grounding Trio, Plan-First staged workflows, unified 7-kind Background Tasks center, and deep security & dual-OS audit hardening.

### 1. Core 8-Crate Architecture, Reliable Run Engine & `AskGate` (Stages 0–4)
- **8-Crate Clean Architecture**: `kernel` (`≤ 1,500` LOC, `ts-rs` single-source bindings with `0 bigint`), `store`, `net`, `drivers`, `core`, `app`, `desktop`, and `server`, enforced by 8/8 `pnpm check` gates (file size `≤ 1,000` LOC, crate allowlists, process spawning isolated to `drivers`, `core` downward layers, frontend `features/` zero cross-imports, zero swallowed errors, zero forbidden UI terms).
- **Reliable Run Engine & Unified `AskGate` (§6.1 / §6.2)**: H1–H5 invariants, attempt rollback (`attempt_reset`), 4-level automatic context compaction with segment restore, virtualized 1,000+ message chat stream (`C-04`), single-entry OS keychain secret storage (`ai.noexp.workspace`) with explicit `0600` file fallback on headless Linux (`S-04`), OpenSSH `~/.ssh/config` aliases, and full trilingual (`en` / `zh-CN` / `zh-TW`) localization.

### 2. Historical agent platform and the 86-item ledger (Stages 5–7)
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

### 6. Historical macOS and Ubuntu debug runs and Linux fixes
- **Headless Linux D-Bus Keyring Hang Prevention (`crates/store/src/secrets.rs`)**: Detected headless Linux sessions without `DISPLAY`/`WAYLAND_DISPLAY` before invoking D-Bus Secret Service so `KeyringSecretStore` immediately degrades cleanly to the explicit `0600` `.noexp_secret` file (`keychain_degraded = true`) instead of hanging indefinitely on a locked `gnome-keyring-daemon`.
- **Linux `procps-ng` Process-Group Cancellation Fix (`crates/drivers/src/terminal/mod.rs`)**: Switched Unix process-group termination to POSIX `kill -s KILL -- -<pgid>` with `pgid > 1` guard so Linux `procps-ng 4.x` never misparses `-<pgid>` without `--`, achieving `<10 ms` terminal cancellation on both macOS and Ubuntu 24.04 without collateral process signals.
- **Linux `multitask_full_e2e` Polling & Loopback Drain Hardening (`crates/server/tests/multitask_full_e2e.rs`)**: Scoped root-run completion polling strictly to `e.run_id == root_run_id` (preventing premature exit on intentional `verifier_rejected` sub-run events on Linux) and drained full HTTP/1.1 `Content-Length` bodies in the test server.
- **Dual-OS End-to-End Real-Machine Verification (Zero Mocks)**:
  - **macOS Local + LAN Dual-Mode & Live Gateway (`ai.noexp.net`)**: Verified `server --lan` (`127.0.0.1` + LAN IPv4), cross-site `Origin` `403`, `/api/auth/logout`, `<10 ms` managed terminal cancel, live `gpt-6-luna` tool calling against real MCP stdio plugin (`plugin__mcp-demo__echo_text`, zero HTTP `400`), real Workspace `read -> write -> exec` + Grounding, and `GRD-040` Read-Before-Edit enforcement.
  - **macOS `noexp` → Ubuntu 24.04 Linux OpenSSH**: Verified `~/.ssh/config` alias parsing, live remote execution (`uname -srm && hostname`), and `21 ms` remote cancellation.
  - **Ubuntu 24.04 Linux x86_64 Native Build & Live `--lan` Server**: Compiled `target/release/server` (22 MiB) on real Ubuntu 24.04 (`rustc 1.100.1`), passed all 7 Rust non-desktop workspace crates (`kernel`, `store`, `net`, `drivers`, `core`, `app`, `server`), and verified live Linux `server --lan`, headless `0600` `.noexp_secret` degradation (`keychainDegraded: true`), `/api/monitor/summary`, and `5 ms` managed terminal cancellation.


<a id="integration-history"></a>

## 2026-12-02 整合批次历史记录（自 integration-progress.md 迁入）

以下是整合期间各批次当时的状态、证据与判断，原样保留。文中的“当前”“已完成”“未测”均指该批记录的时点；现行状态只看[当前交付与验收状态](integration-progress.md#current-status)。

### 历史批次记录

#### 更新设置接入前的 PLAT 状态（已替代）

| 需求 | 当时状态 | 当时证据 | 当时开发 | 当时验收 |
| --- | --- | --- | --- | --- |
| PLAT-01 平台 | 开发中 | 原生更新与三平台发布工具 r2 已接入，设置 UI 仍在按批准设计修订。根原生 6/6 和七包八目标清单正负验证已通过。清单输入混用历史包及简化测试 MSI，不能算最终发行或 Windows 安装证据。[平台编译](../bench/results/integration-2026-12-02/noexp-linux-cargo-check.log) · [装配归属](integration-progress.md#adr-009) | 原生更新与发布工具 r2 已接入，原生文件/URL/检查绑定定向 6/6 通过；更新设置按批准设计继续修订接入。平台报告独立原生基线已验证更新源恢复，主线原生界面与实际升级尚未复验。随后提供统一客户端不可变快照重新构建。 | 分别验证三平台编译、打包、安装启动、签名升级和用户数据保留。Windows 实机、Intel Mac、Linux 物理机和正式 HTTPS 更新源缺环境，均未测；容器原生窗证据单列。 |


#### 批准界面接入前的 SIDE/UX 状态（已被当前表替代）

| 需求 | 当时状态 | 当时证据 | 当时开发 | 当时验收 |
| --- | --- | --- | --- | --- |
| SIDE-01 关联侧面聊天 | 开发中 | 单一分叉/ChatWorkspace/chat store/run store/ModelClient 链路，v023 持久父子、参考截止点及共享目录。队列/历史 HTTP 6/6、传输 15/15；主集成 UI13 批次 14/14（Node 统计含父测试与子测试，不含 C7），预览版本归属、主产物完成不抢侧预览、空会话解锁清预览，父发送 ACK 前回传入队、取消后可见部分的显式回传按字面处理 @、390px 主侧输入焦点通过。真实 NOEXP Web 重启后侧聊回复、主草稿保留及英/繁体 390px 已部分操作。[UI13](../bench/results/integration-2026-12-02/noexp-side-ui13-green.log) · [队列与历史](../bench/results/integration-2026-12-02/noexp-side-receipt-branches-green.log) · [最新部分 Web 实测](../bench/results/integration-2026-12-02/side-live-web-restart-partial.json) | 独立复审新复现跨主聊返回与同对话后续产物会重置手动预览版本，预览选择候选已接入并构建通过，根新增回归待补跑。首页候选在暂停前已接入单一工作区并构建通过，完整真机验收未完成。运行内仍沿用单条聚合回复，不声称历史树复现逐段插话交错。 | 桌面与 Web/LAN 最终同快照四态、三语、重启、多尺寸和数据保留仍未全部验收；旧 Web/原生证据不充作最终通过。 |
| UX-01 交互与会话 | 开发中（设计已批准） | 真实 Web 操作确认工作区栏由两条恢复为一条，打开分栏后保留创建位置通知。两个真实 HTTP 服务与同一独立 Chromium 配置的会话回归 1/1 通过，退出 A 后 B 仍可用。[Chromium 会话实测](../bench/results/integration-2026-12-02/noexp-session-browser-green.log) · [创建位置通知](../bench/results/integration-2026-12-02/noexp-workspace-created-notice.png) | 首页已复用原 Composer、文件夹入口与 TasksHub 接入；[构建通过](../bench/results/integration-2026-12-02/noexp-unified-home-build.log)。新的 UI 改动按 ADR-010 已批准版本继续，保留终端、SSH、浏览器及多 Agent 余项。 | 分别记录桌面和 Web 的成功、失败、取消和空态。 |


#### 2026-12-02 05:00 状态更新前的表项（已被当前表替代）

以下保存更新前的判断。目录归属、预览待修与 Rust 审计未结束等状态均指旧批次。

| Requirement | Then status | Then evidence | Then development | Then acceptance |
| --- | --- | --- | --- | --- |
| DOC-01 文档一致性 | 已验证（未提交） | 十份文档与 README 已统一 13 个需求、当前行为/任务/验收/状态职责；保留历史并标明替代。独立复审发现的 LAN 边界、旧凭据来源、历史排期、Windows 文件权限表述和侧聊摘要缺口均已修订。250 个本地链接及锚点、围栏、冲突与凭据检查通过。[文档核对记录](../bench/results/integration-2026-12-02/docs-unification.json) | 本批文档变更尚未提交；整合索引与后续产品修改归 GATE-01。 | 仅文档一致性已验证，不代表产品验收完成。后续需求变化继续维护同一套文档。 |
| GW-01 模型网关 | 已实现待验证 | 产品仅接入 `https://ai.noexp.net/v1` 的 `gpt-6.1-terra`。真实 WebSocket 回复、五档推理、工具读取本地文件后继续回答均已操作。原生桌面通过 HTTP Responses 收到回复并恢复发送按钮，另有界面停止生成的操作记录。网关未报的费用保持未知。[五档响应记录](../bench/results/integration-2026-12-02/live-noexp-efforts.json) | 处置完整严格基准中与现行网关契约有关的旧场景及行为差异。 | 补真实图片输入、失败与降级路径，以及两端逐项四态。使用回环协议对端的自动化单独计。 |
| WS-01 本地工作区与终端 | 开发中 | 默认目录与 worktree 绑定 8 项真实 HTTP 回归通过，另有 SQLite 绑定竞态覆盖。真实服务、数据库和文件系统覆盖并发预留、跨日/改名/重启、共享目录、非空占用拒绝，以及创建 worktree 期间重绑仍保留新目录并清理新建 checkout。模型按需建目录 W1 定向通过。Web 已操作文件 CRUD、冲突和 Git 初始化；终端验证跨聊天并发、等待批准时停止及实际批准后写入。[8 项实际运行](../bench/results/integration-2026-12-02/noexp-side-workspace-green.log) · [终端回归](../tests/terminal-real.test.mjs) · [W1](../bench/results/2026-12-01T19-35-58-workspace-green.json) · [Web 文件实测](../bench/results/integration-2026-12-02/noexp-files-browser-real.log) | 空预留目录目前无法区分外部占用和自身中断恢复，需补可靠归属；完成本地审查、提交与回滚流程。 | 完成桌面与 Web 的文件、审查、提交、回滚四态。W1 属单组运行。 |
| SSH-01 远端环境 | 开发中 | 临时本机 OpenSSH 服务覆盖连接、转发及本地客户端取消，取消保留“远端可能仍在运行”。[本机 SSH 运行记录](../bench/results/integration-2026-12-02/noexp-folder-ssh-real.log) | 补齐统一环境入口中的远端目录、文件、转发与重连流程。 | 本轮缺 `NOEXP_ACCEPT_SSH_HOST`。真实远端 Linux SSH 的连接、文件、转发和清理记为未测。 |
| M7-01 电脑操作 | 开发中 | Tauri 装配原生驱动。HTTP 拒绝原生电脑命令已有真实服务回归。独立桌面配置已实际启动应用并收到模型回复。敏感目标策略及窗口发现有定向程序回归。[HTTP 边界回归](../bench/results/integration-2026-12-02/m7-http-after.log) | 收口逐应用授权、规划模式屏幕边界、屏幕数据生命周期和系统停止。移除常规自动化中枚举用户窗口/Dock 的探针，缺驱动不能直接返回算通过。 | 用真实桌面核对逐应用授权、敏感目标拒绝、屏幕隔离、全局停止时限及四态。 |
| M9-01 远程控制 | 未开始 | WIP 提供 kernel 类型和部分存储测试草稿。集成服务器实际登录后请求远程控制配置返回 HTTP 404。 [真实 HTTP 失败回归](../bench/results/integration-2026-12-02/m9-remote-control-red.log) | 实现六位配对码、限时锁定、设备凭据和撤销、Host 限制、命令与审批来源。 | 使用受控通道验证配对成功、过期/第五次错误锁定、撤销后活动流关闭、远端受限命令和窄屏。 |
| M10-01 团队协作 | 未开始 | 只读审查发现独立 WIP 中的 kernel 类型、事件和端口草稿。集成树缺少对应产品入口与存储实现。 | 沿 M9 身份实现项目成员、权限、成员工作树、待审记忆、用量、看板与可见事件补发。 | 用两个实际成员验证权限、隔离工作树、持久用量及断线期间的事件可见性。 |
| SIDE-01 关联侧面聊天 | 开发中 | 复用分叉、SQLite、ChatWorkspace、草稿和运行状态。v023 保存父子关系、参考截止点和共享目录。存储 6/6、插话归属/取消恢复/确认落盘/分支顺序 HTTP 6/6、传输 15/15；SSE、WS 和 JSON 受理回调不会重复确认。最终回复快照及直接委派分叉已修，新建聊天期间隐藏旧输入框。真实 NOEXP Web 和原生桌面已部分操作独立回复、取消和草稿保留，证据明确注明旧快照。[队列和历史](../bench/results/integration-2026-12-02/noexp-side-receipt-branches-green.log) · [传输](../bench/results/integration-2026-12-02/noexp-side-receipt-net-green.log) · [部分真机记录](../bench/results/integration-2026-12-02/side-live-partial-acceptance.json) | 侧聊错误反馈、后台诊断、迟到改名和技能抽屉归属修复已集成待回归；预览版本列表归属仍在修复。运行内仍沿用单条聚合回复，不声称历史树能够复现插话前后的逐段交错。 | 最终快照重跑桌面和 Web/LAN；三语、重启、多尺寸及成功/失败/取消/空态未全部完成。自动化对端为本地协议程序，不等同真实网关。 |
| UX-01 交互与会话 | 开发中 | 真实 Web 操作确认工作区栏由两条恢复为一条，打开分栏后保留创建位置通知。两个真实 HTTP 服务与同一独立 Chromium 配置的会话回归 1/1 通过，退出 A 后 B 仍可用。[Chromium 会话实测](../bench/results/integration-2026-12-02/noexp-session-browser-green.log) · [创建位置通知](../bench/results/integration-2026-12-02/noexp-workspace-created-notice.png) | 继续处理终端、SSH、浏览器及多 Agent 的交互与状态余项。 | 分别记录桌面和 Web 的成功、失败、取消和空态。 |
| MOTION-01 布局与动效 | 开发中 | 1024px 窗口的窄聊天区从实测 212.8px 恢复到 360px，390px Web 文件视图已截图。[修复前](../bench/results/integration-2026-12-02/noexp-ui-chat-minimum-before.png) · [修复后](../bench/results/integration-2026-12-02/noexp-ui-chat-minimum-after.png) · [390px 文件视图](../bench/results/integration-2026-12-02/noexp-files-390.png) | 在受影响流程接入统一动效，并补齐可中断和减弱动效行为。 | 在多尺寸深浅主题下实测帧率，并操作中断与减弱动效。 |
| GOV-01 架构治理 | 开发中 | 两处吞错目录查询已迁入统一 ModelClient 的真实模型目录校验与缓存；最新 `pnpm check` 12 项、0 错误、0 警告。此脚本未覆盖 kernel 总量硬约束；当前 `crates/kernel/src/*.rs` 共 1,715 行，仍超 1,500 行，142 个类型绑定已重新生成。[检查记录](../bench/results/integration-2026-12-02/noexp-side-current-check.log) · [绑定](../bench/results/integration-2026-12-02/noexp-side-bindings.log) · [规则定义](../scripts/check.mjs) | 收敛 kernel 实际职责和重复实现；ADR-007 装配依赖文字与实现差异仍待确认，不能以检查全绿掩盖。 | 最终同一快照重跑检查、kernel 计数和绑定，并完成 12 维独立复审。 |
| PLAT-01 平台 | 已实现待验证 | macOS 和 Linux 工作区 `cargo check` 编译通过。macOS 完成临时 HTTP 壳启动验证，独立原生应用收到了真实模型回复。[macOS 编译](../bench/results/integration-2026-12-02/noexp-protocol07-check.log) · [Linux 编译](../bench/results/integration-2026-12-02/noexp-linux-cargo-check.log) · [启动验证](../bench/results/integration-2026-12-02/noexp-cross-platform-smoke.log) | 按各平台构建与安装结果处理兼容问题，复用已有打包矩阵。 | Linux 本轮仅有编译证据。Windows 编译、三平台安装包、安装启动及适用的桌面和 Web/LAN 流程仍待测。 |
| GATE-01 自动化与严格基准 | 未通过 | 最近完整 Node 批次 179 项中 178 通过，队列错配一项失败后已有定向修复证据；尚未称完整重跑通过。Rust 实际执行已发现 app 三条旧模型契约失败，继续审计后续目标。构建/check 通过。最新完整严格报告仍是必过 47 PASS / 5 FAIL / 4 SKIP；其后 D/S2 定向必过 10/10，C 组必过 1/1、计分 6 通过/1 失败，C4 最差读延迟 68.7ms 超标。[完整严格旧快照](../bench/results/2026-12-01T19-36-16-terra-integration.json) · [D/S2](../bench/results/2026-12-01T20-31-49-side-responses-boundary.json) · [C 组](../bench/results/2026-12-01T20-34-51-side-compaction-observed.json) | 迁移旧测试模型/协议契约，继续修复 H2/R14c 审批与严格门禁实际问题；处理剩余合并索引。不得恢复其他模型或降低阈值换绿。 | 执行同一最终快照的完整 check/test/build/bindings 与非 quick strict。定向结果不替代完整重跑；全部门禁与真机验收完成后方可确认本地合回 main。 |


以下保留整合期间各次检查的原文、先后状态和证据来源。文中的“当前”“已完成”“未测”均指该段记录的批次。后续结论统一见[当前交付与验收状态](integration-progress.md#current-status)。

#### 基线与保护

- 主树起点为 `main@9f72cec`。
- `codex/backup-main-20261202@ad6067c` 保存主树 204 个变更路径，独立索引快照与主树逐文件一致。主树索引保持原状。
- 隔离树位于 `/Users/leon/.codex/worktrees/noexp-integration/client`，工作分支为 `codex/noexp-integration`，基于卡 2–6 的 `2aaf3b4`。
- 当前正在合并备份，合并初始有 55 个冲突路径。编译和验收尚未完成。
- 开始时通过 Security API 仅查询持久引用计数，`ai.noexp.workspace` 条目数为 0。
- 初次环境检查没有 `NOEXP_LIVE_API_KEY`、`NOEXP_LIVE_BASE_URL`、`NOEXP_ACCEPT_SSH_HOST`。真实网关验收需从应用已保存配置读取，真实远端 SSH 验收需指定变量。

#### 交付矩阵

| 范围 | 当前状态 | 完成证据要求 |
| --- | --- | --- |
| 统一基线 | 合并中 | 保留卡 2–6、M7、UI、协议修复及最新规划文档，编译和回归通过 |
| A 模型网关 | HTTP/WS、工具回合、五档推理及取消真机已验证；图片与失败仍待测 | Responses SSE/WS、五档推理、仅 Terra、工具/图片/usage、通知降级、真实网关四态 |
| B 本地开发 | 现有目录及默认工作区 Web 已验证；按需模型工具接入中 | 目录选择和最近列表、Files 全操作、路径护栏、Plan 禁写、git init、完整审查提交回滚 |
| B SSH | 待收口 | 环境切换器、指纹 Ask、远端文件与终端、转发重建、取消和清理、临时 sshd 验收 |
| C M7 | 独立复审发现阻塞项 | 仅桌面、逐应用授权、敏感目标拒绝、屏幕隔离、全局停止、Plan 截图 |
| C M9 | 待整合 WIP | 配对/锁定/哈希凭据/撤销、Host 白名单、远端命令限制、Ask、轨迹、窄屏 |
| C M10 | 待整合 WIP | 迁移/RBAC/成员工作树/待确认记忆/可见事件补发/真实用量/看板 |
| D UX | 合并现有批次中 | 逐流四态审查和实际操作证据 |
| E 动效 | 待审查 | 统一 token、可中断、减弱动效、真实帧率与多尺寸主题截图 |
| 最终门禁 | check/typecheck/build 通过；全量 Rust 旧 usage 测试编译待迁移 | check/test/build/bindings/完整 strict bench、安全和结构计数 |
| 最终交付 | 未开始 | 独立复审闭环、双端真机、架构报告、README/CHANGELOG、本地合并 main |

#### 2026-12-02 当前批验证更新

- NOEXP 专用后端已集成：仅固定网关、Terra、HTTP Responses 与 WebSocket；迁移旧配置并隔离其他来源旧密钥。整包 net 16 条协议/辅助回归通过，设置页已迁移。真实目录检查成功，HTTP Responses 返回 NOEXP_HTTP_OK，网关实报输入 2270 / 输出 8 / 合计 2278，未报费用。UI 未消费 run:usage 序号导致完成状态卡住，正在修复，不将后台成功视为界面验收通过。
- 文件编辑器与模型的读取、整体写入、精确编辑已复用 `core::guard::workspace_files`。删除 app 与工具中的重复路径读写/原子保存实现，app 仅处理会话、资源锁与 Git 装配。core 文件工具 5 条、app 文件夹 6 条通过；搜索和项目提示的两个新增失败用例正在迁移同一边界。
- 同进程文件写入复用同一个工作区锁，保存校验内容摘要并原子替换。外部编辑器在最终校验与替换之间写入仍属于跨进程竞态，不宣称操作系统提供了摘要与替换的联合事务。
- Web 真机已实际执行：浏览和绑定临时目录、编辑与 Cmd+S 保存、引用到聊天、新建/重命名/删除、删除取消、外部文件修改后的冲突保留、重新加载取消与确认、Git 初始化、终端读取同一目录内容。1440px 和 390px 文件视图截图已保存；390px 的文档宽度实测为 390px。
- 终端显示和手动停止按命令所属对话控制；真实 HTTP/SSE 加两个本地进程证明 B 可在 A 运行时执行，B 不显示 A 的停止入口，A 取消小于 1 秒。等待审批时的停止仍在收口。
- 最新 TypeScript 与 `pnpm check` 的 12 项检查通过，旧重试模型选择函数已删除。NOEXP 主线前端及原生桌面构建通过；新增默认工作区契约已生成 142 个类型，后端分派仍在实现。全量 strict bench 与桌面/真实网关四态/远端 SSH 尚未通过最终门禁。
- UI-Run-Usage 已修复：用量、文本和思考事件由同一运行游标处理，删除并行用量订阅。五条状态/流式回归通过，Web 实际 WS 回复和原生实际 HTTP 回复均正常收尾。WS 工具实测读取 readme.txt，后续模型回复与实际磁盘内容相同；没有降级通知。
- 终端等待审批时停止已按真实 watch 取消链接通。实际 HTTP/SSE 证明取消清理待审批状态且不写文件；随后重新批准同一命令才实际写入。根测试已通过。

#### 工作区新验收约定（用户已确认）

打开已有目录直接复用；新增目录位于操作系统文档目录/noexp/本地日期/项目名-短ID。纯聊天不建目录，首次文件或依赖目录的本地操作按需创建，同一对话并发/重试幂等。现有对话存储是目录关联唯一权威，跨日、改名、重启不新建或移动；失效目录明确报错并允许重新定位。多对话可复用目录，普通工作区不自动建 Git worktree。复用单一工作区入口和最近目录，创建后显示位置并允许在文件管理器打开。

#### 独立桌面配置验证

显式 NOEXP_DATA_DIR 使用独立锁、SQLite、日志、0600 凭据文件和私有 WebView，不迁移原用户数据库；agent-desktop 状态也位于独立根。三个真实临时 SQLite/文件回归先两条失败，修复后三条全过；desktop check/build 通过。Orca runtime 未启动（runtime_unavailable），因此通过可用的原生应用控制接口启动独立 NOEXP Acceptance.app。真实输入、发送并收到 NOEXP_DESKTOP_OK，实报用量 2383 / 9 / 2392，界面正常恢复发送按钮；其余原生流程四态仍待验收。

#### 独立复审待修复问题

以下均为备份 M7 静态代码发现，尚无真机通过证据。

- INT-M7-01，HTTP 壳与桌面共用电脑驱动和命令，须分别验证命令边界与模型工具边界。
- INT-M7-02，会话级 Computer 授权缺少逐应用 Ask，窗口/引用与实际动作目标须绑定。
- INT-M7-03，终端、系统设置、凭据和支付目标默认拒绝尚不完整。
- INT-M7-04，Plan 工具列表和执行入口未完整阻止输入。
- INT-M7-05，截图序列化后进入持久输出，模型视觉输入和内存生命周期需修复。
- INT-M7-06，缺少系统全局停止键及直接 IPC 取消传播，尚无一秒内停止证据。
- INT-M7-07，驱动把部分畸形外部数据当成空状态，须在协议边界显式解析失败。

#### 架构决策

- 保留卡 2–6 的统一命令表、Run/Ask/StoredOutput 命名、集中布局状态、Review/Fanout 和模型调用入口。将备份的新行为迁入其当前拥有模块。
- 已删除的 telemetry、外部 CLI 探测和 enhancer 并行实现按现有真实调用关系处理。备份仅修改已删除行为的差异留在备份提交中。
- 一棵工作树由主代理写入，独立复审代理只读。

#### 12 维巡检池

UI/设计系统、领域逻辑、API 契约、状态数据流、存储缓存、配置环境、错误重试、日志观测、身份权限、命名模块边界、公共工具基础设施、测试构建均待完成全量审查。每批记录实际发现、修改位置和运行证据，避免仅凭静态扫描判定完成。

#### 当前集成验证（2026-12-02，尚未验收）

- `pnpm check` 的 12 项门禁通过，0 错误、0 警告；`pnpm typecheck` 通过。
- `cargo test --workspace --no-run` 通过，仅证明全量测试可编译。未将编译结果视为运行通过。
- 真实 HTTP 响应 CSP 与实际 `index.html` prepaint 脚本哈希测试通过（server/http_shell 1 条）。桌面配置与同一脚本的哈希由执行脚本的 Node 测试覆盖。
- UI 重设计/动效 8 条通过，UI 审计/布局 19 条通过。布局用例先复现 360px 下限失败，Ask 用例先复现协作审批理由未翻译，再修复并重跑。
- 真实 TCP 网关回归确认提示词增强会误把 HTTP 200 业务拒绝归为 NET-031，已用类型化上游错误分类修复。真实 TCP、重试、超时、工具顺序、JSON/SSE 响应及 usage 的 31 条定向回归通过。
- 旧 fetch 替身的 SSE 重连测试已迁到真实 Rust server、两个临时 SQLite 数据库和实际 fetch 客户端。先确认旧实现会丢弃重启后的低序号事件，再确认当前实现正确接收。
- M7 自动化含替代本机桌面程序的旧测试，仍需替换；尚未执行真机验收。
- 当前日志保存于 `bench/results/integration-2026-12-02/`。全量 pnpm test、非 quick strict bench、真实桌面/浏览器/网关/SSH 均未完成。

#### 首轮真实 Web 界面检查

在独立临时数据目录运行真实 Rust server 与 Vite 构建产物，用 ego-browser 完成 Web 口令解锁和系统菜单进入诊断面板，空轨迹正常展示。浏览器复现1024px旧分栏比例使聊天区仅212.8px；补充渲染层最小宽度后实测360px。未激活 Review 面板已补 inert 与 visibility，防止隐藏内容仍被访问。390px文档没有横向溢出。

尚未通过的真实界面项：360px聊天区的Composer控件仍有竖排挤压和重叠；未绑定工作区时Diff同时显示英文错误和“0个变更”，空态与失败态混淆。截图与结构化记录见 `bench/results/integration-2026-12-02/browser-ui.json`。

#### 第三轮：用户收口与独立并行补丁（进行中）

- 接入范围按用户最新要求收口为 NOEXP Responses HTTP SSE / WebSocket 和 gpt-6.1-terra。旧多供应商 A-01 候选不再采用；全部模型调用、配置和 UI 正在迁移，真实密钥不进入源码或日志。
- UI-Nav-1：TopNav 只负责工作区显隐，SplitWorkspace 唯一负责标签选择。17 条相邻渲染测试通过，真实 1440px 截图确认无重复。
- UI-Audit-10：未绑定、加载中和失败的 Diff 不再显示成功的零变更状态；真实 1024px 页面已确认绑定提示。
- B-Files-1/2：文件视图复用统一 IPC、WorkspaceBar/Store、Dialog 和三语。包括文件树、编辑器、行号、引用、CRUD、Git 初始化入口、按对话和目录隔离的草稿。已先取得缺少 Files 标签及真实 HTTP Unknown command 的红灯；相邻界面 18 条通过，完整文件读写与浏览器验收尚未完成。
- 保存使用后端 revision 检查，失败时保留草稿。新前端 store 测试穿过真实 HTTP、Rust、SQLite 和文件系统；测试端点没有替换 IPC 或文件操作。两个 Node 集成测试复用同一个 Cargo 构建辅助函数。
- SSH 已改用真实临时 OpenSSH 夹具，临时密钥、配置、known_hosts 和 ControlMaster 独立；drivers 4 条通过，app 取消测试待后端整合后重跑。
- 非 quick 严格基准基线：must 53 PASS / 1 FAIL / 1 SKIP；scored 38 PASS / 2 FAIL / 2 SKIP。S1 失败来自旧 SSH 取消测试，钥匙串计数仍为 0 到 0；M14b 缺隔离浏览器配置。B7 流内过载重试、T6 日志保留基准仍需处理。新 strict 逻辑将必过 SKIP 计为不完整。
- 既有 kernel 1541 行已超 1500，新增文件跨边界类型后该门禁仍未解决。不得压行或移动子目录规避，最终合并前需真实职责收口或明确产品决策。
- 并行子任务分别维护协议、文件后端、浏览器与编排候选补丁，主工作树由主代理单写。尚未提交或合并 main。

#### 第二轮修复与复查

- UI-Sidebar-1：根据用户要求移除左侧技能卡片区及其专属属性、图标和三语标题，保留紧凑技能入口。Sidebar 实际渲染用例先失败后通过；1440px 与 390px 真实浏览器截图已核对。
- UI-Audit-7：Composer 两组操作按整组换行，实测 360px 聊天区（输入框 312px）没有原有竖排和重叠。工作区标签根据自身宽度显示图标或完整文字；未绑定工作区的错误与空态混淆仍待修复。
- INT-M7-01：仅 Tauri 装配 ComputerDriver；HTTP 命令登记拒绝五条电脑操作命令、服务器启动拒绝注入原生上下文，模型能力申请在查询历史授权前检查壳可用性。真实 Cookie/CSRF HTTP 回归先复现 200 放行，再通过 404 拒绝；包含 LAN 和身份验证在内 4 条测试通过，前端 9 条行为测试通过。其余 M7 安全项未完成。
- GOV-008：移除基准默认的假浏览器程序；真实 server 生命周期验证覆盖正常停止、并发停止复用、崩溃和启动失败的文件描述符释放。R2 旧假浏览器仍在替换，不能据此声称严格基准通过。
- 全量 Node 156 条已通过。首次全量运行发现新 SSR 测试临时产物在 tests 目录被并行架构检查误计为产品源码，已迁入既有 `.test-cache` 并重跑通过。

#### 持久工作区与三端集成（当前）

- B-Workspace-Default：六条真实 HTTP/SQLite/文件系统回归通过。8 路并发一次创建、已绑定目录跨日/改名/重启保持、共享已有目录、缺失目录不重建、预留失败后跨日恢复、非空预留路径不覆盖、Plan 拒绝和 Ask 否决不生成目录。W1 模型用例已先跑红（未绑定聊天没有文件工具），正在接入。
- 工作区 UI：实际浏览器创建了两个默认目录，保持原有目录和聊天，自动打开 Files；真实渲染确认只有一条工作区栏。发现并修复兄弟组件 key 冲突造成的重复栏，以及打开分栏重挂造成的创建通知丢失。创建通知现在归已有工作区状态模块所有，事件订阅在稳定 App hook；真实截图显示完整保存位置和复制按钮。
- UI-Web-Session：两个真实 HTTP server 与全新临时 Chromium profile 的回归通过，A/B 登录与 A 退出不互相影响。
- 三平台：复用 release.yml 的现有 macOS/Windows/Linux 打包矩阵供 CI 调用；删除三份仅检查 banner 的启动脚本，复用 bench 启动和客户端，验证真实锁定/解锁、SQLite 与命令分派。macOS 实跑通过。pnpm test:rust 改为 Node 传环境参数，消除 Windows 不支持的 shell 变量赋值语法。Linux 容器正在安装依赖；未声称 Windows/Linux 真机 UI 或安装包验收已完成。
- 最新完整 Node 168 条中 167 通过，唯一失败为新增 Plan 终端落目录回归；修复后对应6条重跑全绿。全量 Rust 首个失败是 store 旧 TokenUsage 测试仍用必填数值，正在迁移。
