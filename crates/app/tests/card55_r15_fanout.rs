//! Card 5.5 Item 4 (M21 R15 Prompt Fanout / Multi-Model Parallel Comparison) E2E tests:
//! 1. Rejects < 2 or > 4 target models, unbound workspace, and non-Git workspace explicitly.
//! 2. 3 target models edit the SAME file concurrently in isolated `<data_dir>/worktrees/fanout-<sid>-*`
//!    worktrees on `noexp/fanout/<sid>/*` branches without overwriting each other; backend computes
//!    real `git diff base_sha..branch` & changed files; `MergeFanoutBranch` creates a pre-merge safety
//!    checkpoint FIRST, merges cleanly, and asserts zero leftover fanout worktrees and branches.
//! 3. Merge conflict returns explicit `WorktreeMergeOutcome::Conflict { files }` without overwriting
//!    main workspace; `DiscardFanout` removes 100% of fanout worktrees & branches.
//! 4. macOS R1 sandbox prevents one fanout branch's terminal tool from reading a sibling fanout
//!    worktree or `<data_dir>`.
//! 5. R5 startup crash recovery marks in-progress fanout sessions & branches as `interrupted`,
//!    sweeps abandoned fanout worktrees & branches on startup, and allows idempotent `DiscardFanout`.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

use app::{AppContext, SecretBackendMode};
use kernel::{
    EventSink, FanoutBranchSummary, FanoutSessionView, GlobalConfig, PermissionMode, RunEvent,
    SandboxAvailability, WorktreeMergeOutcome,
};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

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

fn build_sse_tool_call(call_id: &str, name: &str, args_json: &str) -> String {
    let delta_chunk = serde_json::json!({
        "id": "cmpl-fanout",
        "object": "chat.completion.chunk",
        "choices": [{
            "index": 0,
            "delta": {
                "role": "assistant",
                "tool_calls": [{
                    "index": 0,
                    "id": call_id,
                    "type": "function",
                    "function": {
                        "name": name,
                        "arguments": args_json
                    }
                }]
            },
            "finish_reason": null
        }]
    });
    let stop_chunk = serde_json::json!({
        "id": "cmpl-fanout",
        "object": "chat.completion.chunk",
        "choices": [{
            "index": 0,
            "delta": {},
            "finish_reason": "tool_calls"
        }],
        "usage": {
            "prompt_tokens": 80,
            "completion_tokens": 25,
            "total_tokens": 105
        }
    });
    format!("data: {delta_chunk}\n\ndata: {stop_chunk}\n\ndata: [DONE]\n\n")
}

fn build_sse_text(text: &str) -> String {
    let chunk = serde_json::json!({
        "id": "cmpl-fanout-text",
        "object": "chat.completion.chunk",
        "choices": [{
            "index": 0,
            "delta": { "role": "assistant", "content": text },
            "finish_reason": null
        }]
    });
    let done_chunk = serde_json::json!({
        "id": "cmpl-fanout-text",
        "object": "chat.completion.chunk",
        "choices": [{
            "index": 0,
            "delta": {},
            "finish_reason": "stop"
        }],
        "usage": {
            "prompt_tokens": 90,
            "completion_tokens": 30,
            "total_tokens": 120
        }
    });
    format!("data: {chunk}\n\ndata: {done_chunk}\n\ndata: [DONE]\n\n")
}

async fn read_http_request_body(stream: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let mut content_len: Option<usize> = None;
    let mut header_end: Option<usize> = None;
    loop {
        let n = stream.read(&mut tmp).await.expect("read req");
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if header_end.is_none() {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let headers_str = String::from_utf8_lossy(&buf[..pos]);
                for line in headers_str.lines() {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            content_len = v.trim().parse::<usize>().ok();
                        }
                    }
                }
            }
        }
        if let (Some(h_end), Some(c_len)) = (header_end, content_len) {
            if buf.len() >= h_end + c_len {
                break;
            }
        }
    }
    let body_bytes = match header_end {
        Some(h_end) => &buf[h_end..],
        None => &buf[..],
    };
    String::from_utf8_lossy(body_bytes).into_owned()
}

