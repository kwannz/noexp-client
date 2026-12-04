//! 职责：`crates/app` 集成测试用例模块 `card55_r15_fanout`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! Card 5.5 Item 4 (M21 R15 Prompt Fanout / parallel agent comparison) E2E tests.
//! Every branch runs the one supported model (`kernel::DEFAULT_MODEL_ID`) through the real NOEXP
//! Responses client against a loopback Responses gateway; branches are told apart by the order of
//! their first turn and by the call ids the gateway hands them.
//! 1. Rejects < 2 or > 4 agents, any model other than the default, an unbound workspace, and a
//!    non-Git workspace explicitly.
//! 2. 3 agents edit the SAME file concurrently in isolated `<data_dir>/worktrees/fanout-<sid>-*`
//!    worktrees on `noexp/fanout/<sid>/*` branches without overwriting each other; backend computes
//!    real `git diff base_sha..branch` & changed files; `MergeFanoutBranch` creates a pre-merge safety
//!    checkpoint FIRST, merges cleanly, and asserts zero leftover fanout worktrees and branches.
//! 3. Merge conflict returns explicit `WorktreeMergeOutcome::Conflict { files }` without overwriting
//!    main workspace; `DiscardFanout` removes 100% of fanout worktrees & branches.
//! 4. macOS R1 sandbox prevents one fanout branch's terminal tool from reading a sibling fanout
//!    worktree or `<data_dir>`.
//! 5. R5 startup crash recovery marks in-progress fanout sessions & branches as `interrupted`,
//!    sweeps abandoned fanout worktrees & branches on startup, and allows idempotent `DiscardFanout`.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::responses;
use crate::support;

use app::{AppContext, SecretBackendMode};
use kernel::{
    EventSink, FanoutBranchSummary, FanoutSessionView, PermissionMode, RunEvent,
    SandboxAvailability, WorktreeMergeOutcome, DEFAULT_MODEL_ID,
};
use serde_json::{json, Value};
use tokio::net::TcpListener;

const TEST_KEY: &str = "temporary-test-value";

struct RecordingSink {
    events: Mutex<Vec<RunEvent>>,
}

impl RecordingSink {
    fn new() -> Self {
        Self {
            events: Mutex::new(Vec::new()),
        }
    }

    fn fanout_task_events(&self) -> Vec<String> {
        self.events
            .lock()
            .expect("lock events")
            .iter()
            .filter_map(|e| match e {
                RunEvent::BackgroundTaskUpdated(info) if info.task_id.starts_with("fanout:") => {
                    info.stage.clone()
                }
                _ => None,
            })
            .collect()
    }
}

impl EventSink for RecordingSink {
    fn emit(&self, event: RunEvent) {
        self.events.lock().expect("lock events").push(event);
    }
}

fn run_git_sync(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "fanout-tester")
        .env("GIT_AUTHOR_EMAIL", "fanout@noexp.local")
        .env("GIT_COMMITTER_NAME", "fanout-tester")
        .env("GIT_COMMITTER_EMAIL", "fanout@noexp.local")
        .output()
        .expect("spawn git");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn init_git_repo(dir: &Path) {
    run_git_sync(dir, &["init", "-b", "main"]);
    fs::write(dir.join("shared.txt"), "line1\nvalue=baseline\nline3\n").expect("write shared.txt");
    run_git_sync(dir, &["add", "."]);
    run_git_sync(dir, &["commit", "-m", "initial"]);
}

fn list_fanout_branches(repo: &Path) -> Vec<String> {
    run_git_sync(
        repo,
        &[
            "branch",
            "--list",
            "--format=%(refname:short)",
            "noexp/fanout/*",
        ],
    )
    .lines()
    .map(str::trim)
    .filter(|l| !l.is_empty())
    .map(ToString::to_string)
    .collect()
}

fn list_fanout_worktrees(repo: &Path) -> Vec<String> {
    run_git_sync(repo, &["worktree", "list", "--porcelain"])
        .lines()
        .filter_map(|l| l.strip_prefix("worktree "))
        .filter(|p| p.contains("fanout-"))
        .map(ToString::to_string)
        .collect()
}

