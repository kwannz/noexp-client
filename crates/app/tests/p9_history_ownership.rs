//! 职责：用真实 Git、SQLite 和 JSONL 验证撤销只使用属于当前用户回合的检查点。
//! 边界与依赖：通过 AppContext 和实际存储接口构造旧历史；所有文件、密钥和仓库位于临时目录。
//! 核心不变量：同名检查点不能替代明确归属；拒绝不改文件和历史，已绑定及只读回合仍可撤销重做。

use app::{AppContext, SecretBackendMode};
use kernel::{GitCheckpoint, MessageRole, PermissionMode, RunItem};
use serde_json::json;
use std::path::PathBuf;

struct History {
    data: tempfile::TempDir,
    workspace: PathBuf,
    ctx: AppContext,
    conversation: String,
}

#[derive(Clone, Copy)]
enum Alternative {
    Branch,
    Retry,
}

impl History {
    fn new() -> Self {
        let data = tempfile::tempdir().unwrap();
        let workspace = data.path().join("workspace");
        std::fs::create_dir(&workspace).unwrap();
        for args in [
            vec!["init", "--quiet", "--initial-branch=history-base"],
            vec!["config", "user.name", "History test"],
            vec!["config", "user.email", "history@example.invalid"],
        ] {
            assert!(std::process::Command::new("git")
                .args(args)
                .current_dir(&workspace)
                .status()
                .unwrap()
                .success());
        }
        std::fs::write(workspace.join("state.txt"), "before\n").unwrap();
        for args in [
            vec!["add", "state.txt"],
            vec!["commit", "--quiet", "-m", "base"],
        ] {
            assert!(std::process::Command::new("git")
                .args(args)
                .current_dir(&workspace)
                .status()
                .unwrap()
                .success());
        }
        let ctx =
            AppContext::open_with_secret_mode(data.path().join("app.db"), SecretBackendMode::File)
                .unwrap();
        let conversation = ctx.create_conversation(None, None, None).unwrap().id;
        ctx.store
            .update_conversation_permission(&conversation, PermissionMode::Yolo)
            .unwrap();
        ctx.bind_workspace(&conversation, workspace.to_str())
            .unwrap();
        Self {
            data,
            workspace,
            ctx,
            conversation,
        }
    }

    fn message(&self, parent: Option<&str>, role: MessageRole, content: &str) -> String {
        self.ctx
            .store
            .add_message_branch(
                &self.conversation,
                parent.map(str::to_owned),
                role,
                None,
                content.into(),
                None,
                vec![],
                None,
            )
            .unwrap()
            .id
    }

    async fn checkpoint(&self, user: Option<&str>, turn: u32) -> GitCheckpoint {
        let cp = drivers::workspace_git::create_turn_checkpoint(
            &self.conversation,
            self.workspace.to_str().unwrap(),
            turn,
            &format!("Turn {turn}"),
        )
        .await
        .unwrap();
        self.ctx.store.save_git_checkpoint(&cp).unwrap();
        if let Some(user) = user {
            self.ctx
                .store
                .bind_turn_checkpoint(&self.conversation, user, &cp.id)
                .unwrap();
        }
        cp
    }

    fn write_turn(&self, user: &str, content: &str) -> String {
        let reply = self.message(Some(user), MessageRole::Assistant, content);
        let call_id = format!("write-{reply}");
        self.ctx
            .store
            .append_run_item(
                &reply,
                &reply,
                1,
                &RunItem::FunctionCall {
                    call_id: call_id.clone(),
                    name: "write".into(),
                    arguments: json!({ "path": "state.txt", "content": content }).to_string(),
                },
            )
            .unwrap();
        std::fs::write(self.workspace.join("state.txt"), content).unwrap();
        self.ctx
            .store
            .append_run_item(
                &reply,
                &reply,
                1,
                &RunItem::FunctionCallOutput {
                    call_id,
                    output: "Saved state.txt".into(),
                },
            )
            .unwrap();
        reply
    }

    fn export(&self) -> PathBuf {
        self.ctx
            .store
            .export_legacy_conversation_to_jsonl_v3(
                &self.conversation,
                &self.data.path().join("pi/sessions"),
                true,
            )
            .unwrap()
            .jsonl_path
    }

    fn path(&self) -> Vec<String> {
        self.ctx
            .store
            .get_active_path(&self.conversation)
            .unwrap()
            .into_iter()
            .map(|node| node.id)
            .collect()
    }

