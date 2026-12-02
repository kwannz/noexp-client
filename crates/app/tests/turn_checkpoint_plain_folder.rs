//! WS-01: a plain (non-Git) bound folder gets no per-turn checkpoint, and the run records that it
//! was unavailable instead of skipping silently. After the one-click "Initialize Git" (which makes
//! no commit), the next turn's checkpoint is created and a rollback to it restores the files.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};
use tokio::net::TcpListener;

#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;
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
    let (_, prepared) = ctx
        .runner
        .prepare_send_message(&SendMessageRequest {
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
        })
        .expect("prepare run");
    ctx.runner.execute_run(prepared, sink).await.expect("run");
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
                dir.path(),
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
                dir.path(),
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
