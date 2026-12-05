//! 职责：使用真实 PTY、SQLite、JSONL 与 Git 验证终端和回合历史的工作区互斥。
//! 边界与依赖：临时工作区中复用 AppContext 命令入口，不替换驱动或历史实现。
//! 核心不变量：待审批、附着及后台终端都阻止重叠目录撤销；结束后立即释放。

#![cfg(unix)]

use app::{AppContext, SecretBackendMode};
use kernel::{AskRequest, EventSink, MessageRole, PermissionMode, RunEvent};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinHandle;

struct Fixture {
    _data: tempfile::TempDir,
    ctx: Arc<AppContext>,
    workspace: PathBuf,
    history_id: String,
}

impl Fixture {
    async fn new() -> Self {
        let data = tempfile::tempdir().unwrap();
        let workspace = data.path().join("workspace");
        std::fs::create_dir(&workspace).unwrap();
        assert!(std::process::Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&workspace)
            .status()
            .unwrap()
            .success());
        std::fs::write(workspace.join("a.txt"), "before\n").unwrap();
        let ctx = Arc::new(
            AppContext::open_with_secret_mode(data.path().join("app.db"), SecretBackendMode::File)
                .unwrap(),
        );
        let history_id = conversation(&ctx, &workspace);
        let cp = drivers::workspace_git::create_turn_checkpoint(
            &history_id,
            workspace.to_str().unwrap(),
            1,
            "Turn 1",
        )
        .await
        .unwrap();
        ctx.store.save_git_checkpoint(&cp).unwrap();
        let user = ctx
            .store
            .add_message_branch(
                &history_id,
                None,
                MessageRole::User,
                None,
                "change".into(),
                None,
                vec![],
                None,
            )
            .unwrap();
        ctx.store
            .bind_turn_checkpoint(&history_id, &user.id, &cp.id)
            .unwrap();
        ctx.store
            .add_message_branch(
                &history_id,
                Some(user.id),
                MessageRole::Assistant,
                None,
                "changed".into(),
                None,
                vec![],
                None,
            )
            .unwrap();
        std::fs::write(workspace.join("a.txt"), "after\n").unwrap();
        ctx.store
            .export_legacy_conversation_to_jsonl_v3(
                &history_id,
                &data.path().join("pi/sessions"),
                true,
            )
            .unwrap();
        Self {
            _data: data,
            ctx,
            workspace,
            history_id,
        }
    }

    fn approving_sink(&self) -> Arc<dyn EventSink> {
        let ctx = self.ctx.clone();
        Arc::new(move |event| {
            if let RunEvent::AskRequired(request) = event {
                ctx.resolve_ask_with_decision(
                    &request.request_id,
                    true,
                    None,
                    None,
                    &|_: RunEvent| {},
                )
                .unwrap();
            }
        })
    }

    async fn undo_redo(&self) {
        self.ctx.undo_turn(&self.history_id).await.unwrap();
        assert_eq!(
            std::fs::read_to_string(self.workspace.join("a.txt")).unwrap(),
            "before\n"
        );
        self.ctx.redo_turn(&self.history_id).await.unwrap();
        assert_eq!(
            std::fs::read_to_string(self.workspace.join("a.txt")).unwrap(),
            "after\n"
        );
    }
}

fn conversation(ctx: &AppContext, root: &Path) -> String {
    let conv = ctx
        .create_conversation(Some("terminal/history".into()), None, None)
        .unwrap();
    ctx.store
        .update_conversation_permission(&conv.id, PermissionMode::Yolo)
        .unwrap();
    ctx.bind_workspace(&conv.id, root.to_str()).unwrap();
    conv.id
}