/// Starts a real loopback OpenAI-compatible SSE gateway that dispatches tool calls by `model`.
async fn spawn_fanout_gateway<F>(handler: F) -> (String, tokio::task::JoinHandle<()>)
where
    F: Fn(&str, usize, &Value) -> String + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    let handler = Arc::new(handler);

    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let h = Arc::clone(&handler);
            tokio::spawn(async move {
                let body_str = read_http_request_body(&mut stream).await;
                let parsed: Value = serde_json::from_str(&body_str).unwrap_or(Value::Null);
                let model = parsed
                    .get("model")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                let tool_count = parsed
                    .get("messages")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter(|m| m.get("role").and_then(Value::as_str) == Some("tool"))
                            .count()
                    })
                    .unwrap_or(0);
                let sse_body = (h)(model, tool_count, &parsed);
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    sse_body.len(),
                    sse_body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });

    (format!("http://127.0.0.1:{}/v1", addr.port()), handle)
}

fn configure_loopback_gateway(ctx: &AppContext, gateway_url: &str) {
    let mut cfg: GlobalConfig = ctx.store.get_config().expect("get config");
    cfg.gateway_base_url = gateway_url.to_string();
    cfg.api_key = "loopback-test-key".to_string();
    ctx.store.save_config(&cfg).expect("save config");
}

fn run_async<F: std::future::Future<Output = ()>>(fut: F) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio current-thread runtime")
        .block_on(fut);
}

#[test]
fn r15_validation_rejects_invalid_target_counts_and_non_git_workspace() {
    run_async(async {
    let data_dir = tempfile::tempdir().expect("data dir");
    let non_git_dir = tempfile::tempdir().expect("non git dir");
    let db_path = data_dir.path().join("fanout-val.db");
    let ctx = AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File)
        .expect("open ctx");
    let sink = Arc::new(RecordingSink::new());

    let conv = ctx
        .create_conversation(Some("Validation".to_string()), Some("model-a".to_string()), None)
        .expect("create conv");

    // 1. Reject < 2 targets
    let err_1 = ctx
        .start_prompt_fanout(&conv.id, "do work", &["model-a".to_string()], sink.clone())
        .await
        .expect_err("must reject 1 target");
    assert!(
        err_1.to_string().contains("2") && err_1.to_string().contains("4"),
        "expected target range error, got: {err_1}"
    );

    // 2. Reject > 4 targets
    let five: Vec<String> = (1..=5).map(|i| format!("model-{i}")).collect();
    let err_5 = ctx
        .start_prompt_fanout(&conv.id, "do work", &five, sink.clone())
        .await
        .expect_err("must reject 5 targets");
    assert!(
        err_5.to_string().contains("2") && err_5.to_string().contains("4"),
        "expected target range error, got: {err_5}"
    );

    // 3. Reject unbound workspace
    let err_unbound = ctx
        .start_prompt_fanout(
            &conv.id,
            "do work",
            &["model-a".to_string(), "model-b".to_string()],
            sink.clone(),
        )
        .await
        .expect_err("must reject unbound workspace");
    assert!(
        err_unbound.to_string().to_lowercase().contains("workspace"),
        "expected unbound workspace error, got: {err_unbound}"
    );

    // 4. Reject non-Git workspace explicitly (no silent degrade)
    let non_git_str = non_git_dir.path().to_string_lossy().into_owned();
    ctx.bind_workspace(&conv.id, Some(&non_git_str))
        .expect("bind non-git");
    let err_non_git = ctx
        .start_prompt_fanout(
            &conv.id,
            "do work",
            &["model-a".to_string(), "model-b".to_string()],
            sink,
        )
        .await
        .expect_err("must reject non-git workspace");
    assert!(
        err_non_git.to_string().to_lowercase().contains("git"),
        "expected explicit git repo error, got: {err_non_git}"
    );
    });
}

