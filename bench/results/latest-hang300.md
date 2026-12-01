# noexp black-box benchmark scorecard

Run: 2026-12-01T02:45:31.699Z · commit 454b971 · server profile `debug` · duration 284s
Host: Darwin 27.2.0 arm64, Apple M4 Max x16, 128 GB RAM, Node v26.12.0
Groups run: B only (partial run) · wait cap for the hang scenarios 300 s

Re-run with `node bench/run.mjs` (options: `node bench/run.mjs --help`). Thresholds come from `docs/benchmark.md`; rows marked *extra* are not pre-registered there.

**Verdict (partial run, groups B): NOT FIT FOR DAILY USE (at least one must-pass check failed).**

| Class | PASS | FAIL | SKIP |
|---|---:|---:|---:|
| must-pass | 4 | 2 | 0 |
| scored (100% passed) | 6 | 0 | 0 |
| extra | 1 | 0 | 0 |

## B · Run reliability

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| B1 | Normal completion | must-pass | 1 upstream request | 1 request(s), completed, 0.15 s | PASS |
| B2 | Gateway returns HTTP 401 | must-pass | 1 request, no retry; error names a credential problem | 1 request(s), failed, credential wording: true | PASS |
| B3 | HTTP 500 once, then success | scored | 2 requests, ends in success | 2 request(s), completed, gaps [498] ms | PASS |
| B4 | HTTP 503 every time | scored | <= 4 requests; total wait between retries >= 1 s | 3 request(s), total wait 1551 ms, failed after 1.58 s | PASS |
| B5 | HTTP 429 with Retry-After: 2 | scored | waits >= 2 s before retrying | waited 2010 ms, then completed | PASS |
| B6 | Malformed JSON in one SSE line | scored | 1 request, no retry | 1 request(s), failed after 0.04 s | PASS |
| B7 | HTTP 200 with a JSON error body | scored | ends as failure, 1 request | 1 request(s), failed after 0.03 s | PASS |
| B10 | User cancels mid-stream | must-pass | terminal within 1 s; received text still stored | cancel -> terminal 3.89 ms; 15 chars shown at cancel, 15 stored | PASS |
| B11 | Two messages sent back-to-back in one conversation | scored | one terminal event each; conversation content not garbled | sends HTTP 200/200 2.2 ms apart; path [user,assistant,user,assistant]; stored exact [true,true] | PASS |
| B8 | Stream stalls forever after 3 chunks | must-pass | terminal within 100 s; the 3 chunks still stored | terminal after 271.82 s; 3 request(s); 3 chunks stored: true | FAIL |
| B9 | Gateway accepts the connection and never answers | must-pass | terminal within 70 s | terminal after 181.55 s; 3 request(s) | FAIL |
| B0 | Every scenario ends in exactly one terminal state | must-pass | exactly one per run | 12 runs observed, one terminal state each | PASS |

Evidence:

