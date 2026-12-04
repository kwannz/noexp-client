//! 职责：`crates/store` 集成测试用例模块 `global_search`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! CREAO-01: the conversation search behind the global search dialog, against a real SQLite file.
use kernel::MessageRole;
use store::{SecretBackendMode, SqliteStore};

#[test]
fn search_matches_titles_messages_tags_workspaces_worktrees_and_branches_literally() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("search.sqlite3");
    let open = || SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).unwrap();
    let store = open();
    let launch = store
        .create_conversation(Some("Launch notes".into()), None, None)
        .unwrap();
    let other = store
        .create_conversation(Some("Other".into()), None, None)
        .unwrap();
    let unbound = store
        .create_conversation(Some("Unbound".into()), None, None)
        .unwrap();
    for (id, root) in [
        (&launch.id, "/projects/MAP_100%"),
        (&other.id, "/projects/MAPx1000"),
    ] {
        // A worktree is recorded against the folder already bound, as the app does.
        store
            .update_conversation_workspace(id, Some(root), None, None)
            .unwrap();
        store
            .update_conversation_workspace(
                id,
                Some(root),
                Some(&format!("{root}/release-tree")),
                Some("topic/launch"),
            )
            .unwrap();
    }
    store
        .update_conversation_tags(&launch.id, &["field-guide".into()])
        .unwrap();
    let tree = store.clone();
    // Two messages that both match must not list the conversation twice.
    let first = tree
        .add_message_branch(
            &launch.id,
            None,
            MessageRole::User,
            None,
            "Switchback waypoints".into(),
            None,
            vec![],
            None,
        )
        .unwrap();
    tree.add_message_branch(
        &launch.id,
        Some(first.id),
        MessageRole::Assistant,
        None,
        "More switchback detail".into(),
        None,
        vec![],
        None,
    )
    .unwrap();
    drop(tree);
    drop(store);

    let reopened = open();
    let ids = |q: &str| {
        reopened
            .list_conversations(Some(q))
            .unwrap()
            .into_iter()
            .map(|c| c.id)
            .collect::<Vec<_>>()
    };
    // `%` and `_` are plain characters, not wildcards: MAPx1000 does not match "map_100%".
    assert_eq!(ids("map_100%"), vec![launch.id.clone()]);
    assert_eq!(ids("100%/release"), vec![launch.id.clone()]);
    assert_eq!(ids("launch notes"), vec![launch.id.clone()]);
    assert_eq!(ids("SWITCHBACK"), vec![launch.id.clone()]);
    assert_eq!(ids("field-guide"), vec![launch.id.clone()]);
    assert_eq!(ids("mapx1000/RELEASE-tree"), vec![other.id.clone()]);
    let branch = ids("TOPIC/LAUNCH");
    assert_eq!(branch.len(), 2);
    assert!(branch.contains(&launch.id) && branch.contains(&other.id));
    assert!(ids("no such words").is_empty());
    assert!(!ids("unbound").contains(&launch.id));
    assert_eq!(ids("unbound"), vec![unbound.id.clone()]);
    assert_eq!(reopened.list_conversations(None).unwrap().len(), 3);
}