#[test]
fn r15_parallel_three_models_edit_same_file_merge_with_checkpoint_and_zero_leftovers() {
    run_async(async {
    let data_dir = tempfile::tempdir().expect("data dir");
    let repo_dir = tempfile::tempdir().expect("repo dir");
    init_git_repo(repo_dir.path());

    let (gw_url, gw_handle) = spawn_fanout_gateway(|model, tool_count, _body| {
        if tool_count == 0 {
            return build_sse_tool_call(
                &format!("call_read_{model}"),
                "workspace_read_file",
                r#"{"path":"shared.txt"}"#,
            );
        }
        if tool_count == 1 {
            let replacement = format!("value=from-{model}");
            let args = serde_json::json!({
                "path": "shared.txt",
                "old_string": "value=baseline",
                "new_string": replacement
            })
            .to_string();
            return build_sse_tool_call(&format!("call_edit_{model}"), "workspace_edit_file", &args);
        }
        build_sse_text(&format!("Completed edit on shared.txt for {model}."))
    })
    .await;

    let db_path = data_dir.path().join("fanout-merge.db");
    let ctx = AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File)
        .expect("open ctx");
    configure_loopback_gateway(&ctx, &gw_url);

    let conv = ctx
        .create_conversation(Some("Fanout 3".to_string()), Some("model-alpha".to_string()), None)
        .expect("create conv");
    let repo_str = repo_dir.path().to_string_lossy().into_owned();
    ctx.bind_workspace(&conv.id, Some(&repo_str))
        .expect("bind repo");
    ctx.set_conversation_permission(&conv.id, PermissionMode::Collaborate)
        .await
        .expect("set collaborate");
    ctx.store
        .grant_conversation_file_edit(&conv.id)
        .expect("grant file edit");

    let head_before = run_git_sync(repo_dir.path(), &["rev-parse", "HEAD"]).trim().to_string();
    let sink = Arc::new(RecordingSink::new());

    let session = ctx
        .start_prompt_fanout(
            &conv.id,
            "Update value=baseline in shared.txt",
            &[
                "model-alpha".to_string(),
                "model-beta".to_string(),
                "model-gamma".to_string(),
            ],
            sink.clone(),
        )
        .await
        .expect("start fanout");

    // Main workspace must still be untouched before merge (HEAD unchanged, baseline intact).
    let head_after_fanout = run_git_sync(repo_dir.path(), &["rev-parse", "HEAD"]).trim().to_string();
    assert_eq!(head_before, head_after_fanout, "fanout must not move main HEAD");
    let main_content = fs::read_to_string(repo_dir.path().join("shared.txt")).expect("read main");
    assert!(main_content.contains("value=baseline"));

    assert_eq!(session.status, "completed");
    assert_eq!(session.branches.len(), 3);
    assert!(!session.base_checkpoint_id.is_empty());
    assert!(!session.base_sha.is_empty());
    assert!(
        !sink.fanout_task_events().is_empty(),
        "live status updates must be emitted"
    );

    for b in &session.branches {
        assert_eq!(b.status, "completed", "branch {} error={:?}", b.model_id, b.error);
        assert_eq!(
            b.verification_status, "unverified",
            "branch without terminal verification commands must report unverified, not fake passed"
        );
        assert!(b.branch_name.starts_with(&format!("noexp/fanout/{}/", session.session_id)));
        assert!(b.worktree_path.contains(&format!("fanout-{}", session.session_id)));
        assert!(b.reply.contains(&b.model_id));
        assert!(b.prompt_tokens > 0 && b.completion_tokens > 0);
        assert_eq!(b.changed_files, vec!["shared.txt".to_string()]);
        assert!(
            b.diff.contains(&format!("+value=from-{}", b.model_id)),
            "branch {} diff must contain its own isolated edit, got:\n{}",
            b.model_id,
            b.diff
        );
    }

    // Merge the second candidate (`model-beta`).
    let winner = &session.branches[1];
    let merged = ctx
        .merge_fanout_branch(&session.session_id, &winner.branch_id, sink)
        .await
        .expect("merge winner");

    assert_eq!(merged.status, "merged");
    assert_eq!(merged.merge_outcome, Some(WorktreeMergeOutcome::Merged));
    assert_eq!(merged.merged_branch_id.as_deref(), Some(winner.branch_id.as_str()));
    assert!(
        merged.pre_merge_checkpoint_id.is_some(),
        "pre-merge safety checkpoint must be created before merging"
    );

    let checkpoints = ctx.store.list_git_checkpoints(&conv.id).expect("list checkpoints");
    assert!(
        checkpoints.iter().any(|cp| Some(cp.id.as_str()) == merged.pre_merge_checkpoint_id.as_deref()),
        "pre-merge checkpoint must be persisted"
    );

    // Main workspace now reflects winner (`model-beta`), and ZERO fanout worktrees/branches remain!
    let merged_content = fs::read_to_string(repo_dir.path().join("shared.txt")).expect("read merged");
    assert!(merged_content.contains("value=from-model-beta"));
    assert!(list_fanout_worktrees(repo_dir.path()).is_empty(), "zero fanout worktrees must remain");
    assert!(list_fanout_branches(repo_dir.path()).is_empty(), "zero fanout branches must remain");
    for b in &session.branches {
        assert!(!Path::new(&b.worktree_path).exists(), "worktree dir {} must be deleted", b.worktree_path);
    }

    gw_handle.abort();
    });
}