    async fn alternatives(alternative: Alternative, mapped: bool) -> Self {
        let history = Self::new();
        let root = history.message(None, MessageRole::User, "Inspect the workspace");
        let parent = history.message(Some(&root), MessageRole::Assistant, "Ready");
        let user = history.message(Some(&parent), MessageRole::User, "First change");
        let first_cp = history.checkpoint(mapped.then_some(user.as_str()), 2).await;
        history.write_turn(&user, "after first\n");
        let other_user = match alternative {
            Alternative::Branch => {
                history.message(Some(&parent), MessageRole::User, "Other branch")
            }
            Alternative::Retry => user.clone(),
        };
        let other_cp = history
            .checkpoint(mapped.then_some(other_user.as_str()), 2)
            .await;
        history.write_turn(&other_user, "after alternative\n");
        assert_eq!(first_cp.label, other_cp.label);
        assert_ne!(first_cp.snapshot_ref, other_cp.snapshot_ref);
        if matches!(alternative, Alternative::Branch) {
            history
                .ctx
                .switch_branch(&history.conversation, &parent, &user)
                .unwrap();
        }
        history.export();
        history
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

async fn refuses_unmapped(alternative: Alternative) {
    let history = History::alternatives(alternative, false).await;
    let path = history.path();
    let file = std::fs::read(history.workspace.join("state.txt")).unwrap();
    let index = std::fs::read(history.workspace.join(".git/index")).unwrap();
    let head = std::fs::read(history.workspace.join(".git/refs/heads/history-base")).unwrap();
    let session = history
        .ctx
        .store
        .pi_session(&history.conversation)
        .unwrap()
        .unwrap();
    let jsonl = std::fs::read(&session.file).unwrap();
    let checkpoint_count = history
        .ctx
        .store
        .list_git_checkpoints(&history.conversation)
        .unwrap()
        .len();
    let result = history.ctx.undo_turn(&history.conversation).await;
    assert!(
        result.is_err(),
        "Unmapped history must be refused; got {result:?}, workspace is now {:?}",
        std::fs::read_to_string(history.workspace.join("state.txt")).unwrap()
    );
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("Restore a saved checkpoint explicitly"));
    assert_eq!(
        std::fs::read(history.workspace.join("state.txt")).unwrap(),
        file
    );
    assert_eq!(
        std::fs::read(history.workspace.join(".git/index")).unwrap(),
        index
    );
    assert_eq!(
        std::fs::read(history.workspace.join(".git/refs/heads/history-base")).unwrap(),
        head
    );
    assert_eq!(history.path(), path);
    assert_eq!(std::fs::read(&session.file).unwrap(), jsonl);
    assert_eq!(
        history
            .ctx
            .store
            .list_git_checkpoints(&history.conversation)
            .unwrap()
            .len(),
        checkpoint_count
    );
    assert!(history.ctx.store.pending_undo_intents().unwrap().is_empty());
}

#[test]
fn unmapped_legacy_branch_cannot_borrow_a_later_branches_checkpoint() {
    runtime().block_on(refuses_unmapped(Alternative::Branch));
}

#[test]
fn unmapped_legacy_retry_cannot_borrow_a_later_attempts_checkpoint() {
    runtime().block_on(refuses_unmapped(Alternative::Retry));
}

#[test]
fn mapped_branches_and_retries_restore_the_original_turn_checkpoint() {
    runtime().block_on(async {
        for alternative in [Alternative::Branch, Alternative::Retry] {
            let history = History::alternatives(alternative, true).await;
            let path = history.path();
            let index = std::fs::read(history.workspace.join(".git/index")).unwrap();
            history.ctx.undo_turn(&history.conversation).await.unwrap();
            assert_eq!(
                std::fs::read_to_string(history.workspace.join("state.txt")).unwrap(),
                "before\n"
            );
            assert_eq!(history.path().len(), 2);
            history.ctx.redo_turn(&history.conversation).await.unwrap();
            assert_eq!(
                std::fs::read_to_string(history.workspace.join("state.txt")).unwrap(),
                "after alternative\n"
            );
            assert_eq!(history.path(), path);
            assert_eq!(
                std::fs::read(history.workspace.join(".git/index")).unwrap(),
                index
            );
        }
    });
}

#[test]
fn read_only_turn_ignores_unrelated_checkpoint_and_preserves_workspace_on_undo_redo() {
    runtime().block_on(async {
        let history = History::new();
        let user = history.message(None, MessageRole::User, "Read state.txt");
        let reply = history.message(Some(&user), MessageRole::Assistant, "before");
        history
            .ctx
            .store
            .append_run_item(
                &reply,
                &reply,
                1,
                &RunItem::FunctionCall {
                    call_id: "read-state".into(),
                    name: "read".into(),
                    arguments: json!({"path":"state.txt"}).to_string(),
                },
            )
            .unwrap();
        let content = std::fs::read_to_string(history.workspace.join("state.txt")).unwrap();
        history
            .ctx
            .store
            .append_run_item(
                &reply,
                &reply,
                1,
                &RunItem::FunctionCallOutput {
                    call_id: "read-state".into(),
                    output: content,
                },
            )
            .unwrap();
        history.checkpoint(None, 1).await;
        std::fs::write(history.workspace.join("state.txt"), "manual edit\n").unwrap();
        history.export();
        let path = history.path();
        history.ctx.undo_turn(&history.conversation).await.unwrap();
        assert!(history.path().is_empty());
        assert_eq!(
            std::fs::read_to_string(history.workspace.join("state.txt")).unwrap(),
            "manual edit\n"
        );
        history.ctx.redo_turn(&history.conversation).await.unwrap();
        assert_eq!(history.path(), path);
        assert_eq!(
            std::fs::read_to_string(history.workspace.join("state.txt")).unwrap(),
            "manual edit\n"
        );
    });
}