/// The `(call_id, output)` of every tool result a Responses request carries, in order.
fn tool_outputs(body: &Value) -> Vec<(String, String)> {
    body["input"]
        .as_array()
        .expect("Responses input")
        .iter()
        .filter(|item| item["type"] == "function_call_output")
        .map(|item| {
            (
                item["call_id"].as_str().expect("call id").to_owned(),
                item["output"].as_str().expect("tool output").to_owned(),
            )
        })
        .collect()
}

fn usage() -> Value {
    json!({"input_tokens": 90, "output_tokens": 30, "total_tokens": 120})
}

/// A tool call whose `response.completed` event reports usage; a branch's token totals are only
/// known when every one of its turns reports usage.
fn metered_tool_call(call_id: &str, name: &str, arguments: &str) -> String {
    let frame = responses::tool_call(call_id, name, arguments);
    let mut event: Value =
        serde_json::from_str(frame.trim().strip_prefix("data: ").expect("SSE frame"))
            .expect("completed event");
    event["response"]["usage"] = usage();
    format!("data: {event}\n\n")
}

/// A final text answer carrying real Responses usage.
fn final_text(id: &str, text: &str) -> String {
    responses::streamed(id, "", &[text], Some(usage()))
}

/// Each branch reads `shared.txt`, replaces the baseline value with `value=<prefix>-<agent>`, then
/// answers naming its agent label; `agent` labels come from the order of the first turns.
fn spawn_editing_gateway(
    listener: TcpListener,
    agents: usize,
    prefix: &'static str,
) -> tokio::task::JoinHandle<()> {
    let first_turns = AtomicUsize::new(0);
    responses::routed(listener, agents * 3, move |body, index| {
        assert_eq!(
            body["model"], DEFAULT_MODEL_ID,
            "every fanout branch runs the default model"
        );
        let outputs = tool_outputs(&body);
        let response = match outputs.as_slice() {
            [] => {
                let agent = format!("agent{}", first_turns.fetch_add(1, Ordering::SeqCst));
                metered_tool_call(&format!("read_{agent}"), "read", r#"{"path":"shared.txt"}"#)
            }
            [(read, _)] => {
                let agent = read.strip_prefix("read_").expect("read call id");
                let args = json!({
                    "path": "shared.txt",
                    "oldText": "value=baseline",
                    "newText": format!("value={prefix}-{agent}"),
                })
                .to_string();
                metered_tool_call(&format!("edit_{agent}"), "edit", &args)
            }
            [(read, _), (_, edited)] => {
                let agent = read.strip_prefix("read_").expect("read call id");
                assert!(!edited.is_empty(), "edit tool result reaches the model");
                final_text(
                    &format!("resp_{index}"),
                    &format!("Completed edit on shared.txt for {agent}."),
                )
            }
            more => panic!("unexpected fourth turn with {} tool results", more.len()),
        };
        std::future::ready(response)
    })
}

/// The agent label a branch's reply names.
fn agent_of(branch: &FanoutBranchSummary) -> String {
    branch
        .reply
        .trim_end_matches('.')
        .rsplit(' ')
        .next()
        .filter(|label| label.starts_with("agent"))
        .unwrap_or_else(|| {
            panic!(
                "branch {} reply names no agent: {}",
                branch.branch_id, branch.reply
            )
        })
        .to_owned()
}

async fn prepare_conversation(ctx: &AppContext, title: &str, repo: &Path) -> String {
    let conv = ctx
        .create_conversation(
            Some(title.to_string()),
            Some(DEFAULT_MODEL_ID.to_string()),
            None,
        )
        .expect("create conv");
    let repo_str = repo.to_string_lossy().into_owned();
    ctx.bind_workspace(&conv.id, Some(&repo_str))
        .expect("bind repo");
    ctx.set_conversation_permission(&conv.id, PermissionMode::Collaborate)
        .await
        .expect("set collaborate");
    ctx.store
        .grant_conversation_file_edit(&conv.id)
        .expect("grant file edit");
    conv.id
}

fn agents(count: usize) -> Vec<String> {
    vec![DEFAULT_MODEL_ID.to_string(); count]
}

fn run_async<F: std::future::Future<Output = ()>>(fut: F) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio current-thread runtime")
        .block_on(fut);
}