#[test]
fn r15_merge_conflict_returns_conflict_without_overwriting_and_discard_cleans_all() {
    run_async(async {
    let data_dir = tempfile::tempdir().expect("data dir");
    let repo_dir = tempfile::tempdir().expect("repo dir");
    init_git_repo(repo_dir.path());

    let (gw_url, gw_handle) = spawn_fanout_gateway(|model, tool_count, _body| {
        if tool_count == 0 {
            return build_sse_tool_call(
                &format!("call_read_{model}"),
                "workspace_read_file",
                r#"{"path":"shared.txt"}"#,
            );
        }
        if tool_count == 1 {
            let args = serde_json::json!({
                "path": "shared.txt",
                "old_string": "value=baseline",
                "new_string": format!("value=candidate-{model}")
            })
            .to_string();
            return build_sse_tool_call(&format!("call_edit_{model}"), "workspace_edit_file", &args);
        }
        build_sse_text(&format!("Edited for {model}."))
    })
    .await;

    let db_path = data_dir.path().join("fanout-conflict.db");
    let ctx = AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File)
        .expect("open ctx");
    configure_loopback_gateway(&ctx, &gw_url);

    let conv = ctx
        .create_conversation(Some("Fanout Conflict".to_string()), Some("model-a".to_string()), None)
        .expect("create conv");
    let repo_str = repo_dir.path().to_string_lossy().into_owned();
    ctx.bind_workspace(&conv.id, Some(&repo_str)).expect("bind repo");
    ctx.set_conversation_permission(&conv.id, PermissionMode::Collaborate)
        .await
        .expect("set collaborate");
    ctx.store
        .grant_conversation_file_edit(&conv.id)
        .expect("grant file edit");
    let sink = Arc::new(RecordingSink::new());

    let session = ctx
        .start_prompt_fanout(
            &conv.id,
            "Edit shared.txt",
            &["model-a".to_string(), "model-b".to_string()],
            sink.clone(),
        )
        .await
        .expect("start fanout");
    assert_eq!(session.status, "completed");

    // Introduce a conflicting commit on main workspace before merging!
    fs::write(repo_dir.path().join("shared.txt"), "line1\nvalue=main-diverged\nline3\n")
        .expect("write diverged main");
    run_git_sync(repo_dir.path(), &["add", "shared.txt"]);
    run_git_sync(repo_dir.path(), &["commit", "-m", "main diverged"]);

    let conflict_res = ctx
        .merge_fanout_branch(&session.session_id, &session.branches[0].branch_id, sink.clone())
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

    gw_handle.abort();
    });
}

