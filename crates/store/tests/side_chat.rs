use kernel::{MessageRole, PermissionMode, ReasoningEffort, Store, WorkspaceProvisionStep};
use serde_json::json;
use store::{SecretBackendMode, SqliteStore, TreeEngine};

fn create_directory(path: &str, step: WorkspaceProvisionStep) -> kernel::AppResult<()> {
    // Exercise both storage callbacks with real directory operations.
    let receipt = std::path::Path::new(path).join("receipt");
    match step {
        WorkspaceProvisionStep::Publish(_) => {
            std::fs::create_dir(path)?;
            std::fs::create_dir(receipt)?;
        }
        WorkspaceProvisionStep::RemoveReceipt(_) | WorkspaceProvisionStep::Discard(_) => {
            std::fs::remove_dir(receipt)?
        }
    }
    Ok(())
}

#[test]
fn fork_persists_its_source_without_later_summary_or_broader_permissions() {
    let temp = tempfile::tempdir().expect("profile");
    let db = temp.path().join("chat.sqlite3");
    let project = temp.path().join("existing");
    std::fs::create_dir(&project).expect("existing directory");
    std::fs::write(project.join("kept.txt"), "original project").expect("file");
    let store = SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).expect("store");
    let tree = TreeEngine::new(store.clone());
    let parent = store
        .create_conversation(Some("Parent".into()), None, None)
        .expect("parent");
    let early = tree
        .add_message_branch(
            &parent.id,
            None,
            MessageRole::User,
            None,
            "EARLY_REFERENCE".into(),
            None,
            vec![],
            None,
        )
        .expect("early");
    tree.add_message_branch(
        &parent.id,
        Some(early.id.clone()),
        MessageRole::Assistant,
        None,
        "LATER_FACT".into(),
        None,
        vec![],
        None,
    )
    .expect("later");
    store
        .update_conversation_meta(
            &parent.id,
            None,
            None,
            None,
            Some(Some("LATER_FACT in parent summary")),
        )
        .expect("summary");
    store
        .update_conversation_permission(&parent.id, PermissionMode::Plan)
        .expect("permission");
    store
        .update_conversation_reasoning_effort(&parent.id, ReasoningEffort::XHigh)
        .expect("effort");
    store
        .update_conversation_workspace(&parent.id, project.to_str(), None, None)
        .expect("bind existing");
    let child = tree
        .fork_conversation(&parent.id, Some(&early.id), &Vec::new)
        .expect("fork");
    let view = tree.get_tree_view(&child.id).expect("child view");
    assert_eq!(view.active_path.len(), 1);
    assert_eq!(view.active_path[0].content, "EARLY_REFERENCE");
    assert_eq!(
        serde_json::to_value(&child).expect("json")["parentConversationId"],
        json!(parent.id)
    );
    assert_eq!(
        serde_json::to_value(&child).expect("json")["forkMessageId"],
        json!(early.id)
    );
    assert_eq!(
        serde_json::to_value(&child).expect("json")["contextEndMessageId"],
        json!(view.active_path[0].id)
    );
    assert_eq!(
        child.rolling_summary, None,
        "a current parent summary can disclose future messages"
    );
    assert_eq!(child.permission_mode, PermissionMode::Plan);
    assert_eq!(child.reasoning_effort, ReasoningEffort::XHigh);
    assert_eq!(child.workspace_root.as_deref(), project.to_str());
    drop(tree);
    drop(store);
    let reopened =
        SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).expect("reopen");
    assert_eq!(
        reopened.get_conversation(&child.id).expect("restored"),
        child
    );
    assert_eq!(
        std::fs::read_to_string(project.join("kept.txt")).expect("preserved"),
        "original project"
    );
    assert_eq!(std::fs::read_dir(&project).expect("entries").count(), 1);
}

