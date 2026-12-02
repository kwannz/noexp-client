//! Pins the message-tree invariant (`children_ids` / `active_child_id`) and the
//! conversation `updated_at` touch through the public SqliteStore operations.

use tempfile::{tempdir, TempDir};

use kernel::{AppError, MessageNode, MessageRole, QueuedMessageStatus};

use crate::{SecretBackendMode, SqliteStore, TreeEngine};

fn open() -> (TempDir, SqliteStore) {
    let dir = tempdir().expect("tempdir");
    let store =
        SqliteStore::open_with_secret_mode(dir.path().join("tree.db"), SecretBackendMode::File)
            .expect("open store");
    (dir, store)
}

fn add(
    store: &SqliteStore,
    conv: &str,
    parent: Option<&str>,
    role: MessageRole,
    text: &str,
) -> MessageNode {
    TreeEngine::new(store.clone())
        .add_message_branch(
            conv,
            parent.map(str::to_string),
            role,
            None,
            text.into(),
            None,
            Vec::new(),
            None,
        )
        .expect("add message")
}

fn node(store: &SqliteStore, id: &str) -> MessageNode {
    store.get_message_node(id).expect("read node")
}

fn updated_at(store: &SqliteStore, conv: &str) -> String {
    store
        .get_conversation(conv)
        .expect("conversation")
        .updated_at
}

/// Forces `updated_at` to a sentinel so the next touch is observable.
fn reset_touch(store: &SqliteStore, conv: &str) {
    store
        .lock_conn()
        .expect("lock")
        .execute(
            "UPDATE conversations SET updated_at = 'old' WHERE id = ?1",
            [conv],
        )
        .expect("reset updated_at");
}

#[test]
fn inserting_siblings_appends_children_and_selects_newest() {
    let (_dir, store) = open();
    let conv = store
        .create_conversation(Some("t".into()), None, None)
        .expect("conv")
        .id;
    let root = add(&store, &conv, None, MessageRole::User, "q");
    reset_touch(&store, &conv);
    let a = add(&store, &conv, Some(&root.id), MessageRole::Assistant, "a");
    assert_ne!(
        updated_at(&store, &conv),
        "old",
        "child insert touches the conversation"
    );
    let b = add(&store, &conv, Some(&root.id), MessageRole::Assistant, "b");

    let parent = node(&store, &root.id);
    assert_eq!(parent.children_ids, vec![a.id.clone(), b.id.clone()]);
    assert_eq!(parent.active_child_id.as_deref(), Some(b.id.as_str()));

    reset_touch(&store, &conv);
    add(&store, &conv, None, MessageRole::User, "second root");
    assert_ne!(
        updated_at(&store, &conv),
        "old",
        "a second root insert still touches the conversation"
    );

    let other = store
        .create_conversation(Some("o".into()), None, None)
        .expect("conv")
        .id;
    let err = TreeEngine::new(store.clone())
        .add_message_branch(
            &other,
            Some(root.id.clone()),
            MessageRole::User,
            None,
            "x".into(),
            None,
            Vec::new(),
            None,
        )
        .expect_err("cross-conversation parent");
    assert!(matches!(err, AppError::InvalidInput(_)), "{err:?}");
    let err = TreeEngine::new(store.clone())
        .add_message_branch(
            &conv,
            Some("missing".into()),
            MessageRole::User,
            None,
            "x".into(),
            None,
            Vec::new(),
            None,
        )
        .expect_err("missing parent");
    assert!(matches!(err, AppError::NotFound(_)), "{err:?}");
}

#[test]
fn switching_branch_requires_membership_and_keeps_children() {
    let (_dir, store) = open();
    let conv = store
        .create_conversation(Some("t".into()), None, None)
        .expect("conv")
        .id;
    let root = add(&store, &conv, None, MessageRole::User, "q");
    let a = add(&store, &conv, Some(&root.id), MessageRole::Assistant, "a");
    let b = add(&store, &conv, Some(&root.id), MessageRole::Assistant, "b");

    reset_touch(&store, &conv);
    store
        .set_active_child(&conv, &root.id, &a.id)
        .expect("switch");
    let parent = node(&store, &root.id);
    assert_eq!(parent.children_ids, vec![a.id.clone(), b.id.clone()]);
    assert_eq!(parent.active_child_id.as_deref(), Some(a.id.as_str()));
    assert_ne!(updated_at(&store, &conv), "old");

    let err = store
        .set_active_child(&conv, &root.id, &root.id)
        .expect_err("not a child");
    assert!(matches!(err, AppError::InvalidInput(_)), "{err:?}");
    let other = store
        .create_conversation(Some("o".into()), None, None)
        .expect("conv")
        .id;
    let err = store
        .set_active_child(&other, &root.id, &a.id)
        .expect_err("wrong conversation");
    assert!(matches!(err, AppError::InvalidInput(_)), "{err:?}");
    let err = store
        .set_active_child(&conv, "missing", &a.id)
        .expect_err("missing parent");
    assert!(matches!(err, AppError::NotFound(_)), "{err:?}");
    assert_eq!(
        node(&store, &root.id).active_child_id.as_deref(),
        Some(a.id.as_str())
    );
}

