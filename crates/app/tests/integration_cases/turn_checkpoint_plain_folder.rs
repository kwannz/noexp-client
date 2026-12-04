//! 职责：`crates/app` 集成测试用例模块 `turn_checkpoint_plain_folder`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! WS-01: a plain (non-Git) bound folder gets no per-turn checkpoint, and the run records that it
//! was unavailable instead of skipping silently. After the one-click "Initialize Git" (which makes
//! no commit), the next turn's checkpoint is created and a rollback to it restores the files.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};
use tokio::net::TcpListener;

use crate::responses;
use crate::support;
use app::AppContext;
use kernel::{
    AppResult, EventSink, PermissionMode, RunEvent, SendMessageRequest, DEFAULT_MODEL_ID,
};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

async fn call(ctx: &AppContext, id: &str, name: &str, mut args: Value) -> AppResult<Value> {
    args["conversationId"] = json!(id);
    ctx.dispatch_raw(
        json!({"cmd": name, "args": args}),
        ctx.broadcast_sink(),
        true,
    )
    .await
}

async fn turn(ctx: &AppContext, conversation_id: &str, content: &str) {
    turn_with_sink(
        ctx,
        conversation_id,
        content,
        Arc::new(|_event: RunEvent| {}),
    )
    .await;
}

async fn turn_with_sink(
    ctx: &AppContext,
    conversation_id: &str,
    content: &str,
    sink: Arc<dyn EventSink>,
) {
    let done = Arc::new(tokio::sync::Notify::new());
    let done_c = Arc::clone(&done);
    let wrapped: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        let terminal = matches!(&ev, RunEvent::Phase(p) if p.terminal);
        sink.emit(ev);
        if terminal {
            done_c.notify_one();
        }
    });
    ctx.send_message(
        SendMessageRequest {
            conversation_id: conversation_id.into(),
            parent_id: None,
            content: content.into(),
            model: Some(DEFAULT_MODEL_ID.into()),
            skill_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None,
            direct_delegations: Vec::new(),
            preload_skills: Vec::new(),
        },
        wrapped,
    )
    .expect("send_message");
    tokio::time::timeout(std::time::Duration::from_secs(20), done.notified())
        .await
        .expect("run completes");
}

/// L1-01: receiving a complete real model request must observe the checkpoint, including its
/// measured cost. Capturing dirty worktree bytes must preserve the user's distinct staged bytes.
#[test]
fn gateway_arrival_observes_checkpoint_and_its_measured_cost() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let dir = tempfile::tempdir().expect("data dir");
            let root = dir.path().join("repo");
            fs::create_dir(&root).expect("repo");
            git(&root, &["init"]);
            git(&root, &["config", "user.name", "checkpoint-test"]);
            git(&root, &["config", "user.email", "test@localhost"]);
            fs::write(root.join("notes.txt"), "committed\n").expect("initial file");
            git(&root, &["add", "."]);
            git(&root, &["commit", "-m", "initial"]);
            fs::write(root.join("notes.txt"), "staged\n").expect("stage edit");
            git(&root, &["add", "."]);
            fs::write(root.join("notes.txt"), "working\n").expect("working edit");
            fs::write(root.join("untracked.txt"), "draft\n").expect("untracked");
            let head_before = git(&root, &["rev-parse", "HEAD"]);
            let index_before = fs::read(root.join(".git/index")).expect("index bytes");

            let listener = TcpListener::bind("127.0.0.1:0").await.expect("gateway");
            let ctx = support::context(
                &dir.path().join("data"),
                listener.local_addr().expect("addr"),
                "local-fixture-only",
            );
            let conv = ctx
                .create_conversation(
                    Some("L1 checkpoint".into()),
                    Some(DEFAULT_MODEL_ID.into()),
                    None,
                )
                .expect("conversation");
            ctx.bind_workspace(&conv.id, Some(root.to_str().expect("path")))
                .expect("bind");
            let store = Arc::clone(&ctx.store);
            let conv_id = conv.id.clone();
            let gateway = tokio::spawn(async move {
                let (socket, _) = responses::accept(&listener).await;
                let checkpoints = store.list_git_checkpoints(&conv_id).expect("checkpoints");
                assert_eq!(
                    checkpoints.len(),
                    1,
                    "checkpoint completed when the full model request is received"
                );
                let snapshot = &checkpoints[0].snapshot_ref;
                assert_eq!(
                    git(&root, &["show", &format!("{snapshot}:notes.txt")]),
                    "working"
                );
                assert_eq!(
                    git(&root, &["show", &format!("{snapshot}:untracked.txt")]),
                    "draft"
                );
                assert_eq!(git(&root, &["rev-parse", "HEAD"]), head_before);
                assert_eq!(
                    fs::read(root.join(".git/index")).expect("index"),
                    index_before
                );
                let trace = store
                    .list_run_trace(None, Some(&conv_id), 200)
                    .expect("trace");
                let timing = trace
                    .iter()
                    .find(|e| e.event == "latency_breakdown")
                    .expect("timing");
                let value = |key: &str| -> f64 {
                    timing
                        .summary
                        .split_whitespace()
                        .find_map(|part| part.strip_prefix(key))
                        .unwrap_or_else(|| panic!("missing {key} in {}", timing.summary))
                        .parse()
                        .expect("measured milliseconds")
                };
                let checkpoint_ms = value("checkpoint_ms=");
                assert!(
                    checkpoint_ms > 0.0,
                    "real checkpoint must have measured duration"
                );
                assert!(value("pre_request_total_ms=") >= checkpoint_ms);
                let done = responses::completed("resp_done", responses::message("Done."));
                responses::reply(socket, "200 OK", "text/event-stream", &done).await;
            });
            turn(&ctx, &conv.id, "Read this workspace").await;
            gateway
                .await
                .expect("gateway observes completed checkpoint");
        });
}

