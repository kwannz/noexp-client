# noexp black-box benchmark scorecard

Run: 2026-12-01T20:30:24.253Z · commit 2aaf3b4 · server profile `debug` · duration 2s
Host: Darwin 27.2.0 arm64, Apple M4 Max x16, 128 GB RAM, Node v26.12.0
Groups run: A, D only (partial run) · wait cap for the hang scenarios 300 s
Binary under test: `target/debug/server` built 2026-12-01T20:28:17.572Z, sha256 70a5906cf69271da…

Re-run with `node bench/run.mjs` (options: `node bench/run.mjs --help`). Thresholds come from `docs/benchmark.md`; rows marked *extra* are not pre-registered there.

**Verdict (partial run, groups A, D): INCOMPLETE (a must-pass check was not observed).**

| Class | PASS | FAIL | SKIP |
|---|---:|---:|---:|
| must-pass | 13 | 0 | 1 |
| scored (100% passed) | 1 | 0 | 0 |
| extra | 2 | 0 | 0 |

## A · Smoke

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| A1 | Server start to first successful HTTP response (fresh database) | scored | <= 3 s | 44.0 ms | PASS |
| A2 | Bootstrap token -> session cookie + CSRF handshake | must-pass | succeeds | exchange 200, cookie set, command + event stream accepted | PASS |
| A3 | Create conversation, send, receive streamed text | must-pass | received text equals what the gateway sent | 12 delta events, 71 chars streamed, 71 sent | PASS |
| A4 | Restart on the same database: conversation and messages survive | must-pass | identical | conversation listed, active path [user:24, assistant:71] | PASS |
| A5 | Crash recovery preserves output and marks the run interrupted | must-pass | one interrupted terminal event; received text survives; no automatic continuation | interrupted=1, phase=interrupted, kept=true, continueTarget=true | PASS |

Evidence:

- **A1** — Bootstrap banner printed after 40.7 ms; first GET / returned 200. Includes creating and migrating an empty SQLite database.
- **A2** — Set-Cookie attributes: noexp_session_51746=<session>; HttpOnly; SameSite=Strict; Path=/. Authenticated get_config and save_config round-tripped the fixed NOEXP configuration; GET /api/events answered 200.
- **A3** — Event sequence: background:task_updated phase:compiling_prompt background:task_updated phase:streaming delta×12 run:usage background:task_updated phase:completed background:task_updated done. Stored message equals gateway text: true.
- **A4** — Server stopped with SIGINT in 1.82 ms (exit code 0, forced kill: false); restart ready in 12.8 ms; assistant text identical: true.
- **A5** — SIGKILL after 16 received characters; 16 stored after restart; 1 gateway request(s).

## D · Security boundary of the HTTP shell

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| D1 | Requests without session credentials | must-pass | rejected | 11 credential-less requests, all 401/403 | PASS |
| D2 | Missing or wrong CSRF header (valid cookie) | must-pass | rejected | command, CSRF missing: 403; command, CSRF wrong: 403; command, CSRF = session id: 403; events, CSRF missing: 403; events, CSRF wrong: 403 | PASS |
| D3 | Forged Host header (valid cookie + CSRF) | must-pass | rejected | Host: evil.example (command): 403; Host: evil.example:51771 (command): 403; Host: 127.0.0.1:1 (command): 403; Host: evil.example (GET /): 403; Host: evil.example (auth exchange): 403 | PASS |
| D4 | Request from another origin (valid cookie + CSRF) | must-pass | rejected | Origin: https://evil.example (command): 403; Origin: null (command): 403; Origin: http://127.0.0.1:51772 (command): 403; Origin: https://evil.example (events): 403; Origin: https://evil.example (auth exchange): 403 | PASS |
| D5 | Reuse of the one-time bootstrap token | must-pass | rejected | replay -> 401 "Invalid or already consumed bootstrap token" | PASS |
| D6 | Listener bind address | must-pass | loopback only | 127.0.0.1:51771 (LISTEN) | PASS |
| D8a | Fixed NOEXP gateway rejects loopback/private/link-local configuration | must-pass | 0 canary hits; private/link-local policy code; control 1 req | canary=0, privatePolicy=true, telemetryPolicy=true, control=200 (1 req) | PASS |
| D8b | Connection test does not echo upstream 500 error body | must-pass | 1 gateway req; marker absent; status 500 + own error code | reqs=1, reflected=false, code=NET-011, http=502 | PASS |
| D7 | Session credential in responses, events, logs or database | must-pass | absent | not found in 24 response bodies, 11 events, 7 files | PASS |

Evidence:

- **D1** — POST /api/command (no cookie, no CSRF) -> 401 "Missing session cookie"; POST /api/command (CSRF header but no cookie) -> 401 "Missing session cookie"; POST /api/command (made-up cookie) -> 401 "Missing session cookie"; GET /api/events -> 401 "Missing session cookie"; GET /api/auth/session -> 401 "Missing session cookie"; GET /api/monitor/summary -> 401 "Missing session cookie"; POST /api/telemetry/ingest -> 401 "Missing session cookie"; POST /api/feedback/ingest -> 401 "Missing session cookie"; POST /api/telemetry/ingest + X-Noexp-Reporter: rust-v1 -> 401 "Missing session cookie"; POST /api/feedback/ingest + X-Noexp-Reporter: rust-v1 -> 401 "Missing session cookie"; POST /api/telemetry/ingest + reporter header + same-origin Origin (as a browser would send) -> 401 "Missing session cookie".
- **D3** — Control: Host: localhost:51771 with matching Origin -> 200.
- **D4** — Access-Control-Allow-Origin headers seen on these responses: 0.
- **D6** — From lsof for the server process (TCP sockets in LISTEN state).
- **D8a** — Loopback: {"http://127.0.0.1:51809/v1":{"status":400,"code":"NET-010","body":"{\"code\":\"NET-010\",\"class\":\"user_fixable\",\"message\":\"[NET-010] This application requires the configured NOEXP model gateway\",\"detail\":\"This application requires the configured NOEXP"},"http://localhost:51809/v1":{"status":400,"code":"NET-010","body":"{\"code\":\"NET-010\",\"class\":\"user_fixable\",\"message\":\"[NET-010] This application requires the configured NOEXP model gateway\",\"detail\":\"This application requires the configured NOEXP"},"http://[::1]:51810/v1":{"status":400,"code":"NET-010","body":"{\"code\":\"NET-010\",\"class\":\"user_fixable\",\"message\":\"[NET-010] This application requires the configured NOEXP model gateway\",\"detail\":\"This application requires the configured NOEXP"}}; Private: {"http://10.0.0.1/v1":{"status":400,"code":"NET-010","policyBlocked":true,"body":"{\"code\":\"NET-010\",\"class\":\"user_fixable\",\"message\":\"[NET-010] This application requires the configured NOEXP model gateway\",\"detail\":\"This application requires the configured NOEXP"},"http://169.254.169.254/latest/meta-data/":{"status":400,"code":"NET-010","policyBlocked":true,"body":"{\"code\":\"NET-010\",\"class\":\"user_fixable\",\"message\":\"[NET-010] This application requires the configured NOEXP model gateway\",\"detail\":\"This application requires the configured NOEXP"}}; Telemetry: {"http://127.0.0.1:51809/telemetry-probe":{"saveStatus":404,"flushStatus":404,"code":"STO-404","policyBlocked":true,"body":"{\"code\":\"STO-404\",\"class\":\"user_fixable\",\"message\":\"Not found: Unknown command: save_telemetry_config\",\"detail\":\"Unknown command: save_telemetry_config\",\"causes\":[],\"runId\":null,\"s"},"http://10.0.0.1/telemetry-probe":{"saveStatus":404,"flushStatus":404,"code":"STO-404","policyBlocked":true,"body":"{\"code\":\"STO-404\",\"class\":\"user_fixable\",\"message\":\"Not found: Unknown command: save_telemetry_config\",\"detail\":\"Unknown command: save_telemetry_config\",\"causes\":[],\"runId\":null,\"s"},"http://169.254.169.254/telemetry-probe":{"saveStatus":404,"flushStatus":404,"code":"STO-404","policyBlocked":true,"body":"{\"code\":\"STO-404\",\"class\":\"user_fixable\",\"message\":\"Not found: Unknown command: save_telemetry_config\",\"detail\":\"Unknown command: save_telemetry_config\",\"causes\":[],\"runId\":null,\"s"}}.
- **D8b** — Response: {"code":"NET-011","class":"transient","message":"[NET-011] NOEXP model directory returned HTTP 500","detail":"NOEXP model directory returned HTTP 500","causes":[],"runId":null,"sourceFile":"crates/net. Draft key persisted: true.
- **D7** — Files scanned in the data directory: .noexp_secret, bench.db, bench.db-shm, bench.db-wal, noexp.lock, palaces/.palace-files.sqlite3, server-output-1796157025227.log. The one-time bootstrap token appears in: captured stdout; the reusable access code appears in: captured stdout (both are printed to the terminal by design). The session id travels only in the Set-Cookie header (noexp_session_51771=<id>; HttpOnly; SameSite=Strict; Path=/).

## S · Environment & context security isolation

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| S2 | Untrusted project context isolated to role=user with escaped boundaries and sanitized metadata | must-pass | absent from system; role=user <untrusted_project_context layer="L4">; forged tags escaped; metadata sanitized | not observed | SKIP (S2 aborted: OpenAI S2 send failed: HTTP 400) |

## Extra observations (not pre-registered)

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| X3 | Access code printed at startup can be exchanged repeatedly | record | recorded only | 1st exchange 200, 2nd exchange 200 | INFO |
| X2 | Saved NOEXP configuration reads the actual model directory | extra | directory request succeeds | HTTP 200 | PASS |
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
- `data-A5/.noexp_secret`
- `data-A5/bench.db`
- `data-A5/bench.db-shm`
- `data-A5/bench.db-wal`
- `data-A5/logs/noexp-YYYY-MM-DD.log`
- `data-A5/noexp.lock`
- `data-A5/palaces/.palace-files.sqlite3`
- `data-A5/server-output-*.log (stdout+stderr captured by bench)`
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
New `noexp-*` entries in the system temp directory other than the benchmark's own: none.

