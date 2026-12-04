//! 职责：`crates/store` 集成测试用例模块 `chat_drafts`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

use std::sync::{Arc, Barrier};

use kernel::StoredChatDraft;
use rusqlite::Connection;
use store::{SecretBackendMode, SqliteStore};

#[test]
fn draft_revisions_survive_reopen_and_are_owned_by_each_conversation() {
    let dir = tempfile::tempdir().expect("temporary profile");
    let path = dir.path().join("drafts.db");
    let open = || SqliteStore::open_with_secret_mode(&path, SecretBackendMode::File).expect("open");
    let store = open();
    let parent = store.create_conversation(None, None, None).expect("parent");
    assert_eq!(
        store.get_tree_view(&parent.id).expect("parent tree").draft,
        StoredChatDraft::default()
    );

    // Independent WAL writers compete for the first revision of the same draft.
    let barrier = Arc::new(Barrier::new(2));
    let writers: Vec<_> = [" first\n", " second\n"]
        .into_iter()
        .map(|text| {
            let store = open();
            let owner = parent.id.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                (text, store.save_conversation_draft(&owner, text, 0))
            })
        })
        .collect();
    let writes: Vec<_> = writers
        .into_iter()
        .map(|w| w.join().expect("writer"))
        .collect();
    let saved: Vec<_> = writes
        .iter()
        .filter_map(|(text, result)| result.as_ref().ok().map(|draft| (text, draft)))
        .collect();
    assert_eq!(saved.len(), 1);
    let (text, draft) = saved[0];
    assert_eq!(draft.text, *text);
    assert_eq!(draft.revision, 1);
    assert_eq!(
        writes
            .iter()
            .filter_map(|(_, r)| r.as_ref().err().map(|e| e.code()))
            .collect::<Vec<_>>(),
        ["STO-409"]
    );

    let fork = store
        .clone()
        .fork_conversation(&parent.id, None, &Vec::new)
        .expect("fork empty history");
    assert_eq!(
        store.get_tree_view(&fork.id).expect("child tree").draft,
        StoredChatDraft::default()
    );
    let child_draft = store
        .save_conversation_draft(&fork.id, "child only", 0)
        .expect("child draft");
    drop(store);
    let store = open();
    let view = store.get_tree_view(&parent.id).expect("reopen parent");
    assert_eq!(&view.draft, draft);
    assert!(view.nodes.is_empty() && view.active_path.is_empty());
    assert!(store
        .list_message_queue(&parent.id)
        .expect("queue")
        .items
        .is_empty());
    assert_eq!(
        store
            .save_conversation_draft(&parent.id, text, 0)
            .expect("retry receipt"),
        *draft
    );
    assert_eq!(
        store
            .save_conversation_draft(&parent.id, "", 1)
            .expect("clear")
            .revision,
        2
    );
    assert_eq!(
        store
            .save_conversation_draft(&parent.id, "", 1)
            .expect("retry clear")
            .revision,
        2
    );
    assert_eq!(
        store
            .save_conversation_draft(&parent.id, text, 1)
            .unwrap_err()
            .code(),
        "STO-409"
    );
    assert!(store
        .delete_conversation(&parent.id)
        .expect("delete parent"));
    assert_eq!(
        store
            .save_conversation_draft(&parent.id, "", 0)
            .unwrap_err()
            .code(),
        "STO-404"
    );
    assert_eq!(
        store
            .get_tree_view(&fork.id)
            .expect("surviving child")
            .draft,
        child_draft
    );
    let raw = Connection::open(&path).expect("inspect durable rows");
    let count: i64 = raw
        .query_row(
            "SELECT count(*) FROM conversation_drafts WHERE conversation_id = ?1",
            [&parent.id],
            |row| row.get(0),
        )
        .expect("count cascade");
    assert_eq!(count, 0);
}