#[test]
fn parent_and_forks_reserve_one_real_directory_under_concurrent_first_use() {
    let temp = tempfile::tempdir().expect("profile");
    let db = temp.path().join("chat.sqlite3");
    let store = SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).expect("store");
    let tree = TreeEngine::new(store.clone());
    let parent = store
        .create_conversation(Some("Parent".into()), None, None)
        .expect("parent");
    let early = tree
        .add_message_branch(
            &parent.id,
            None,
            MessageRole::User,
            None,
            "Discuss before creating a project".into(),
            None,
            vec![],
            None,
        )
        .expect("message");
    let first = tree
        .fork_conversation(&parent.id, Some(&early.id), &Vec::new)
        .expect("first fork");
    let second = tree
        .fork_conversation(&parent.id, Some(&early.id), &Vec::new)
        .expect("second fork");
    let documents = temp.path().join("Documents");
    std::fs::create_dir(&documents).expect("Documents");
    assert_eq!(std::fs::read_dir(&documents).expect("pure chat").count(), 0);
    let ids = [parent.id, first.id, second.id];
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(6));
    let jobs: Vec<_> = (0..6)
        .map(|n| {
            let store = store.clone();
            let id = ids[n % ids.len()].clone();
            let path = documents.join(format!("candidate-{n}"));
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                store
                    .provision_workspace(&id, path.to_str().expect("path"), &create_directory)
                    .expect("provision")
            })
        })
        .collect();
    let created: Vec<_> = jobs
        .into_iter()
        .filter_map(|job| job.join().expect("worker"))
        .collect();
    assert_eq!(created.len(), 1, "all related chats share one reservation");
    for id in ids {
        assert_eq!(
            store
                .get_conversation(&id)
                .expect("bound")
                .workspace_root
                .as_ref(),
            created.first()
        );
    }
    assert_eq!(
        std::fs::read_dir(&documents).expect("directories").count(),
        1
    );
}

#[test]
fn empty_and_nested_forks_keep_one_binding_after_the_original_parent_is_deleted() {
    let temp = tempfile::tempdir().expect("profile");
    let db = temp.path().join("chat.sqlite3");
    let store = SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).expect("store");
    let tree = TreeEngine::new(store.clone());
    let parent = store
        .create_conversation(Some("Empty parent".into()), None, None)
        .expect("parent");
    let child = tree
        .fork_conversation(&parent.id, None, &Vec::new)
        .expect("empty fork");
    let grandchild = tree
        .fork_conversation(&child.id, None, &Vec::new)
        .expect("nested fork");
    assert_eq!(
        child.parent_conversation_id.as_deref(),
        Some(parent.id.as_str())
    );
    assert_eq!(child.context_end_message_id, None);
    assert!(tree
        .get_tree_view(&child.id)
        .expect("view")
        .active_path
        .is_empty());
    assert_eq!(
        grandchild.parent_conversation_id.as_deref(),
        Some(child.id.as_str())
    );
    assert_eq!(
        grandchild.workspace_owner_id.as_deref(),
        Some(parent.id.as_str())
    );
    let directory = temp.path().join("shared-project");
    store
        .provision_workspace(
            &grandchild.id,
            directory.to_str().expect("path"),
            &create_directory,
        )
        .expect("create once");
    std::fs::write(directory.join("keep.txt"), "keep").expect("write shared data");
    assert!(store
        .delete_conversation(&parent.id)
        .expect("delete original parent"));
    let successor = store.get_conversation(&child.id).expect("child retained");
    assert_eq!(successor.parent_conversation_id, None);
    assert_eq!(successor.workspace_owner_id, None);
    assert_eq!(successor.workspace_root.as_deref(), directory.to_str());
    assert_eq!(
        store
            .get_conversation(&grandchild.id)
            .expect("grandchild")
            .workspace_root,
        successor.workspace_root
    );
    assert_eq!(
        std::fs::read_to_string(directory.join("keep.txt")).expect("existing file"),
        "keep"
    );
    drop(tree);
    drop(store);
    let reopened =
        SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).expect("reopen");
    assert_eq!(
        reopened
            .get_conversation(&grandchild.id)
            .expect("restored")
            .workspace_root,
        successor.workspace_root
    );
}

#[test]
fn an_invalid_fork_message_leaves_no_partial_conversation() {
    let temp = tempfile::tempdir().expect("profile");
    let store = SqliteStore::open_with_secret_mode(
        temp.path().join("chat.sqlite3"),
        SecretBackendMode::File,
    )
    .expect("store");
    let parent = store.create_conversation(None, None, None).expect("parent");
    let tree = TreeEngine::new(store.clone());
    assert!(tree
        .fork_conversation(&parent.id, Some("missing-message"), &Vec::new)
        .is_err());
    assert_eq!(store.list_conversations(None).expect("list").len(), 1);
    let child = tree
        .fork_conversation(&parent.id, None, &Vec::new)
        .expect("valid fork");
    assert_eq!(
        store
            .list_conversations(None)
            .expect("list after successful fork")
            .len(),
        2
    );
    assert_eq!(
        child.parent_conversation_id.as_deref(),
        Some(parent.id.as_str())
    );
}

