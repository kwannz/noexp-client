//! 职责：`crates/store` 集成测试用例模块 `group_members`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! GC-01: group members and reply authors live in the one conversation database.
use kernel::{GroupBot, MessageRole, ReasoningEffort};
use store::{SecretBackendMode, SqliteStore};

fn bot(id: &str, name: &str, model: &str) -> GroupBot {
    GroupBot {
        id: id.into(),
        name: name.into(),
        model_id: model.into(),
        role: None,
        reasoning_effort: ReasoningEffort::Default,
        palace_id: None,
    }
}

#[test]
fn members_are_saved_in_order_replaced_whole_and_reply_authors_survive_reopen() {
    let temp = tempfile::tempdir().expect("profile");
    let db = temp.path().join("chat.sqlite3");
    let store = SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).expect("store");
    let conversation = store
        .create_conversation(Some("Group".into()), None, None)
        .expect("conversation");
    assert!(store
        .list_group_bots(&conversation.id)
        .expect("empty group")
        .is_empty());
    assert_eq!(
        store
            .list_conversations(None)
            .expect("list convs")
            .iter()
            .find(|c| c.id == conversation.id)
            .expect("conv present")
            .group_bot_count,
        0
    );

    let astra = GroupBot {
        role: Some("reviewer".into()),
        reasoning_effort: ReasoningEffort::High,
        ..bot("a", "Astra", "gpt-6.2-astra")
    };
    store
        .save_group_bots(
            &conversation.id,
            &[astra.clone(), bot("l", "Luna", "gpt-6-luna")],
        )
        .expect("save");
    assert_eq!(
        store
            .list_conversations(None)
            .expect("list convs after save")
            .iter()
            .find(|c| c.id == conversation.id)
            .expect("conv present")
            .group_bot_count,
        2
    );
    store
        .save_group_bots(
            &conversation.id,
            &[bot("l", "Luna", "gpt-6-luna"), astra.clone()],
        )
        .expect("reorder");
    let saved = store.list_group_bots(&conversation.id).expect("list");
    assert_eq!(saved, [bot("l", "Luna", "gpt-6-luna"), astra.clone()]);

    for invalid in [
        vec![
            bot("x", "Same", "gpt-6-luna"),
            bot("y", "same", "gpt-6-luna"),
        ],
        vec![bot("x", "One", "gpt-6-luna"), bot("x", "Two", "gpt-6-luna")],
        vec![bot("x", " ", "gpt-6-luna")],
        vec![bot("x", "Blank model", "")],
        // GC-02: one palace per member; two members never share memory.
        vec![
            GroupBot {
                palace_id: Some("shared".into()),
                ..bot("x", "One", "gpt-6-luna")
            },
            GroupBot {
                palace_id: Some("shared".into()),
                ..bot("y", "Two", "gpt-6-luna")
            },
        ],
    ] {
        assert!(store.save_group_bots(&conversation.id, &invalid).is_err());
    }
    assert_eq!(
        store.list_group_bots(&conversation.id).expect("unchanged"),
        saved
    );

    let tree = store.clone();
    let user = tree
        .add_message_branch(
            &conversation.id,
            None,
            MessageRole::User,
            None,
            "hi".into(),
            None,
            vec![],
            None,
        )
        .expect("user");
    let reply = store
        .add_bot_reply(&conversation.id, &user.id, &astra, String::new())
        .expect("reply");
    assert_eq!(
        (reply.bot_id.as_deref(), reply.model.as_deref(), reply.role),
        (Some("a"), Some("gpt-6.2-astra"), MessageRole::Assistant)
    );
    drop(tree);
    drop(store);

    let reopened =
        SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).expect("reopen");
    let path = reopened.get_active_path(&conversation.id).expect("path");
    assert_eq!(
        path.iter()
            .map(|node| node.bot_id.as_deref())
            .collect::<Vec<_>>(),
        [None, Some("a")]
    );
    assert_eq!(
        reopened
            .list_group_bots(&conversation.id)
            .expect("members after reopen"),
        saved
    );
    reopened
        .delete_conversation(&conversation.id)
        .expect("delete");
    assert!(reopened
        .list_group_bots(&conversation.id)
        .expect("members removed with conversation")
        .is_empty());
}
