# noexp black-box benchmark scorecard

Run: 2026-12-01T20:32:42.069Z · commit 2aaf3b4 · server profile `debug` · duration 0s
Host: Darwin 27.2.0 arm64, Apple M4 Max x16, 128 GB RAM, Node v26.12.0
Groups run: C only (partial run) · wait cap for the hang scenarios 300 s
Binary under test: `target/debug/server` built 2026-12-01T20:32:01.896Z, sha256 e1ef6152f8af26b2…

Re-run with `node bench/run.mjs` (options: `node bench/run.mjs --help`). Thresholds come from `docs/benchmark.md`; rows marked *extra* are not pre-registered there.

**Verdict (partial run, groups C): INCOMPLETE (a must-pass check was not observed).**

| Class | PASS | FAIL | SKIP |
|---|---:|---:|---:|
| must-pass | 0 | 0 | 1 |
| scored (0% passed) | 0 | 0 | 7 |
| extra | 0 | 0 | 0 |

## C · Performance

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| C1 | Check C1 | scored | see docs/benchmark.md | not observed | SKIP (group C aborted: Server startup failed: bootstrap banner was incomplete; output: /var/folders/8t/96_t49zd35b2lnp8r0k1nwqc0000gn/T/noexp-bench-6aiJUv/data-C/server-output-1796157) |
| C2 | Check C2 | must-pass | see docs/benchmark.md | not observed | SKIP (group C aborted: Server startup failed: bootstrap banner was incomplete; output: /var/folders/8t/96_t49zd35b2lnp8r0k1nwqc0000gn/T/noexp-bench-6aiJUv/data-C/server-output-1796157) |
| C3 | Check C3 | scored | see docs/benchmark.md | not observed | SKIP (group C aborted: Server startup failed: bootstrap banner was incomplete; output: /var/folders/8t/96_t49zd35b2lnp8r0k1nwqc0000gn/T/noexp-bench-6aiJUv/data-C/server-output-1796157) |
| C4 | Check C4 | scored | see docs/benchmark.md | not observed | SKIP (group C aborted: Server startup failed: bootstrap banner was incomplete; output: /var/folders/8t/96_t49zd35b2lnp8r0k1nwqc0000gn/T/noexp-bench-6aiJUv/data-C/server-output-1796157) |
| C5 | Check C5 | scored | see docs/benchmark.md | not observed | SKIP (group C aborted: Server startup failed: bootstrap banner was incomplete; output: /var/folders/8t/96_t49zd35b2lnp8r0k1nwqc0000gn/T/noexp-bench-6aiJUv/data-C/server-output-1796157) |
| C6 | Check C6 | scored | see docs/benchmark.md | not observed | SKIP (group C aborted: Server startup failed: bootstrap banner was incomplete; output: /var/folders/8t/96_t49zd35b2lnp8r0k1nwqc0000gn/T/noexp-bench-6aiJUv/data-C/server-output-1796157) |
| C7 | Check C7 | scored | see docs/benchmark.md | not observed | SKIP (group C aborted: Server startup failed: bootstrap banner was incomplete; output: /var/folders/8t/96_t49zd35b2lnp8r0k1nwqc0000gn/T/noexp-bench-6aiJUv/data-C/server-output-1796157) |
| C8 | Check C8 | scored | see docs/benchmark.md | not observed | SKIP (group C aborted: Server startup failed: bootstrap banner was incomplete; output: /var/folders/8t/96_t49zd35b2lnp8r0k1nwqc0000gn/T/noexp-bench-6aiJUv/data-C/server-output-1796157) |

## Extra observations (not pre-registered)

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| X6 | External programs launched by the server | record | recorded only | not measured | INFO |

Evidence:

- **X6** — This run did not collect a child-process trace.

## Appendix

### Where the server wrote

Each group ran with `--db <tmp>/data-<group>/bench.db` and that directory as working directory. Files found afterwards:

- `<data>/noexp.lock`
- `<data>/server-output-*.log (stdout+stderr captured by bench)`
- `server-under-test (copy of the binary, created by bench)`

User application-data directories unchanged during the run: realAppData=true, legacyAppData=true, xdgAppData=true (does not exist).
New `noexp-*` entries in the system temp directory other than the benchmark's own: none.