#[test]
fn plain_folder_reports_missing_turn_checkpoints_until_git_is_initialized() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let dir = tempfile::tempdir().expect("data dir");
            let root = dir.path().join("plain");
            fs::create_dir(&root).expect("plain folder");
            fs::write(root.join("notes.txt"), "plain v1\n").expect("seed file");

            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind gateway");
            let ctx = support::context(
                &dir.path().join("data"),
                listener.local_addr().expect("addr"),
                "local-fixture-only",
            );
            let gateway = tokio::spawn(async move {
                loop {
                    let done = responses::completed("resp_done", responses::message("Done."));
                    let (socket, _) = responses::accept(&listener).await;
                    responses::reply(socket, "200 OK", "text/event-stream", &done).await;
                }
            });
            let conv = ctx
                .create_conversation(
                    Some("WS-01 plain folder".into()),
                    Some(DEFAULT_MODEL_ID.into()),
                    None,
                )
                .expect("conversation");
            ctx.bind_workspace(&conv.id, Some(root.to_str().expect("utf-8 path")))
                .expect("bind");
            ctx.store
                .update_conversation_permission(&conv.id, PermissionMode::Collaborate)
                .expect("collaborate");

            turn(&ctx, &conv.id, "First turn in a plain folder").await;
            let traces = ctx
                .store
                .list_run_trace(None, Some(&conv.id), 200)
                .expect("traces");
            let unavailable: Vec<_> = traces
                .iter()
                .filter(|t| t.event == "turn_checkpoint_unavailable")
                .collect();
            assert_eq!(
                unavailable.len(),
                1,
                "the skipped checkpoint is recorded: {traces:?}"
            );
            assert!(ctx
                .store
                .list_git_checkpoints(&conv.id)
                .expect("checkpoints")
                .is_empty());
            assert!(
                !root.join(".git").exists(),
                "a turn never creates a repository on its own"
            );

            call(&ctx, &conv.id, "init_workspace_git", json!({}))
                .await
                .expect("initialize Git");
            assert!(
                git(&root, &["rev-list", "--all"]).is_empty(),
                "initializing makes no commit"
            );

            turn(&ctx, &conv.id, "Second turn after Git is initialized").await;
            let checkpoints = ctx
                .store
                .list_git_checkpoints(&conv.id)
                .expect("checkpoints");
            let checkpoint = checkpoints
                .iter()
                .find(|c| c.label == "Turn 2")
                .expect("Turn 2 checkpoint");
            let refs = git(
                &root,
                &[
                    "for-each-ref",
                    "--format=%(refname)",
                    "refs/noexp/checkpoints/",
                ],
            );
            assert!(
                refs.contains(&format!("refs/noexp/checkpoints/{}/2/", conv.id)),
                "{refs}"
            );
            assert!(
                std::process::Command::new("git")
                    .args(["rev-parse", "--verify", "-q", "HEAD"])
                    .current_dir(&root)
                    .output()
                    .expect("git")
                    .stdout
                    .is_empty(),
                "the checkpoint leaves the branch without commits"
            );

            fs::write(root.join("notes.txt"), "changed later\n").expect("edit");
            fs::write(root.join("extra.txt"), "added later\n").expect("add");
            call(
                &ctx,
                &conv.id,
                "rollback_checkpoint",
                json!({"checkpointId": checkpoint.id}),
            )
            .await
            .expect("rollback in a repository without commits");
            assert_eq!(
                fs::read_to_string(root.join("notes.txt")).unwrap(),
                "plain v1\n"
            );
            assert!(!root.join("extra.txt").exists());
            gateway.abort();
        });
}

