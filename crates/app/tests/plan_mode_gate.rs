//! GOV-017: a Plan-mode conversation is refused by the app's folder/commit commands and by the
//! core agent tool paths with the same rule id and the same user-facing message.

use std::fs;
use std::sync::Arc;

use app::{AppContext, SecretBackendMode};
use core::guard::AskGate;
use core::run::hooks::{run_pre_commit_hooks, HookExecutionContext};
use core::tools::{execute_workspace_write_file, WorkspaceToolContext, WorkspaceWriteArgs};
use kernel::{AppError, AppResult, Conversation, EventSink, PermissionMode, RunEvent};
use app::Command;
use serde_json::{json, Value};
use store::SqliteStore;
use tokio::sync::watch;

async fn call(ctx: &AppContext, id: &str, name: &str, mut args: Value) -> AppResult<Value> {
    args["conversationId"] = json!(id);
    ctx.dispatch_raw(json!({"cmd": name, "args": args}), ctx.broadcast_sink())
        .await
}

fn same_rule(app_err: &AppError, core_err: &AppError, code: &str) {
    assert_eq!(app_err.code(), code, "app path: {app_err}");
    assert_eq!(core_err.code(), code, "core path: {core_err}");
    assert_eq!(app_err.detail(), core_err.detail());
}

#[test]
fn plan_mode_write_and_commit_are_refused_identically_by_app_and_core() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let profile = tempfile::tempdir().expect("temporary profile");
            let root = profile.path().join("project");
            fs::create_dir(&root).expect("project folder");
            fs::write(root.join("notes.txt"), "original\n").expect("seed file");
            let db = profile.path().join("workspace.db");
            let ctx = AppContext::open_with_secret_mode(&db, SecretBackendMode::File)
                .expect("open real SQLite");
            let created = ctx
                .dispatch(
                    Command::CreateConversation {
                        title: None,
                        active_model: None,
                        skill_id: None, workspace_root: None,
                    },
                    ctx.broadcast_sink(),
                )
                .await
                .expect("create conversation");
            let conv: Conversation = serde_json::from_value(created).expect("conversation");
            call(
                &ctx,
                &conv.id,
                "bind_workspace",
                json!({"workspaceRoot": root}),
            )
            .await
            .expect("bind folder");
            call(
                &ctx,
                &conv.id,
                "set_conversation_permission",
                json!({"mode": "plan"}),
            )
            .await
            .expect("plan mode");

            let app_write = call(
                &ctx,
                &conv.id,
                "write_workspace_file",
                json!({"relPath": "notes.txt", "content": "changed\n"}),
            )
            .await
            .expect_err("app refuses Plan write");
            let app_commit = call(
                &ctx,
                &conv.id,
                "commit_workspace_changes",
                json!({"subject": "change", "files": ["notes.txt"]}),
            )
            .await
            .expect_err("app refuses Plan commit");

            let store = SqliteStore::open(&db).expect("reopen the same SQLite file");
            let stored = store
                .get_conversation(&conv.id)
                .expect("stored conversation");
            assert_eq!(stored.permission_mode, PermissionMode::Plan);
            let config = store.get_config().expect("config");
            let gate = AskGate::new();
            let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
            let (_cancel, cancel_rx) = watch::channel(false);

            let tool_ctx = WorkspaceToolContext {
                workspace_root: &root,
                conversation_id: &conv.id,
                run_id: "gov-017",
                permission_mode: stored.permission_mode,
                config: &config,
                store: &store,
                ask_gate: &gate,
                workspace_host: None,
                sink: Arc::clone(&sink),
                cancel_rx: cancel_rx.clone(),
            };
            let core_write = execute_workspace_write_file(
                &tool_ctx,
                WorkspaceWriteArgs {
                    path: "notes.txt".into(),
                    content: "changed\n".into(),
                },
            )
            .await
            .expect_err("core tool refuses Plan write");

            let hook_ctx = HookExecutionContext {
                workspace_root: &root,
                data_dir: Some(profile.path()),
                conversation_id: &conv.id,
                run_id: "gov-017",
                permission_mode: stored.permission_mode,
                config: &config,
                store: &store,
                ask_gate: &gate,
                workspace_host: None,
                sink,
                cancel_rx,
            };
            let core_commit = run_pre_commit_hooks(&hook_ctx, &["notes.txt".to_string()])
                .await
                .expect_err("core pre_commit refuses Plan");

            same_rule(&app_write, &core_write, "PRM-010");
            same_rule(&app_commit, &core_commit, "PRM-012");
            assert_eq!(
                fs::read_to_string(root.join("notes.txt")).unwrap(),
                "original\n"
            );
        });
}
