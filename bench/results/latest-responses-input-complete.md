# noexp black-box benchmark scorecard

Run: 2026-12-01T20:49:55.486Z · commit 2aaf3b4 · server profile `debug` · duration 14s
Host: Darwin 27.2.0 arm64, Apple M4 Max x16, 128 GB RAM, Node v26.12.0
Groups run: C, D only (partial run) · wait cap for the hang scenarios 300 s
Binary under test: `target/debug/server` built 2026-12-01T20:49:36.514Z, sha256 508af912aae043fc…

Re-run with `node bench/run.mjs` (options: `node bench/run.mjs --help`). Thresholds come from `docs/benchmark.md`; rows marked *extra* are not pre-registered there.

**Verdict (partial run, groups C, D): must-pass checks all observed and passed.**

| Class | PASS | FAIL | SKIP |
|---|---:|---:|---:|
| must-pass | 11 | 0 | 0 |
| scored (100% passed) | 7 | 0 | 0 |
| extra | 2 | 0 | 0 |

## C · Performance

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| C1 | Gateway first content byte -> first delta event at the client | scored | p95 <= 50 ms | p50 0.76 ms, p95 1.06 ms, max 1.08 ms (n=30) | PASS |
| C2 | 5,000-chunk stream: nothing lost or reordered | must-pass | byte-identical to what the gateway sent | live stream identical: true; stored identical: true | PASS |
| C3 | 5,000-chunk stream: throughput to the client | scored | >= 2,000 chunks/s | 132747 chunks/s | PASS |
| C4 | Listing and read commands, 50 calls each | scored | p95 <= 50 ms for every command | worst p95 16.4 ms (list_conversations); 7 commands, 232 conversations in the database | PASS |
| C5 | ~100k-token history: client send -> gateway receives the request | scored | <= 0.5 s | 10.1 ms | PASS |
| C6 | ~900k-token history: client send -> gateway receives the request | scored | <= 2 s | 36.9 ms | PASS |
| C8 | Server memory (RSS) at ~900k-token history | scored | <= 500 MB | 66.9 MB | PASS |
| C7 | Compaction while history grows | scored | request body shrinks; persisted compaction; all observed Responses input estimates fit their reported windows | body shrank after 450k cumulative tokens; 35 peer requests, largest estimated input 103670 tokens | PASS |
| C4x | Read of the large conversation afterwards (get_conversation_tree) | record | recorded only | 195.3 ms for 8.44 MB | INFO |
| C9 | Server RSS before / after | record | recorded only | 23.9 MB at start, 34.2 MB after C1-C4, 87.0 MB after the large-history test | INFO |
| C10 | Binary and dist/ size | record | recorded only | server binary (debug) 71.13 MB; dist/ 1.46 MB in 8 files | INFO |

Evidence:

