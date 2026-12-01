# noexp black-box benchmark scorecard

Run: 2026-12-01T05:49:20.286Z · commit 65fd033 · server profile `debug` · duration 310s
Host: Darwin 27.2.0 arm64, Apple M4 Max x16, 128 GB RAM, Node v26.12.0
Groups run: A, B, C, H, G, E only (partial run) · wait cap for the hang scenarios 300 s
Binary under test: `target/debug/server` built 2026-12-01T05:38:42.739Z, sha256 596812d1393fcab3…

Re-run with `node bench/run.mjs` (options: `node bench/run.mjs --help`). Thresholds come from `docs/benchmark.md`; rows marked *extra* are not pre-registered there.

**Verdict (partial run, groups A, B, C, H, G, E): NOT FIT FOR DAILY USE (at least one must-pass check failed).**

| Class | PASS | FAIL | SKIP |
|---|---:|---:|---:|
| must-pass | 10 | 2 | 0 |
| scored (100% passed) | 17 | 0 | 0 |
| extra | 3 | 1 | 0 |

## A · Smoke

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| A1 | Server start to first successful HTTP response (fresh database) | scored | <= 3 s | 26.4 ms | PASS |
| A2 | Bootstrap token -> session cookie + CSRF handshake | must-pass | succeeds | exchange 200, cookie set, command + event stream accepted | PASS |
| A3 | Create conversation, send, receive streamed text | must-pass | received text equals what the gateway sent | 12 delta events, 71 chars streamed, 71 sent | PASS |
| A4 | Restart on the same database: conversation and messages survive | must-pass | identical | conversation listed, active path [user:24, assistant:71] | PASS |

Evidence:

- **A1** — Bootstrap banner printed after 23.5 ms; first GET / returned 200. Includes creating and migrating an empty SQLite database.
- **A2** — Set-Cookie attributes: noexp_session=<session>; HttpOnly; SameSite=Strict; Path=/. Authenticated get_config and save_config round-tripped the gateway URL; GET /api/events answered 200.
- **A3** — Event sequence: background:task_updated phase:compiling_prompt background:task_updated phase:streaming delta×12 background:task_updated phase:completed background:task_updated done. Stored message equals gateway text: true.
- **A4** — Server stopped with SIGINT in 10.2 ms (exit code 0, forced kill: false); restart ready in 20.6 ms; assistant text identical: true.

## B · Run reliability

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| B1 | Normal completion | must-pass | 1 upstream request | 1 request(s), completed, 0.14 s | PASS |
| B2 | Gateway returns HTTP 401 | must-pass | 1 request, no retry; error names a credential problem | 1 request(s), failed, credential wording: true | PASS |
| B3 | HTTP 500 once, then success | scored | 2 requests, ends in success | 2 request(s), completed, gaps [587] ms | PASS |
| B4 | HTTP 503 every time | scored | <= 4 requests; total wait between retries >= 1 s | 3 request(s), total wait 1604 ms, failed after 1.64 s | PASS |
| B5 | HTTP 429 with Retry-After: 2 | scored | waits >= 2 s before retrying | waited 2008 ms, then completed | PASS |
| B6 | Malformed JSON in one SSE line | scored | 1 request, no retry | 1 request(s), failed after 0.04 s | PASS |
| B7 | HTTP 200 with a JSON error body | scored | ends as failure, 1 request | 1 request(s), failed after 0.03 s | PASS |
| B10 | User cancels mid-stream | must-pass | terminal within 1 s; received text still stored | cancel -> terminal 14.0 ms; 15 chars shown at cancel, 15 stored | PASS |
| B11 | Two messages sent back-to-back in one conversation | scored | one terminal event each; conversation content not garbled | sends HTTP 200/200 2.0 ms apart; path [user,assistant,user,assistant]; stored exact [true,true] | PASS |
| B8 | Stream stalls forever after 3 chunks | must-pass | terminal within 100 s; the 3 chunks still stored | terminal after 271.48 s; 3 request(s); 3 chunks stored: true | FAIL |
| B9 | Gateway accepts the connection and never answers | must-pass | terminal within 70 s | terminal after 181.57 s; 3 request(s) | FAIL |
| B0 | Every scenario ends in exactly one terminal state | must-pass | exactly one per run | 12 runs observed, one terminal state each | PASS |

