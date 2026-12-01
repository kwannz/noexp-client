# noexp black-box benchmark scorecard

Run: 2026-12-01T02:48:58.858Z · commit 454b971 · server profile `release` · duration 11s
Host: Darwin 27.2.0 arm64, Apple M4 Max x16, 128 GB RAM, Node v26.12.0
Groups run: A, C only (partial run) · wait cap for the hang scenarios 150 s

Re-run with `node bench/run.mjs` (options: `node bench/run.mjs --help`). Thresholds come from `docs/benchmark.md`; rows marked *extra* are not pre-registered there.

**Verdict (partial run, groups A, C): must-pass checks all observed and passed.**

| Class | PASS | FAIL | SKIP |
|---|---:|---:|---:|
| must-pass | 4 | 0 | 0 |
| scored (100% passed) | 8 | 0 | 0 |
| extra | 0 | 0 | 0 |

## A · Smoke

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| A1 | Server start to first successful HTTP response (fresh database) | scored | <= 3 s | 15.0 ms | PASS |
| A2 | Bootstrap token -> session cookie + CSRF handshake | must-pass | succeeds | exchange 200, cookie set, command + event stream accepted | PASS |
| A3 | Create conversation, send, receive streamed text | must-pass | received text equals what the gateway sent | 12 delta events, 71 chars streamed, 71 sent | PASS |
| A4 | Restart on the same database: conversation and messages survive | must-pass | identical | conversation listed, active path [user:24, assistant:71] | PASS |

Evidence:

- **A1** — Bootstrap banner printed after 12.2 ms; first GET / returned 200. Includes creating and migrating an empty SQLite database.
- **A2** — Set-Cookie attributes: noexp_session=<session>; HttpOnly; SameSite=Strict; Path=/. Authenticated get_config and save_config round-tripped the gateway URL; GET /api/events answered 200.
- **A3** — Event sequence: background:task_updated phase:compiling_prompt background:task_updated phase:streaming delta×12 background:task_updated phase:completed background:task_updated done. Stored message equals gateway text: true.
- **A4** — Server stopped with SIGINT in 10.5 ms (exit code 0, forced kill: false); restart ready in 13.6 ms; assistant text identical: true.

## C · Performance

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| C1 | Gateway first content byte -> first delta event at the client | scored | p95 <= 50 ms | p50 0.44 ms, p95 0.63 ms, max 0.79 ms (n=30) | PASS |
| C2 | 5,000-chunk stream: nothing lost or reordered | must-pass | byte-identical to what the gateway sent | live stream identical: true; stored identical: true | PASS |
| C3 | 5,000-chunk stream: throughput to the client | scored | >= 2,000 chunks/s | 116868 chunks/s | PASS |
| C4 | Listing and read commands, 50 calls each | scored | p95 <= 50 ms for every command | worst p95 0.80 ms (list_conversations (query)); 7 commands, 232 conversations in the database | PASS |
| C5 | ~100k-token history: client send -> gateway receives the request | scored | <= 0.5 s | 22.1 ms | PASS |
| C6 | ~900k-token history: client send -> gateway receives the request | scored | <= 2 s | 36.2 ms | PASS |
| C8 | Server memory (RSS) at ~900k-token history | scored | <= 500 MB | 73.1 MB | PASS |
| C7 | Compaction while history grows | scored | request body shrinks before history exceeds the context window | body shrank at 800k tokens of history (window 1000k) | PASS |
| C4x | Read of the large conversation afterwards (get_conversation_tree) | record | recorded only | 27.6 ms for 8.44 MB | INFO |
| C9 | Server RSS before / after | record | recorded only | 16.9 MB at start, 22.3 MB after C1-C4, 84.5 MB after the large-history test | INFO |
| C10 | Binary and dist/ size | record | recorded only | server binary (release) 17.05 MB; dist/ 1.27 MB in 6 files | INFO |

Evidence:

- **C1** — Same runs: client send -> gateway receives the request p50 20.6 ms, p95 24.3 ms (small history).
- **C2** — Burst (gateway wrote 5,000 chunks in 28.6 ms): stream identical: true (5000 delta events, 69315/69315 bytes); stored identical: true; system:lagged signals: 0 (skipped 0 events). Paced variant (one chunk per event-loop turn, written in 87.7 ms): stream identical: true (5000 delta events, 69315/69315 bytes); stored identical: true; system:lagged signals: 0 (skipped 0 events).
- **C3** — 5,000 gateway chunks reached the client as 5000 delta events over 42.8 ms (gateway first write -> last delta at the client); run wall time 0.07 s. Paced variant: 51298 chunks/s.
- **C4** — list_conversations: p50 0.64 ms / p95 0.71 ms / 94.1 KB; list_conversations (query): p50 0.74 ms / p95 0.80 ms / 80.6 KB; get_conversation_tree: p50 0.19 ms / p95 0.24 ms / 2.8 KB; get_token_budget: p50 0.14 ms / p95 0.18 ms / 347 B; get_config: p50 0.10 ms / p95 0.13 ms / 325 B; list_models: p50 0.06 ms / p95 0.07 ms / 1.0 KB; list_presets: p50 0.09 ms / p95 0.12 ms / 6.0 KB
- **C5** — history 100k tokens (server budget 100k, 10.01%): send -> main request 22.1 ms, body 396.1 KB, 0 other upstream request(s), turn wall 0.03 s, RSS 27.8 MB
- **C6** — history 900k tokens (server budget 550k, 55.03%): send -> main request 36.2 ms, body 2.10 MB, 0 other upstream request(s), turn wall 0.06 s, RSS 73.1 MB
- **C8** — RSS by turn (MB): 23.9, 25.8, 27.8, 30.3, 32, 34.3, 36.3, 48.3, 52.3, 56, 58.4, 60.6, 62.5, 64.6, 68.3, 70.1, 72.9, 72.9, 73.1, 74.8, 76.8, 78.9.
- **C7** — Main request body by turn: 0k->5.3 KB, 50k->200.7 KB, 100k->396.1 KB, 150k->591.5 KB, 200k->786.9 KB, 250k->982.3 KB, 300k->1.15 MB, 350k->1.34 MB, 400k->1.53 MB, 450k->1.72 MB, 500k->1.91 MB, 550k->2.10 MB, 600k->2.30 MB, 650k->2.49 MB, 700k->2.68 MB, 750k->2.87 MB, 800k->1.72 MB, 850k->1.91 MB, 900k->2.10 MB, 950k->2.30 MB, 1000k->2.49 MB, 1050k->2.68 MB. Compaction segments afterwards: [{"level":"deep_summary","messageCount":14,"originalTokens":350121,"compactedTokens":16,"restored":false}].
- **C4x** — Conversation holds about 1100k tokens; get_token_budget took 13.1 ms before the last turn.
- **C9** — Database files at the end: bench.db 3.71 MB, bench.db-shm 32.0 KB, bench.db-wal 3.94 MB.

## Extra observations (not pre-registered)

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| X6 | External programs the server ran on its own | record | recorded only | 2 call(s) to the ego-browser binary | INFO |

Evidence:

- **X6** — The server resolves an ego-browser binary (EGO_BROWSER_BIN, then ~/.local/bin, PATH, /opt/homebrew/bin, /usr/local/bin) and executes it with --version on the first message after each start; nothing in the request asks for a browser. The benchmark points EGO_BROWSER_BIN at a stub that records the call, prints a version and exits 0 (a success is cached for the life of the process; a failing binary is re-executed on every message). Recorded: data-A: ego-browser --version; data-C: ego-browser --version.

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

