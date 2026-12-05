//! 职责：通过真实命令分发、SQLite 与 AskGate 验证 PTY 权限及保留审批。
//! 边界与依赖：使用临时目录和真实 shell，无模型调用和用户配置写入。
//! 核心不变量：远端不能控制交互进程；拒绝保留不会改变会话归属。

#![cfg(unix)]

use app::{AppContext, SecretBackendMode};
use kernel::{EventSink, PermissionMode, RunEvent};
use serde_json::json;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};
use std::time::Duration;

#[test]
fn interactive_terminal_requires_local_peer_and_explicit_detach_approval() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let data = tempfile::tempdir().unwrap();
        let workspace = tempfile::tempdir().unwrap();
        let ctx = Arc::new(AppContext::open_with_secret_mode(data.path().join("app.sqlite"), SecretBackendMode::File).unwrap());
        let conv = ctx.create_conversation(Some("PTY".into()), None, None).unwrap();
        ctx.store.update_conversation_permission(&conv.id, PermissionMode::Yolo).unwrap();
        ctx.bind_workspace(&conv.id, Some(workspace.path().to_str().unwrap())).unwrap();
        let allow_detach = Arc::new(AtomicBool::new(false));
        let detached_asks = Arc::new(AtomicUsize::new(0));
        let approval = allow_detach.clone();
        let asked = detached_asks.clone();
        let responder = ctx.clone();
        let sink: Arc<dyn EventSink> = Arc::new(move |event| {
            if let RunEvent::AskRequired(request) = event {
                let approved = if request.rule_id.as_deref() == Some("fixed.terminal_detach") {
                    asked.fetch_add(1, Ordering::SeqCst);
                    approval.load(Ordering::SeqCst)
                } else { true };
                responder.resolve_ask_with_decision(&request.request_id, approved, None, None, &|_: RunEvent| {}).unwrap();
            }
        });
        for command in [
            json!({"cmd":"list_terminal_sessions"}),
            json!({"cmd":"write_terminal","args":{"execId":"pty","input":"x"}}),
            json!({"cmd":"resize_terminal","args":{"execId":"pty","size":{"rows":20,"cols":80}}}),
            json!({"cmd":"detach_terminal","args":{"execId":"pty"}}),
            json!({"cmd":"signal_terminal","args":{"execId":"pty","signal":"kill"}}),
            json!({"cmd":"execute_interactive_terminal","args":{"req":{"execId":"pty","command":"echo blocked"},"size":{"rows":20,"cols":80}}}),
        ] {
            assert_eq!(ctx.dispatch_raw(command, sink.clone(), false).await.unwrap_err().code(), "ACC-040");
        }
        let before = ctx.dispatch_desktop(json!({"cmd":"list_terminal_sessions"}), sink.clone()).await.unwrap();
        assert_eq!(before, json!([]));
        let owner = ctx.clone();
        let events = sink.clone();
        let id = conv.id.clone();
        let run = tokio::spawn(async move {
            owner.dispatch_desktop(json!({"cmd":"execute_interactive_terminal","args":{"req":{"execId":"pty","conversationId":id,"command":"read value; printf 'accepted=%s\\n' \"$value\"","timeoutSecs":20},"size":{"rows":24,"cols":80}}}), events).await
        });
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let list = ctx.dispatch_desktop(json!({"cmd":"list_terminal_sessions"}), sink.clone()).await.unwrap();
                if list.as_array().is_some_and(|rows| !rows.is_empty()) { break; }
                tokio::task::yield_now().await;
            }
        }).await.unwrap();
        let duplicate = json!({"cmd":"execute_interactive_terminal","args":{"req":{"execId":" pty ","conversationId":conv.id,"command":"printf duplicate-should-not-run"},"size":{"rows":24,"cols":80}}});
        assert!(ctx.dispatch_desktop(duplicate, sink.clone()).await.unwrap_err().to_string().contains("already active"));
        for command in [
            json!({"cmd":"cancel_terminal_command","args":{"execId":"pty"}}),
            json!({"cmd":"cancel_background_task","args":{"taskId":"term:pty"}}),
        ] {
            assert_eq!(ctx.dispatch_raw(command, sink.clone(), false).await.unwrap_err().code(), "ACC-040");
        }
        let detach = json!({"cmd":"detach_terminal","args":{"execId":"pty"}});
        assert!(ctx.dispatch_desktop(detach.clone(), sink.clone()).await.is_err());
        let list = ctx.dispatch_desktop(json!({"cmd":"list_terminal_sessions"}), sink.clone()).await.unwrap();
        assert_eq!(list[0]["detached"], false);
        let (asked_tx, asked_rx) = tokio::sync::mpsc::unbounded_channel();
        let waiting_sink: Arc<dyn EventSink> = Arc::new(move |event| {
            if let RunEvent::AskRequired(request) = event {
                asked_tx.send(request).unwrap();
            }
        });
        let mut asked_rx = asked_rx;
        let remote_target = ctx.clone();
        let pending_detach = tokio::spawn(async move {
            remote_target.dispatch_desktop(json!({"cmd":"detach_terminal","args":{"execId":"pty"}}), waiting_sink).await
        });
        let request = asked_rx.recv().await.unwrap();
        let resolve = json!({"cmd":"resolve_ask","args":{"requestId":request.request_id,"approved":true,"note":null}});
        assert_eq!(ctx.dispatch_raw(resolve, sink.clone(), false).await.unwrap_err().code(), "ACC-040");
        ctx.resolve_ask_with_decision(&request.request_id, false, None, None, sink.as_ref()).unwrap();
        assert!(pending_detach.await.unwrap().is_err());
        allow_detach.store(true, Ordering::SeqCst);
        let session = ctx.dispatch_desktop(detach, sink.clone()).await.unwrap();
        assert_eq!(session["detached"], true);
        assert_eq!(detached_asks.load(Ordering::SeqCst), 2);
        run.abort();
        assert!(run.await.unwrap_err().is_cancelled());
        ctx.dispatch_desktop(json!({"cmd":"write_terminal","args":{"execId":"pty","input":"real input\n"}}), sink.clone()).await.unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let tasks = ctx.dispatch_desktop(json!({"cmd":"list_background_tasks"}), sink.clone()).await.unwrap();
                if tasks.as_array().unwrap().iter().any(|task| task["taskId"] == "term:pty" && task["status"] == "completed") { break; }
                tokio::task::yield_now().await;
            }
        }).await.expect("detached result must finish tracking after the caller disconnects");
        assert_eq!(ctx.dispatch_desktop(json!({"cmd":"list_terminal_sessions"}), sink).await.unwrap(), json!([]));
        ctx.shutdown_terminals();
    });
}