fn launch(
    ctx: &Arc<AppContext>,
    conv: &str,
    id: &str,
    sink: Arc<dyn EventSink>,
    interactive: bool,
) -> JoinHandle<kernel::AppResult<Value>> {
    let ctx = ctx.clone();
    let req = json!({"execId":id,"conversationId":conv,"command":"printf terminal-ready; read value","timeoutSecs":20});
    let command = if interactive {
        json!({"cmd":"execute_interactive_terminal","args":{"req":req,"size":{"rows":24,"cols":80}}})
    } else {
        json!({"cmd":"execute_terminal_command","args":{"req":req}})
    };
    tokio::spawn(async move { ctx.dispatch_desktop(command, sink).await })
}

fn pending_sink() -> (
    Arc<dyn EventSink>,
    tokio::sync::mpsc::UnboundedReceiver<AskRequest>,
) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    (
        Arc::new(move |event| {
            if let RunEvent::AskRequired(request) = event {
                tx.send(request).unwrap();
            }
        }),
        rx,
    )
}

async fn wait_until(mut predicate: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !predicate() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

#[test]
fn pending_terminal_approval_blocks_undo_in_another_conversation_and_releases_on_cancel() {
    runtime().block_on(async {
        let fixture = Fixture::new().await;
        let terminal_id = conversation(&fixture.ctx, &fixture.workspace);
        fixture
            .ctx
            .store
            .update_conversation_permission(&terminal_id, PermissionMode::Collaborate)
            .unwrap();
        let (sink, mut asks) = pending_sink();
        let command = launch(&fixture.ctx, &terminal_id, "pending-terminal", sink, true);
        let ask = tokio::time::timeout(Duration::from_secs(5), asks.recv())
            .await
            .unwrap()
            .unwrap();
        let undo = fixture.ctx.undo_turn(&fixture.history_id).await;
        fixture
            .ctx
            .cancel_terminal_command("pending-terminal")
            .await
            .unwrap();
        assert!(command.await.unwrap().is_err());
        assert!(!fixture
            .ctx
            .list_pending_asks()
            .iter()
            .any(|item| item.request_id == ask.request_id));
        assert!(
            undo.is_err(),
            "undo changed a workspace while its terminal awaited approval"
        );
        assert_eq!(
            std::fs::read_to_string(fixture.workspace.join("a.txt")).unwrap(),
            "after\n"
        );
        fixture.undo_redo().await;
    });
}

fn active(ctx: &AppContext, id: &str) -> bool {
    ctx.workspace_host
        .as_ref()
        .unwrap()
        .terminal_sessions()
        .iter()
        .any(|session| session.exec_id == id)
}

#[test]
fn attached_child_folder_terminal_blocks_ancestor_undo_until_real_exit() {
    runtime().block_on(async {
        let fixture = Fixture::new().await;
        let child = fixture.workspace.join("child");
        std::fs::create_dir(&child).unwrap();
        let terminal_id = conversation(&fixture.ctx, &child);
        let sink = fixture.approving_sink();
        let command = launch(
            &fixture.ctx,
            &terminal_id,
            "child-terminal",
            sink.clone(),
            true,
        );
        wait_until(|| active(&fixture.ctx, "child-terminal")).await;
        let rejected = fixture.ctx.undo_turn(&fixture.history_id).await;
        assert!(rejected.unwrap_err().to_string().contains("terminal"));
        fixture
            .ctx
            .dispatch_desktop(
                json!({"cmd":"write_terminal","args":{"execId":"child-terminal","input":"done\n"}}),
                sink,
            )
            .await
            .unwrap();
        assert_eq!(command.await.unwrap().unwrap()["exitCode"], 0);
        assert!(!active(&fixture.ctx, "child-terminal"));
        fixture.undo_redo().await;
    });
}

#[test]
fn retained_terminal_keeps_redo_blocked_after_caller_disconnect_until_stopped() {
    runtime().block_on(async {
        let fixture = Fixture::new().await;
        fixture.ctx.undo_turn(&fixture.history_id).await.unwrap();
        let terminal_id = conversation(&fixture.ctx, &fixture.workspace);
        let sink = fixture.approving_sink();
        let command = launch(&fixture.ctx, &terminal_id, "retained-terminal", sink.clone(), true);
        wait_until(|| active(&fixture.ctx, "retained-terminal")).await;
        let kept = fixture.ctx.dispatch_desktop(json!({"cmd":"detach_terminal","args":{"execId":"retained-terminal"}}), sink.clone()).await.unwrap();
        assert_eq!(kept["detached"], true);
        command.abort();
        assert!(command.await.unwrap_err().is_cancelled());
        assert!(fixture.ctx.redo_turn(&fixture.history_id).await.unwrap_err().to_string().contains("terminal"));
        fixture.ctx.dispatch_desktop(json!({"cmd":"signal_terminal","args":{"execId":"retained-terminal","signal":"kill"}}), sink).await.unwrap();
        wait_until(|| fixture.ctx.background_tracker.list_tasks().iter().any(|task| task.task_id == "term:retained-terminal" && !task.cancellable)).await;
        fixture.ctx.redo_turn(&fixture.history_id).await.unwrap();
        assert_eq!(std::fs::read_to_string(fixture.workspace.join("a.txt")).unwrap(), "after\n");
        assert!(!active(&fixture.ctx, "retained-terminal"));
    });
}

#[test]
fn attached_caller_disconnect_releases_history_lease_after_cleanup() {
    runtime().block_on(async {
        let fixture = Fixture::new().await;
        let terminal_id = conversation(&fixture.ctx, &fixture.workspace);
        let command = launch(
            &fixture.ctx,
            &terminal_id,
            "abandoned-terminal",
            fixture.approving_sink(),
            true,
        );
        wait_until(|| active(&fixture.ctx, "abandoned-terminal")).await;
        command.abort();
        assert!(command.await.unwrap_err().is_cancelled());
        wait_until(|| {
            fixture
                .ctx
                .background_tracker
                .list_tasks()
                .iter()
                .any(|task| task.task_id == "term:abandoned-terminal" && !task.cancellable)
        })
        .await;
        assert!(!active(&fixture.ctx, "abandoned-terminal"));
        fixture.undo_redo().await;
    });
}

#[test]
fn queued_file_write_rechecks_pending_history_after_acquiring_workspace_lock() {
    runtime().block_on(async {
        let fixture = Fixture::new().await;
        let conv = fixture
            .ctx
            .store
            .get_conversation(&fixture.history_id)
            .unwrap();
        let root = conv.workspace_root.unwrap();
        let lock = fixture
            .ctx
            .workspace_write_locks
            .lock_key(&core::guard::workspace_files::workspace_write_lock_key(
                &root,
            ))
            .await;
        let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
        let read = fixture
            .ctx
            .dispatch_desktop(
                json!({
                    "cmd": "read_workspace_file",
                    "args": {"conversationId": fixture.history_id, "relPath": "a.txt"}
                }),
                sink.clone(),
            )
            .await
            .unwrap();
        let write = fixture.ctx.dispatch_desktop(
            json!({
                "cmd": "write_workspace_file",
                "args": {
                    "conversationId": fixture.history_id,
                    "relPath": "a.txt",
                    "content": "must not overwrite recovery\n",
                    "expectedRevision": read["revision"]
                }
            }),
            sink,
        );
        tokio::pin!(write);
        assert!(tokio::time::timeout(Duration::from_millis(20), &mut write)
            .await
            .is_err());
        let session = fixture
            .ctx
            .store
            .pi_session(&fixture.history_id)
            .unwrap()
            .unwrap();
        let cp = fixture
            .ctx
            .store
            .list_git_checkpoints(&fixture.history_id)
            .unwrap()
            .remove(0);
        let reference =
            drivers::workspace_git::checkpoint::checkpoint_ref(&fixture.history_id, 1, &cp.id);
        let record = store::UndoRecord {
            intent: kernel::UndoIntent {
                intent_id: "queued-write-recovery".into(),
                conversation_id: fixture.history_id.clone(),
                target_pi_entry_id: None,
                target_git_ref: reference.clone(),
                stage: kernel::UndoStage::Pending,
            },
            source_pi_entry_id: fixture
                .ctx
                .store
                .get_projection_cursor(&session.session_id)
                .unwrap()
                .unwrap()
                .last_entry_id,
            source_git_ref: reference,
            session_id: session.session_id,
            session_file: session.file,
            workspace_path: root,
            reverses_intent_id: None,
        };
        fixture.ctx.store.begin_undo_intent(&record).unwrap();
        drop(lock);
        let outcome = write.await;
        assert!(
            outcome.is_err(),
            "queued write bypassed a pending history operation"
        );
        assert_eq!(
            std::fs::read_to_string(fixture.workspace.join("a.txt")).unwrap(),
            "after\n"
        );
        assert_eq!(fixture.ctx.store.pending_undo_intents().unwrap().len(), 1);
        assert!(fixture
            .ctx
            .bind_workspace(&fixture.history_id, None)
            .is_err());
        assert!(fixture
            .ctx
            .delete_conversation(&fixture.history_id)
            .await
            .is_err());
        assert_eq!(fixture.ctx.store.pending_undo_intents().unwrap().len(), 1);
    });
}

#[test]
fn deleting_a_conversation_stops_its_retained_terminal_and_releases_the_workspace() {
    runtime().block_on(async {
        let fixture = Fixture::new().await;
        let terminal_id = conversation(&fixture.ctx, &fixture.workspace);
        let sink = fixture.approving_sink();
        let command = launch(
            &fixture.ctx,
            &terminal_id,
            "delete-terminal",
            sink.clone(),
            true,
        );
        wait_until(|| active(&fixture.ctx, "delete-terminal")).await;
        fixture
            .ctx
            .dispatch_desktop(
                json!({"cmd":"detach_terminal","args":{"execId":"delete-terminal"}}),
                sink,
            )
            .await
            .unwrap();
        command.abort();
        assert!(command.await.unwrap_err().is_cancelled());
        assert!(fixture.ctx.delete_conversation(&terminal_id).await.unwrap());
        assert!(fixture.ctx.store.get_conversation(&terminal_id).is_err());
        assert!(!active(&fixture.ctx, "delete-terminal"));
        fixture.undo_redo().await;
    });
}

#[test]
fn pipe_command_disconnect_waits_for_real_process_cleanup_before_releasing_history() {
    runtime().block_on(async {
        let fixture = Fixture::new().await;
        let terminal_id = conversation(&fixture.ctx, &fixture.workspace);
        let (ready, mut chunks) = tokio::sync::mpsc::unbounded_channel();
        let approving = fixture.approving_sink();
        let sink: Arc<dyn EventSink> = Arc::new(move |event: RunEvent| {
            if matches!(&event, RunEvent::TerminalStreamChunk(chunk) if chunk.chunk.contains("pipe-ready")) { ready.send(()).unwrap(); }
            approving.emit(event);
        });
        let owner = fixture.ctx.clone();
        let command = tokio::spawn(async move {
            owner.dispatch_desktop(json!({
                "cmd": "execute_terminal_command",
                "args": {"req": {
                    "execId": "pipe-terminal",
                    "conversationId": terminal_id,
                    "command": "sleep 60 & echo $! > child.pid; printf pipe-ready; wait",
                    "timeoutSecs": 20
                }}
            }), sink).await
        });
        tokio::time::timeout(Duration::from_secs(5), chunks.recv()).await.unwrap().unwrap();
        let pid: u32 = std::fs::read_to_string(fixture.workspace.join("child.pid")).unwrap().trim().parse().unwrap();
        assert!(fixture.ctx.undo_turn(&fixture.history_id).await.is_err());
        command.abort();
        assert!(command.await.unwrap_err().is_cancelled());
        wait_until(|| fixture.ctx.background_tracker.list_tasks().iter().any(|task| task.task_id == "term:pipe-terminal" && !task.cancellable)).await;
        assert!(!std::process::Command::new("kill").args(["-0", &pid.to_string()]).stderr(std::process::Stdio::null()).status().unwrap().success(), "pipe child survived completion");
        fixture.undo_redo().await;
    });
}
