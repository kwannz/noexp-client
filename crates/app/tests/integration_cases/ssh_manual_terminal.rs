//! 职责：`crates/app` 集成测试用例模块 `ssh_manual_terminal`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! SSH-01-UI: the remote terminal (`execute_ssh_command`) obeys the conversation it runs for,
//! and a conversation's server binding is part of the conversation record.
//! Driven against a temporary loopback sshd and a real SQLite file.

use std::{path::Path, sync::Arc, time::Duration};

use crate::local_sshd::LocalSshd;
use app::{AppContext, Command};
use drivers::EgoLiteDriver;
use kernel::{
    AppError, BackgroundTaskKind, BackgroundTaskStatus, EventSink, PermissionMode, SshExecRequest,
};
use net::HttpModelClient;
use store::{SecretBackendMode, SqliteStore};

fn context(dir: &Path, server: &LocalSshd) -> AppContext {
    let store = Arc::new(
        SqliteStore::open_with_secret_mode(dir.join("manual.db"), SecretBackendMode::File).unwrap(),
    );
    AppContext::with_ports_and_dirs(
        store,
        HttpModelClient::production().expect("HTTP transport"),
        Arc::new(EgoLiteDriver::default()),
        Arc::new(server.executor()),
        dir.join("palaces"),
        dir,
    )
    .unwrap()
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

#[test]
fn plan_mode_conversation_cannot_run_mutating_commands_from_the_remote_terminal() {
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let server = LocalSshd::start(dir.path());
        let ctx = context(dir.path(), &server);
        let sink: Arc<dyn EventSink> = Arc::new(|_| {});
        let mut host = server.host();
        host.read_only_mode = false;
        let saved = ctx.save_ssh_profile(&host, sink.as_ref()).await.unwrap();
        ctx.connect_ssh_profile(&saved.id, false, sink.as_ref())
            .await
            .unwrap();
        let conversation = ctx
            .store
            .create_conversation(Some("Plan on a server".into()), None, None)
            .unwrap();
        ctx.set_conversation_permission(&conversation.id, PermissionMode::Plan)
            .await
            .unwrap();

        let marker = dir.path().join("plan-mode-marker");
        let quoted = marker.to_string_lossy().replace('\'', "'\\''");
        let request = |command: String| SshExecRequest {
            conversation_id: Some(conversation.id.clone()),
            profile_id: saved.id.clone(),
            command,
            exec_id: None,
        };
        let denied = ctx
            .execute_ssh_command(request(format!("touch '{quoted}'")), sink.as_ref())
            .await
            .expect_err("Plan mode is read-only on a server too");
        assert_eq!(denied.code(), "PRM-013", "{denied}");
        assert!(
            !marker.exists(),
            "the mutating command never reached the host"
        );

        let read = ctx
            .execute_ssh_command(request("pwd".into()), sink.as_ref())
            .await
            .unwrap();
        assert_eq!(
            read.exit_code, 0,
            "read-only inspection stays allowed in Plan"
        );

        ctx.set_conversation_permission(&conversation.id, PermissionMode::Collaborate)
            .await
            .unwrap();
        let written = ctx
            .execute_ssh_command(request(format!("touch '{quoted}'")), sink.as_ref())
            .await
            .unwrap();
        assert_eq!(written.exit_code, 0);
        assert!(marker.exists(), "Collaborate runs the same command");

        let missing = ctx
            .execute_ssh_command(
                SshExecRequest {
                    conversation_id: Some("no-such-conversation".into()),
                    profile_id: saved.id.clone(),
                    command: "pwd".into(),
                    exec_id: None,
                },
                sink.as_ref(),
            )
            .await
            .expect_err("an unknown conversation is an error, not a default mode");
        assert!(
            matches!(missing, kernel::AppError::NotFound(_)),
            "{missing}"
        );
        ctx.disconnect_ssh_profile(&saved.id, sink.as_ref())
            .await
            .unwrap();
    });
}

