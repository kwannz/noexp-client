//! 职责：`crates/app` 集成测试用例模块 `review_active_run`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! WS-01: while a chat has a run in progress, rollback, single-file revert and commit are refused
//! with `WKS-060` instead of racing the run's own file writes. The run here is real: a loopback
//! Responses gateway asks for a `workspace_write_file` call, and the run waits on its approval.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};
use tokio::net::TcpListener;

use crate::responses;
use crate::support;
use app::AppContext;
use kernel::{
    AppResult, AskRequest, EventSink, PermissionMode, RunEvent, SendMessageRequest,
    DEFAULT_MODEL_ID,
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

#[test]
fn rollback_revert_and_commit_are_refused_while_the_chat_has_a_run_in_progress() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let dir = tempfile::tempdir().expect("data dir");
            let root = dir.path().join("project");
            fs::create_dir(&root).expect("project folder");
            git(&root, &["init"]);
            git(&root, &["config", "user.name", "noexp-test"]);
            git(&root, &["config", "user.email", "test@noexp.local"]);
            fs::write(root.join("app.txt"), "committed\n").expect("seed file");
            git(&root, &["add", "-A"]);
            git(&root, &["commit", "-m", "seed"]);

            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind gateway");
            let ctx = support::context(
                &dir.path().join("data"),
                listener.local_addr().expect("addr"),
                "local-fixture-only",
            );
            let gateway = tokio::spawn(async move {
                let call = responses::tool_call(
                    "call_write",
                    "workspace_write_file",
                    &json!({"path": "app.txt", "content": "agent write\n"}).to_string(),
                );
                let (socket, _) = responses::accept(&listener).await;
                responses::reply(socket, "200 OK", "text/event-stream", &call).await;
                loop {
                    let done = responses::completed("resp_done", responses::message("Stopped."));
                    let (socket, _) = responses::accept(&listener).await;
                    responses::reply(socket, "200 OK", "text/event-stream", &done).await;
                }
            });

            let conv = ctx
                .create_conversation(
                    Some("WS-01 active run".into()),
                    Some(DEFAULT_MODEL_ID.into()),
                    None,
                )
                .expect("conversation");
            ctx.bind_workspace(&conv.id, Some(root.to_str().expect("utf-8 path")))
                .expect("bind");
            ctx.store
                .update_conversation_permission(&conv.id, PermissionMode::Collaborate)
                .expect("collaborate");
            let checkpoint = call(
                &ctx,
                &conv.id,
                "create_checkpoint",
                json!({"label": "Turn 1"}),
            )
            .await
            .expect("checkpoint");
            let checkpoint_id = checkpoint["id"]
                .as_str()
                .expect("checkpoint id")
                .to_string();
            fs::write(root.join("app.txt"), "user edit\n").expect("user edit");

            let (ask_tx, ask_rx) = tokio::sync::oneshot::channel::<AskRequest>();
            let ask_tx = std::sync::Mutex::new(Some(ask_tx));
            let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
            let done_tx = std::sync::Mutex::new(Some(done_tx));
            let sink: Arc<dyn EventSink> = Arc::new(move |event: RunEvent| match event {
                RunEvent::AskRequired(request) => {
                    if let Some(tx) = ask_tx.lock().expect("ask channel").take() {
                        let _ = tx.send(request);
                    }
                }
                RunEvent::Phase(p) if p.terminal => {
                    if let Some(tx) = done_tx.lock().expect("done channel").take() {
                        let _ = tx.send(());
                    }
                }
                _ => {}
            });
            let _started = ctx
                .send_message(
                    SendMessageRequest {
                        conversation_id: conv.id.clone(),
                        parent_id: None,
                        content: "Rewrite app.txt".into(),
                        model: Some(DEFAULT_MODEL_ID.into()),
                        skill_id: None,
                        attachments: vec![],
                        enable_thinking: false,
                        enable_browser: false,
                        reasoning_effort: None,
                        direct_delegations: Vec::new(),
                        preload_skills: Vec::new(),
                    },
                    sink,
                )
                .expect("send_message");
            let ask = tokio::time::timeout(std::time::Duration::from_secs(20), ask_rx)
                .await
                .expect("the run asks before writing")
                .expect("ask request");

            let refusals = [
                (
                    "rollback_checkpoint",
                    json!({"checkpointId": checkpoint_id}),
                ),
                (
                    "revert_checkpoint_file",
                    json!({"checkpointId": checkpoint_id, "filePath": "app.txt"}),
                ),
                (
                    "commit_workspace_changes",
                    json!({"subject": "mid-run", "body": "", "files": ["app.txt"]}),
                ),
            ];
            let head = git(&root, &["rev-parse", "HEAD"]);
            for (name, args) in refusals {
                let err = call(&ctx, &conv.id, name, args)
                    .await
                    .expect_err("refused while the run is active");
                assert_eq!(err.code(), "WKS-060", "{name}: {err}");
                assert_eq!(
                    fs::read_to_string(root.join("app.txt")).unwrap(),
                    "user edit\n",
                    "{name}"
                );
            }
            assert_eq!(
                git(&root, &["rev-parse", "HEAD"]),
                head,
                "no commit was made mid-run"
            );

            let noop: Arc<dyn EventSink> = Arc::new(|_event: RunEvent| {});
            ctx.resolve_ask_with_decision(&ask.request_id, false, None, None, noop.as_ref())
                .expect("deny the write");
            tokio::time::timeout(std::time::Duration::from_secs(20), done_rx)
                .await
                .expect("run finishes")
                .expect("done signal");
            assert!(!ctx.pi.is_conversation_active(&conv.id));
            assert_eq!(
                fs::read_to_string(root.join("app.txt")).unwrap(),
                "user edit\n"
            );

            call(
                &ctx,
                &conv.id,
                "rollback_checkpoint",
                json!({"checkpointId": checkpoint_id}),
            )
            .await
            .expect("rollback once the run has ended");
            assert_eq!(
                fs::read_to_string(root.join("app.txt")).unwrap(),
                "committed\n"
            );
            gateway.abort();
        });
}