Evidence:

- **B1** — terminal phases=[completed] done=1 terminalErrors=0; text kept: yes (stored == streamed); upstream requests: 1 [200]; time to terminal: 0.14 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming delta×20 background:task_updated phase:completed background:task_updated done.
- **B2** — terminal phases=[failed] done=0 terminalErrors=1; text kept: n/a (no text streamed); upstream requests: 1 [401]; time to terminal: 0.03 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming background:task_updated error(terminal) background:task_updated phase:failed. Error: "Gateway error: Gateway returned HTTP 401: {"error":{"message":"Incorrect API key provided: bench","type":"invalid_request_error","code":"invalid_api_key"}}" (NET-001).
- **B3** — terminal phases=[completed] done=1 terminalErrors=0; text kept: yes (stored == streamed); upstream requests: 2 [500,200]; time to terminal: 0.66 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming delta×8 background:task_updated phase:completed background:task_updated done.
- **B4** — terminal phases=[failed] done=0 terminalErrors=1; text kept: n/a (no text streamed); upstream requests: 3 [503,503,503]; time to terminal: 1.64 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming background:task_updated error(terminal) background:task_updated phase:failed. Error: "Gateway error: Gateway returned HTTP 503: {"error":{"message":"service unavailable"}}" (NET-001). Gaps between attempts: [555,1049] ms.
- **B5** — terminal phases=[completed] done=1 terminalErrors=0; text kept: yes (stored == streamed); upstream requests: 2 [429,200]; time to terminal: 2.07 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming delta×6 background:task_updated phase:completed background:task_updated done.
- **B6** — terminal phases=[failed] done=0 terminalErrors=1; text kept: yes (stored == streamed); upstream requests: 1 [200]; time to terminal: 0.04 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming delta×2 background:task_updated error(terminal) background:task_updated phase:failed. Error: "Bug [NET-020]: Invalid OpenAI SSE JSON chunk: EOF while parsing a string at line 1 column 39" (NET-020).
- **B7** — terminal phases=[failed] done=0 terminalErrors=1; text kept: n/a (no text streamed); upstream requests: 1 [200]; time to terminal: 0.03 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming background:task_updated error(terminal) background:task_updated phase:failed. Error: "Gateway error: Gateway error: The model is overloaded" (NET-001).
- **B10** — terminal phases=[cancelled] done=0 terminalErrors=0; text kept: yes (stored == streamed); upstream requests: 1 [200]; time to terminal: 0.15 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming delta×5 background:task_updated×2 phase:cancelled. cancel_run returned true in 2.26 ms; stored text starts with the text shown at cancel: true; stored == all deltas: true; deltas after terminal: 0; upstream socket closed by server 13.7 ms after cancel (gateway had written 6/400 chunks).
- **B11** — Run 1: terminal phases=[completed] done=1 terminalErrors=0; run 2: terminal phases=[completed] done=1 terminalErrors=0. Delta streams unmixed: [true,true]. Upstream requests: 1+1. History the gateway saw on request 2 (role:chars): ["system:3009","user:22","assistant:0","user:23"].
- **B8** — terminal phases=[failed] done=0 terminalErrors=1; text kept: yes (stored == streamed); upstream requests: 3 [200,200,200]; time to terminal: 271.48 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming delta×3 attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming delta×3 attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming delta×3 background:task_updated error(terminal) background:task_updated phase:failed. Error: "Gateway error: OpenAI gateway stream idle timeout after 90000ms" (NET-001). Upstream requests arrived at t=[0,90.5,181.4] s and were dropped by the server at t=[90.1,180.6,271.5] s. Stored assistant text at the cap: "s0 s1 s2 ".
- **B9** — terminal phases=[failed] done=0 terminalErrors=1; text kept: n/a (no text streamed); upstream requests: 3 [,,]; time to terminal: 181.57 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming background:task_updated error(terminal) background:task_updated phase:failed. Error: "Gateway error: Gateway first-byte timeout after 60000ms" (NET-001). Upstream requests arrived at t=[0,60.5,121.6] s and were dropped by the server at t=[60,120.5,181.6] s.
- **B0** — A terminal state = one terminal phase event (completed/failed/cancelled) with its single matching done / terminal-error event, and nothing contradictory within the settle window.