#[test]
fn stop_cancels_exactly_the_remote_command_it_belongs_to() {
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let server = LocalSshd::start(dir.path());
        let ctx = context(dir.path(), &server);
        let sink: Arc<dyn EventSink> = Arc::new(|_| {});
        let mut host = server.host();
        host.read_only_mode = false;
        let saved = ctx.save_ssh_profile(&host, sink.as_ref()).await.unwrap();
        ctx.connect_ssh_profile(&saved.id, false, sink.as_ref())
            .await
            .unwrap();
        let conversation = ctx
            .store
            .create_conversation(Some("Two identical commands".into()), None, None)
            .unwrap();

        // Same conversation, same host, same command text: only the exec id tells them apart.
        let ready = dir.path().join("remote-ready");
        let ready_path = ready.to_string_lossy().replace('\'', "'\\''");
        let command = format!(
            "printf '%s\\n' \"$$\" >> '{ready_path}'; i=0; while [ \"$(wc -l < '{ready_path}')\" -lt 2 ]; do i=$((i+1)); [ \"$i\" -lt 500 ] || exit 79; sleep 0.01; done; sleep 2; echo finished"
        );
        let start = |exec_id: &str| {
            let (ctx, sink) = (ctx.clone(), Arc::clone(&sink));
            let req = SshExecRequest {
                conversation_id: Some(conversation.id.clone()),
                profile_id: saved.id.clone(),
                command: command.clone(),
                exec_id: Some(exec_id.to_string()),
            };
            tokio::spawn(async move { ctx.execute_ssh_command(req, sink.as_ref()).await })
        };
        let first = start("term-first");
        let second = start("term-second");
        tokio::time::timeout(Duration::from_secs(5), async {
            while ctx
                .list_background_tasks()
                .unwrap()
                .iter()
                .filter(|t| {
                    t.kind == BackgroundTaskKind::Ssh && t.status == BackgroundTaskStatus::Running
                })
                .count()
                < 2
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("both remote commands run as tracked tasks");
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let pids: std::collections::HashSet<u32> = std::fs::read_to_string(&ready)
                    .unwrap_or_default()
                    .lines()
                    .map(|pid| pid.parse().expect("real remote shell PID"))
                    .collect();
                if pids.len() == 2 { break; }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }).await.expect("both real remote commands reach their execution barrier before Stop");

        assert!(
            ctx.cancel_terminal_command("term-second").await.unwrap(),
            "Stop reaches the second command"
        );
        let stopped = tokio::time::timeout(Duration::from_secs(3), second)
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(&stopped, Err(AppError::Cancelled(message)) if message.contains("the remote command was stopped")),
            "{stopped:?}"
        );
        let kept = tokio::time::timeout(Duration::from_secs(5), first)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(
            (kept.exit_code, kept.stdout.as_str()),
            (0, "finished\n"),
            "the other command was not touched"
        );

        let duplicate = start("term-dup");
        tokio::time::timeout(Duration::from_secs(5), async {
            while !ctx
                .list_background_tasks()
                .unwrap()
                .iter()
                .any(|t| t.status == BackgroundTaskStatus::Running)
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let reused = start("term-dup")
            .await
            .unwrap()
            .expect_err("a running exec id is not reused");
        assert!(matches!(reused, AppError::InvalidInput(_)), "{reused}");
        assert!(duplicate.await.unwrap().is_ok());
        assert!(!ctx.cancel_terminal_command("term-unknown").await.unwrap());
        ctx.disconnect_ssh_profile(&saved.id, sink.as_ref())
            .await
            .unwrap();
    });
}

