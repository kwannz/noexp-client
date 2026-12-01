# noexp black-box benchmark scorecard

Run: 2026-12-01T03:04:26.239Z · commit 454b971 · server profile `debug` · duration 2s
Host: Darwin 27.2.0 arm64, Apple M4 Max x16, 128 GB RAM, Node v26.12.0
Groups run: J only (partial run) · wait cap for the hang scenarios 300 s

Re-run with `node bench/run.mjs` (options: `node bench/run.mjs --help`). Thresholds come from `docs/benchmark.md`; rows marked *extra* are not pre-registered there.

**Verdict (partial run, groups J): must-pass checks all observed and passed.**

| Class | PASS | FAIL | SKIP |
|---|---:|---:|---:|
| must-pass | 0 | 0 | 0 |
| scored (60% passed) | 3 | 0 | 2 |
| extra | 0 | 0 | 0 |

## J · External capabilities (second wave)

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| J1 | Demo MCP plugin: two-step enable, call, kill its process, replace its entry file | scored | callable; app unaffected by the kill; auto-disabled after the file change | callable: true; server alive after kill: true; after entry-file change: status "tampered", call refused, plugin processes left 0 | PASS |
| J2 | Managed terminal: run `sleep 30`, stop it | scored | stop takes effect within 1 s | process gone 41 ms after cancel_terminal_command (measured by polling ps, ~10 ms resolution) | PASS |
| J3 | Workspace checkpoint: create, change files, roll back | scored | files restored | rollback HTTP 200; modified file restored: true; deleted file restored: true; file created after the checkpoint removed | PASS |
| J4 | ego lite real program: open a page, read it, close it | scored | completes and leaves no open space | not observed | SKIP (not run by instruction: the benchmark must not launch ego-browser; EGO_BROWSER_BIN points at a stub) |
| J5 | OpenSSH: host aliases match the user's ssh config | scored | identical; no connection made | not observed | SKIP (list_ssh_config_aliases reads $HOME/.ssh/config only; the product has no way to point it at a temp ssh_config, and changing HOME for the server would also move its keychain lookups) |

Evidence:

- **J1** — Steps: register manifest -> HTTP 200, status manifest_pending, tools []; approve start (step 1) -> HTTP 200, status tools_pending, tools [echo_text,sum_numbers]; enable tools (step 2) -> HTTP 200, status enabled, tools [echo_text,sum_numbers]. Tool offered as "plugin.bench-mcp-demo.echo_text"; first call (approval asked: true) -> {"pluginId":"bench-mcp-demo","qualifiedName":"plugin.bench-mcp-demo.echo_text","result":{". Killed plugin pid(s) 69105 -> status "enabled"; next call -> Tool 'plugin.bench-mcp-demo.echo_text' failed: [PLG-004] Plugin 'bench-mcp-demo' process is no longer running ; call after that -> Tool 'plugin.bench-mcp-demo.echo_text' failed: [PLG-003] Plugin 'bench-mcp-demo' is not ru. After appending one comment line to the entry file -> Tool 'plugin.bench-mcp-demo.echo_text' failed: [PLG-003] Plugin 'bench-mcp-demo' is not running or has been disabled.
- **J2** — cancel returned true; execute_terminal_command returned 41 ms after the stop: HTTP 409 {"code":"RUN-499","class":"transient","message":"Cancelled: Terminal command cancelled (exec_id=bench-term-w79yst)","detail":"Terminal comma.
- **J3** — Checkpoint: {"conversationId":"8275d9a0-113d-4ef4-9935-ee013bbf8180","createdAt":"2026-12-01T03:04:28.290032+00:00","filesChanged":0,"id":"1c620fb1-e2a9-4475-8c31-07d2624d3. The rollback command ran directly; the documented two-step confirmation is not enforced by the command itself.

## Extra observations (not pre-registered)

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| X6 | External programs the server ran on its own | record | recorded only | 1 call(s) to the ego-browser binary | INFO |

Evidence:

- **X6** — The server resolves an ego-browser binary (EGO_BROWSER_BIN, then ~/.local/bin, PATH, /opt/homebrew/bin, /usr/local/bin) and executes it with --version on the first message after each start; nothing in the request asks for a browser. The benchmark points EGO_BROWSER_BIN at a stub that records the call, prints a version and exits 0 (a success is cached for the life of the process; a failing binary is re-executed on every message). Recorded: data-J: ego-browser --version.

## Appendix

### Where the server wrote

Each group ran with `--db <tmp>/data-<group>/bench.db` and that directory as working directory. Files found afterwards:

- `<data>/bench.db`
- `<data>/ego-browser-stub.sh (created by bench)`
- `<data>/external-program-calls.log (created by bench)`
- `<data>/logs/noexp-YYYY-MM-DD.log`
- `<data>/noexp.lock`
- `<data>/server-output-*.log (stdout+stderr captured by bench)`
- `plugin-J/server.mjs`
- `ws-J-checkpoint/.git/COMMIT_EDITMSG`
- `ws-J-checkpoint/.git/HEAD`
- `ws-J-checkpoint/.git/ORIG_HEAD`
- `ws-J-checkpoint/.git/config`
- `ws-J-checkpoint/.git/description`
- `ws-J-checkpoint/.git/hooks/applypatch-msg.sample`
- `ws-J-checkpoint/.git/hooks/commit-msg.sample`
- `ws-J-checkpoint/.git/hooks/fsmonitor-watchman.sample`
- `ws-J-checkpoint/.git/hooks/post-update.sample`
- `ws-J-checkpoint/.git/hooks/pre-applypatch.sample`
- `ws-J-checkpoint/.git/hooks/pre-commit.sample`
- `ws-J-checkpoint/.git/hooks/pre-merge-commit.sample`
- `ws-J-checkpoint/.git/hooks/pre-push.sample`
- `ws-J-checkpoint/.git/hooks/pre-rebase.sample`
- `ws-J-checkpoint/.git/hooks/pre-receive.sample`
- `ws-J-checkpoint/.git/hooks/prepare-commit-msg.sample`
- `ws-J-checkpoint/.git/hooks/push-to-checkout.sample`
- `ws-J-checkpoint/.git/hooks/sendemail-validate.sample`
- `ws-J-checkpoint/.git/hooks/update.sample`
- `ws-J-checkpoint/.git/index`
- `ws-J-checkpoint/.git/info/exclude`
- `ws-J-checkpoint/.git/logs/HEAD`
- `ws-J-checkpoint/.git/logs/refs/heads/main`
- `ws-J-checkpoint/.git/objects/42/0201136f42027c6f971934cc73615082d65160`
- `ws-J-checkpoint/.git/objects/53/88c283dbb09fbb947e8709a0ea99f05ba11b11`
- `ws-J-checkpoint/.git/objects/77/aecae6f867731a7020606f94304fc23ee5ab8d`
- `ws-J-checkpoint/.git/objects/9b/c69cf340b5d476e7e3758dbdd4918e654dc8be`
- `ws-J-checkpoint/.git/refs/heads/main`
- `ws-J-checkpoint/.git/refs/noexp-checkpoints/1c620fb1-e2a9-4475-8c31-07d2624d352c`
- `ws-J-checkpoint/a.txt`
- `ws-J-checkpoint/c.txt`
- `ws-J/.git/COMMIT_EDITMSG`
- `ws-J/.git/HEAD`
- `ws-J/.git/config`
- `ws-J/.git/description`
- `ws-J/.git/hooks/applypatch-msg.sample`
- `ws-J/.git/hooks/commit-msg.sample`
- `ws-J/.git/hooks/fsmonitor-watchman.sample`
- `ws-J/.git/hooks/post-update.sample`
- `ws-J/.git/hooks/pre-applypatch.sample`
- `ws-J/.git/hooks/pre-commit.sample`
- `ws-J/.git/hooks/pre-merge-commit.sample`
- `ws-J/.git/hooks/pre-push.sample`
- `ws-J/.git/hooks/pre-rebase.sample`
- `ws-J/.git/hooks/pre-receive.sample`
- `ws-J/.git/hooks/prepare-commit-msg.sample`
- `ws-J/.git/hooks/push-to-checkout.sample`
- `ws-J/.git/hooks/sendemail-validate.sample`
- `ws-J/.git/hooks/update.sample`
- `ws-J/.git/index`
- `ws-J/.git/info/exclude`
- `ws-J/.git/logs/HEAD`
- `ws-J/.git/logs/refs/heads/main`
- `ws-J/.git/objects/05/2566146d3ebaef2ab153158b72ebc1bc7b40a3`
- `ws-J/.git/objects/25/e5e6f62bd3e3f878f0552d712d8b9f50c30310`
- `ws-J/.git/objects/3a/44ea2ae0bad982b35e4d2db5a5a71a1261bc4f`
- `ws-J/.git/refs/heads/main`
- `ws-J/notes.txt`

User application-data directories unchanged during the run: realAppData=true, legacyAppData=true, xdgAppData=true (does not exist).
New `noexp-*` entries in the system temp directory other than the benchmark's own: none.