#[test]
fn rebinding_a_related_chat_clears_inherited_worktree_targets() {
    let temp = tempfile::tempdir().expect("profile");
    let store = SqliteStore::open_with_secret_mode(
        temp.path().join("chat.sqlite3"),
        SecretBackendMode::File,
    )
    .expect("store");
    let parent = store.create_conversation(None, None, None).expect("parent");
    let root = temp.path().join("original");
    let isolated = temp.path().join("worktree");
    let relocated = temp.path().join("relocated");
    for path in [&root, &isolated, &relocated] {
        std::fs::create_dir(path).expect("directory");
    }
    store
        .update_conversation_workspace(&parent.id, root.to_str(), None, None)
        .expect("bind root");
    store
        .update_conversation_workspace(&parent.id, root.to_str(), isolated.to_str(), Some("review"))
        .expect("bind worktree");
    let child = TreeEngine::new(store.clone())
        .fork_conversation(&parent.id, None, &Vec::new)
        .expect("fork");
    assert_eq!(child.worktree_path.as_deref(), isolated.to_str());
    store
        .update_conversation_workspace(&parent.id, relocated.to_str(), None, None)
        .expect("relocate");
    let refreshed = store
        .get_conversation(&child.id)
        .expect("related workspace");
    assert_eq!(refreshed.workspace_root.as_deref(), relocated.to_str());
    assert_eq!(
        refreshed.worktree_path, None,
        "an inherited worktree must not redirect writes into the previous project"
    );
    assert_eq!(refreshed.worktree_branch, None);
    store
        .update_conversation_workspace(
            &parent.id,
            relocated.to_str(),
            isolated.to_str(),
            Some("review"),
        )
        .expect("explicit isolation");
    store
        .update_conversation_workspace(&child.id, relocated.to_str(), None, None)
        .expect("open the same root as an ordinary folder");
    assert_eq!(
        store
            .get_conversation(&parent.id)
            .expect("parent")
            .worktree_path,
        None
    );
    let late = store
        .update_conversation_workspace(&child.id, root.to_str(), isolated.to_str(), Some("late"))
        .expect_err(
            "a worktree created for the previous root must not replace the new shared binding",
        );
    assert_eq!(late.code(), "WKS-033");
    for id in [&parent.id, &child.id] {
        assert_eq!(
            store
                .get_conversation(id)
                .expect("kept relocation")
                .workspace_root
                .as_deref(),
            relocated.to_str()
        );
    }
}

#[test]
fn pending_creation_follows_an_owner_transfer_before_the_finish_transaction() {
    let temp = tempfile::tempdir().expect("profile");
    let db = temp.path().join("chat.sqlite3");
    let store = SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).expect("store");
    let parent = store.create_conversation(None, None, None).expect("parent");
    let child = TreeEngine::new(store.clone())
        .fork_conversation(&parent.id, None, &Vec::new)
        .expect("fork");
    let connection = rusqlite::Connection::open(&db).expect("second connection");
    // A real SQLite trigger fixes the interleaving: transfer the persisted reservation
    // before provision_workspace opens its finish transaction, as owner deletion can do.
    connection.execute_batch(&format!(
        "PRAGMA foreign_keys = ON;
         CREATE TRIGGER transfer_reserved_owner AFTER UPDATE OF workspace_creation_pending ON conversations
         WHEN NEW.id = '{}' AND NEW.workspace_creation_pending = 1 BEGIN
           UPDATE conversations SET workspace_owner_id = NULL, workspace_root = NEW.workspace_root,
             workspace_creation_pending = 1, workspace_creation_token = NEW.workspace_creation_token WHERE id = '{}';
           DELETE FROM conversations WHERE id = NEW.id;
         END;", parent.id, child.id,
    )).expect("deterministic reservation transfer");
    let destination = temp.path().join("project");
    let created = store
        .provision_workspace(
            &child.id,
            destination.to_str().expect("path"),
            &create_directory,
        )
        .expect("create after transfer");
    assert_eq!(created.as_deref(), destination.to_str());
    assert!(destination.is_dir());
    assert_eq!(
        store
            .get_conversation(&child.id)
            .expect("successor")
            .workspace_root
            .as_deref(),
        destination.to_str()
    );
}
