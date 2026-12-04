//! 职责：`crates/app` 集成测试用例模块 `project_task_creation`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! PORT-DESK-PROJECT: a conversation started from a workspace in the sidebar is bound to that
//! folder in the same SQLite transaction that creates it. A folder that cannot be bound fails the
//! command and leaves no conversation behind.

use app::{AppContext, SecretBackendMode};
use kernel::AppResult;
use serde_json::{json, Value};

async fn create(ctx: &AppContext, root: Option<&std::path::Path>) -> AppResult<Value> {
    let mut args = json!({"title": "New chat", "activeModel": null, "skillId": null});
    if let Some(root) = root {
        args["workspaceRoot"] = json!(root);
    }
    ctx.dispatch_raw(
        json!({"cmd": "create_conversation", "args": args}),
        ctx.broadcast_sink(),
        true,
    )
    .await
}

#[test]
fn a_conversation_created_in_a_workspace_is_bound_at_creation_and_a_bad_folder_creates_nothing() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let project = dir.path().join("selected project");
            std::fs::create_dir(&project).unwrap();
            let canonical = dunce::canonicalize(&project).unwrap();
            let db = dir.path().join("workspace.sqlite");
            let ctx = AppContext::open_with_secret_mode(&db, SecretBackendMode::File).unwrap();

            let bound = create(&ctx, Some(&project))
                .await
                .expect("create in workspace");
            assert_eq!(bound["workspaceRoot"], json!(canonical));
            let unbound = create(&ctx, None).await.expect("create without workspace");
            assert!(unbound["workspaceRoot"].is_null());

            std::fs::remove_dir(&project).unwrap();
            create(&ctx, Some(&project))
                .await
                .expect_err("a missing folder is refused");
            create(&ctx, Some(std::path::Path::new("relative/folder")))
                .await
                .expect_err("a relative path is refused");
            drop(ctx);

            let reopened = AppContext::open_with_secret_mode(&db, SecretBackendMode::File).unwrap();
            let listed = reopened.list_conversations(None).unwrap();
            assert_eq!(listed.len(), 2, "refused creations leave no conversation");
            let stored = listed
                .iter()
                .find(|c| c.id == bound["id"].as_str().unwrap())
                .unwrap();
            assert_eq!(stored.workspace_root.as_deref(), canonical.to_str());
        });
}

/// Creating in a folder and create-then-bind leave identical state: the same binding columns,
/// and the folder recorded as recently visited (the reviewer found the create path skipped it).
#[test]
fn creating_in_a_workspace_leaves_the_same_state_as_create_then_bind() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let first = dir.path().join("first project");
            let second = dir.path().join("second project");
            std::fs::create_dir(&first).unwrap();
            std::fs::create_dir(&second).unwrap();
            let ctx = AppContext::open_with_secret_mode(&dir.path().join("db.sqlite"), SecretBackendMode::File).unwrap();

            let created = create(&ctx, Some(&first)).await.expect("create in workspace");
            let created_id = created["id"].as_str().unwrap().to_owned();
            let canonical_first = dunce::canonicalize(&first).unwrap().to_string_lossy().into_owned();
            assert_eq!(ctx.store.recent_workspace_roots(12).unwrap(), vec![canonical_first.clone()]);

            let plain = create(&ctx, None).await.expect("create without workspace");
            let plain_id = plain["id"].as_str().unwrap().to_owned();
            ctx.dispatch_raw(
                json!({"cmd": "bind_workspace", "args": {"conversationId": plain_id, "workspaceRoot": second}}),
                ctx.broadcast_sink(), true,
            )
            .await
            .expect("bind after creation");
            let canonical_second = dunce::canonicalize(&second).unwrap().to_string_lossy().into_owned();
            assert_eq!(ctx.store.recent_workspace_roots(12).unwrap(), vec![canonical_second.clone(), canonical_first.clone()]);

            let in_workspace = ctx.store.get_conversation(&created_id).unwrap();
            let bound_later = ctx.store.get_conversation(&plain_id).unwrap();
            let binding = |c: &kernel::Conversation, root: &str| {
                assert_eq!(c.workspace_root.as_deref(), Some(root));
                (c.worktree_path.clone(), c.worktree_branch.clone(), c.workspace_owner_id.clone(), c.permission_mode, c.reasoning_effort)
            };
            assert_eq!(binding(&in_workspace, &canonical_first), binding(&bound_later, &canonical_second));
            assert_eq!(
                ctx.store.pending_workspace_root(&created_id).unwrap(),
                ctx.store.pending_workspace_root(&plain_id).unwrap()
            );
        });
}

/// Only an absent `workspaceRoot` means "no workspace"; a provided blank one is refused.
#[test]
fn a_blank_workspace_root_is_refused_and_creates_nothing() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let ctx = AppContext::open_with_secret_mode(&dir.path().join("db.sqlite"), SecretBackendMode::File).unwrap();
            for blank in ["", "   "] {
                let args = json!({"title": "New chat", "activeModel": null, "skillId": null, "workspaceRoot": blank});
                let err = ctx
                    .dispatch_raw(json!({"cmd": "create_conversation", "args": args}), ctx.broadcast_sink(), true)
                    .await
                    .expect_err("a blank folder is refused");
                assert!(matches!(err, kernel::AppError::InvalidInput(_)), "blank {blank:?} gave {err:?}");
            }
            assert!(ctx.list_conversations(None).unwrap().is_empty(), "refused creations leave no conversation");
            assert!(ctx.store.recent_workspace_roots(12).unwrap().is_empty());
        });
}