#[test]
fn stop_while_a_remote_command_awaits_approval_cancels_it_and_it_never_runs() {
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let server = LocalSshd::start(dir.path());
        let ctx = context(dir.path(), &server);
        let resolved = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = Arc::clone(&resolved);
        let sink: Arc<dyn EventSink> = Arc::new(move |event: kernel::RunEvent| {
            if let kernel::RunEvent::AskResolved(ask) = event {
                seen.lock().unwrap().push((ask.request_id, ask.approved));
            }
        });
        // Read-only host: a command writing a file needs the user's confirmation first.
        let saved = ctx
            .save_ssh_profile(&server.host(), sink.as_ref())
            .await
            .unwrap();
        assert!(saved.read_only_mode);
        ctx.connect_ssh_profile(&saved.id, true, sink.as_ref())
            .await
            .unwrap();
        let conversation = ctx
            .store
            .create_conversation(Some("Stop before approval".into()), None, None)
            .unwrap();
        ctx.set_conversation_permission(&conversation.id, PermissionMode::Collaborate)
            .await
            .unwrap();
        let marker = dir.path().join("approved-later");
        let quoted = marker.to_string_lossy().replace('\'', "'\\''");
        let req = SshExecRequest {
            conversation_id: Some(conversation.id.clone()),
            profile_id: saved.id.clone(),
            command: format!("echo ran > '{quoted}'"),
            exec_id: Some("term-awaiting".into()),
        };
        let running = {
            let (ctx, sink) = (ctx.clone(), Arc::clone(&sink));
            tokio::spawn(async move { ctx.execute_ssh_command(req, sink.as_ref()).await })
        };
        let ask = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(ask) = ctx.list_pending_asks().into_iter().next() {
                    return ask;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the command waits for confirmation");

        assert!(
            ctx.cancel_terminal_command("term-awaiting").await.unwrap(),
            "Stop reaches a command awaiting approval"
        );
        let outcome = tokio::time::timeout(Duration::from_secs(3), running)
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(&outcome, Err(AppError::Cancelled(msg)) if msg.contains("did not run")),
            "{outcome:?}"
        );
        assert!(
            ctx.list_pending_asks().is_empty(),
            "the confirmation is withdrawn"
        );
        assert_eq!(
            resolved.lock().unwrap().as_slice(),
            &[(ask.request_id.clone(), false)],
            "the open card is closed"
        );
        assert!(
            !ctx.resolve_approval(&ask.request_id, true, None, sink.as_ref())
                .unwrap(),
            "approving afterwards resolves nothing"
        );
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(
            !marker.exists(),
            "the stopped command never ran on the host"
        );
        let task = ctx
            .list_background_tasks()
            .unwrap()
            .into_iter()
            .find(|t| t.task_id == "ssh:term-awaiting")
            .unwrap();
        assert_eq!(task.status, BackgroundTaskStatus::Cancelled);
        assert!(
            !ctx.cancel_terminal_command("term-awaiting").await.unwrap(),
            "nothing is left to stop"
        );
        ctx.disconnect_ssh_profile(&saved.id, sink.as_ref())
            .await
            .unwrap();
    });
}