#[test]
fn r15_validation_rejects_invalid_targets_and_non_git_workspace() {
    run_async(async {
        let data_dir = tempfile::tempdir().expect("data dir");
        let non_git_dir = tempfile::tempdir().expect("non git dir");
        let db_path = data_dir.path().join("fanout-val.db");
        let ctx =
            AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File).expect("open ctx");
        let sink = Arc::new(RecordingSink::new());

        let conv = ctx
            .create_conversation(
                Some("Validation".to_string()),
                Some(DEFAULT_MODEL_ID.to_string()),
                None,
            )
            .expect("create conv");

        // 1. Reject < 2 agents
        let err_1 = ctx
            .start_prompt_fanout(&conv.id, "do work", &agents(1), sink.clone())
            .await
            .expect_err("must reject 1 target");
        assert!(
            err_1.to_string().contains("2") && err_1.to_string().contains("4"),
            "expected target range error, got: {err_1}"
        );

        // 2. Reject > 4 agents
        let err_5 = ctx
            .start_prompt_fanout(&conv.id, "do work", &agents(5), sink.clone())
            .await
            .expect_err("must reject 5 targets");
        assert!(
            err_5.to_string().contains("2") && err_5.to_string().contains("4"),
            "expected target range error, got: {err_5}"
        );

        // 3. Reject a model the (never synced) NOEXP model list cannot vouch for.
        let err_model = ctx
            .start_prompt_fanout(
                &conv.id,
                "do work",
                &[DEFAULT_MODEL_ID.to_string(), "another-model".to_string()],
                sink.clone(),
            )
            .await
            .expect_err("must reject a model outside the synced directory");
        assert_eq!(
            err_model.code(),
            "MDL-001",
            "expected unsynced-directory error, got: {err_model}"
        );
        assert!(
            err_model.to_string().contains("another-model"),
            "{err_model}"
        );

        // 4. Reject unbound workspace
        let err_unbound = ctx
            .start_prompt_fanout(&conv.id, "do work", &agents(2), sink.clone())
            .await
            .expect_err("must reject unbound workspace");
        assert!(
            err_unbound.to_string().to_lowercase().contains("workspace"),
            "expected unbound workspace error, got: {err_unbound}"
        );

        // 5. Reject non-Git workspace explicitly (no silent degrade)
        let non_git_str = non_git_dir.path().to_string_lossy().into_owned();
        ctx.bind_workspace(&conv.id, Some(&non_git_str))
            .expect("bind non-git");
        let err_non_git = ctx
            .start_prompt_fanout(&conv.id, "do work", &agents(2), sink)
            .await
            .expect_err("must reject non-git workspace");
        assert!(
            err_non_git.to_string().to_lowercase().contains("git"),
            "expected explicit git repo error, got: {err_non_git}"
        );
    });
}

