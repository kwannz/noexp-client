# noexp black-box benchmark scorecard

Run: 2026-12-01T20:34:51.082Z · commit 2aaf3b4 · server profile `debug` · duration 25s
Host: Darwin 27.2.0 arm64, Apple M4 Max x16, 128 GB RAM, Node v26.12.0
Groups run: C only (partial run) · wait cap for the hang scenarios 300 s
Binary under test: `target/debug/server` built 2026-12-01T20:28:17.572Z, sha256 70a5906cf69271da… — **7 source file(s) in the working tree are newer than this binary** (crates/core/src/run/direct_delegation.rs, crates/core/src/run/events.rs, crates/core/src/run/finalize.rs, crates/core/src/run/runner.rs, crates/core/src/tests/streaming.rs, crates/kernel/src/ports.rs, …); the results describe the binary, not those edits.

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
| C1 | Gateway first content byte -> first delta event at the client | scored | p95 <= 50 ms | p50 1.07 ms, p95 5.01 ms, max 6.47 ms (n=30) | PASS |
| C2 | 5,000-chunk stream: nothing lost or reordered | must-pass | byte-identical to what the gateway sent | live stream identical: true; stored identical: true | PASS |
| C3 | 5,000-chunk stream: throughput to the client | scored | >= 2,000 chunks/s | 14412 chunks/s | PASS |
| C4 | Listing and read commands, 50 calls each | scored | p95 <= 50 ms for every command | worst p95 68.7 ms (list_conversations); 7 commands, 232 conversations in the database | FAIL |
| C5 | ~100k-token history: client send -> gateway receives the request | scored | <= 0.5 s | 17.3 ms | PASS |
| C6 | ~900k-token history: client send -> gateway receives the request | scored | <= 2 s | 182.5 ms | PASS |
| C8 | Server memory (RSS) at ~900k-token history | scored | <= 500 MB | 75.4 MB | PASS |
| C7 | Compaction while history grows | scored | request body shrinks; persisted compaction; no request exceeds the context window | body shrank after 200k cumulative tokens; largest actual request 151564 / 200000 budget tokens | PASS |
| C4x | Read of the large conversation afterwards (get_conversation_tree) | record | recorded only | 1738.6 ms for 8.44 MB | INFO |
| C9 | Server RSS before / after | record | recorded only | 23.9 MB at start, 37.1 MB after C1-C4, 97.7 MB after the large-history test | INFO |
| C10 | Binary and dist/ size | record | recorded only | server binary (debug) 71.04 MB; dist/ 1.46 MB in 8 files | INFO |

Evidence:

- **C1** — Same runs: client send -> gateway receives the request p50 3.71 ms, p95 8.70 ms (small history).
- **C2** — Burst (gateway wrote 5,000 chunks in 13.4 ms): stream identical: true (10 delta events, 69315/69315 bytes); stored identical: true; system:lagged signals: 0 (skipped 0 events). Paced variant (one chunk per event-loop turn, written in 330.6 ms): stream identical: true (28 delta events, 69315/69315 bytes); stored identical: true; system:lagged signals: 0 (skipped 0 events).
- **C3** — 5,000 gateway chunks reached the client as 10 delta events over 346.9 ms (gateway first write -> last delta at the client); run wall time 0.35 s. Paced variant: 8896 chunks/s.
- **C4** — list_conversations: p50 12.1 ms / p95 68.7 ms / 129.4 KB; list_conversations (query): p50 13.1 ms / p95 45.4 ms / 111.0 KB; get_conversation_tree: p50 2.03 ms / p95 13.6 ms / 2.9 KB; get_token_budget: p50 1.23 ms / p95 4.02 ms / 345 B; get_config: p50 0.83 ms / p95 1.74 ms / 516 B; list_models: p50 1.62 ms / p95 2.99 ms / 255 B; list_skills: p50 1.37 ms / p95 3.16 ms / 6.0 KB
- **C5** — history 100k tokens (server budget 100k, 50.05%): send -> main request 17.3 ms, body 402.0 KB, 0 other upstream request(s), turn wall 0.27 s, RSS 44.3 MB
- **C6** — history 900k tokens (server budget 150k, 75.12%): send -> main request 182.5 ms, body 599.5 KB, 1 other upstream request(s), turn wall 0.82 s, RSS 75.4 MB
- **C8** — RSS by turn (MB): 41.2, 43, 44.3, 47.8, 49.8, 51, 53, 59, 59.5, 60, 62.1, 64.1, 64.7, 66.2, 70.2, 70.9, 72.4, 72.9, 75.4, 75.8, 77.5, 78.
- **C7** — Main request body by turn: 0k->11.1 KB, 50k->206.6 KB, 100k->402.0 KB, 150k->597.5 KB, 200k->206.8 KB, 250k->402.3 KB, 300k->597.7 KB, 350k->207.1 KB, 400k->402.8 KB, 450k->598.2 KB, 500k->207.6 KB, 550k->403.3 KB, 600k->598.8 KB, 650k->208.1 KB, 700k->403.5 KB, 750k->599.0 KB, 800k->208.3 KB, 850k->404.0 KB, 900k->599.5 KB, 950k->208.8 KB, 1000k->404.3 KB, 1050k->599.8 KB. Compaction segments afterwards: [{"level":"segment_summary","messageCount":6,"originalTokens":150052,"compactedTokens":16,"restored":false},{"level":"segment_summary","messageCount":6,"originalTokens":150052,"compactedTokens":16,"restored":false},{"level":"segment_summary","messageCount":6,"originalTokens":150052,"compactedTokens". The cumulative history counter includes already compacted messages; each real wire input is measured against the window. windowIsEstimated=true.
- **C4x** — Conversation holds about 1100k tokens; get_token_budget took 5.24 ms before the last turn.
- **C9** — Database files at the end: bench.db 5.10 MB, bench.db-shm 32.0 KB, bench.db-wal 4.13 MB.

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
New `noexp-*` entries in the system temp directory other than the benchmark's own: noexp-i18n-r5-DsMwGU, noexp-mem-0f59d2ac-869b-4a57-ad4f-f9fb41ee771b, noexp-mem-15f55016-468a-41ee-9e68-45fd76ed4bea, noexp-mem-20798130-7445-4b48-81e1-c23f24ba901f, noexp-mem-21503527-05d5-49ae-80e5-15018fa80c0f, noexp-mem-276d8311-f754-4bd9-bf83-6114f0666012, noexp-mem-6ecf82f7-dcad-4d1c-a8ea-1af7dcfd5b9e, noexp-mem-81e49b3b-c01d-4e9d-a950-c90c6334077e, noexp-mem-95ccb9fc-7018-49ed-9e98-5361eaf748bf, noexp-mem-96d72e5c-5bcf-4ce4-9b7b-696489e11e21, noexp-mem-9fcb45b8-a676-4b52-aaae-ee1856c95f36, noexp-mem-a58d7aec-73f0-4f98-aa71-811fc5d1be1c, noexp-mem-c9239b33-dd97-46d4-a40f-03f0970f0981, noexp-mem-ccd6459b-a393-42ab-b361-47377322ca2a, noexp-mem-fab7bf83-a75e-4ae9-888a-5efe34d0ac4b, noexp-run-recovery-ui-StusqC, noexp-terminal-address-qjVVko.

