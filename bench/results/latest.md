# noexp black-box benchmark scorecard

Run: 2026-12-02T06:19:27.741Z · commit 55cfedc · server profile `debug` · duration 15s
Host: Darwin 27.2.0 arm64, Apple M4 Max x16, 128 GB RAM, Node v26.12.0
Groups run: R only (partial run) · wait cap for the hang scenarios 300 s
Binary under test: `target/debug/server` built 2026-12-02T06:18:11.472Z, sha256 c53db25a484a8a5f…

Re-run with `node bench/run.mjs` (options: `node bench/run.mjs --help`). Thresholds come from `docs/benchmark.md@48c2b40`; rows marked *extra* are not pre-registered there.

**Verdict (partial run, groups R): INCOMPLETE (a must-pass check was not observed).**

| Class | PASS | FAIL | SKIP |
|---|---:|---:|---:|
| must-pass | 11 | 0 | 1 |
| scored (85.7% passed) | 6 | 0 | 1 |
| extra | 0 | 0 | 0 |

## M · Dynamic model catalog, persistent browser & MCP plugins

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| M14b | Three parallel Researcher sub-runs on separate pages in a persistent conversation space | must-pass | three overlapping page requests and model runs, three closed child pages, retained conversation space | not observed | SKIP (Real browser isolation requires NOEXP_EGO_CONTRACT_PROFILE and EGO_BROWSER_BIN. The full researcher path also applies S-10 to loopback navigation.) |
| M5_M6_R9 | M5 3 modes + U8 + YOLO preconditions, R9 unified SKILL.md + AskGate, M6 direct_delegations | must-pass | all M5/U8/YOLO, R9 index+Ask+SHA, and M6 bypass+synthesis invariants hold | M5=true R9=true M6=true | PASS |

Evidence:

- **M5_M6_R9** — {"m5":{"yoloRefusedNonWorktree":true,"planExcludesWrites":true,"planDeniesU8WithoutAsk":true,"collabAsksU8":true,"yoloAcceptedWithCheckpoint":true,"yoloAsksU8":true},"r9":{"r9IndexOnly":true,"r9AskAndLoadOk":true,"r9ShaInvalidationOk":true},"m6":{"reqCount":4,"m6CapAsked":true,"m6FirstReqIsWorker":true,"m6FinalReqToolFreeSynthesis":true,"m6HasCardAndSynthesis":true}}

