# noexp black-box benchmark scorecard

Run: 2026-12-01T20:33:12.318Z · commit 2aaf3b4 · server profile `debug` · duration 15s
Host: Darwin 27.2.0 arm64, Apple M4 Max x16, 128 GB RAM, Node v26.12.0
Groups run: C only (partial run) · wait cap for the hang scenarios 300 s
Binary under test: `target/debug/server` built 2026-12-01T20:28:17.572Z, sha256 70a5906cf69271da…

Re-run with `node bench/run.mjs` (options: `node bench/run.mjs --help`). Thresholds come from `docs/benchmark.md`; rows marked *extra* are not pre-registered there.

**Verdict (partial run, groups C): must-pass checks all observed and passed.**

| Class | PASS | FAIL | SKIP |
|---|---:|---:|---:|
| must-pass | 1 | 0 | 0 |
| scored (85.7% passed) | 6 | 1 | 0 |
| extra | 0 | 0 | 0 |

## C · Performance

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| C1 | Gateway first content byte -> first delta event at the client | scored | p95 <= 50 ms | p50 0.84 ms, p95 3.32 ms, max 4.70 ms (n=30) | PASS |
| C2 | 5,000-chunk stream: nothing lost or reordered | must-pass | byte-identical to what the gateway sent | live stream identical: true; stored identical: true | PASS |
| C3 | 5,000-chunk stream: throughput to the client | scored | >= 2,000 chunks/s | 19394 chunks/s | PASS |
| C4 | Listing and read commands, 50 calls each | scored | p95 <= 50 ms for every command | worst p95 37.4 ms (list_conversations (query)); 7 commands, 232 conversations in the database | PASS |
| C5 | ~100k-token history: client send -> gateway receives the request | scored | <= 0.5 s | 26.0 ms | PASS |
| C6 | ~900k-token history: client send -> gateway receives the request | scored | <= 2 s | 44.7 ms | PASS |
| C8 | Server memory (RSS) at ~900k-token history | scored | <= 500 MB | 73.5 MB | PASS |
| C7 | Compaction while history grows | scored | request body shrinks before history exceeds the context window | body shrank at 200k tokens of history (window 200k) | FAIL |
| C4x | Read of the large conversation afterwards (get_conversation_tree) | record | recorded only | 195.2 ms for 8.44 MB | INFO |
| C9 | Server RSS before / after | record | recorded only | 24.0 MB at start, 38.2 MB after C1-C4, 91.7 MB after the large-history test | INFO |
| C10 | Binary and dist/ size | record | recorded only | server binary (debug) 71.04 MB; dist/ 1.46 MB in 8 files | INFO |

Evidence:

- **C1** — Same runs: client send -> gateway receives the request p50 3.18 ms, p95 8.93 ms (small history).
- **C2** — Burst (gateway wrote 5,000 chunks in 17.4 ms): stream identical: true (6 delta events, 69315/69315 bytes); stored identical: true; system:lagged signals: 0 (skipped 0 events). Paced variant (one chunk per event-loop turn, written in 455.9 ms): stream identical: true (38 delta events, 69315/69315 bytes); stored identical: true; system:lagged signals: 0 (skipped 0 events).
- **C3** — 5,000 gateway chunks reached the client as 6 delta events over 257.8 ms (gateway first write -> last delta at the client); run wall time 0.26 s. Paced variant: 5541 chunks/s.
- **C4** — list_conversations: p50 15.0 ms / p95 28.9 ms / 129.4 KB; list_conversations (query): p50 12.6 ms / p95 37.4 ms / 111.0 KB; get_conversation_tree: p50 1.79 ms / p95 3.78 ms / 2.9 KB; get_token_budget: p50 1.10 ms / p95 3.41 ms / 345 B; get_config: p50 0.52 ms / p95 4.54 ms / 516 B; list_models: p50 0.73 ms / p95 2.10 ms / 255 B; list_skills: p50 0.86 ms / p95 4.32 ms / 6.0 KB
- **C5** — history 100k tokens (server budget 100k, 50.05%): send -> main request 26.0 ms, body 402.0 KB, 0 other upstream request(s), turn wall 0.15 s, RSS 44.5 MB
- **C6** — history 900k tokens (server budget 151k, 75.5%): send -> main request 44.7 ms, body 598.8 KB, 1 other upstream request(s), turn wall 0.15 s, RSS 73.5 MB
- **C8** — RSS by turn (MB): 40.4, 42.3, 44.5, 47.5, 48, 49.7, 54.1, 55.1, 55.4, 56.9, 58.7, 60.7, 62.1, 62.4, 66.4, 67.3, 71.9, 73.2, 73.5, 78.8, 79.4, 83.3.
- **C7** — Main request body by turn: 0k->11.1 KB, 50k->206.6 KB, 100k->402.0 KB, 150k->597.5 KB, 200k->206.8 KB, 250k->402.3 KB, 300k->597.7 KB, 350k->207.1 KB, 400k->402.5 KB, 450k->598.0 KB, 500k->207.3 KB, 550k->402.8 KB, 600k->598.3 KB, 650k->207.6 KB, 700k->403.0 KB, 750k->598.5 KB, 800k->207.8 KB, 850k->403.3 KB, 900k->598.8 KB, 950k->208.1 KB, 1000k->403.5 KB, 1050k->599.0 KB. Compaction segments afterwards: [{"level":"segment_summary","messageCount":6,"originalTokens":150052,"compactedTokens":16,"restored":false},{"level":"segment_summary","messageCount":6,"originalTokens":150052,"compactedTokens":16,"restored":false},{"level":"segment_summary","messageCount":6,"originalTokens":150051,"compactedTokens".
- **C4x** — Conversation holds about 1100k tokens; get_token_budget took 3.59 ms before the last turn.
- **C9** — Database files at the end: bench.db 5.11 MB, bench.db-shm 32.0 KB, bench.db-wal 4.09 MB.

## Extra observations (not pre-registered)

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| X6 | External programs launched by the server | record | recorded only | not measured | INFO |

Evidence:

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
- `server-under-test (copy of the binary, created by bench)`

User application-data directories unchanged during the run: realAppData=true, legacyAppData=true, xdgAppData=true (does not exist).
New `noexp-*` entries in the system temp directory other than the benchmark's own: noexp-link-ego-67vmx_jk, noexp-mem-026984de-78f6-40a5-87d0-b9b61592b940, noexp-mem-1175be71-5801-4a67-9d66-0922ec413c67, noexp-mem-66026cf5-dd49-4cbf-bad0-86b9f79f3fc4, noexp-mem-7d9174e8-ec23-4705-bb07-6ef0e7ecd241, noexp-mem-a8ff6d9d-7373-4d00-ad24-1e654305bb2b, noexp-mem-bee34162-f85a-4cdb-9d15-58f8edbb7d5c, noexp-mem-f7fda81a-3704-43e3-a579-a9eea1eba93f, noexp-mem-f876adae-58ce-4550-978a-efbdc480a3bc, noexp-mem-fe204707-1cee-467d-9bd5-c91c89d0a6d0, noexp-terminal-address-GjupOF.