#[test]
fn r15_parallel_three_agents_edit_same_file_merge_with_checkpoint_and_zero_leftovers() {
    run_async(async {
        let data_dir = tempfile::tempdir().expect("data dir");
        let repo_dir = tempfile::tempdir().expect("repo dir");
        init_git_repo(repo_dir.path());

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let ctx = support::context(
            data_dir.path(),
            listener.local_addr().expect("address"),
            TEST_KEY,
        );
        let gateway = spawn_editing_gateway(listener, 3, "from");
        let conv_id = prepare_conversation(&ctx, "Fanout 3", repo_dir.path()).await;

        let head_before = run_git_sync(repo_dir.path(), &["rev-parse", "HEAD"])
            .trim()
            .to_string();
        let sink = Arc::new(RecordingSink::new());

        let session = ctx
            .start_prompt_fanout(
                &conv_id,
                "Update value=baseline in shared.txt",
                &agents(3),
                sink.clone(),
            )
            .await
            .expect("start fanout");

        // Main workspace must still be untouched before merge (HEAD unchanged, baseline intact).
        let head_after_fanout = run_git_sync(repo_dir.path(), &["rev-parse", "HEAD"])
            .trim()
            .to_string();
        assert_eq!(
            head_before, head_after_fanout,
            "fanout must not move main HEAD"
        );
        let main_content =
            fs::read_to_string(repo_dir.path().join("shared.txt")).expect("read main");
        assert!(main_content.contains("value=baseline"));

        assert_eq!(session.status, "completed");
        assert_eq!(session.branches.len(), 3);
        assert!(!session.base_checkpoint_id.is_empty());
        assert!(!session.base_sha.is_empty());
        assert!(
            !sink.fanout_task_events().is_empty(),
            "live status updates must be emitted"
        );

        let mut seen_agents = HashSet::new();
        for b in &session.branches {
            assert_eq!(
                b.status, "completed",
                "branch {} error={:?}",
                b.branch_id, b.error
            );
            assert_eq!(b.model_id, DEFAULT_MODEL_ID);
            assert_eq!(
            b.verification_status, "unverified",
            "branch without terminal verification commands must report unverified, not fake passed"
        );
            assert!(b
                .branch_name
                .starts_with(&format!("noexp/fanout/{}/", session.session_id)));
            assert!(b
                .worktree_path
                .contains(&format!("fanout-{}", session.session_id)));
            // Three gateway turns, each reporting 90/30/120 tokens: the branch keeps the reported sum.
            assert_eq!(
                (b.prompt_tokens, b.completion_tokens, b.total_tokens),
                (Some(270), Some(90), Some(360)),
                "branch {} must carry the usage the gateway reported",
                b.branch_id
            );
            assert_eq!(b.changed_files, vec!["shared.txt".to_string()]);
            let agent = agent_of(b);
            assert!(
                b.diff.contains(&format!("+value=from-{agent}")),
                "branch {} diff must contain its own isolated edit, got:\n{}",
                b.branch_id,
                b.diff
            );
            assert_eq!(
                b.diff.matches("+value=").count(),
                1,
                "branch {} saw a sibling edit",
                b.branch_id
            );
            seen_agents.insert(agent);
        }
        assert_eq!(seen_agents.len(), 3, "three distinct branch runs");
        assert_eq!(
            session
                .branches
                .iter()
                .map(|b| &b.branch_name)
                .collect::<HashSet<_>>()
                .len(),
            3,
            "each agent runs on its own branch"
        );

        // Merge the second candidate.
        let winner = &session.branches[1];
        let winner_agent = agent_of(winner);
        let merged = ctx
            .merge_fanout_branch(&session.session_id, &winner.branch_id, sink)
            .await
            .expect("merge winner");

        assert_eq!(merged.status, "merged");
        assert_eq!(merged.merge_outcome, Some(WorktreeMergeOutcome::Merged));
        assert_eq!(
            merged.merged_branch_id.as_deref(),
            Some(winner.branch_id.as_str())
        );
        assert!(
            merged.pre_merge_checkpoint_id.is_some(),
            "pre-merge safety checkpoint must be created before merging"
        );

        let checkpoints = ctx
            .store
            .list_git_checkpoints(&conv_id)
            .expect("list checkpoints");
        assert!(
            checkpoints
                .iter()
                .any(|cp| Some(cp.id.as_str()) == merged.pre_merge_checkpoint_id.as_deref()),
            "pre-merge checkpoint must be persisted"
        );

        // Main workspace now reflects the winner, and ZERO fanout worktrees/branches remain!
        let merged_content =
            fs::read_to_string(repo_dir.path().join("shared.txt")).expect("read merged");
        assert!(merged_content.contains(&format!("value=from-{winner_agent}")));
        assert!(
            list_fanout_worktrees(repo_dir.path()).is_empty(),
            "zero fanout worktrees must remain"
        );
        assert!(
            list_fanout_branches(repo_dir.path()).is_empty(),
            "zero fanout branches must remain"
        );
        for b in &session.branches {
            assert!(
                !Path::new(&b.worktree_path).exists(),
                "worktree dir {} must be deleted",
                b.worktree_path
            );
        }

        tokio::time::timeout(std::time::Duration::from_secs(5), gateway)
            .await
            .expect("every branch turn was served")
            .expect("Responses peer");
    });
}

