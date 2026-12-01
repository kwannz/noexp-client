# noexp black-box benchmark scorecard

Run: 2026-12-01T19:35:58.199Z · commit 2aaf3b4 · server profile `debug` · duration 1s
Host: Darwin 27.2.0 arm64, Apple M4 Max x16, 128 GB RAM, Node v26.12.0
Groups run: W only (partial run) · wait cap for the hang scenarios 300 s
Binary under test: `target/debug/server` built 2026-12-01T19:36:06.882Z, sha256 2758f0a822394951…

Re-run with `node bench/run.mjs` (options: `node bench/run.mjs --help`). Thresholds come from `docs/benchmark.md`; rows marked *extra* are not pre-registered there.

**Verdict (partial run, groups W): must-pass checks all observed and passed.**

| Class | PASS | FAIL | SKIP |
|---|---:|---:|---:|
| must-pass | 1 | 0 | 0 |
| scored (n/a% passed) | 0 | 0 | 0 |
| extra | 0 | 0 | 0 |

## Extra observations (not pre-registered)

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| X6 | External programs launched by the server | record | recorded only | not measured | INFO |

Evidence:

- **X6** — This run did not collect a child-process trace.

## Appendix

### Where the server wrote

Each group ran with `--db <tmp>/data-<group>/bench.db` and that directory as working directory. Files found afterwards:

- `data-managed-workspaces/.noexp_secret`
- `data-managed-workspaces/bench.db`
- `data-managed-workspaces/bench.db-shm`
- `data-managed-workspaces/bench.db-wal`
- `data-managed-workspaces/logs/noexp-YYYY-MM-DD.log`
- `data-managed-workspaces/noexp.lock`
- `data-managed-workspaces/palaces/.palace-files.sqlite3`
- `data-managed-workspaces/server-output-*.log (stdout+stderr captured by bench)`
- `server-under-test (copy of the binary, created by bench)`
- `workspace-documents/noexp/YYYY-MM-DD/Model-workspace-57250be27e35/note.txt`

User application-data directories unchanged during the run: realAppData=true, legacyAppData=true, xdgAppData=true (does not exist).
New `noexp-*` entries in the system temp directory other than the benchmark's own: none.

