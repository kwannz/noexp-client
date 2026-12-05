//! 职责：验证真实 pi 进程在撤销后的暖池复用不会继续携带已撤销上下文。
//! 边界与依赖：使用真实应用、Git、SQLite 与固定 pi，只有外部模型网关由回环协议服务提供。
//! 核心不变量：首回合的输入和答复在撤销后不进入下一次网关请求；子进程完整退出。

use app::AppContext;
use kernel::{EventSink, PermissionMode, RunEvent, SendMessageRequest, DEFAULT_MODEL_ID};
use std::sync::{Arc, Mutex};

#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;

async fn turn(ctx: &AppContext, conv: &str, content: &str) {
    let terminal = Arc::new(tokio::sync::Notify::new());
    let errors = Arc::new(Mutex::new(Vec::new()));
    let notify = Arc::clone(&terminal);
    let seen = Arc::clone(&errors);
    let sink: Arc<dyn EventSink> = Arc::new(move |event: RunEvent| {
        if let RunEvent::Error(error) = &event {
            if error.terminal {
                seen.lock().unwrap().push(error.message.clone());
            }
        }
        if matches!(event, RunEvent::Phase(ref phase) if phase.terminal) {
            notify.notify_one();
        }
    });
    ctx.send_message(
        SendMessageRequest {
            conversation_id: conv.into(),
            parent_id: None,
            content: content.into(),
            model: Some(DEFAULT_MODEL_ID.into()),
            skill_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None,
            direct_delegations: vec![],
            preload_skills: vec![],
        },
        sink,
    )
    .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(25), terminal.notified())
        .await
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        while ctx.pi.is_conversation_active(conv) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(
        errors.lock().unwrap().is_empty(),
        "{:?}",
        errors.lock().unwrap()
    );
}

#[test]
fn undo_reloads_the_real_warm_pi_session_before_the_next_prompt() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let data = tempfile::tempdir().unwrap();
            let workspace = data.path().join("workspace");
            std::fs::create_dir(&workspace).unwrap();
            assert!(std::process::Command::new("git")
                .args(["init", "--quiet"])
                .current_dir(&workspace)
                .status()
                .unwrap()
                .success());
            std::fs::write(workspace.join("notes.txt"), "unchanged\n").unwrap();
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let ctx = support::context(
                &data.path().join("data"),
                listener.local_addr().unwrap(),
                "temporary-fixture-key",
            );
            let conv = ctx
                .create_conversation(Some("history".into()), Some(DEFAULT_MODEL_ID.into()), None)
                .unwrap();
            ctx.store
                .update_conversation_permission(&conv.id, PermissionMode::Yolo)
                .unwrap();
            ctx.bind_workspace(&conv.id, workspace.to_str()).unwrap();
            let server = tokio::spawn(async move {
                let (socket, first) = responses::accept(&listener).await;
                responses::reply(
                    socket,
                    "200 OK",
                    "text/event-stream",
                    &responses::streamed("first", "", &["old reply marker"], None),
                )
                .await;
                let (socket, next) = responses::accept(&listener).await;
                responses::reply(
                    socket,
                    "200 OK",
                    "text/event-stream",
                    &responses::streamed("next", "", &["new reply"], None),
                )
                .await;
                (first.body, next.body)
            });
            turn(&ctx, &conv.id, "old user marker").await;
            ctx.undo_turn(&conv.id).await.unwrap();
            turn(&ctx, &conv.id, "new user marker").await;
            let (first, next) = server.await.unwrap();
            assert!(first.to_string().contains("old user marker"));
            assert!(
                !next.to_string().contains("old user marker"),
                "old input leaked into restored context"
            );
            assert!(
                !next.to_string().contains("old reply marker"),
                "old reply leaked into restored context"
            );
            assert!(next.to_string().contains("new user marker"));
            assert_eq!(ctx.store.get_active_path(&conv.id).unwrap().len(), 2);
            ctx.pi.shutdown().await;
        });
}