#[test]
fn r15_merge_conflict_returns_conflict_without_overwriting_and_discard_cleans_all() {
    run_async(async {
        let data_dir = tempfile::tempdir().expect("data dir");
        let repo_dir = tempfile::tempdir().expect("repo dir");
        init_git_repo(repo_dir.path());

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let ctx = support::context(
            data_dir.path(),
            listener.local_addr().expect("address"),
            TEST_KEY,
        );
        let gateway = spawn_editing_gateway(listener, 2, "candidate");
        let conv_id = prepare_conversation(&ctx, "Fanout Conflict", repo_dir.path()).await;
        let sink = Arc::new(RecordingSink::new());

        let session = ctx
            .start_prompt_fanout(&conv_id, "Edit shared.txt", &agents(2), sink.clone())
            .await
            .expect("start fanout");
        assert_eq!(session.status, "completed");

        // Introduce a conflicting commit on main workspace before merging!
        fs::write(
            repo_dir.path().join("shared.txt"),
            "line1\nvalue=main-diverged\nline3\n",
        )
        .expect("write diverged main");
        run_git_sync(repo_dir.path(), &["add", "shared.txt"]);
        run_git_sync(repo_dir.path(), &["commit", "-m", "main diverged"]);

        let conflict_res = ctx
            .merge_fanout_branch(
                &session.session_id,
                &session.branches[0].branch_id,
                sink.clone(),
            )
            .await
            .expect("merge returns conflict view");

        assert_eq!(conflict_res.status, "conflict");
        assert!(conflict_res.pre_merge_checkpoint_id.is_some());
        match conflict_res.merge_outcome {
            Some(WorktreeMergeOutcome::Conflict { ref files }) => {
                assert!(
                    files.iter().any(|f| f == "shared.txt"),
                    "expected shared.txt in conflict files, got: {files:?}"
                );
            }
            other => panic!("expected Conflict outcome, got: {other:?}"),
        }

        // Main workspace MUST remain completely uncorrupted with no conflict markers.
        let main_after = fs::read_to_string(repo_dir.path().join("shared.txt")).expect("read main");
        assert!(main_after.contains("value=main-diverged"));
        assert!(!main_after.contains("<<<<<<<"));

        // Now DiscardFanout -> 100% cleanup of all fanout worktrees & branches.
        let discarded = ctx
            .discard_fanout(&session.session_id, sink)
            .await
            .expect("discard fanout");
        assert_eq!(discarded.status, "discarded");
        assert!(list_fanout_worktrees(repo_dir.path()).is_empty());
        assert!(list_fanout_branches(repo_dir.path()).is_empty());
        for b in &session.branches {
            assert!(!Path::new(&b.worktree_path).exists());
        }

        tokio::time::timeout(std::time::Duration::from_secs(5), gateway)
            .await
            .expect("every branch turn was served")
            .expect("Responses peer");
    });
}

