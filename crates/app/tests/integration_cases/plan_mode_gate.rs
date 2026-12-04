//! 职责：`crates/app` 集成测试用例模块 `plan_mode_gate`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! GOV-017: a Plan-mode conversation is refused by the app's folder/commit commands and by the
//! core agent tool paths with the same rule id and the same user-facing message.

use std::fs;
use std::sync::Arc;

use app::Command;
use app::{AppContext, SecretBackendMode};
use core::guard::hooks::{run_pre_commit_hooks, HookExecutionContext};
use core::guard::{evaluate_mode_policy, AskGate, M5Action, ModePolicyContext, PermissionVerdict};
use kernel::{AppError, AppResult, Conversation, EventSink, PermissionMode, RunEvent};
use serde_json::{json, Value};
use store::SqliteStore;
use tokio::sync::watch;

async fn call(ctx: &AppContext, id: &str, name: &str, mut args: Value) -> AppResult<Value> {
    args["conversationId"] = json!(id);
    ctx.dispatch_raw(
        json!({"cmd": name, "args": args}),
        ctx.broadcast_sink(),
        true,
    )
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
                        skill_id: None,
                        workspace_root: None,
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

            let policy_ctx = ModePolicyContext {
                workspace_root: &root,
                mode: stored.permission_mode,
                config: &config,
                session_allowed_prefixes: &[],
                conversation_file_edits_granted: false,
            };
            let core_write = match evaluate_mode_policy(
                &policy_ctx,
                M5Action::WriteWorkspace {
                    path: std::path::Path::new("notes.txt"),
                },
            ) {
                PermissionVerdict::Deny { code, reason, .. } => {
                    AppError::coded(code, kernel::ErrorClass::UserFixable, reason)
                }
                other => panic!("expected Deny in Plan mode, got {other:?}"),
            };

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

fn git(dir: &std::path::Path, args: &[&str]) {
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
}

/// WS-01: rollback and single-file revert rewrite working-tree files, so Plan refuses them with the
/// same rule as any other file write, and outside Plan they wait for the same per-folder write lock.
#[test]
fn plan_mode_refuses_rollback_and_revert_and_both_wait_for_the_folder_write_lock() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let profile = tempfile::tempdir().expect("temporary profile");
            let root = profile.path().join("project");
            fs::create_dir(&root).expect("project folder");
            git(&root, &["init"]);
            git(&root, &["config", "user.name", "noexp-test"]);
            git(&root, &["config", "user.email", "test@noexp.local"]);
            fs::write(root.join("notes.txt"), "original\n").expect("seed file");
            git(&root, &["add", "-A"]);
            git(&root, &["commit", "-m", "seed"]);
            let ctx = AppContext::open_with_secret_mode(
                &profile.path().join("workspace.db"),
                SecretBackendMode::File,
            )
            .expect("open real SQLite");
            let created = ctx
                .dispatch(
                    Command::CreateConversation {
                        title: None,
                        active_model: None,
                        skill_id: None,
                        workspace_root: None,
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
                json!({"mode": "collaborate"}),
            )
            .await
            .expect("collaborate mode");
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
            fs::write(root.join("notes.txt"), "edited after the checkpoint\n").expect("edit");

            call(
                &ctx,
                &conv.id,
                "set_conversation_permission",
                json!({"mode": "plan"}),
            )
            .await
            .expect("plan mode");
            let rollback = call(
                &ctx,
                &conv.id,
                "rollback_checkpoint",
                json!({"checkpointId": checkpoint_id}),
            )
            .await
            .expect_err("Plan refuses rollback");
            let revert = call(
                &ctx,
                &conv.id,
                "revert_checkpoint_file",
                json!({"checkpointId": checkpoint_id, "filePath": "notes.txt"}),
            )
            .await
            .expect_err("Plan refuses single-file revert");
            assert_eq!(rollback.code(), "PRM-010", "rollback: {rollback}");
            assert_eq!(revert.code(), "PRM-010", "revert: {revert}");
            assert_eq!(
                fs::read_to_string(root.join("notes.txt")).unwrap(),
                "edited after the checkpoint\n"
            );

            call(
                &ctx,
                &conv.id,
                "set_conversation_permission",
                json!({"mode": "collaborate"}),
            )
            .await
            .expect("collaborate mode again");
            let bound = ctx.store.get_conversation(&conv.id).expect("conversation");
            let key = core::guard::workspace_files::workspace_write_lock_key(
                bound.workspace_root.as_deref().expect("bound folder"),
            );
            for (name, args) in [
                (
                    "revert_checkpoint_file",
                    json!({"checkpointId": checkpoint_id, "filePath": "notes.txt"}),
                ),
                (
                    "rollback_checkpoint",
                    json!({"checkpointId": checkpoint_id}),
                ),
            ] {
                fs::write(root.join("notes.txt"), "edited after the checkpoint\n")
                    .expect("edit again");
                let held = ctx.workspace_write_locks.lock_key(&key).await;
                let mut restore = std::pin::pin!(call(&ctx, &conv.id, name, args));
                assert!(
                    tokio::time::timeout(std::time::Duration::from_millis(300), &mut restore)
                        .await
                        .is_err(),
                    "{name} must wait while another writer holds the folder write lock"
                );
                assert_eq!(
                    fs::read_to_string(root.join("notes.txt")).unwrap(),
                    "edited after the checkpoint\n"
                );
                drop(held);
                restore
                    .await
                    .unwrap_or_else(|err| panic!("{name} after the lock is released: {err}"));
                assert_eq!(
                    fs::read_to_string(root.join("notes.txt")).unwrap(),
                    "original\n",
                    "{name}"
                );
            }
        });
}