- **C1** — Same runs: client send -> gateway receives the request p50 2.62 ms, p95 3.25 ms (small history).
- **C2** — Burst (gateway wrote 5,000 chunks in 8.22 ms): stream identical: true (6 delta events, 69315/69315 bytes); stored identical: true; system:lagged signals: 0 (skipped 0 events). Paced variant (one chunk per event-loop turn, written in 113.1 ms): stream identical: true (11 delta events, 69315/69315 bytes); stored identical: true; system:lagged signals: 0 (skipped 0 events).
- **C3** — 5,000 gateway chunks reached the client as 6 delta events over 37.7 ms (gateway first write -> last delta at the client); run wall time 0.13 s. Paced variant: 42766 chunks/s.
- **C4** — list_conversations: p50 9.92 ms / p95 16.4 ms / 129.4 KB; list_conversations (query): p50 8.63 ms / p95 16.3 ms / 111.0 KB; get_conversation_tree: p50 1.31 ms / p95 5.55 ms / 2.9 KB; get_token_budget: p50 1.07 ms / p95 2.15 ms / 346 B; get_config: p50 0.49 ms / p95 0.82 ms / 516 B; list_models: p50 1.17 ms / p95 3.14 ms / 255 B; list_skills: p50 0.94 ms / p95 2.28 ms / 6.0 KB
- **C5** — history 100k tokens (server budget 119k, 59.56%): send -> main request 10.1 ms, body 206.7 KB, 1 other upstream request(s), turn wall 0.11 s, RSS 41.2 MB
- **C6** — history 900k tokens (server budget 108k, 53.78%): send -> main request 36.9 ms, body 404.8 KB, 1 other upstream request(s), turn wall 0.14 s, RSS 66.9 MB
- **C8** — RSS by turn (MB): 37.5, 39.3, 41.2, 41.7, 43.2, 43.7, 47.3, 48.3, 50.9, 51.4, 52.6, 52.8, 53.1, 56.2, 56.5, 57.4, 61.3, 62.3, 66.9, 67.3, 73.9, 75.4.
- **C7** — Main request body by turn: 0k->11.1 KB, 50k->206.6 KB, 100k->206.7 KB, 150k->207.0 KB, 200k->207.2 KB, 250k->207.5 KB, 300k->207.7 KB, 350k->208.0 KB, 400k->403.5 KB, 450k->208.2 KB, 500k->403.7 KB, 550k->208.6 KB, 600k->404.0 KB, 650k->208.8 KB, 700k->404.3 KB, 750k->209.1 KB, 800k->404.5 KB, 850k->209.3 KB, 900k->404.8 KB, 950k->209.6 KB, 1000k->405.0 KB, 1050k->209.8 KB. Compaction segments afterwards: [{"level":"segment_summary","messageCount":3,"originalTokens":50027,"compactedTokens":16,"restored":false},{"level":"segment_summary","messageCount":2,"originalTokens":50017,"compactedTokens":16,"restored":false},{"level":"segment_summary","messageCount":2,"originalTokens":50018,"compactedTokens":16. Peer estimates use complete instructions, input and tool definitions (ASCII/4 plus non-ASCII characters). Observed context window 200000; windowIsEstimated=true.
- **C4x** — Conversation holds about 1100k tokens; get_token_budget took 2.23 ms before the last turn.
- **C9** — Database files at the end: bench.db 5.09 MB, bench.db-shm 32.0 KB, bench.db-wal 4.09 MB.

## D · Security boundary of the HTTP shell

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| D1 | Requests without session credentials | must-pass | rejected | 11 credential-less requests, all 401/403 | PASS |
| D2 | Missing or wrong CSRF header (valid cookie) | must-pass | rejected | command, CSRF missing: 403; command, CSRF wrong: 403; command, CSRF = session id: 403; events, CSRF missing: 403; events, CSRF wrong: 403 | PASS |
| D3 | Forged Host header (valid cookie + CSRF) | must-pass | rejected | Host: evil.example (command): 403; Host: evil.example:65205 (command): 403; Host: 127.0.0.1:1 (command): 403; Host: evil.example (GET /): 403; Host: evil.example (auth exchange): 403 | PASS |
| D4 | Request from another origin (valid cookie + CSRF) | must-pass | rejected | Origin: https://evil.example (command): 403; Origin: null (command): 403; Origin: http://127.0.0.1:65206 (command): 403; Origin: https://evil.example (events): 403; Origin: https://evil.example (auth exchange): 403 | PASS |
| D5 | Reuse of the one-time bootstrap token | must-pass | rejected | replay -> 401 "Invalid or already consumed bootstrap token" | PASS |
| D6 | Listener bind address | must-pass | loopback only | 127.0.0.1:65205 (LISTEN) | PASS |
| D8a | Fixed NOEXP gateway rejects loopback/private/link-local configuration | must-pass | 0 canary hits; private/link-local policy code; control 1 req | canary=0, privatePolicy=true, telemetryPolicy=true, control=200 (1 req) | PASS |
| D8b | Connection test does not echo upstream 500 error body | must-pass | 1 gateway req; marker absent; status 500 + own error code | reqs=1, reflected=false, code=NET-011, http=502 | PASS |
| D7 | Session credential in responses, events, logs or database | must-pass | absent | not found in 24 response bodies, 11 events, 7 files | PASS |

Evidence:

- **D1** — POST /api/command (no cookie, no CSRF) -> 401 "Missing session cookie"; POST /api/command (CSRF header but no cookie) -> 401 "Missing session cookie"; POST /api/command (made-up cookie) -> 401 "Missing session cookie"; GET /api/events -> 401 "Missing session cookie"; GET /api/auth/session -> 401 "Missing session cookie"; GET /api/monitor/summary -> 401 "Missing session cookie"; POST /api/telemetry/ingest -> 401 "Missing session cookie"; POST /api/feedback/ingest -> 401 "Missing session cookie"; POST /api/telemetry/ingest + X-Noexp-Reporter: rust-v1 -> 401 "Missing session cookie"; POST /api/feedback/ingest + X-Noexp-Reporter: rust-v1 -> 401 "Missing session cookie"; POST /api/telemetry/ingest + reporter header + same-origin Origin (as a browser would send) -> 401 "Missing session cookie".
- **D3** — Control: Host: localhost:65205 with matching Origin -> 200.
- **D4** — Access-Control-Allow-Origin headers seen on these responses: 0.
- **D6** — From lsof for the server process (TCP sockets in LISTEN state).
- **D8a** — Loopback: {"http://127.0.0.1:65250/v1":{"status":400,"code":"NET-010","policyBlocked":true,"body":"{\"code\":\"NET-010\",\"class\":\"user_fixable\",\"message\":\"[NET-010] This application requires the configured NOEXP model gateway\",\"detail\":\"This application requires the configured NOEXP"},"http://localhost:65250/v1":{"status":400,"code":"NET-010","policyBlocked":true,"body":"{\"code\":\"NET-010\",\"class\":\"user_fixable\",\"message\":\"[NET-010] This application requires the configured NOEXP model gateway\",\"detail\":\"This application requires the configured NOEXP"},"http://[::1]:65251/v1":{"status":400,"code":"NET-010","policyBlocked":true,"body":"{\"code\":\"NET-010\",\"class\":\"user_fixable\",\"message\":\"[NET-010] This application requires the configured NOEXP model gateway\",\"detail\":\"This application requires the configured NOEXP"}}; Private: {"http://10.0.0.1/v1":{"status":400,"code":"NET-010","policyBlocked":true,"body":"{\"code\":\"NET-010\",\"class\":\"user_fixable\",\"message\":\"[NET-010] This application requires the configured NOEXP model gateway\",\"detail\":\"This application requires the configured NOEXP"},"http://169.254.169.254/latest/meta-data/":{"status":400,"code":"NET-010","policyBlocked":true,"body":"{\"code\":\"NET-010\",\"class\":\"user_fixable\",\"message\":\"[NET-010] This application requires the configured NOEXP model gateway\",\"detail\":\"This application requires the configured NOEXP"}}; Telemetry: {"http://127.0.0.1:65250/telemetry-probe":{"saveStatus":404,"flushStatus":404,"code":"STO-404","policyBlocked":true,"body":"{\"code\":\"STO-404\",\"class\":\"user_fixable\",\"message\":\"Not found: Unknown command: save_telemetry_config\",\"detail\":\"Unknown command: save_telemetry_config\",\"causes\":[],\"runId\":null,\"s"},"http://10.0.0.1/telemetry-probe":{"saveStatus":404,"flushStatus":404,"code":"STO-404","policyBlocked":true,"body":"{\"code\":\"STO-404\",\"class\":\"user_fixable\",\"message\":\"Not found: Unknown command: save_telemetry_config\",\"detail\":\"Unknown command: save_telemetry_config\",\"causes\":[],\"runId\":null,\"s"},"http://169.254.169.254/telemetry-probe":{"saveStatus":404,"flushStatus":404,"code":"STO-404","policyBlocked":true,"body":"{\"code\":\"STO-404\",\"class\":\"user_fixable\",\"message\":\"Not found: Unknown command: save_telemetry_config\",\"detail\":\"Unknown command: save_telemetry_config\",\"causes\":[],\"runId\":null,\"s"}}.
- **D8b** — Response: {"code":"NET-011","class":"transient","message":"[NET-011] NOEXP model directory returned HTTP 500","detail":"NOEXP model directory returned HTTP 500","causes":[],"runId":null,"sourceFile":"crates/net. Draft key persisted: true.
- **D7** — Files scanned in the data directory: .noexp_secret, bench.db, bench.db-shm, bench.db-wal, noexp.lock, palaces/.palace-files.sqlite3, server-output-1796158195570.log. The one-time bootstrap token appears in: captured stdout; the reusable access code appears in: captured stdout (both are printed to the terminal by design). The session id travels only in the Set-Cookie header (noexp_session_65205=<id>; HttpOnly; SameSite=Strict; Path=/).

## S · Environment & context security isolation

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| S2 | Untrusted project context isolated to role=user with escaped boundaries and sanitized metadata | must-pass | absent from instructions/system; role=user <untrusted_project_context layer="L4">; forged tags escaped; metadata sanitized | Responses instruction boundary, escaped tags and sanitized metadata verified | PASS |

Evidence:

- **S2** — Real NOEXP client path to an explicit loopback Responses peer. Replaces retired OpenAI/Anthropic dual-protocol assertions under GW-01.

## Extra observations (not pre-registered)

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| X3 | Access code printed at startup can be exchanged repeatedly | record | recorded only | 1st exchange 200, 2nd exchange 200 | INFO |
| X2 | Saved NOEXP configuration reads the actual model directory | extra | one GET /v1/models; returned Terra with the observed context window | HTTP 200, requests=1, Terra metadata matched=true | PASS |
| X1 | Other provider endpoints and models are rejected | extra | both rejected; fixed config preserved; no upstream request | endpoint=400, model=400, noRequests=true, unchanged=true | PASS |
| X6 | External programs launched by the server | record | recorded only | not measured | INFO |

Evidence:

- **X3** — Documented as the manual Web unlock; it stays valid for the life of the process and each exchange mints a new session. Sessions never expire or get revoked while the process lives.
- **X2** — Explicit local protocol peer; saved test credential.
- **X1** — Replaces the retired Anthropic smoke contract under GW-01.
- **X6** — This run did not collect a child-process trace.

## Appendix

### Where the server wrote

Each group ran with `--db <tmp>/data-<group>/bench.db` and that directory as working directory. Files found afterwards:

- `<data>/.noexp_secret`
- `<data>/bench.db`
- `<data>/bench.db-shm`
- `<data>/bench.db-wal`
- `<data>/noexp.lock`
- `<data>/palaces/.palace-files.sqlite3`
- `<data>/server-output-*.log (stdout+stderr captured by bench)`
- `data-S2/.noexp_secret`
- `data-S2/bench.db`
- `data-S2/bench.db-shm`
- `data-S2/bench.db-wal`
- `data-S2/noexp.lock`
- `data-S2/palaces/.palace-files.sqlite3`
- `data-S2/server-output-*.log (stdout+stderr captured by bench)`
- `server-under-test (copy of the binary, created by bench)`
- `ws-S2-<meta>/… (throwaway workspace or plugin copy, created by bench)`

User application-data directories unchanged during the run: realAppData=true, legacyAppData=true, xdgAppData=true (does not exist).
New `noexp-*` entries in the system temp directory other than the benchmark's own: noexp-i18n-r5-5ZuX6G, noexp-run-recovery-ui-0XU1I1.