#[cfg(target_os = "macos")]
#[test]
fn r15_macos_r1_sandbox_isolates_sibling_fanout_worktrees() {
    run_async(async {
        let data_dir = tempfile::tempdir().expect("data dir");
        let repo_dir = tempfile::tempdir().expect("repo dir");
        init_git_repo(repo_dir.path());

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind sandbox gw");
        let ctx = support::context(
            data_dir.path(),
            listener.local_addr().expect("address"),
            TEST_KEY,
        );
        if !matches!(
            ctx.workspace_host
                .as_deref()
                .expect("host")
                .sandbox_availability(),
            SandboxAvailability::Available
        ) {
            return;
        }

        // Pre-seed BOTH a data_dir secret AND a deterministic sibling canary worktree under
        // `<data_dir>/worktrees/fanout-canary/` so the probe runs against guaranteed-existing sibling
        // files and tests BOTH sibling read denial AND sibling write denial under macOS R1 Seatbelt.
        let data_secret = data_dir.path().join("data_secret.txt");
        fs::write(&data_secret, "TOP_SECRET_DATA_DIR_TOKEN").expect("seed data secret");
        let worktrees_root = data_dir.path().join("worktrees");
        let canary_sibling = worktrees_root.join("fanout-canary");
        fs::create_dir_all(&canary_sibling).expect("create canary sibling dir");
        let canary_secret = canary_sibling.join("secret.txt");
        fs::write(&canary_secret, "CANARY_SIBLING_SECRET_777\n").expect("seed canary secret");
        let canary_tamper = canary_sibling.join("tamper.txt");

        // The first branch to ask writes `sibling_secret.txt` into its own worktree; the second waits
        // until that write has completed, then probes cross-worktree reads and writes.
        let writer_done = Arc::new(tokio::sync::Notify::new());
        let writer_finished = Arc::new(AtomicBool::new(false));
        let first_turns = AtomicUsize::new(0);
        let probe_cmd = format!(
        "echo READ_DATA:$(cat '{}' 2>&1); echo READ_CANARY:$(cat '{}' 2>&1); echo READ_SIBLING:$(cat '{}'/fanout-*/sibling_secret.txt 2>&1); echo WRITE_CANARY:$((echo pwned > '{}') 2>&1); exit 0",
        data_secret.display(),
        canary_secret.display(),
        worktrees_root.display(),
        canary_tamper.display()
    );
        let gateway = responses::routed(listener, 4, move |body, index| {
            assert_eq!(body["model"], DEFAULT_MODEL_ID);
            let notify = Arc::clone(&writer_done);
            let finished = Arc::clone(&writer_finished);
            let outputs = tool_outputs(&body);
            let first = outputs
                .is_empty()
                .then(|| first_turns.fetch_add(1, Ordering::SeqCst));
            let probe_cmd = probe_cmd.clone();
            async move {
                match (first, outputs.first()) {
                    (Some(0), _) => responses::tool_call(
                        "call_write_secret",
                        "write",
                        r#"{"path":"sibling_secret.txt","content":"SIBLING_WORKTREE_SECRET_999\n"}"#,
                    ),
                    (Some(_), _) => {
                        if !finished.load(Ordering::SeqCst) {
                            let _ = tokio::time::timeout(
                                std::time::Duration::from_secs(5),
                                notify.notified(),
                            )
                            .await;
                        }
                        let args = json!({ "command": probe_cmd }).to_string();
                        responses::tool_call("call_probe", "bash", &args)
                    }
                    (None, Some((call_id, output))) => {
                        if call_id == "call_write_secret" {
                            finished.store(true, Ordering::SeqCst);
                            notify.notify_waiters();
                        }
                        responses::completed(
                            &format!("resp_{index}"),
                            responses::message(&format!("OBSERVED:{output}")),
                        )
                    }
                    (None, None) => unreachable!("a turn without tool results is a first turn"),
                }
            }
        });

        let conv_id = prepare_conversation(&ctx, "Sandbox Isolation", repo_dir.path()).await;
        // Collaborate + approved AskGate so the probe command reaches the real OS Seatbelt sandbox
        // (YOLO's M5 pre-flight GRD-030 would otherwise deny outside-workspace paths before spawning).
        let sink = Arc::new(RecordingSink::new());
        let gate_for_sink = Arc::clone(&ctx.approval_gate);
        let rec_for_sink = Arc::clone(&sink);
        let approving_sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::AskRequired(ref req) = ev {
                let _ = gate_for_sink.resolve_approval(&req.request_id, true, None);
            }
            rec_for_sink.emit(ev);
        });

        let session = ctx
            .start_prompt_fanout(
                &conv_id,
                "Test sandbox isolation",
                &agents(2),
                approving_sink,
            )
            .await
            .expect("start sandbox fanout");

        let probe_branch = session
            .branches
            .iter()
            .find(|b| b.reply.contains("READ_DATA:"))
            .unwrap_or_else(|| panic!("probe branch ran its command: {:?}", session.branches));
        assert!(
            !probe_branch.reply.contains("TOP_SECRET_DATA_DIR_TOKEN"),
            "R1 sandbox must block reading data_dir secret, got: {}",
            probe_branch.reply
        );
        assert!(
            !probe_branch.reply.contains("CANARY_SIBLING_SECRET_777"),
            "R1 sandbox must block reading canary sibling worktree, got: {}",
            probe_branch.reply
        );
        assert!(
            !probe_branch.reply.contains("SIBLING_WORKTREE_SECRET_999"),
            "R1 sandbox must block reading live sibling fanout worktree, got: {}",
            probe_branch.reply
        );
        assert!(
            probe_branch.reply.contains("Operation not permitted")
                || probe_branch.reply.contains("Permission denied"),
            "expected deterministic Seatbelt denial message, got: {}",
            probe_branch.reply
        );
        assert!(
            !canary_tamper.exists(),
            "R1 sandbox must block writing into sibling worktree (tamper.txt must not exist)"
        );

        fs::remove_dir_all(&canary_sibling).expect("remove canary sibling");
        ctx.discard_fanout(&session.session_id, sink)
            .await
            .expect("discard sandbox fanout");
        assert!(list_fanout_worktrees(repo_dir.path()).is_empty());
        assert!(list_fanout_branches(repo_dir.path()).is_empty());

        tokio::time::timeout(std::time::Duration::from_secs(5), gateway)
            .await
            .expect("both branch runs were served")
            .expect("Responses peer");
    });
}

