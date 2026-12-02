# noexp black-box benchmark scorecard

Run: 2026-12-02T03:43:12.984Z · commit 0f069c5 · server profile `debug` · duration 13s
Host: Darwin 27.2.0 arm64, Apple M4 Max x16, 128 GB RAM, Node v26.12.0
Groups run: B only (partial run) · wait cap for the hang scenarios 300 s · --quick
Binary under test: `../../target/debug/server` built 2026-12-02T03:38:46.601Z, sha256 d97302ae5fd64a99…

Re-run with `node bench/run.mjs` (options: `node bench/run.mjs --help`). Thresholds come from `docs/benchmark.md`; rows marked *extra* are not pre-registered there.

**Verdict (partial run, groups B): INCOMPLETE (a must-pass check was not observed).**

| Class | PASS | FAIL | SKIP |
|---|---:|---:|---:|
| must-pass | 5 | 0 | 3 |
| scored (83.3% passed) | 5 | 1 | 0 |
| extra | 1 | 0 | 0 |

## B · Run reliability

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| B1 | Normal completion | must-pass | 1 upstream request | 1 request(s), completed, 0.11 s | PASS |
| B2 | Gateway returns HTTP 401 | must-pass | 1 request, no retry; error names a credential problem | 1 request(s), failed, credential wording: true | PASS |
| B3 | HTTP 500 once, then success | scored | 2 requests, ends in success | 2 request(s), completed, gaps [424] ms | PASS |
| B4 | HTTP 503 every time | scored | <= 4 requests; total wait between retries >= 1 s | 3 request(s), total wait 1355 ms, failed after 1.36 s | PASS |
| B5 | HTTP 429 with Retry-After: 2 | scored | waits >= 2 s before retrying | waited 2004 ms, then completed | PASS |
| B6 | Malformed JSON in one SSE line | scored | 1 request, no retry | 1 request(s), failed after 0.02 s | PASS |
| B7 | HTTP 200 with a JSON error body | scored | ends as failure, 1 request | 3 request(s), failed after 1.50 s | FAIL |
| B10 | User cancels mid-stream | must-pass | terminal within 1 s; received text still stored | cancel -> terminal 2.54 ms; 15 chars shown at cancel, 15 stored | PASS |
| B11 | Two messages sent back-to-back in one conversation | scored | one terminal event each; conversation content not garbled | sends HTTP 200/200 0.5 ms apart; path [user,assistant,user,assistant]; stored exact [true,true] | PASS |
| B8 | Stream stalls forever after 3 chunks | must-pass | terminal within 100 s; the 3 chunks still stored | not observed | SKIP (--quick: hang scenarios not run) |
| B9 | Gateway accepts the connection and never answers | must-pass | terminal within 70 s | not observed | SKIP (--quick: hang scenarios not run) |
| B0 | Every scenario ends in exactly one terminal state | must-pass | exactly one per run | 10 runs observed, one terminal state each | SKIP (not run: B8, B9) |
| B13 | Event stream reconnect replays missing events | must-pass | all text and one terminal outcome delivered after reconnect, with monotonic seqs and without duplicates | 2 connections, 86/86 characters, done=1, monotonicSeqs=true | PASS |
| B12 | Send button becomes available within 1 s after run failure | must-pass | <= 1 s to sendable state; late send response never reverts terminal run to streaming | recovered in 5.51 ms, sendableAfterFail=true, lateResponseSafe=true | PASS |

Evidence:

- **B1** — terminal phases=[completed] done=1 terminalErrors=0; text kept: yes (stored == streamed); upstream requests: 1 [200]; time to terminal: 0.11 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming delta×8 run:usage background:task_updated phase:completed background:task_updated done.
- **B2** — terminal phases=[failed] done=0 terminalErrors=1; text kept: n/a (no text streamed); upstream requests: 1 [401]; time to terminal: 0.01 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming background:task_updated error(terminal) background:task_updated phase:failed. Error: "Gateway error: Gateway returned HTTP 401" (NET-001).
- **B3** — terminal phases=[completed] done=1 terminalErrors=0; text kept: yes (stored == streamed); upstream requests: 2 [500,200]; time to terminal: 0.48 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming delta×4 run:usage background:task_updated phase:completed background:task_updated done.
- **B4** — terminal phases=[failed] done=0 terminalErrors=1; text kept: n/a (no text streamed); upstream requests: 3 [503,503,503]; time to terminal: 1.36 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming background:task_updated error(terminal) background:task_updated phase:failed. Error: "Gateway error: Gateway returned HTTP 503" (NET-001). Gaps between attempts: [521,834] ms.
- **B5** — terminal phases=[completed] done=1 terminalErrors=0; text kept: yes (stored == streamed); upstream requests: 2 [429,200]; time to terminal: 2.04 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming delta×3 run:usage background:task_updated phase:completed background:task_updated done.
- **B6** — terminal phases=[failed] done=0 terminalErrors=1; text kept: yes (stored == streamed); upstream requests: 1 [200]; time to terminal: 0.02 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming delta×2 background:task_updated error(terminal) background:task_updated phase:failed. Error: "Bug [NET-020]: Invalid Responses data: EOF while parsing a value at line 1 column 8" (NET-020).
- **B7** — terminal phases=[failed] done=0 terminalErrors=1; text kept: n/a (no text streamed); upstream requests: 3 [200,200,200]; time to terminal: 1.50 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming background:task_updated error(terminal) background:task_updated phase:failed. Error: "Gateway error: The model is overloaded" (NET-001).
- **B10** — terminal phases=[cancelled] done=0 terminalErrors=0; text kept: yes (stored == streamed); upstream requests: 1 [200]; time to terminal: 0.11 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming delta×5 background:task_updated×2 phase:cancelled. cancel_run returned true in 1.06 ms; stored text starts with the text shown at cancel: true; stored == all deltas: true; deltas after terminal: 0; upstream socket closed by server 2.33 ms after cancel (gateway had written 6/400 chunks).
- **B11** — Run 1: terminal phases=[completed] done=1 terminalErrors=0; run 2: terminal phases=[completed] done=1 terminalErrors=0. Delta streams unmixed: [true,true]. Upstream requests: 1+1. History the gateway saw on request 2 (role:chars): ["system:4105","user:22","user:23"].
- **B13** — Built and ran src/core/transport/httpShell.ts; interrupted its real SSE socket after two deltas while the backend continued to completion.
- **B12** — Built and ran production httpShell.ts + runStore.ts against real server on HTTP 401 failure and late-response race.

## Extra observations (not pre-registered)

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| X5 | Model calls a tool that does not exist | extra | exactly one terminal state within 60 s | 2 request(s), completed after 0.01 s | PASS |
| X6 | External programs launched by the server | record | recorded only | not measured | INFO |

Evidence:

- **X5** — terminal phases=[completed] done=1 terminalErrors=0; text kept: yes (stored == streamed); upstream requests: 2 [200,200]; time to terminal: 0.01 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming delta run:usage background:task_updated phase:executing_tool background:task_updated phase:streaming delta run:usage background:task_updated phase:completed background:task_updated done. Tools offered to the model by default: ["delegate","load_skill","workspace_read_file","workspace_glob","workspace_grep","workspace_edit_file","workspace_write_file","workspace_terminal_exec"].
- **X6** — This run did not collect a child-process trace.

## Appendix

### Where the server wrote

Each group ran with `--db <tmp>/data-<group>/bench.db` and that directory as working directory. Files found afterwards:

- `<data>/.noexp_secret`
- `<data>/bench.db`
- `<data>/bench.db-shm`
- `<data>/bench.db-wal`
- `<data>/logs/noexp-YYYY-MM-DD.log`
- `<data>/noexp.lock`
- `<data>/palaces/.palace-files.sqlite3`
- `<data>/server-output-*.log (stdout+stderr captured by bench)`
- `data-B12/.noexp_secret`
- `data-B12/bench.db`
- `data-B12/bench.db-shm`
- `data-B12/bench.db-wal`
- `data-B12/logs/noexp-YYYY-MM-DD.log`
- `data-B12/noexp.lock`
- `data-B12/palaces/.palace-files.sqlite3`
- `data-B12/server-output-*.log (stdout+stderr captured by bench)`
- `data-B13/.noexp_secret`
- `data-B13/bench.db`
- `data-B13/bench.db-shm`
- `data-B13/bench.db-wal`
- `data-B13/logs/noexp-YYYY-MM-DD.log`
- `data-B13/noexp.lock`
- `data-B13/palaces/.palace-files.sqlite3`
- `data-B13/server-output-*.log (stdout+stderr captured by bench)`
- `frontend-runstore/assets/index-RrNs_ECq.js`
- `frontend-runstore/assets/transport-CDWxoE1p.js`
- `frontend-runstore/favicon.ico`
- `frontend-runstore/favicon.svg`
- `frontend-runstore/runStore.mjs`
- `frontend-runstore/transport.mjs`
- `frontend-transport/assets/transport-BlJIze14.js`
- `frontend-transport/favicon.ico`
- `frontend-transport/favicon.svg`
- `frontend-transport/transport.mjs`
- `server-under-test (copy of the binary, created by bench)`

User application-data directories unchanged during the run: realAppData=true, legacyAppData=true, xdgAppData=true (does not exist).
New `noexp-*` entries in the system temp directory other than the benchmark's own: none.