#[test]
fn deleting_active_child_selects_last_remaining_sibling() {
    let (_dir, store) = open();
    let conv = store
        .create_conversation(Some("t".into()), None, None)
        .expect("conv")
        .id;
    let root = add(&store, &conv, None, MessageRole::User, "q");
    let a = add(&store, &conv, Some(&root.id), MessageRole::Assistant, "a");
    let b = add(&store, &conv, Some(&root.id), MessageRole::Assistant, "b");
    let c = add(&store, &conv, Some(&root.id), MessageRole::Assistant, "c");
    store
        .set_active_child(&conv, &root.id, &b.id)
        .expect("select middle");

    reset_touch(&store, &conv);
    assert!(store.delete_message_node(&b.id).expect("delete"));
    let parent = node(&store, &root.id);
    assert_eq!(parent.children_ids, vec![a.id.clone(), c.id.clone()]);
    assert_eq!(parent.active_child_id.as_deref(), Some(c.id.as_str()));
    assert_ne!(updated_at(&store, &conv), "old");

    assert!(store.delete_message_node(&c.id).expect("delete"));
    assert!(store.delete_message_node(&a.id).expect("delete"));
    let parent = node(&store, &root.id);
    assert!(parent.children_ids.is_empty());
    assert_eq!(parent.active_child_id, None);
    assert!(!store.delete_message_node(&a.id).expect("already gone"));
}

#[test]
fn deleting_inactive_child_keeps_selection_and_refuses_non_leaf() {
    let (_dir, store) = open();
    let conv = store
        .create_conversation(Some("t".into()), None, None)
        .expect("conv")
        .id;
    let root = add(&store, &conv, None, MessageRole::User, "q");
    let a = add(&store, &conv, Some(&root.id), MessageRole::Assistant, "a");
    let b = add(&store, &conv, Some(&root.id), MessageRole::Assistant, "b");
    store
        .set_active_child(&conv, &root.id, &a.id)
        .expect("select first");

    assert!(store.delete_message_node(&b.id).expect("delete"));
    let parent = node(&store, &root.id);
    assert_eq!(parent.children_ids, vec![a.id.clone()]);
    assert_eq!(parent.active_child_id.as_deref(), Some(a.id.as_str()));

    let err = store.delete_message_node(&root.id).expect_err("non-leaf");
    assert!(matches!(err, AppError::InvalidInput(_)), "{err:?}");
}

#[test]
fn queue_confirmation_attaches_inputs_between_parent_and_running_assistant() {
    let (_dir, store) = open();
    let conv = store
        .create_conversation(Some("t".into()), None, None)
        .expect("conv")
        .id;
    let root = add(&store, &conv, None, MessageRole::User, "q");
    let user = add(&store, &conv, Some(&root.id), MessageRole::Assistant, "a1");
    let sibling = add(
        &store,
        &conv,
        Some(&user.id),
        MessageRole::User,
        "earlier branch",
    );
    let assistant = add(&store, &conv, Some(&user.id), MessageRole::Assistant, "");
    let later = add(
        &store,
        &conv,
        Some(&user.id),
        MessageRole::User,
        "later branch",
    );
    store
        .set_active_child(&conv, &user.id, &assistant.id)
        .expect("select running assistant");

    let run_id = "run-1";
    let first = store.enqueue_message(&conv, "first", &[]).expect("enqueue");
    let second = store
        .enqueue_message(&conv, "second", &[])
        .expect("enqueue");
    for queued in [&first, &second] {
        let claimed = store
            .claim_queued_message(&conv, run_id, Some(&queued.id))
            .expect("claim")
            .expect("claimed");
        assert_eq!(claimed.status, QueuedMessageStatus::AwaitingConfirmation);
    }

    reset_touch(&store, &conv);
    assert!(store
        .confirm_run_inputs(
            run_id,
            &assistant.id,
            &[first.id.clone(), second.id.clone()]
        )
        .expect("confirm"));
    assert_ne!(updated_at(&store, &conv), "old");

    let parent = node(&store, &user.id);
    assert_eq!(
        parent.children_ids,
        vec![sibling.id.clone(), first.id.clone(), later.id.clone()]
    );
    assert_eq!(parent.active_child_id.as_deref(), Some(first.id.as_str()));
    let first_node = node(&store, &first.id);
    assert_eq!(first_node.parent_id.as_deref(), Some(user.id.as_str()));
    assert_eq!(first_node.children_ids, vec![second.id.clone()]);
    assert_eq!(
        first_node.active_child_id.as_deref(),
        Some(second.id.as_str())
    );
    let second_node = node(&store, &second.id);
    assert_eq!(second_node.children_ids, vec![assistant.id.clone()]);
    assert_eq!(
        second_node.active_child_id.as_deref(),
        Some(assistant.id.as_str())
    );
    assert_eq!(
        node(&store, &assistant.id).parent_id.as_deref(),
        Some(second.id.as_str())
    );

    assert!(!store
        .confirm_run_inputs(run_id, &assistant.id, &[first.id.clone()])
        .expect("already confirmed"));
}

#[test]
fn queue_confirmation_keeps_another_selected_sibling() {
    let (_dir, store) = open();
    let conv = store
        .create_conversation(Some("t".into()), None, None)
        .expect("conv")
        .id;
    let root = add(&store, &conv, None, MessageRole::User, "q");
    let assistant = add(&store, &conv, Some(&root.id), MessageRole::Assistant, "");
    let other = add(
        &store,
        &conv,
        Some(&root.id),
        MessageRole::Assistant,
        "other",
    );
    assert_eq!(
        node(&store, &root.id).active_child_id.as_deref(),
        Some(other.id.as_str())
    );

    let queued = store.enqueue_message(&conv, "input", &[]).expect("enqueue");
    store
        .claim_queued_message(&conv, "run-2", Some(&queued.id))
        .expect("claim")
        .expect("claimed");
    assert!(store
        .confirm_run_inputs("run-2", &assistant.id, &[queued.id.clone()])
        .expect("confirm"));

    let parent = node(&store, &root.id);
    assert_eq!(
        parent.children_ids,
        vec![queued.id.clone(), other.id.clone()]
    );
    assert_eq!(parent.active_child_id.as_deref(), Some(other.id.as_str()));
}
