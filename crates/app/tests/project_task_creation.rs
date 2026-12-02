//! PORT-DESK-PROJECT: a conversation started from a workspace in the sidebar is bound to that
//! folder in the same SQLite insert that creates it. A folder that cannot be bound fails the
//! command and leaves no conversation behind.

use app::{AppContext, SecretBackendMode};
use kernel::AppResult;
use serde_json::{json, Value};

async fn create(ctx: &AppContext, root: Option<&std::path::Path>) -> AppResult<Value> {
    let mut args = json!({"title": "New chat", "activeModel": null, "skillId": null});
    if let Some(root) = root {
        args["workspaceRoot"] = json!(root);
    }
    ctx.dispatch_raw(json!({"cmd": "create_conversation", "args": args}), ctx.broadcast_sink())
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

            let bound = create(&ctx, Some(&project)).await.expect("create in workspace");
            assert_eq!(bound["workspaceRoot"], json!(canonical));
            let unbound = create(&ctx, None).await.expect("create without workspace");
            assert!(unbound["workspaceRoot"].is_null());

            std::fs::remove_dir(&project).unwrap();
            create(&ctx, Some(&project)).await.expect_err("a missing folder is refused");
            create(&ctx, Some(std::path::Path::new("relative/folder")))
                .await
                .expect_err("a relative path is refused");
            drop(ctx);

            let reopened = AppContext::open_with_secret_mode(&db, SecretBackendMode::File).unwrap();
            let listed = reopened.list_conversations(None).unwrap();
            assert_eq!(listed.len(), 2, "refused creations leave no conversation");
            let stored = listed.iter().find(|c| c.id == bound["id"].as_str().unwrap()).unwrap();
            assert_eq!(stored.workspace_root.as_deref(), canonical.to_str());
        });
}