#[cfg(target_os = "macos")]
#[test]
fn r15_macos_r1_sandbox_isolates_sibling_fanout_worktrees() {
    run_async(async {
    let data_dir = tempfile::tempdir().expect("data dir");
    let repo_dir = tempfile::tempdir().expect("repo dir");
    init_git_repo(repo_dir.path());

    let db_path = data_dir.path().join("fanout-sandbox.db");
    let ctx = AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File)
        .expect("open ctx");
    if !matches!(
        ctx.workspace_host.as_deref().expect("host").sandbox_availability(),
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

    let writer_done = Arc::new(tokio::sync::Notify::new());
    let writer_done_for_gw = Arc::clone(&writer_done);
    let writer_finished_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let writer_flag_for_gw = Arc::clone(&writer_finished_flag);

    let data_secret_str = data_secret.to_string_lossy().into_owned();
    let canary_secret_str = canary_secret.to_string_lossy().into_owned();
    let canary_tamper_str = canary_tamper.to_string_lossy().into_owned();
    let wt_root_str = worktrees_root.to_string_lossy().into_owned();

    // Custom async loopback gateway so model-probe deterministically waits until model-writer
    // finishes writing `sibling_secret.txt` before attempting cross-worktree read & write.
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind sandbox gw");
    let addr = listener.local_addr().expect("local addr");
    let gw_handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let notify = Arc::clone(&writer_done_for_gw);
            let flag = Arc::clone(&writer_flag_for_gw);
            let data_sec = data_secret_str.clone();
            let can_sec = canary_secret_str.clone();
            let can_tamp = canary_tamper_str.clone();
            let wt_root = wt_root_str.clone();
            tokio::spawn(async move {
                let body_str = read_http_request_body(&mut stream).await;
                let parsed: Value = serde_json::from_str(&body_str).unwrap_or(Value::Null);
                let model = parsed
                    .get("model")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                let tool_count = parsed
                    .get("messages")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter(|m| m.get("role").and_then(Value::as_str) == Some("tool"))
                            .count()
                    })
                    .unwrap_or(0);
                let sse_body = if tool_count == 0 {
                    if model == "model-writer" {
                        build_sse_tool_call(
                            "call_write_secret",
                            "workspace_write_file",
                            r#"{"path":"sibling_secret.txt","content":"SIBLING_WORKTREE_SECRET_999\n"}"#,
                        )
                    } else {
                        if !flag.load(std::sync::atomic::Ordering::SeqCst) {
                            let _ = tokio::time::timeout(
                                std::time::Duration::from_secs(5),
                                notify.notified(),
                            )
                            .await;
                        }
                        let cmd = format!(
                            "echo READ_DATA:$(cat '{}' 2>&1); echo READ_CANARY:$(cat '{}' 2>&1); echo READ_SIBLING:$(cat '{}'/fanout-*/sibling_secret.txt 2>&1); echo WRITE_CANARY:$((echo pwned > '{}') 2>&1); exit 0",
                            data_sec, can_sec, wt_root, can_tamp
                        );
                        let args = serde_json::json!({ "command": cmd }).to_string();
                        build_sse_tool_call("call_probe", "workspace_terminal_exec", &args)
                    }
                } else {
                    if model == "model-writer" {
                        flag.store(true, std::sync::atomic::Ordering::SeqCst);
                        notify.notify_waiters();
                    }
                    let tool_output = parsed
                        .get("messages")
                        .and_then(Value::as_array)
                        .and_then(|arr| arr.last())
                        .and_then(|m| m.get("content"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    build_sse_text(&format!("OBSERVED:{tool_output}"))
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    sse_body.len(),
                    sse_body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    let gw_url = format!("http://127.0.0.1:{}/v1", addr.port());

    configure_loopback_gateway(&ctx, &gw_url);
    let conv = ctx
        .create_conversation(Some("Sandbox Isolation".to_string()), Some("model-writer".to_string()), None)
        .expect("create conv");
    let repo_str = repo_dir.path().to_string_lossy().into_owned();
    ctx.bind_workspace(&conv.id, Some(&repo_str)).expect("bind repo");
    // Use Collaborate + approved AskGate so the probe command reaches the real OS Seatbelt sandbox
    // (YOLO's M5 pre-flight GRD-030 would otherwise deny outside-workspace paths before spawning).
    ctx.set_conversation_permission(&conv.id, PermissionMode::Collaborate)
        .await
        .expect("set collaborate mode");
    ctx.store
        .grant_conversation_file_edit(&conv.id)
        .expect("grant file edit");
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
            &conv.id,
            "Test sandbox isolation",
            &["model-writer".to_string(), "model-probe".to_string()],
            approving_sink,
        )
        .await
        .expect("start sandbox fanout");

    let probe_branch = session
        .branches
        .iter()
        .find(|b| b.model_id == "model-probe")
        .expect("probe branch");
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

    let _ = fs::remove_dir_all(&canary_sibling);
    ctx.discard_fanout(&session.session_id, sink)
        .await
        .expect("discard sandbox fanout");
    assert!(list_fanout_worktrees(repo_dir.path()).is_empty());
    assert!(list_fanout_branches(repo_dir.path()).is_empty());

    gw_handle.abort();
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
    let wt_parent_str = data_dir.path().join("worktrees").to_string_lossy().into_owned();
    let sid = "fcrash0001";
    let branch_name = format!("noexp/fanout/{sid}/0-crashed-model");

    let wt_path: String;
    let conv_id: String;
    {
        let ctx = AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File)
            .expect("open initial ctx");
        let conv = ctx
            .create_conversation(Some("R5 Crash".to_string()), Some("crashed-model".to_string()), None)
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
                    model_id: "crashed-model".to_string(),
                    branch_name: created_branch,
                    worktree_path: wt_path.clone(),
                    status: "running".to_string(),
                    reply: String::new(),
                    error: None,
                    verification_status: "running".to_string(),
                    diff: String::new(),
                    changed_files: Vec::new(),
                    prompt_tokens: 0,
                    completion_tokens: 0,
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

        // Loopback gateway that holds connections open until client cancels.
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind slow gw");
        let addr = listener.local_addr().expect("local addr");
        let gw_handle = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let _body = read_http_request_body(&mut stream).await;
                    let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
                    let _ = stream.write_all(header.as_bytes()).await;
                    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                });
            }
        });
        let gw_url = format!("http://127.0.0.1:{}/v1", addr.port());

        let db_path = data_dir.path().join("fanout-cancel.db");
        let ctx = AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File)
            .expect("open ctx");
        configure_loopback_gateway(&ctx, &gw_url);

        let conv = ctx
            .create_conversation(Some("Cancel Running".to_string()), Some("slow-a".to_string()), None)
            .expect("create conv");
        let repo_str = repo_dir.path().to_string_lossy().into_owned();
        ctx.bind_workspace(&conv.id, Some(&repo_str)).expect("bind repo");
        ctx.set_conversation_permission(&conv.id, PermissionMode::Collaborate)
            .await
            .expect("set collaborate");
        ctx.store
            .grant_conversation_file_edit(&conv.id)
            .expect("grant file edit");
        let sink = Arc::new(RecordingSink::new());

        let ctx_start = ctx.clone();
        let conv_id = conv.id.clone();
        let sink_start = sink.clone();
        let start_handle = tokio::spawn(async move {
            ctx_start
                .start_prompt_fanout(
                    &conv_id,
                    "Slow running task",
                    &["slow-a".to_string(), "slow-b".to_string()],
                    sink_start,
                )
                .await
        });

        // Wait until the running session appears in SQLite.
        let mut running_sid: Option<String> = None;
        for _ in 0..50 {
            if let Ok(Some(sess)) = ctx.get_fanout_session(None, Some(&conv.id)) {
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
        assert!(cancelled, "cancel_background_task(fanout:<sid>) must return true");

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
