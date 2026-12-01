# noexp black-box benchmark scorecard

Run: 2026-12-01T05:38:06.543Z · commit 65fd033 · server profile `debug` · duration 14s
Host: Darwin 27.2.0 arm64, Apple M4 Max x16, 128 GB RAM, Node v26.12.0
Groups run: C only (partial run) · wait cap for the hang scenarios 300 s
Binary under test: `target/debug/server` built 2026-12-01T04:44:57.159Z, sha256 686d23a9859d3acf…

Re-run with `node bench/run.mjs` (options: `node bench/run.mjs --help`). Thresholds come from `docs/benchmark.md`; rows marked *extra* are not pre-registered there.

**Verdict (partial run, groups C): must-pass checks all observed and passed.**

| Class | PASS | FAIL | SKIP |
|---|---:|---:|---:|
| must-pass | 1 | 0 | 0 |
| scored (100% passed) | 7 | 0 | 0 |
| extra | 0 | 0 | 0 |

## C · Performance

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| C1 | Gateway first content byte -> first delta event at the client | scored | p95 <= 50 ms | p50 1.04 ms, p95 2.45 ms, max 3.20 ms (n=30) | PASS |
| C2 | 5,000-chunk stream: nothing lost or reordered | must-pass | byte-identical to what the gateway sent | live stream identical: true; stored identical: true | PASS |
| C3 | 5,000-chunk stream: throughput to the client | scored | >= 2,000 chunks/s | 59390 chunks/s | PASS |
| C4 | Listing and read commands, 50 calls each | scored | p95 <= 50 ms for every command | worst p95 4.34 ms (list_conversations); 7 commands, 232 conversations in the database | PASS |
| C5 | ~100k-token history: client send -> gateway receives the request | scored | <= 0.5 s | 54.8 ms | PASS |
| C6 | ~900k-token history: client send -> gateway receives the request | scored | <= 2 s | 138.0 ms | PASS |
| C8 | Server memory (RSS) at ~900k-token history | scored | <= 500 MB | 0 MB | PASS |
| C7 | Compaction while history grows | scored | request body shrinks before history exceeds the context window | body shrank at 800k tokens of history (window 1000k) | PASS |
| C4x | Read of the large conversation afterwards (get_conversation_tree) | record | recorded only | 210.1 ms for 8.44 MB | INFO |
| C9 | Server RSS before / after | record | recorded only | 0.0 MB at start, 0.0 MB after C1-C4, 0.0 MB after the large-history test | INFO |
| C10 | Binary and dist/ size | record | recorded only | server binary (debug) 57.01 MB; dist/ 1.28 MB in 6 files | INFO |

Evidence:

- **C1** — Same runs: client send -> gateway receives the request p50 25.9 ms, p95 29.0 ms (small history).
- **C2** — Burst (gateway wrote 5,000 chunks in 29.2 ms): stream identical: true (5000 delta events, 69315/69315 bytes); stored identical: true; system:lagged signals: 0 (skipped 0 events). Paced variant (one chunk per event-loop turn, written in 102.4 ms): stream identical: true (5000 delta events, 69315/69315 bytes); stored identical: true; system:lagged signals: 0 (skipped 0 events).
- **C3** — 5,000 gateway chunks reached the client as 5000 delta events over 84.2 ms (gateway first write -> last delta at the client); run wall time 0.18 s. Paced variant: 28064 chunks/s.
- **C4** — list_conversations: p50 4.06 ms / p95 4.34 ms / 94.1 KB; list_conversations (query): p50 3.98 ms / p95 4.11 ms / 80.6 KB; get_conversation_tree: p50 0.54 ms / p95 0.69 ms / 2.8 KB; get_token_budget: p50 0.39 ms / p95 0.63 ms / 347 B; get_config: p50 0.26 ms / p95 0.42 ms / 324 B; list_models: p50 0.16 ms / p95 0.22 ms / 1.0 KB; list_presets: p50 0.36 ms / p95 0.45 ms / 6.0 KB
- **C5** — history 100k tokens (server budget 100k, 10.01%): send -> main request 54.8 ms, body 396.1 KB, 0 other upstream request(s), turn wall 0.11 s, RSS 0 MB
- **C6** — history 900k tokens (server budget 550k, 55.03%): send -> main request 138.0 ms, body 2.10 MB, 0 other upstream request(s), turn wall 0.20 s, RSS 0 MB
- **C8** — RSS by turn (MB): 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0.
- **C7** — Main request body by turn: 0k->5.3 KB, 50k->200.7 KB, 100k->396.1 KB, 150k->591.5 KB, 200k->786.9 KB, 250k->982.3 KB, 300k->1.15 MB, 350k->1.34 MB, 400k->1.53 MB, 450k->1.72 MB, 500k->1.91 MB, 550k->2.10 MB, 600k->2.30 MB, 650k->2.49 MB, 700k->2.68 MB, 750k->2.87 MB, 800k->1.72 MB, 850k->1.91 MB, 900k->2.10 MB, 950k->2.30 MB, 1000k->2.49 MB, 1050k->2.68 MB. Compaction segments afterwards: [{"level":"deep_summary","messageCount":14,"originalTokens":350121,"compactedTokens":16,"restored":false}].
- **C4x** — Conversation holds about 1100k tokens; get_token_budget took 14.5 ms before the last turn.
- **C9** — Database files at the end: bench.db 3.71 MB, bench.db-shm 32.0 KB, bench.db-wal 3.98 MB.
- **C10** — An existing release binary at target/release/server is 17.09 MB (not rebuilt by this run).

## Extra observations (not pre-registered)

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| X6 | External programs the server ran on its own | record | recorded only | 1 call(s) to the ego-browser binary | INFO |

Evidence:

- **X6** — The server resolves an ego-browser binary (EGO_BROWSER_BIN, then ~/.local/bin, PATH, /opt/homebrew/bin, /usr/local/bin) and executes it with --version on the first message after each start; nothing in the request asks for a browser. The benchmark points EGO_BROWSER_BIN at a stub that records the call, prints a version and exits 0 (a success is cached for the life of the process; a failing binary is re-executed on every message). Recorded: data-C: ego-browser --version.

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

User application-data directories unchanged during the run: realAppData=true, legacyAppData=true, xdgAppData=true (does not exist).
New `noexp-*` entries in the system temp directory other than the benchmark's own: none.