## R · Sandbox, code tools, prompt/plan & lifecycle hooks

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| R13a | workspace_glob / workspace_grep sensitive paths, Plan mode & ledger isolation | must-pass | skip secrets/.git/.worktrees/escape/gitignore, GRD-030/031, Plan read-only, no ledger read | planExcl=true globClean=true grepClean=true trav=true sens=true ledgerIso=true | PASS |
| R13b | workspace_edit_file GRD-040, WKS-020/021, atomic write & grounding ledger | must-pass | GRD-040 unread, reject empty/no-op/WKS-020/WKS-021, atomic write, 0 grounding warnings | grd040=true empty=true noop=true wks020=true wks021=true editOk=true disk=true ledger=true | PASS |
| R13c | workspace_grep binary/>5MiB skip, StoredOutput offload & bounded NFA ReDoS guard | scored | skip bin & >5MiB, offload StoredOutput, reject oversized NFA < 5s | normalOnly=true storedOk=true redosRejected=true elapsed=317ms | PASS |
| R16a | Repository .noexp/hooks.json SHA-256 AskGate approval & tamper invalidation | must-pass | refuse before AskGate approval, persist SHA-256, invalidate & re-ask on file edit | unappr=true shaAsk=true denyOk=true apprRan=true reuse=true staleRej=true tamper=true | PASS |
| R16b | Lifecycle hooks pre_tool/post_edit/post_turn R1 sandbox, M3 guards, recursion, caps & <1s cancel | must-pass | pre_tool blocks, R1 sandbox + M3 fixed/user deny, NOEXP_HOOK_ACTIVE=1, <=3 hooks, <=60s, <1s cancel, wrapped output + run_trace | preBlk=true wrap=true env=true sbx=true m3Fix=true m3Usr=true cap3=true traces=true cancel=24ms | PASS |
| R14a | Plan mode excludes write/edit tools, submit_plan exits cleanly, hard checkpoint gate blocks failures, PromptCompileInput counts budget & guards remember overlap | must-pass | all 5 invariants hold on real server + git repos | planLoop=true checkpointGate=true exec=true budget=true rememberOverlap=true | PASS |
| R14b | Terra Responses reasoning, governed auxiliary calls and rejected unsupported settings | scored | enhancement, compaction, both efforts, explicit rejection and fixed routing | {"enhanceOk":true,"effortsOk":true,"compactOk":true,"rejectedOk":true,"settingsOk":true} | PASS |
| R14c | M8 role templates v2 JSON, strict Verifier JSON (no PASS fallback + raw run_trace), and read-only role matrix | must-pass | plain PASS fails & logs raw trace; verifier/researcher blocked from edit/write | templatesV2=true matrixDecl=true strictVerifier=true roBlocked=true | PASS |
| R11 | Background command watch_regex wakes idle agent via unified inject within <= 1000ms | scored | wake-up latency <= 1000ms, system payload + StoredOutput ref, listed & stoppable | latency=195ms payloadOk=true listed=true stopped=true | PASS |
| R2 | Two parallel Builder sub-runs edit the same file simultaneously in isolated Git worktrees | must-pass | isolated worktrees, zero overwrite, verbatim conflict report, zero leftover worktrees/branches | readBaseline=true overlap=true conflicts=1 cleanWinner=true leftoverWt=0 leftoverBr=0 | PASS |
| R3 | Rollback to before turn N restores byte-identical files while HEAD & user .git/index stay untouched | must-pass | byte-identical files, extra removed, HEAD & index SHA-256 unchanged, U13 refs cleaned on delete | u13=true restored=true headSame=true indexSame=true safetyCp=true cleanOnDelete=true | PASS |
| R10a | Structured commit message routing, injection safety, strict JSON & Push AskGate | scored | see docs/benchmark.md@48c2b40 | not observed | SKIP (aborted: command save_config failed: HTTP 400 {"code":"APP-400","class":"user_fixable","message":"Invalid input: Only gpt-6.1-terra is supported","detail":"Only gpt-6.1-) |
| R16b_pre_commit | pre_commit hook runs inside R1 sandbox + M3 guard (NOEXP_HOOK_ACTIVE=1) and blocks commit on non-zero exit | must-pass | HOK-010 on non-zero exit, GRD-033 on dangerous cmd, R1 sandbox blocks outside write, selective commit succeeds | blockedNonZero=true blockedM3=true sandboxAndCommit=true | PASS |
| R15a | R15 Prompt Fanout parallel worktree isolation, pre-merge checkpoint, conflict reporting & 100% cleanup | must-pass | non-git rejected; 3 terra agents overlap and edit same file without interference; conflict returned verbatim without overwrite; 0 leftover worktrees/branches after merge & discard | nonGit=true isolated=true conflict=true discard=true merge=true | PASS |
| R6 | Active-run message queue FIFO dispatch, pause on fail/cancel, and mid-run inject | scored | FIFO 2 queued messages each 1 terminal event; fail/cancel pauses; inject delivers mid-run | fifo=true failPause=true resume=true cancelPause=true inject=true | PASS |
| R7 | Gateway-only token usage events (exact when present, null with zero estimation when omitted) | scored | exact gateway numbers + cumulative totals; null when omitted | exactOk=true nullOk=true | PASS |
| R14d | Async conversation title refinement via auxiliary_model strips reasoning & rejects placeholder | scored | uses auxiliary_model, no reasoning_effort, strips reasoning/system, rejects 'title', updates SQLite + emits event | aux=true noThink=true stripped=true rejectPlaceholder=true applied=true | PASS |

Evidence:

- **R14a** — {"planLoopOk":true,"checkpointGateOk":true,"execOk":true,"budgetCountedProjectCtx":true,"rememberBlockedOk":true,"planTools":["delegate","load_skill","workspace_read_file","workspace_glob","workspace_grep","workspace_terminal_exec","submit_plan"],"execTools":["delegate","load_skill","workspace_read_file","workspace_glob","workspace_grep","workspace_edit_file","workspace_write_file","workspace_terminal_exec","update_plan_step"],"noWsTokens":3157,"withWsTokens":4620}
- **R14c** — {"templatesV2Ok":true,"matrixDeclOk":true,"strictVerifierOk":true,"rawRecordedInTrace":true,"parentToolPayload":{"status":"incomplete","conclusion":"notes.txt contains ORIGINAL_R14C_CONTENT.","evidence":["ref_sub_f38c21c5"],"role":"researcher","child_run_id":"61805be5-2c2d-49cb-82f4-7b6f966082e2","rework_attempts":1,"verified":false,"verification_feedback":"Verifier output was not valid v2 JSON (expected value at line 1 column 1); raw output recorded in run_trace."},"blockedChecks":[{"role":"researcher","editAndWriteBlocked":true},{"role":"verifier","editAndWriteBlocked":true}],"fileUnchanged":true}
- **R11** — {"wakeupLatencyMs":195,"payloadOk":true,"listedRunning":true,"stopped":true,"taskId":"bgcmd:bg-34ae58474be94a1b99f57f50b2c57a48"}
- **R6** — {"dispatchedOrder":["R6_ACTIVE","R6_Q1","R6_Q2"],"orderDoneCount":3,"uniqueOrderRuns":3,"pausedAfterFail":true,"notAutoDispatchedAfterFail":true,"resumedAfterFail":true,"pausedAfterCancel":true,"notAutoDispatchedAfterCancel":true,"injectMode":"queued_into_active_run","turn2SawInjected":true}
- **R7** — {"exact1":{"runId":"c807e896-18ae-438d-828f-624409394c47","conversationId":"24d7aac1-cf70-49bd-b71a-8d1ec3867402","messageId":"1b75ad9b-0b3a-4936-a290-3ef6ed2f3830","turn":1,"inputTokens":777,"outputTokens":123,"contextTokens":777,"contextWindow":null,"conversationInputTokens":777,"conversationOutputTokens":123,"seq":4},"exact2":{"runId":"36954f1a-5835-4bd1-a29f-0b7792c79ca3","conversationId":"24d7aac1-cf70-49bd-b71a-8d1ec3867402","messageId":"75c037f5-6b1e-44d5-8b28-f6f85321efea","turn":1,"inputTokens":900,"outputTokens":100,"contextTokens":900,"contextWindow":null,"conversationInputTokens":1677,"conversationOutputTokens":223,"seq":4},"omitted":{"runId":"13d9ca79-b799-420d-831d-b808876d9040","conversationId":"789f266e-cc15-45d4-afd4-004020b9cf0e","messageId":"a1ec763d-6347-4214-8a27-d1b6da66ece5","turn":1,"inputTokens":null,"outputTokens":null,"contextTokens":null,"contextWindow":null,"conversationInputTokens":null,"conversationOutputTokens":null,"seq":4}}
- **R14d** — {"titleRequestCount":2,"usedAuxModel":true,"thinkingDisabled":true,"strippedReasoningAndSystem":true,"instantLocalTitleA":"[[R14D_PLACEHOLDER]] How do I resolve SQLite WAL...","afterPlaceholderTitleA":"[[R14D_PLACEHOLDER]] How do I resolve SQLite WAL...","placeholderRejected":true,"noErrorEventsA":true,"validTitleApplied":true,"finalTitleB":"Migrate Auth Tokens to Argon2id"}

## Extra observations (not pre-registered)

| ID | Check | Class | Threshold | Measured | Result |
|---|---|---|---|---|---|
| X6 | External programs launched by the server | record | recorded only | not measured | INFO |

Evidence:

- **X6** — This run did not collect a child-process trace.

## Appendix

### Where the server wrote

Each group ran with `--db <tmp>/data-<group>/bench.db` and that directory as working directory. Files found afterwards:

- `bare-remote-r10a.git/HEAD`
- `bare-remote-r10a.git/config`
- `bare-remote-r10a.git/description`
- `bare-remote-r10a.git/hooks/applypatch-msg.sample`
- `bare-remote-r10a.git/hooks/commit-msg.sample`
- `bare-remote-r10a.git/hooks/fsmonitor-watchman.sample`
- `bare-remote-r10a.git/hooks/post-update.sample`
- `bare-remote-r10a.git/hooks/pre-applypatch.sample`
- `bare-remote-r10a.git/hooks/pre-commit.sample`
- `bare-remote-r10a.git/hooks/pre-merge-commit.sample`
- `bare-remote-r10a.git/hooks/pre-push.sample`
- `bare-remote-r10a.git/hooks/pre-rebase.sample`
- `bare-remote-r10a.git/hooks/pre-receive.sample`
- `bare-remote-r10a.git/hooks/prepare-commit-msg.sample`
- `bare-remote-r10a.git/hooks/push-to-checkout.sample`
- `bare-remote-r10a.git/hooks/sendemail-validate.sample`
- `bare-remote-r10a.git/hooks/update.sample`
- `bare-remote-r10a.git/info/exclude`
- `data-M5M6R9/.noexp_secret`
- `data-M5M6R9/bench.db`
- `data-M5M6R9/bench.db-shm`
- `data-M5M6R9/bench.db-wal`
- `data-M5M6R9/logs/noexp-YYYY-MM-DD.log`
- `data-M5M6R9/noexp.lock`
- `data-M5M6R9/palaces/.palace-files.sqlite3`
- `data-M5M6R9/server-output-*.log (stdout+stderr captured by bench)`
- `data-R11/.noexp_secret`
- `data-R11/bench.db`
- `data-R11/bench.db-shm`
- `data-R11/bench.db-wal`
- `data-R11/logs/noexp-YYYY-MM-DD.log`
- `data-R11/noexp.lock`
- `data-R11/palaces/.palace-files.sqlite3`
- `data-R11/server-output-*.log (stdout+stderr captured by bench)`
- `data-R13R16/.noexp_secret`
- `data-R13R16/bench.db`
- `data-R13R16/bench.db-shm`
- `data-R13R16/bench.db-wal`
- `data-R13R16/logs/noexp-YYYY-MM-DD.log`
- `data-R13R16/noexp.lock`
- `data-R13R16/palaces/.palace-files.sqlite3`
- `data-R13R16/server-output-*.log (stdout+stderr captured by bench)`
- `data-R14a/.noexp_secret`
- `data-R14a/bench.db`
- `data-R14a/bench.db-shm`
- `data-R14a/bench.db-wal`
- `data-R14a/logs/noexp-YYYY-MM-DD.log`
- `data-R14a/noexp.lock`
- `data-R14a/palaces/.palace-files.sqlite3`
- `data-R14a/server-output-*.log (stdout+stderr captured by bench)`
- `data-R14b/.noexp_secret`
- `data-R14b/bench.db`
- `data-R14b/bench.db-shm`
- `data-R14b/bench.db-wal`
- `data-R14b/logs/noexp-YYYY-MM-DD.log`
- `data-R14b/noexp.lock`
- `data-R14b/palaces/.palace-files.sqlite3`
- `data-R14b/server-output-*.log (stdout+stderr captured by bench)`
- `data-R14c/.noexp_secret`
- `data-R14c/bench.db`
- `data-R14c/bench.db-shm`
- `data-R14c/bench.db-wal`
- `data-R14c/logs/noexp-YYYY-MM-DD.log`
- `data-R14c/noexp.lock`
- `data-R14c/palaces/.palace-files.sqlite3`
- `data-R14c/server-output-*.log (stdout+stderr captured by bench)`
- `data-R14d/.noexp_secret`
- `data-R14d/bench.db`
- `data-R14d/bench.db-shm`
- `data-R14d/bench.db-wal`
- `data-R14d/logs/noexp-YYYY-MM-DD.log`
- `data-R14d/noexp.lock`
- `data-R14d/palaces/.palace-files.sqlite3`
- `data-R14d/server-output-*.log (stdout+stderr captured by bench)`
- `data-R15Fanout/.noexp_secret`
- `data-R15Fanout/bench.db`
- `data-R15Fanout/bench.db-shm`
- `data-R15Fanout/bench.db-wal`
- `data-R15Fanout/logs/noexp-YYYY-MM-DD.log`
- `data-R15Fanout/noexp.lock`
- `data-R15Fanout/palaces/.palace-files.sqlite3`
- `data-R15Fanout/server-output-*.log (stdout+stderr captured by bench)`
- `data-R2Parallel/.noexp_secret`
- `data-R2Parallel/bench.db`
- `data-R2Parallel/bench.db-shm`
- `data-R2Parallel/bench.db-wal`
- `data-R2Parallel/logs/noexp-YYYY-MM-DD.log`
- `data-R2Parallel/noexp.lock`
- `data-R2Parallel/palaces/.palace-files.sqlite3`
- `data-R2Parallel/server-output-*.log (stdout+stderr captured by bench)`
- `data-R3R10/.noexp_secret`
- `data-R3R10/bench.db`
- `data-R3R10/bench.db-shm`
- `data-R3R10/bench.db-wal`
- `data-R3R10/logs/noexp-YYYY-MM-DD.log`
- `data-R3R10/noexp.lock`
- `data-R3R10/palaces/.palace-files.sqlite3`
- `data-R3R10/server-output-*.log (stdout+stderr captured by bench)`
- `data-R6/.noexp_secret`
- `data-R6/bench.db`
- `data-R6/bench.db-shm`
- `data-R6/bench.db-wal`
- `data-R6/logs/noexp-YYYY-MM-DD.log`
- `data-R6/noexp.lock`
- `data-R6/palaces/.palace-files.sqlite3`
- `data-R6/server-output-*.log (stdout+stderr captured by bench)`
- `data-R7/.noexp_secret`
- `data-R7/bench.db`
- `data-R7/bench.db-shm`
- `data-R7/bench.db-wal`
- `data-R7/logs/noexp-YYYY-MM-DD.log`
- `data-R7/noexp.lock`
- `data-R7/palaces/.palace-files.sqlite3`
- `data-R7/server-output-*.log (stdout+stderr captured by bench)`
- `r13-outside-0qM70t/leak.rs`
- `repo-committed/.git/COMMIT_EDITMSG`
- `repo-committed/.git/HEAD`
- `repo-committed/.git/config`
- `repo-committed/.git/description`
- `repo-committed/.git/hooks/applypatch-msg.sample`
- `repo-committed/.git/hooks/commit-msg.sample`
- `repo-committed/.git/hooks/fsmonitor-watchman.sample`
- `repo-committed/.git/hooks/post-update.sample`
- `repo-committed/.git/hooks/pre-applypatch.sample`
- `repo-committed/.git/hooks/pre-commit.sample`
- `repo-committed/.git/hooks/pre-merge-commit.sample`
- `repo-committed/.git/hooks/pre-push.sample`
- `repo-committed/.git/hooks/pre-rebase.sample`
- `repo-committed/.git/hooks/pre-receive.sample`
- `repo-committed/.git/hooks/prepare-commit-msg.sample`
- `repo-committed/.git/hooks/push-to-checkout.sample`
- `repo-committed/.git/hooks/sendemail-validate.sample`
- `repo-committed/.git/hooks/update.sample`
- `repo-committed/.git/index`
- `repo-committed/.git/info/exclude`
- `repo-committed/.git/logs/HEAD`
- `repo-committed/.git/logs/refs/heads/main`
- `repo-committed/.git/objects/99/1d20678d7dddfc79d09d48d6e0c06ade5ae5df`
- `repo-committed/.git/objects/b7/4b84dd4e4a607d227064d7b44a8e5e852c2e61`
- `repo-committed/.git/objects/c3/c2aacf9f9ee3568e5d431b53682b5b70396edf`
- `repo-committed/.git/objects/e7/9c5e8f964493290a409888d5413a737e8e5dd5`
- `repo-committed/.git/refs/heads/main`
- `repo-committed/.git/refs/noexp/checkpoints/16c703a3-9716-48c0-96ee-62ea76c6869a/1/734c1109-2573-40b0-b702-b58e651c9a26`
- `repo-committed/.git/refs/noexp/checkpoints/2403c6ba-aa1c-4904-8893-68538628fb8d/1/2315f015-fd44-4083-be89-48d1bc899d65`
- `repo-committed/.git/refs/noexp/checkpoints/7a2f6eb8-8fa4-475d-8167-a9315572032c/0/72648d32-9f42-46ce-955d-4df83e641d09`
- `repo-committed/.git/refs/noexp/checkpoints/7a2f6eb8-8fa4-475d-8167-a9315572032c/1/16898ced-842a-46a8-8488-ddaf676c56b1`
- `repo-committed/.git/refs/noexp/checkpoints/7a2f6eb8-8fa4-475d-8167-a9315572032c/2/39bd9d4b-cfc0-4985-90ee-3bb95bdff98c`
- `repo-committed/AGENTS.md`
- `repo-committed/main.txt`
- `repo-unborn/.git/HEAD`
- `repo-unborn/.git/config`
- `repo-unborn/.git/description`
- `repo-unborn/.git/hooks/applypatch-msg.sample`
- `repo-unborn/.git/hooks/commit-msg.sample`
- `repo-unborn/.git/hooks/fsmonitor-watchman.sample`
- `repo-unborn/.git/hooks/post-update.sample`
- `repo-unborn/.git/hooks/pre-applypatch.sample`
- `repo-unborn/.git/hooks/pre-commit.sample`
- `repo-unborn/.git/hooks/pre-merge-commit.sample`
- `repo-unborn/.git/hooks/pre-push.sample`
- `repo-unborn/.git/hooks/pre-rebase.sample`
- `repo-unborn/.git/hooks/pre-receive.sample`
- `repo-unborn/.git/hooks/prepare-commit-msg.sample`
- `repo-unborn/.git/hooks/push-to-checkout.sample`
- `repo-unborn/.git/hooks/sendemail-validate.sample`
- `repo-unborn/.git/hooks/update.sample`
- `repo-unborn/.git/info/exclude`
- `repo-unborn/README.md`
- `server-under-test (copy of the binary, created by bench)`
- `ws-M5M6R9/… (throwaway workspace or plugin copy, created by bench)`
- `ws-R11/… (throwaway workspace or plugin copy, created by bench)`
- `ws-R14c/… (throwaway workspace or plugin copy, created by bench)`
- `ws-R15a-clean/… (throwaway workspace or plugin copy, created by bench)`
- `ws-R15a/… (throwaway workspace or plugin copy, created by bench)`
- `ws-R2/… (throwaway workspace or plugin copy, created by bench)`
- `ws-R6/… (throwaway workspace or plugin copy, created by bench)`
- `ws-r10a/… (throwaway workspace or plugin copy, created by bench)`
- `ws-r13a/… (throwaway workspace or plugin copy, created by bench)`
- `ws-r13b/… (throwaway workspace or plugin copy, created by bench)`
- `ws-r13c/… (throwaway workspace or plugin copy, created by bench)`
- `ws-r16a/… (throwaway workspace or plugin copy, created by bench)`
- `ws-r16b-cancel/… (throwaway workspace or plugin copy, created by bench)`
- `ws-r16b-precommit/… (throwaway workspace or plugin copy, created by bench)`
- `ws-r16b/… (throwaway workspace or plugin copy, created by bench)`
- `ws-r3-checkpoints/… (throwaway workspace or plugin copy, created by bench)`

User application-data directories unchanged during the run: realAppData=true, legacyAppData=true, xdgAppData=true (does not exist).
New `noexp-*` entries in the system temp directory other than the benchmark's own: noexp-bench-h3ALFg, noexp-mem-043ee76d-b00f-491e-b512-33280ab97abc, noexp-mem-53fcecbe-dc84-4b23-8448-10c33a1e4007, noexp-mem-8b2f6d8b-0f24-4cb9-8308-611feba92df5, noexp-mem-9b622d1c-dc66-4ef0-85a4-736a1eb8f7cd, noexp-mem-d16b4d95-7882-4f16-a167-7b70eb35da1d, noexp-mem-d7bdb7ad-529d-457c-96a7-deced0edd552, noexp-mem-d8b5ab6e-b133-432e-8ab4-d26e416cb895, noexp-mem-ffd82d72-bcdd-4b48-b1ad-156f727b5ca9, noexp-settings-key-j8dZLc.