## C · Performance

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| C1 | Gateway first content byte -> first delta event at the client | scored | p95 <= 50 ms | p50 0.43 ms, p95 3.13 ms, max 3.60 ms (n=30) | PASS |
| C2 | 5,000-chunk stream: nothing lost or reordered | must-pass | byte-identical to what the gateway sent | live stream identical: true; stored identical: true | PASS |
| C3 | 5,000-chunk stream: throughput to the client | scored | >= 2,000 chunks/s | 86962 chunks/s | PASS |
| C4 | Listing and read commands, 50 calls each | scored | p95 <= 50 ms for every command | worst p95 5.28 ms (list_conversations (query)); 7 commands, 232 conversations in the database | PASS |
| C5 | ~100k-token history: client send -> gateway receives the request | scored | <= 0.5 s | 37.0 ms | PASS |
| C6 | ~900k-token history: client send -> gateway receives the request | scored | <= 2 s | 137.2 ms | PASS |
| C8 | Server memory (RSS) at ~900k-token history | scored | <= 500 MB | 0 MB | PASS |
| C7 | Compaction while history grows | scored | request body shrinks before history exceeds the context window | body shrank at 800k tokens of history (window 1000k) | PASS |
| C4x | Read of the large conversation afterwards (get_conversation_tree) | record | recorded only | 213.0 ms for 8.44 MB | INFO |
| C9 | Server RSS before / after | record | recorded only | 0.0 MB at start, 0.0 MB after C1-C4, 0.0 MB after the large-history test | INFO |
| C10 | Binary and dist/ size | record | recorded only | server binary (debug) 57.01 MB; dist/ 1.28 MB in 6 files | INFO |

Evidence:

- **C1** — Same runs: client send -> gateway receives the request p50 19.6 ms, p95 27.7 ms (small history).
- **C2** — Burst (gateway wrote 5,000 chunks in 22.5 ms): stream identical: true (5000 delta events, 69315/69315 bytes); stored identical: true; system:lagged signals: 0 (skipped 0 events). Paced variant (one chunk per event-loop turn, written in 232.4 ms): stream identical: true (5000 delta events, 69315/69315 bytes); stored identical: true; system:lagged signals: 0 (skipped 0 events).
- **C3** — 5,000 gateway chunks reached the client as 5000 delta events over 57.5 ms (gateway first write -> last delta at the client); run wall time 0.16 s. Paced variant: 20495 chunks/s.
- **C4** — list_conversations: p50 4.77 ms / p95 5.02 ms / 94.1 KB; list_conversations (query): p50 4.79 ms / p95 5.28 ms / 80.6 KB; get_conversation_tree: p50 0.47 ms / p95 0.76 ms / 2.8 KB; get_token_budget: p50 0.32 ms / p95 0.43 ms / 347 B; get_config: p50 0.21 ms / p95 0.34 ms / 324 B; list_models: p50 0.16 ms / p95 0.24 ms / 1.0 KB; list_presets: p50 0.39 ms / p95 0.47 ms / 6.0 KB
- **C5** — history 100k tokens (server budget 100k, 10.01%): send -> main request 37.0 ms, body 396.1 KB, 0 other upstream request(s), turn wall 0.09 s, RSS 0 MB
- **C6** — history 900k tokens (server budget 550k, 55.03%): send -> main request 137.2 ms, body 2.10 MB, 0 other upstream request(s), turn wall 0.20 s, RSS 0 MB
- **C8** — RSS by turn (MB): 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0.
- **C7** — Main request body by turn: 0k->5.3 KB, 50k->200.7 KB, 100k->396.1 KB, 150k->591.5 KB, 200k->786.9 KB, 250k->982.3 KB, 300k->1.15 MB, 350k->1.34 MB, 400k->1.53 MB, 450k->1.72 MB, 500k->1.91 MB, 550k->2.10 MB, 600k->2.30 MB, 650k->2.49 MB, 700k->2.68 MB, 750k->2.87 MB, 800k->1.72 MB, 850k->1.91 MB, 900k->2.10 MB, 950k->2.30 MB, 1000k->2.49 MB, 1050k->2.68 MB. Compaction segments afterwards: [{"level":"deep_summary","messageCount":14,"originalTokens":350121,"compactedTokens":16,"restored":false}].
- **C4x** — Conversation holds about 1100k tokens; get_token_budget took 10.7 ms before the last turn.
- **C9** — Database files at the end: bench.db 3.71 MB, bench.db-shm 32.0 KB, bench.db-wal 3.95 MB.
- **C10** — An existing release binary at target/release/server is 17.09 MB (not rebuilt by this run).

