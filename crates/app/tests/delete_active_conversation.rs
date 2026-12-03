//! LIFE-01: deleting a conversation while its reply is running stops that reply before the rows
//! go. The run here is real: a loopback Responses gateway asks for a `workspace_write_file`
//! call and the run waits on its approval, the way a reply sits while the user deletes the chat.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tokio::net::TcpListener;

#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;
use kernel::{
    AskRequest, EventSink, PermissionMode, RunEvent, SendMessageRequest, DEFAULT_MODEL_ID,
};

#[test]
fn deleting_a_conversation_stops_its_running_reply() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let dir = tempfile::tempdir().expect("data dir");
            let root = dir.path().join("project");
            std::fs::create_dir(&root).expect("project folder");
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind gateway");
            let ctx = support::context(
                dir.path(),
                listener.local_addr().expect("addr"),
                "local-fixture-only",
            );
            let requests = Arc::new(AtomicUsize::new(0));
            let seen = Arc::clone(&requests);
            let gateway = tokio::spawn(async move {
                let call = responses::tool_call(
                    "call_write",
                    "workspace_write_file",
                    &json!({"path": "app.txt", "content": "agent write\n"}).to_string(),
                );
                let (socket, _) = responses::accept(&listener).await;
                seen.fetch_add(1, Ordering::SeqCst);
                responses::reply(socket, "200 OK", "text/event-stream", &call).await;
                loop {
                    let done = responses::completed("resp_done", responses::message("Done."));
                    let (socket, _) = responses::accept(&listener).await;
                    seen.fetch_add(1, Ordering::SeqCst);
                    responses::reply(socket, "200 OK", "text/event-stream", &done).await;
                }
            });

            let conv = ctx
                .create_conversation(Some("LIFE-01".into()), Some(DEFAULT_MODEL_ID.into()), None)
                .expect("conversation");
            ctx.bind_workspace(&conv.id, Some(root.to_str().expect("utf-8 path")))
                .expect("bind");
            ctx.store
                .update_conversation_permission(&conv.id, PermissionMode::Collaborate)
                .expect("collaborate");

            let (ask_tx, ask_rx) = tokio::sync::oneshot::channel::<AskRequest>();
            let ask_tx = std::sync::Mutex::new(Some(ask_tx));
            let sink: Arc<dyn EventSink> = Arc::new(move |event: RunEvent| {
                if let RunEvent::AskRequired(request) = event {
                    if let Some(tx) = ask_tx.lock().expect("ask channel").take() {
                        let _ = tx.send(request);
                    }
                }
            });
            let (_, prepared) = ctx
                .runner
                .prepare_send_message(&SendMessageRequest {
                    conversation_id: conv.id.clone(),
                    parent_id: None,
                    content: "Write app.txt".into(),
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
            let runner = ctx.runner.clone();
            let run = tokio::spawn(async move { runner.execute_run(prepared, sink).await });
            tokio::time::timeout(Duration::from_secs(20), ask_rx)
                .await
                .expect("the run asks before writing")
                .expect("ask request");
            assert!(ctx.runner.is_conversation_active(&conv.id));

            let deleted = ctx.delete_conversation(&conv.id).await.expect("delete");
            assert!(deleted, "the conversation row is gone");
            assert!(
                !ctx.runner.is_conversation_active(&conv.id),
                "the deleted conversation's reply is still running"
            );
            let _ended = tokio::time::timeout(Duration::from_secs(5), run)
                .await
                .expect("the reply ended once its conversation was deleted")
                .expect("run task");
            assert!(
                !root.join("app.txt").exists(),
                "the stopped reply must not write into the workspace"
            );
            assert_eq!(
                requests.load(Ordering::SeqCst),
                1,
                "no gateway request after the delete"
            );
            gateway.abort();
        });
}