/// WS-01: when the bound folder cannot be inspected, the turn still runs but the missing
/// checkpoint is recorded in the run trace and shown to the user, not only logged.
#[test]
fn uninspectable_folder_reports_missing_turn_checkpoint_to_the_user() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let dir = tempfile::tempdir().expect("data dir");
            let root = dir.path().join("repo");
            fs::create_dir(&root).expect("repo folder");
            git(&root, &["init"]);
            fs::write(root.join("notes.txt"), "v1\n").expect("seed file");
            git(&root, &["add", "-A"]);
            git(
                &root,
                &[
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@noexp.local",
                    "commit",
                    "-m",
                    "init",
                ],
            );
            // A real damaged index: `git status` refuses it, so the folder cannot be inspected.
            fs::write(root.join(".git").join("index"), b"DIRC-garbage").expect("damage index");

            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind gateway");
            let ctx = support::context(
                &dir.path().join("data"),
                listener.local_addr().expect("addr"),
                "local-fixture-only",
            );
            let gateway = tokio::spawn(async move {
                loop {
                    let done = responses::completed("resp_done", responses::message("Done."));
                    let (socket, _) = responses::accept(&listener).await;
                    responses::reply(socket, "200 OK", "text/event-stream", &done).await;
                }
            });
            let conv = ctx
                .create_conversation(
                    Some("WS-01 uninspectable".into()),
                    Some(DEFAULT_MODEL_ID.into()),
                    None,
                )
                .expect("conversation");
            ctx.bind_workspace(&conv.id, Some(root.to_str().expect("utf-8 path")))
                .expect("bind");
            ctx.store
                .update_conversation_permission(&conv.id, PermissionMode::Collaborate)
                .expect("collaborate");

            let events: Arc<std::sync::Mutex<Vec<RunEvent>>> = Arc::default();
            let seen = Arc::clone(&events);
            let sink: Arc<dyn EventSink> =
                Arc::new(move |event: RunEvent| seen.lock().unwrap().push(event));
            turn_with_sink(
                &ctx,
                &conv.id,
                "Turn in a folder that cannot be inspected",
                sink,
            )
            .await;

            let traces = ctx
                .store
                .list_run_trace(None, Some(&conv.id), 200)
                .expect("traces");
            let unavailable: Vec<_> = traces
                .iter()
                .filter(|t| t.event == "turn_checkpoint_unavailable")
                .collect();
            assert_eq!(
                unavailable.len(),
                1,
                "the skipped checkpoint is recorded: {traces:?}"
            );
            assert_eq!(
                unavailable[0].error_code.as_deref(),
                Some("GIT-004"),
                "{unavailable:?}"
            );
            assert!(
                unavailable[0].summary.contains("could not inspect"),
                "{unavailable:?}"
            );
            assert!(ctx
                .store
                .list_git_checkpoints(&conv.id)
                .expect("checkpoints")
                .is_empty());

            let events = events.lock().unwrap();
            let notice = events.iter().find_map(|e| match e {
                RunEvent::Error(p) if !p.terminal => Some(p.clone()),
                _ => None,
            });
            let notice = notice
                .unwrap_or_else(|| panic!("a non-terminal notice reaches the user: {events:?}"));
            assert_eq!(notice.error_code.as_deref(), Some("GIT-004"));
            assert!(notice.message.contains("no checkpoint"), "{notice:?}");
            assert!(
                events.iter().any(|e| matches!(e, RunEvent::Done(_))),
                "the turn still completes: {events:?}"
            );
            gateway.abort();
        });
}