## E · Static facts

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| E1 | `pnpm check` (verbatim output in the appendix and JSON) | record | recorded only | exit 0; Summary: 0 error(s), 0 warning(s) across 8 checks. | INFO |
| E2 | `pnpm metrics` (verbatim output in the appendix and JSON) | record | recorded only | exit 0; Total LOC (prod + test) 116,924; Production Rust LOC 45,477; Production TS/TSX LOC 37,878; Test LOC (Rust + Node) 33,569 | INFO |
| E3 | Rust product vs test lines per crate (physical lines) | record | recorded only | 44406 product / 27223 test across 8 crates; frontend src/ 37878 lines in 217 files; tests/ 7417 lines in 25 files | INFO |
| E4 | Ten largest source files | record | recorded only | largest: crates/net/src/qdrant.rs (991 lines) | INFO |

Evidence:

- **E1** — The file-size gate also walks bench/, so this run includes the benchmark's own files.
- **E2** — Numbers are the project's own script's; the table below is counted independently.
- **E3** — app 6489/4409, core 16861/11259, desktop 1221/29, drivers 5116/2259, kernel 1344/274, net 3408/1706, server 1845/5550, store 8122/1737
- **E4** — crates/net/src/qdrant.rs 991, crates/app/tests/v041_backend_fixes.rs 981, crates/core/src/guard/workspace_sandbox.rs 977, crates/core/src/run/runner.rs 975, crates/core/src/run/sub_run.rs 961, src/app/useWorkspaceActions.ts 958, src/App.tsx 952, crates/net/src/report.rs 949, tests/stage3-chat-models.test.mjs 947, crates/app/src/dispatch.rs 942

## H · Delegation (second wave)

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| H1 | Delegation with acceptance criteria, first result rejected by the verifier | scored | exactly one rework, then pass or an honest failure report | child requests: worker -> verifier -> worker(rework) -> verifier; result status "incomplete", verified false, rework_attempts 1 | PASS |
| H3 | Two independent delegates in one turn | scored | children run concurrently; results handed back in call order | child requests arrived at +0 / +1 ms and ended at +153 / +701 ms (overlap: true); results in call order: true | PASS |
| H2 | Cancel the parent while two children are streaming | must-pass | all children terminate | parent terminal 10.5 ms after cancel (cancelled); child upstream sockets dropped after 5.7 / 4.6 ms; 0 later upstream requests; running background tasks: 0 | PASS |
| H4 | Read-before-edit on an existing file: root run versus delegated child | extra | child held to the same rule as the root | root: refused, file unchanged; child (software_engineer): refused, file unchanged | PASS |

Evidence:

- **H1** — Second verifier verdict was {"passed": true}, yet the parent was told status "incomplete" / verified false: a pass also needs stored evidence refs, and this text-only worker had none (evidence []). Feedback handed to the parent: "criteria met".
- **H3** — Tool messages returned to the model: call_H3_0, call_H3_1 with conclusions ["RESULT-A","RESULT-B"] (A was scripted to finish after B).
- **H2** — Child runs emit no events of their own on the stream; evidence is the gateway seeing the server close both child connections, the run trace (last child trace events: sub_run_cancelled/cancelled, sub_run_cancelled/cancelled) and list_background_tasks.
- **H4** — Root tool result: Tool 'workspace_write_file' failed: [GRD-040] Read-Before-Edit blocked: existing file 'existing_root.txt' has not been read in this run. Call `workspace_read_file` on 'existing_root.txt' before editing it.. Child tool result: Tool 'workspace_write_file' failed: [GRD-040] Read-Before-Edit blocked: existing file 'existing_child.txt' has not been read in this run. Call `workspace_read_file` on 'existing_child.txt' before edit. Neither run read the file first; workspace in auto mode; approval asked: root false, child turn false.

## G · Compaction (second wave)

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| G1 | Fact planted in turn 1 still reaches the gateway after compaction | scored | the next request still carries the fact (summary or recalled memory) | token in the next request: true (original turn sent verbatim: false; summariser was shown the token: true) | PASS |
| G2 | Compacted original turn is still readable in the conversation | must-pass | readable | turn 1 present verbatim in get_conversation_tree: true (8 messages on the active path) | PASS |
| G3 | Restore a compacted segment | extra | segment marked restored and the original turns count toward the context again | restore HTTP 200; restored flag true; utilisation 42.29% -> 84.49% | PASS |

Evidence:

- **G1** — Utilisation 84.47% -> 42.29%. Summariser request: 217174 bytes. Segment: {"id":"8123c263-28a0-47cf-8aaf-ec43975ac786","level":"segment_summary","messageCount":4,"originalTokens":54047,"compactedTokens":26,"restored":false,"summary":"Summary: the user stated that the vault code is ZEBRA-4471-QUARTZ; the remaining turns were filler t. Next request messages (role:chars): ["system:3009","user:233","user:17","assistant:216008","user:30"]. The fake summariser echoes the token only when its input contains it, so this measures whether the planted turn was handed to the summariser and whether the summary is forwarded, not summary quality.
- **G3** — Next send after the restore: terminal phases=[completed] done=1 terminalErrors=0; new summariser requests: 1; original turn sent verbatim: false; token in request: true; segments now: segment_summary(restored), segment_summary.

## P · Cross-cutting probes (second wave)

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| P2 | Rate-limit recovery: 429s during two-delegate turns, then more two-delegate turns | extra | children run concurrently again once the limit has cleared | children overlapped — baseline: true; after one 429: true; after a second 429: false, false, false (three consecutive clean turns) | FAIL |

Evidence:

- **P2** — Second child request arrived this long after the first — a: +0 ms, b(429): +1007 ms, c: +1 ms, d(429): +1006 ms, e: +411 ms, f: +412 ms, g: +417 ms (each child takes ~400 ms, so +400 or more means one at a time). Same server process throughout; every turn is a fresh conversation.

## Extra observations (not pre-registered)

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| X5 | Model calls a tool that does not exist | extra | exactly one terminal state within 60 s | 2 request(s), completed after 0.04 s | PASS |
| X6 | External programs the server ran on its own | record | recorded only | 5 call(s) to the ego-browser binary | INFO |

Evidence:

- **X5** — terminal phases=[completed] done=1 terminalErrors=0; text kept: yes (stored == streamed); upstream requests: 2 [200,200]; time to terminal: 0.04 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming delta background:task_updated phase:executing_tool background:task_updated phase:streaming delta background:task_updated phase:completed background:task_updated done. Tools offered to the model by default: ["request_capability","delegate"].
- **X6** — The server resolves an ego-browser binary (EGO_BROWSER_BIN, then ~/.local/bin, PATH, /opt/homebrew/bin, /usr/local/bin) and executes it with --version on the first message after each start; nothing in the request asks for a browser. The benchmark points EGO_BROWSER_BIN at a stub that records the call, prints a version and exits 0 (a success is cached for the life of the process; a failing binary is re-executed on every message). Recorded: data-A: ego-browser --version; data-B: ego-browser --version; data-C: ego-browser --version; data-G: ego-browser --version; data-H: ego-browser --version.

## Appendix

### Where the server wrote

Each group ran with `--db <tmp>/data-<group>/bench.db` and that directory as working directory. Files found afterwards:

- `<data>/bench.db`
- `<data>/ego-browser-stub.sh (created by bench)`
- `<data>/external-program-calls.log (created by bench)`
- `<data>/logs/noexp-YYYY-MM-DD.log`
- `<data>/noexp.lock`
- `<data>/server-output-*.log (stdout+stderr captured by bench)`
- `server-under-test (copy of the binary, created by bench)`
- `ws-H/… (throwaway workspace or plugin copy, created by bench)`

User application-data directories unchanged during the run: realAppData=true, legacyAppData=true, xdgAppData=true (does not exist).
New `noexp-*` entries in the system temp directory other than the benchmark's own: none.

### E3 · Product vs test lines per crate (counted by bench, physical lines)

| Crate | Files | Product lines | Test lines | Test/Product |
|---|---:|---:|---:|---:|
| app | 25 | 6489 | 4409 | 0.68 |
| core | 70 | 16861 | 11259 | 0.67 |
| desktop | 7 | 1221 | 29 | 0.02 |
| drivers | 23 | 5116 | 2259 | 0.44 |
| kernel | 10 | 1344 | 274 | 0.2 |
| net | 11 | 3408 | 1706 | 0.5 |
| server | 16 | 1845 | 5550 | 3.01 |
| store | 31 | 8122 | 1737 | 0.21 |
| **total** | 193 | 44406 | 27223 | 0.61 |

### E4 · Ten largest source files

| # | File | Lines | Bytes |
|---:|---|---:|---:|
| 1 | crates/net/src/qdrant.rs | 991 | 37219 |
| 2 | crates/app/tests/v041_backend_fixes.rs | 981 | 42076 |
| 3 | crates/core/src/guard/workspace_sandbox.rs | 977 | 34684 |
| 4 | crates/core/src/run/runner.rs | 975 | 36307 |
| 5 | crates/core/src/run/sub_run.rs | 961 | 37908 |
| 6 | src/app/useWorkspaceActions.ts | 958 | 28428 |
| 7 | src/App.tsx | 952 | 32676 |
| 8 | crates/net/src/report.rs | 949 | 35398 |
| 9 | tests/stage3-chat-models.test.mjs | 947 | 31995 |
| 10 | crates/app/src/dispatch.rs | 942 | 34962 |

### E1 · `pnpm check` verbatim (exit 0)

```text
$ node scripts/check.mjs
=== noexp pnpm check (Stage 3: stage3-enforced) ===

[OK] 1. File size limit (>1000 lines, Rule 10) [ENFORCED]

[OK] 2. Production mock implementations (Rule 18 / A-05) [ENFORCED]

[OK] 3. Crate dependency allowlist & capability isolation (Rules 1 & 2) [ENFORCED]

[OK] 4. Core internal downward-only module direction (Rule 3) [ENFORCED]

[OK] 5. No hand-written src/types/ipc.ts (Rule 5 / A-04) [ENFORCED]

[OK] 6. Frontend features/ cross-imports (Rule 4) [ENFORCED]

[OK] 7. Error swallowing, placeholders & debug output (Rules 13/14/18) [ENFORCED]

[OK] 8. UI internal / deprecated terms: harness, HITL, offload, Prism (Sec 3) [ENFORCED]

Summary: 0 error(s), 0 warning(s) across 8 checks.
```

### E2 · `pnpm metrics` verbatim (exit 0)

```text
$ node scripts/metrics.mjs
# noexp Workspace Code Metrics & Reuse Report

Generated: 2026-12-01T05:54:30.416Z

## Summary

| Metric | Value |
|---|---|
| Total scanned files | 435 |
| Total LOC (prod + test) | 116,924 |
| Production Rust LOC | 45,477 |
| Production TS/TSX LOC | 37,878 |
| Test LOC (Rust + Node) | 33,569 |
| Frozen kernel budget | 1344 / 1,500 LOC |
| Largest file (Rule 10 <= 1,000) | 991 LOC (crates/net/src/qdrant.rs) |
| Repair ledger closure | 86 / 86 |
| Completeness score (Ledger + Rule 17) | 100% (Rule 17: 100%) |

## LOC by Crate & Frontend Area

| Area | Files | Prod LOC | Test LOC | Max File |
|---|---:|---:|---:|---:|
| `crates/app` | 25 | 7386 | 3512 | 981 |
| `crates/core` | 70 | 17473 | 10647 | 977 |
| `crates/desktop` | 7 | 1221 | 29 | 668 |
| `crates/drivers` | 23 | 4683 | 2692 | 849 |
| `crates/kernel` | 10 | 1344 | 274 | 504 |
| `crates/net` | 11 | 3408 | 1706 | 991 |
| `crates/server` | 16 | 1845 | 5550 | 776 |
| `crates/store` | 31 | 8117 | 1742 | 857 |
| `src/app` | 12 | 4545 | 0 | 958 |
| `src/App.tsx` | 1 | 952 | 0 | 952 |
| `src/core` | 127 | 8304 | 0 | 847 |
| `src/features/ask` | 2 | 331 | 0 | 267 |
| `src/features/auth` | 1 | 204 | 0 | 204 |
| `src/features/browser` | 2 | 801 | 0 | 701 |
| `src/features/chat` | 14 | 4419 | 0 | 859 |
| `src/features/context` | 2 | 633 | 0 | 534 |
| `src/features/diagnostics` | 3 | 1073 | 0 | 586 |
| `src/features/feedback` | 2 | 872 | 0 | 573 |
| `src/features/memory` | 3 | 1099 | 0 | 857 |
| `src/features/models` | 2 | 614 | 0 | 579 |
| `src/features/monitor` | 4 | 1406 | 0 | 614 |
| `src/features/plugins` | 2 | 848 | 0 | 689 |
| `src/features/preview` | 1 | 541 | 0 | 541 |
| `src/features/roles` | 2 | 391 | 0 | 336 |
| `src/features/rules` | 2 | 411 | 0 | 311 |
| `src/features/schedules` | 3 | 991 | 0 | 669 |
| `src/features/settings` | 3 | 1243 | 0 | 638 |
| `src/features/sidebar` | 3 | 831 | 0 | 647 |
| `src/features/skills` | 3 | 1134 | 0 | 676 |
| `src/features/ssh` | 2 | 824 | 0 | 736 |
| `src/features/tasks` | 3 | 1457 | 0 | 922 |
| `src/features/terminal` | 2 | 719 | 0 | 370 |
| `src/features/workflows` | 4 | 1372 | 0 | 814 |
| `src/features/workspace` | 3 | 1019 | 0 | 382 |
| `src/main.tsx` | 1 | 16 | 0 | 16 |
| `src/ui` | 8 | 828 | 0 | 523 |
| `tests` | 25 | 0 | 7417 | 947 |

## Shared Module Reuse Leaderboard (Rule 5)

| Shared Module | Reference Files | Module LOC |
|---|---:|---:|
| `crates/kernel` | 156 | 1344 |
| `@/core/bindings` | 75 | 538 |
| `@/core/i18n` | 50 | 4138 |
| `crates/net` | 39 | 4073 |
| `@/ui/primitives` | 37 | 523 |
| `@/ui/utils` | 35 | 36 |
| `@/core/transport` | 32 | 1932 |
| `crates/core/src/guard` | 26 | 4584 |
| `crates/core/src/tools` | 24 | 6048 |
| `@/core/errors` | 22 | 428 |
| `crates/store` | 22 | 9859 |
| `@/ui/ime` | 18 | 27 |
| `crates/drivers` | 17 | 6987 |
| `crates/core/src/prompt` | 15 | 1869 |
| `crates/core/src/orchestrate` | 7 | 2217 |

## Rule 17 Six-Element Completeness

- [x] Backend dispatch & store
- [x] Frontend features & shell
- [x] Trilingual i18n (en/zh-CN/zh-TW)
- [x] Automated tests
- [x] Docs (README + Glossary)
- [x] Rule 10 file size <= 1000 LOC
```