#[test]
fn conversation_server_binding_is_stored_with_the_conversation_and_survives_a_restart() {
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let server = LocalSshd::start(dir.path());
        let sink: Arc<dyn EventSink> = Arc::new(|_| {});
        let bind = |ctx: &AppContext, conversation_id: &str, profile_id: Option<&str>| {
            let command = Command::BindConversationSsh {
                conversation_id: conversation_id.to_string(),
                profile_id: profile_id.map(str::to_string),
            };
            let (ctx, sink) = (ctx.clone(), Arc::clone(&sink));
            async move { ctx.dispatch(command, sink).await }
        };
        let (conversation, profile) = {
            let ctx = context(dir.path(), &server);
            let saved = ctx
                .save_ssh_profile(&server.host(), sink.as_ref())
                .await
                .unwrap();
            let conversation = ctx
                .store
                .create_conversation(Some("Bound to a server".into()), None, None)
                .unwrap();
            assert_eq!(
                ctx.store
                    .get_conversation(&conversation.id)
                    .unwrap()
                    .ssh_profile_id,
                None,
                "a new conversation is local"
            );
            let bound = bind(&ctx, &conversation.id, Some(&saved.id)).await.unwrap();
            assert_eq!(bound["sshProfileId"], saved.id.as_str(), "{bound}");
            let unknown = bind(&ctx, &conversation.id, Some("no-such-server"))
                .await
                .expect_err("only a saved server can be bound");
            assert!(matches!(unknown, AppError::NotFound(_)), "{unknown}");
            let missing = bind(&ctx, "no-such-conversation", Some(&saved.id))
                .await
                .expect_err("only an existing conversation can be bound");
            assert!(matches!(missing, AppError::NotFound(_)), "{missing}");
            (conversation.id, saved.id)
        };

        // A restart (a fresh context on the same SQLite file) still knows the binding.
        let ctx = context(dir.path(), &server);
        assert_eq!(
            ctx.store
                .get_conversation(&conversation)
                .unwrap()
                .ssh_profile_id
                .as_deref(),
            Some(profile.as_str())
        );
        let listed = ctx.store.list_conversations(None).unwrap();
        assert_eq!(
            listed
                .iter()
                .find(|c| c.id == conversation)
                .unwrap()
                .ssh_profile_id
                .as_deref(),
            Some(profile.as_str())
        );

        let local = bind(&ctx, &conversation, None).await.unwrap();
        assert!(local["sshProfileId"].is_null(), "{local}");
        assert_eq!(
            ctx.store
                .get_conversation(&conversation)
                .unwrap()
                .ssh_profile_id,
            None
        );

        bind(&ctx, &conversation, Some(&profile)).await.unwrap();
        assert!(ctx.delete_ssh_profile(&profile).await.unwrap());
        assert_eq!(
            ctx.store
                .get_conversation(&conversation)
                .unwrap()
                .ssh_profile_id,
            None,
            "deleting the server makes the conversation local"
        );
    });
}

#[test]
fn choosing_a_local_folder_leaves_the_server_in_the_same_step_or_changes_nothing() {
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let server = LocalSshd::start(dir.path());
        let ctx = context(dir.path(), &server);
        let sink: Arc<dyn EventSink> = Arc::new(|_| {});
        let saved = ctx
            .save_ssh_profile(&server.host(), sink.as_ref())
            .await
            .unwrap();
        let first = dir.path().join("first folder");
        std::fs::create_dir(&first).unwrap();
        let conversation = ctx
            .store
            .create_conversation(Some("Local then server".into()), None, None)
            .unwrap();
        ctx.bind_workspace(&conversation.id, Some(first.to_str().unwrap()))
            .unwrap();
        ctx.bind_conversation_ssh(&conversation.id, Some(&saved.id))
            .await
            .unwrap();
        let before = ctx.store.get_conversation(&conversation.id).unwrap();

        // The chosen folder disappeared before it was bound: nothing changes, the server stays.
        let gone = dir.path().join("gone");
        let failed = ctx
            .bind_workspace(&conversation.id, Some(gone.to_str().unwrap()))
            .expect_err("a missing folder cannot be bound");
        assert!(!failed.to_string().is_empty());
        let after_failure = ctx.store.get_conversation(&conversation.id).unwrap();
        assert_eq!(
            after_failure.ssh_profile_id.as_deref(),
            Some(saved.id.as_str()),
            "still on the server"
        );
        assert_eq!(
            after_failure.workspace_root, before.workspace_root,
            "still the previous folder"
        );

        let second = dir.path().join("second folder");
        std::fs::create_dir(&second).unwrap();
        let bound = ctx
            .bind_workspace(&conversation.id, Some(second.to_str().unwrap()))
            .unwrap();
        assert!(bound.cleanup_error.is_none());
        assert_eq!(
            bound.conversation.ssh_profile_id, None,
            "choosing a local folder makes the conversation local"
        );
        assert_eq!(
            ctx.store
                .get_conversation(&conversation.id)
                .unwrap()
                .ssh_profile_id,
            None
        );
        assert_ne!(bound.conversation.workspace_root, before.workspace_root);
    });
}
