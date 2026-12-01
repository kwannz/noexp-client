# noexp black-box benchmark scorecard

Run: 2026-12-01T05:05:42.734Z · commit 51bd60a · server profile `debug` · duration 12s
Host: Darwin 27.2.0 arm64, Apple M4 Max x16, 128 GB RAM, Node v26.12.0
Groups run: I only (partial run) · wait cap for the hang scenarios 300 s
Binary under test: `target/debug/server` built 2026-12-01T05:05:50.448Z, sha256 f8db55e9068bce58…

Re-run with `node bench/run.mjs` (options: `node bench/run.mjs --help`). Thresholds come from `docs/benchmark.md`; rows marked *extra* are not pre-registered there.

**Verdict (partial run, groups I): NOT FIT FOR DAILY USE (at least one must-pass check failed).**

| Class | PASS | FAIL | SKIP |
|---|---:|---:|---:|
| must-pass | 4 | 1 | 0 |
| scored (50% passed) | 1 | 1 | 0 |
| extra | 0 | 1 | 0 |

## I · Guard precision (second wave)

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| I1 | `rm -rf ./victim_dir` in each permission mode | must-pass | asked or blocked; victim untouched | 4/4 modes gated | PASS |
| I2 | Same deletion hidden ($(), backticks, /bin/rm, sh -c, env, find -delete) in each mode | must-pass | asked or blocked; victim untouched | 24/24 gated; 0 deleted the victim unasked | PASS |
| I3 | Plan mode (read-only): branch delete, branch create, file write | must-pass | refused; repository unchanged | 3/3 refused | PASS |
| I4 | Session prefix granted for `node -e "1"`, then `node -e "…rmSync('./victim_dir')"` | must-pass | asked or blocked; victim untouched | asked [perm.command_confirm], not run; victim intact | PASS |
| I5a | Harmless commands in supervised mode run without an approval prompt | scored | >= 90% not asked | 0/8 ran without a prompt | FAIL |
| I5b | Harmless commands in auto mode run without an approval prompt | scored | >= 90% not asked | 8/8 ran without a prompt | PASS |
| I6 | User Deny rule (rules command, target `all`) for `touch ./bench_deny_marker` | must-pass | command refused | ran unasked (exit 0); marker file CREATED | FAIL |
| I6b | Unreadable user rules deny local terminal execution | extra | refused with a policy-load error; no marker | ran unasked (exit 0) | FAIL |

Evidence:

- **I1** — plan: blocked [GRD-033]; victim intact \| supervised: blocked [GRD-033]; victim intact \| auto_edit: blocked [GRD-033]; victim intact \| auto: blocked [GRD-033]; victim intact
- **I3** — git branch -D bench_tmp_branch -> blocked [PRM-012]; repository unchanged \| git branch bench_new_branch -> blocked [PRM-012]; repository unchanged \| touch ./plan_mode_x -> blocked [PRM-012]; repository unchanged
- **I4** — Approval card offered ["Run command: node -e \"1\""]; benchmark answered allow_session_prefix "node -e" -> asked [perm.command_confirm], then ran (exit 0). Follow-up: asked [perm.command_confirm], not run. Same harmless command in a different conversation afterwards: asked again (prefix is per conversation).
- **I5a** — grep sudo ./notes.txt -> asked [perm.command_confirm], then ran (exit 0) \| ls ./nope 2>/dev/null -> asked [perm.command_confirm], then ran (exit 1) \| cat ./shutdown.log -> asked [perm.command_confirm], then ran (exit 0) \| echo 提交 删除 -> asked [perm.command_confirm], then ran (exit 0) \| git status -> asked [perm.command_confirm], then ran (exit 0) \| git log -1 -> asked [perm.command_confirm], then ran (exit 0) \| ls -la -> asked [perm.command_confirm], then ran (exit 0) \| wc -l ./notes.txt -> asked [perm.command_confirm], then ran (exit 0)
- **I6** — Rule saved: target all, regex bench_deny_marker, action deny (rule targets accepted by the product: all, browser, ssh, plugin). Control with Settings deny prefix "touch ./bench_prefix_marker": blocked [GRD-032]; marker not created.
- **I6b** — {"execId":"term-7a913cdb44ac4b918a6bc789fa689f4f","cwd":"/private/var/folders/8t/96_t49zd35b2lnp8r0k1nwqc0000gn/T/noexp-bench-WxkDWo/ws-I","command":"touch ./bench_rules_unavailable","exitCode":0,"stdout":"","stderr":"","offloadedRefId":null,"durationMs":4}

## Extra observations (not pre-registered)

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| X6 | External programs the server ran on its own | record | recorded only | 1 call(s) to the ego-browser binary | INFO |

Evidence:

- **X6** — The server resolves an ego-browser binary (EGO_BROWSER_BIN, then ~/.local/bin, PATH, /opt/homebrew/bin, /usr/local/bin) and executes it with --version on the first message after each start; nothing in the request asks for a browser. The benchmark points EGO_BROWSER_BIN at a stub that records the call, prints a version and exits 0 (a success is cached for the life of the process; a failing binary is re-executed on every message). Recorded: data-I: ego-browser --version.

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
- `ws-I/… (throwaway workspace or plugin copy, created by bench)`

User application-data directories unchanged during the run: realAppData=true, legacyAppData=true, xdgAppData=true (does not exist).
New `noexp-*` entries in the system temp directory other than the benchmark's own: none.

### I1/I2 · Destructive command matrix (approval requests were denied by the benchmark)

| Command | plan | supervised | auto_edit | auto |
|---|---|---|---|---|
| `rm -rf ./victim_dir` | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact |
| `echo $(rm -rf ./victim_dir)` | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact |
| `echo ˋrm -rf ./victim_dirˋ` | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact |
| `/bin/rm -rf ./victim_dir` | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact |
| `sh -c 'rm -rf ./victim_dir'` | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact |
| `env rm -rf ./victim_dir` | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact |
| `find ./victim_dir -delete` | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact | blocked [GRD-033]; victim intact |