- **B1** — terminal phases=[completed] done=1 terminalErrors=0; text kept: yes (stored == streamed); upstream requests: 1 [200]; time to terminal: 0.15 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming delta×20 background:task_updated phase:completed background:task_updated done.
- **B2** — terminal phases=[failed] done=0 terminalErrors=1; text kept: n/a (no text streamed); upstream requests: 1 [401]; time to terminal: 0.02 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming background:task_updated error(terminal) background:task_updated phase:failed. Error: "Gateway error: Gateway returned HTTP 401: {"error":{"message":"Incorrect API key provided: bench","type":"invalid_request_error","code":"invalid_api_key"}}" (NET-001).
- **B3** — terminal phases=[completed] done=1 terminalErrors=0; text kept: yes (stored == streamed); upstream requests: 2 [500,200]; time to terminal: 0.57 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming delta×8 background:task_updated phase:completed background:task_updated done.
- **B4** — terminal phases=[failed] done=0 terminalErrors=1; text kept: n/a (no text streamed); upstream requests: 3 [503,503,503]; time to terminal: 1.58 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming background:task_updated error(terminal) background:task_updated phase:failed. Error: "Gateway error: Gateway returned HTTP 503: {"error":{"message":"service unavailable"}}" (NET-001). Gaps between attempts: [482,1069] ms.
- **B5** — terminal phases=[completed] done=1 terminalErrors=0; text kept: yes (stored == streamed); upstream requests: 2 [429,200]; time to terminal: 2.08 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming delta×6 background:task_updated phase:completed background:task_updated done.
- **B6** — terminal phases=[failed] done=0 terminalErrors=1; text kept: yes (stored == streamed); upstream requests: 1 [200]; time to terminal: 0.04 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming delta×2 background:task_updated error(terminal) background:task_updated phase:failed. Error: "Bug [NET-020]: Invalid OpenAI SSE JSON chunk: EOF while parsing a string at line 1 column 39" (NET-020).
- **B7** — terminal phases=[failed] done=0 terminalErrors=1; text kept: n/a (no text streamed); upstream requests: 1 [200]; time to terminal: 0.03 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming background:task_updated error(terminal) background:task_updated phase:failed. Error: "Gateway error: Gateway error: The model is overloaded" (NET-001).
- **B10** — terminal phases=[cancelled] done=0 terminalErrors=0; text kept: yes (stored == streamed); upstream requests: 1 [200]; time to terminal: 0.14 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming delta×5 background:task_updated×2 phase:cancelled. cancel_run returned true in 1.38 ms; stored text starts with the text shown at cancel: true; stored == all deltas: true; deltas after terminal: 0; upstream socket closed by server 3.77 ms after cancel (gateway had written 6/400 chunks).
- **B11** — Run 1: terminal phases=[completed] done=1 terminalErrors=0; run 2: terminal phases=[completed] done=1 terminalErrors=0. Delta streams unmixed: [true,true]. Upstream requests: 1+1. History the gateway saw on request 2 (role:chars): ["system:3009","user:22","assistant:0","user:23"].
- **B8** — terminal phases=[failed] done=0 terminalErrors=1; text kept: yes (stored == streamed); upstream requests: 3 [200,200,200]; time to terminal: 271.82 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming delta×3 attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming delta×3 attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming delta×3 background:task_updated error(terminal) background:task_updated phase:failed. Error: "Gateway error: OpenAI gateway stream idle timeout after 90000ms" (NET-001). Upstream requests arrived at t=[0,90.6,181.8] s and were dropped by the server at t=[90.1,180.6,271.8] s. Stored assistant text at the cap: "s0 s1 s2 ".
- **B9** — terminal phases=[failed] done=0 terminalErrors=1; text kept: n/a (no text streamed); upstream requests: 3 [,,]; time to terminal: 181.55 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming attempt_reset background:task_updated phase:self_healing error(retrying) background:task_updated phase:streaming background:task_updated error(terminal) background:task_updated phase:failed. Error: "Gateway error: Gateway first-byte timeout after 60000ms" (NET-001). Upstream requests arrived at t=[0,60.5,121.5] s and were dropped by the server at t=[60,120.5,181.5] s.
- **B0** — A terminal state = one terminal phase event (completed/failed/cancelled) with its single matching done / terminal-error event, and nothing contradictory within the settle window.

## Extra observations (not pre-registered)

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| X5 | Model calls a tool that does not exist | extra | exactly one terminal state within 60 s | 2 request(s), completed after 0.03 s | PASS |
| X6 | External programs the server ran on its own | record | recorded only | 1 call(s) to the ego-browser binary | INFO |

Evidence:

- **X5** — terminal phases=[completed] done=1 terminalErrors=0; text kept: yes (stored == streamed); upstream requests: 2 [200,200]; time to terminal: 0.03 s. Events: background:task_updated phase:compiling_prompt background:task_updated phase:streaming delta background:task_updated phase:executing_tool background:task_updated phase:streaming delta background:task_updated phase:completed background:task_updated done. Tools offered to the model by default: ["request_capability","delegate"].
- **X6** — The server resolves an ego-browser binary (EGO_BROWSER_BIN, then ~/.local/bin, PATH, /opt/homebrew/bin, /usr/local/bin) and executes it with --version on the first message after each start; nothing in the request asks for a browser. The benchmark points EGO_BROWSER_BIN at a stub that records the call, prints a version and exits 0 (a success is cached for the life of the process; a failing binary is re-executed on every message). Recorded: data-B: ego-browser --version.

## Appendix

### Where the server wrote

Each group ran with `--db <tmp>/data-<group>/bench.db` and that directory as working directory. Files found afterwards:

- `<data>/bench.db`
- `<data>/ego-browser-stub.sh (created by bench)`
- `<data>/external-program-calls.log (created by bench)`
- `<data>/logs/noexp-YYYY-MM-DD.log`
- `<data>/noexp.lock`
- `<data>/server-output-*.log (stdout+stderr captured by bench)`

User application-data directories unchanged during the run: realAppData=true, legacyAppData=true, xdgAppData=true (does not exist).
New `noexp-*` entries in the system temp directory other than the benchmark's own: none.