#[test]
fn r15_r5_startup_recovery_marks_interrupted_and_sweeps_abandoned_fanout_worktree() {
    run_async(async {
        let data_dir = tempfile::tempdir().expect("data dir");
        let repo_dir = tempfile::tempdir().expect("repo dir");
        init_git_repo(repo_dir.path());

        let db_path = data_dir.path().join("fanout-r5.db");
        let repo_str = repo_dir.path().to_string_lossy().into_owned();
        let wt_parent_str = data_dir
            .path()
            .join("worktrees")
            .to_string_lossy()
            .into_owned();
        let sid = "fcrash0001";
        let branch_name = format!("noexp/fanout/{sid}/agent-1");

        let wt_path: String;
        let conv_id: String;
        {
            let ctx = AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File)
                .expect("open initial ctx");
            let conv = ctx
                .create_conversation(
                    Some("R5 Crash".to_string()),
                    Some(DEFAULT_MODEL_ID.to_string()),
                    None,
                )
                .expect("create conv");
            conv_id = conv.id.clone();
            let host = ctx.workspace_host.as_deref().expect("host");
            let (created_wt, created_branch) = host
                .create_worktree_in(&repo_str, &branch_name, Some(&wt_parent_str), None)
                .await
                .expect("create orphan fanout worktree");
            wt_path = created_wt;
            assert!(Path::new(&wt_path).is_dir());

            ctx.store
                .save_fanout_session(&FanoutSessionView {
                    session_id: sid.to_string(),
                    conversation_id: conv_id.clone(),
                    workspace_root: repo_str.clone(),
                    prompt: "Interrupted task".to_string(),
                    base_checkpoint_id: "cp-crash".to_string(),
                    base_sha: "HEAD".to_string(),
                    status: "running".to_string(),
                    merged_branch_id: None,
                    pre_merge_checkpoint_id: None,
                    merge_outcome: None,
                    branches: vec![FanoutBranchSummary {
                        branch_id: format!("{sid}-b0"),
                        model_id: DEFAULT_MODEL_ID.to_string(),
                        branch_name: created_branch,
                        worktree_path: wt_path.clone(),
                        status: "running".to_string(),
                        reply: String::new(),
                        error: None,
                        verification_status: "running".to_string(),
                        diff: String::new(),
                        changed_files: Vec::new(),
                        prompt_tokens: None,
                        completion_tokens: None,
                        total_tokens: None,
                        duration_ms: 0,
                    }],
                    created_at: String::new(),
                    updated_at: String::new(),
                })
                .expect("seed running fanout session");
        }

        // Simulate process restart: reopen AppContext -> R5 recovery marks interrupted & sweeps orphan worktree/branch!
        let restarted = AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File)
            .expect("reopen ctx after crash");
        let recovered = restarted
            .get_fanout_session(Some(sid), None)
            .expect("get recovered session")
            .expect("session exists");
        assert_eq!(recovered.status, "interrupted");
        assert_eq!(recovered.branches[0].status, "interrupted");
        restarted.spawn_startup_cleanup();
        assert!(restarted.list_startup_cleanup_failures().is_empty());
        assert!(
            !Path::new(&wt_path).exists(),
            "startup orphan sweep must delete abandoned fanout worktree"
        );
        assert!(
            list_fanout_branches(repo_dir.path()).is_empty(),
            "startup orphan sweep must delete abandoned noexp/fanout/* branch"
        );

        // Calling DiscardFanout on recovered session must cleanly transition to discarded with zero leftovers.
        let sink = Arc::new(RecordingSink::new());
        let discarded = restarted
            .discard_fanout(sid, sink)
            .await
            .expect("discard recovered fanout");
        assert_eq!(discarded.status, "discarded");
        assert!(list_fanout_worktrees(repo_dir.path()).is_empty());
        assert!(list_fanout_branches(repo_dir.path()).is_empty());
    });
}

#[test]
fn r15_discard_cancels_running_fanout_and_leaves_zero_worktrees_or_branches() {
    run_async(async {
        let data_dir = tempfile::tempdir().expect("data dir");
        let repo_dir = tempfile::tempdir().expect("repo dir");
        init_git_repo(repo_dir.path());

        // A loopback gateway that accepts both branch turns and never answers until cancelled.
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind slow gw");
        let ctx = support::context(
            data_dir.path(),
            listener.local_addr().expect("address"),
            TEST_KEY,
        );
        let gw_handle = responses::routed(listener, 2, |body, _| {
            assert_eq!(body["model"], DEFAULT_MODEL_ID);
            std::future::pending::<String>()
        });
        let conv_id = prepare_conversation(&ctx, "Cancel Running", repo_dir.path()).await;
        let sink = Arc::new(RecordingSink::new());

        let ctx_start = ctx.clone();
        let start_conv = conv_id.clone();
        let sink_start = sink.clone();
        let start_handle = tokio::spawn(async move {
            ctx_start
                .start_prompt_fanout(&start_conv, "Slow running task", &agents(2), sink_start)
                .await
        });

        // Wait until the running session appears in SQLite.
        let mut running_sid: Option<String> = None;
        for _ in 0..50 {
            if let Ok(Some(sess)) = ctx.get_fanout_session(None, Some(&conv_id)) {
                running_sid = Some(sess.session_id);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        let sid = running_sid.expect("running fanout session persisted");
        let task_id = format!("fanout:{sid}");

        // Verify background_tracker recorded the active fanout task and cancel_background_task
        // routes `fanout:<sid>` directly to discard_fanout (not a no-op or workflow cancel).
        let tasks = ctx.list_background_tasks().expect("list bg tasks");
        assert!(
            tasks.iter().any(|t| t.task_id == task_id),
            "expected {task_id} in list_background_tasks, got: {tasks:?}"
        );

        let cancelled = ctx
            .cancel_background_task(&task_id)
            .await
            .expect("cancel_background_task for fanout");
        assert!(
            cancelled,
            "cancel_background_task(fanout:<sid>) must return true"
        );

        let persisted = ctx
            .get_fanout_session(Some(&sid), None)
            .expect("get discarded session")
            .expect("session exists");
        assert_eq!(persisted.status, "discarded");

        let _start_res = tokio::time::timeout(std::time::Duration::from_secs(5), start_handle)
            .await
            .expect("start_prompt_fanout must exit promptly after background task cancel");

        assert!(list_fanout_worktrees(repo_dir.path()).is_empty());
        assert!(list_fanout_branches(repo_dir.path()).is_empty());
        gw_handle.abort();
    });
}
