use tempfile::tempdir;

use crate::TreeEngine;
use kernel::AppError;
use kernel::{Attachment, GlobalConfig, MessageRole, TokenUsage};
use crate::SqliteStore;

#[test]
fn schema_init_config_balance_and_presets() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("test.db");
    let store = SqliteStore::open(&db_path).expect("open sqlite store");

    let presets = store.list_presets().expect("list presets");
    assert_eq!(presets.len(), 4);
    assert!(presets.iter().any(|p| p.id == "code-review"));
    assert!(presets.iter().any(|p| p.id == "browser-research"));

    let mut cfg = store.get_config().expect("get default config");
    assert!((cfg.balance_usd - 0.0).abs() < 1e-9);

    cfg.gateway_base_url = "https://gateway.prism.local/v1///".to_string();
    cfg.api_key = "sk-test-12345".to_string();
    cfg.global_user_rules = "Respond concisely in Markdown.".to_string();
    cfg.balance_usd = 10.0;
    let saved = store.save_config(&cfg).expect("save config");
    assert_eq!(saved.gateway_base_url, "https://gateway.prism.local/v1");
    assert_eq!(saved.api_key, "sk-test-12345");
    assert_eq!(saved.global_user_rules, "Respond concisely in Markdown.");

    // Reject malformed URL schemes
    let bad_cfg = GlobalConfig {
        gateway_base_url: "ftp://invalid.local/v1".to_string(),
        ..saved.clone()
    };
    let bad_err = store
        .save_config(&bad_cfg)
        .expect_err("non-http gateway URL should fail");
    assert!(matches!(bad_err, AppError::InvalidInput(_)));

    let after_deduct = store.deduct_balance(1.25).expect("deduct balance");
    assert!((after_deduct - 8.75).abs() < 1e-9);

    let clamped = store.deduct_balance(100.0).expect("clamp balance at zero");
    assert!((clamped - 0.0).abs() < 1e-9);

    // Re-open from disk to confirm persistence.
    drop(store);
    let reopened = SqliteStore::open(&db_path).expect("reopen sqlite store");
    let persisted = reopened.get_config().expect("read persisted config");
    assert_eq!(persisted.gateway_base_url, "https://gateway.prism.local/v1");
    assert!((persisted.balance_usd - 0.0).abs() < 1e-9);
}

#[test]
fn message_tree_crud_and_sibling_branch_switching() {
    let store = SqliteStore::open_in_memory().expect("in-memory store");
    let tree = TreeEngine::new(store.clone());

    let conv = store
        .create_conversation(
            Some("Rust Lifetime Question".to_string()),
            Some("claude-sonnet-4".to_string()),
            Some("code-review".to_string()),
        )
        .expect("create conversation");

    let user_msg = tree
        .add_message_branch(
            &conv.id,
            None,
            MessageRole::User,
            None,
            "Explain borrow checker lifetimes".to_string(),
            None,
            vec![],
            None,
        )
        .expect("add user root");

    let reply_claude = tree
        .add_message_branch(
            &conv.id,
            Some(user_msg.id.clone()),
            MessageRole::Assistant,
            Some("claude-sonnet-4".to_string()),
            "Claude explanation of lifetimes.".to_string(),
            Some("Thinking about variance and regions...".to_string()),
            vec![],
            Some(TokenUsage {
                prompt_tokens: 120,
                completion_tokens: 80,
                total_tokens: 200,
                cost_usd: 0.00156,
            }),
        )
        .expect("add claude reply");

    // In-place model retry creates sibling branch (< 1/2 >) under same user message
    let reply_gpt = tree
        .add_message_branch(
            &conv.id,
            Some(user_msg.id.clone()),
            MessageRole::Assistant,
            Some("gpt-4.1".to_string()),
            "GPT-4.1 explanation of lifetimes.".to_string(),
            None,
            vec![],
            None,
        )
        .expect("add gpt sibling reply");

    let view = tree.get_tree_view(&conv.id).expect("tree view");
    let parent_node = view.nodes.get(&user_msg.id).expect("user parent in map");
    assert_eq!(
        parent_node.children_ids,
        vec![reply_claude.id.clone(), reply_gpt.id.clone()]
    );
    assert_eq!(parent_node.active_child_id.as_deref(), Some(reply_gpt.id.as_str()));
    assert_eq!(view.active_path.len(), 2);
    assert_eq!(view.active_path[1].id, reply_gpt.id);

    // Switch back to branch 1/2 (Claude)
    let switched = tree
        .switch_branch(&conv.id, &user_msg.id, &reply_claude.id)
        .expect("switch to claude branch");
    assert_eq!(switched.active_path.len(), 2);
    assert_eq!(switched.active_path[1].id, reply_claude.id);

    // Invalid child switch returns InvalidInput
    let err = tree
        .switch_branch(&conv.id, &user_msg.id, "non-existent-child")
        .expect_err("invalid child should fail");
    assert!(matches!(err, AppError::InvalidInput(_)));

    // Search conversations by title and message content
    let found_by_content = store
        .list_conversations(Some("borrow checker"))
        .expect("search by content");
    assert_eq!(found_by_content.len(), 1);
    assert_eq!(found_by_content[0].id, conv.id);
}

#[test]
fn fork_conversation_is_isolated_and_preserves_metadata() {
    let store = SqliteStore::open_in_memory().expect("in-memory store");
    let tree = TreeEngine::new(store.clone());

    let orig = store
        .create_conversation(Some("Architecture".to_string()), None, None)
        .expect("create orig");

    let u1 = tree
        .add_message_branch(
            &orig.id,
            None,
            MessageRole::User,
            None,
            "Design a message tree".to_string(),
            None,
            vec![Attachment {
                id: "att-1".to_string(),
                kind: "image".to_string(),
                name: "diagram.png".to_string(),
                mime_type: "image/png".to_string(),
                data_url_or_path: "data:image/png;base64,AAA".to_string(),
                size_bytes: 512,
            }],
            None,
        )
        .expect("u1");

    let a1 = tree
        .add_message_branch(
            &orig.id,
            Some(u1.id.clone()),
            MessageRole::Assistant,
            Some("claude-sonnet-4".to_string()),
            "Use parent_id + children_ids + active_child_id.".to_string(),
            Some("Considering DAG vs tree.".to_string()),
            vec![],
            None,
        )
        .expect("a1");

    let _u2 = tree
        .add_message_branch(
            &orig.id,
            Some(a1.id.clone()),
            MessageRole::User,
            None,
            "Follow-up only in original".to_string(),
            None,
            vec![],
            None,
        )
        .expect("u2");

    // Mute u1 before forking to ensure muted flag is preserved
    tree.set_message_muted(&orig.id, &u1.id, true)
        .expect("mute u1");

    let forked = tree
        .fork_conversation(&orig.id, &a1.id)
        .expect("fork from a1");
    assert_ne!(forked.id, orig.id);
    assert_eq!(forked.title, "Architecture (Fork)");

    let forked_view = tree.get_tree_view(&forked.id).expect("forked view");
    assert_eq!(forked_view.active_path.len(), 2);
    assert_ne!(forked_view.active_path[0].id, u1.id);
    assert_ne!(forked_view.active_path[1].id, a1.id);
    assert!(forked_view.active_path[0].muted_from_context);
    assert_eq!(forked_view.active_path[0].attachments.len(), 1);
    assert_eq!(
        forked_view.active_path[1].reasoning.as_deref(),
        Some("Considering DAG vs tree.")
    );

    // Mutating forked conversation does NOT affect original
    tree.add_message_branch(
        &forked.id,
        Some(forked_view.active_path[1].id.clone()),
        MessageRole::User,
        None,
        "Divergent branch in fork".to_string(),
        None,
        vec![],
        None,
    )
    .expect("add divergent message");

    let orig_view = tree.get_tree_view(&orig.id).expect("orig view");
    assert_eq!(orig_view.active_path.len(), 3);
    assert_eq!(orig_view.active_path[2].content, "Follow-up only in original");

    let forked_after = tree.get_tree_view(&forked.id).expect("forked after");
    assert_eq!(forked_after.active_path.len(), 3);
    assert_eq!(forked_after.active_path[2].content, "Divergent branch in fork");

    // Deleting original does not delete fork
    assert!(store.delete_conversation(&orig.id).expect("delete orig"));
    assert!(tree.get_tree_view(&forked.id).is_ok());
}

#[test]
fn mute_from_context_and_layered_token_budget() {
    let store = SqliteStore::open_in_memory().expect("in-memory store");
    let tree = TreeEngine::new(store.clone());

    let cfg = GlobalConfig {
        global_user_rules: "Always prefer zero-copy Rust idioms and explain trade-offs."
            .to_string(),
        ..GlobalConfig::default()
    };
    store.save_config(&cfg).expect("save rules");

    let conv = store
        .create_conversation(
            Some("Context Test".to_string()),
            Some("claude-sonnet-4".to_string()),
            Some("architecture-design".to_string()),
        )
        .expect("create conv");

    store
        .update_conversation_meta(
            &conv.id,
            None,
            None,
            None,
            Some(Some("Earlier discussion covered SQLite WAL mode.")),
        )
        .expect("set summary");

    let m1 = tree
        .add_message_branch(
            &conv.id,
            None,
            MessageRole::User,
            None,
            "Please analyze this long architectural requirement in English and 中文混合内容测试。".to_string(),
            None,
            vec![],
            None,
        )
        .expect("m1");

    let m2 = tree
        .add_message_branch(
            &conv.id,
            Some(m1.id.clone()),
            MessageRole::Assistant,
            Some("claude-sonnet-4".to_string()),
            "Here is a thorough breakdown of the storage engine and context pipeline.".to_string(),
            None,
            vec![],
            None,
        )
        .expect("m2");

    let before = tree.get_token_budget(&conv.id).expect("budget before mute");
    assert!(before.system_protocol_tokens > 0);
    assert!(before.global_rules_tokens > 0);
    assert!(before.preset_tokens > 0);
    assert!(before.summary_tokens > 0);
    assert!(before.history_tokens > 0);
    assert_eq!(before.muted_saved_tokens, 0);
    assert_eq!(before.context_window, 200_000);
    assert_eq!(
        before.total_context_tokens,
        before.system_protocol_tokens
            + before.global_rules_tokens
            + before.preset_tokens
            + before.summary_tokens
            + before.history_tokens
    );

    // Mute m2 -> history decreases and muted_saved increases by the exact same delta
    let after = tree
        .set_message_muted(&conv.id, &m2.id, true)
        .expect("mute m2");
    assert!(after.muted_saved_tokens > 0);
    assert_eq!(after.history_tokens + after.muted_saved_tokens, before.history_tokens);
    assert_eq!(
        after.total_context_tokens + after.muted_saved_tokens,
        before.total_context_tokens
    );

    // Unmuting restores exact original budget
    let restored = tree
        .set_message_muted(&conv.id, &m2.id, false)
        .expect("unmute m2");
    assert_eq!(restored, before);
}


#[test]
fn compact_conversation_and_preset_update() {
    let store = SqliteStore::open_in_memory().expect("in-memory store");
    let tree = TreeEngine::new(store.clone());

    let conv = store
        .create_conversation(Some("Ops Incident".to_string()), None, Some("code-review".to_string()))
        .expect("create conv");

    // Update preset to None (Clear) and verify persisted
    let cleared = store
        .update_conversation_preset(&conv.id, None)
        .expect("clear preset");
    assert!(cleared.preset_id.is_none());

    let mut parent: Option<String> = None;
    for i in 0..6 {
        let role = if i % 2 == 0 {
            MessageRole::User
        } else {
            MessageRole::Assistant
        };
        let content = if i == 0 {
            "Investigate high CPU on prod-app-01?".to_string()
        } else {
            format!("Turn {i} diagnostic output referencing fetch_ref(\"ref_ssh_1234\") and details.")
        };
        let node = tree
            .add_message_branch(&conv.id, parent, role, None, content, None, vec![], None)
            .expect("add turn");
        parent = Some(node.id);
    }

    let before = tree.get_tree_view(&conv.id).expect("before compact");
    assert!(before.conversation.rolling_summary.is_none());

    let after = tree.compact_conversation(&conv.id).expect("compact");
    let summary = after
        .conversation
        .rolling_summary
        .as_deref()
        .expect("rolling summary generated");
    assert!(summary.contains("## Goal & Constraints"));
    assert!(summary.contains("## Confirmed Facts"));
    assert!(summary.contains("## Key State / Refs"));
    assert!(summary.contains("## Open Questions"));
    // Oldest 2 turns compacted & muted, latest 4 kept active
    assert!(after.active_path[0].muted_from_context);
    assert!(after.active_path[1].muted_from_context);
    assert!(!after.active_path[5].muted_from_context);
    assert!(after.budget.summary_tokens > 0);
    assert!(after.budget.muted_saved_tokens > 0);
}

#[test]
fn t02_fresh_storage_seeds_no_ssh_profiles() {
    let store = SqliteStore::open_in_memory().expect("in-memory store");
    let profiles = store.list_ssh_profiles().expect("list ssh profiles");
    assert!(
        profiles.is_empty(),
        "fresh SQLite store must not seed example SSH hosts, got: {profiles:?}"
    );
}

#[test]
fn d15_deleting_conversation_cascades_stored_outputs_without_affecting_other_conversations() {
    let store = SqliteStore::open_in_memory().expect("in-memory store");
    let conv_a = store
        .create_conversation(Some("Conv A".to_string()), None, None)
        .expect("conv A");
    let conv_b = store
        .create_conversation(Some("Conv B".to_string()), None, None)
        .expect("conv B");

    let ref_a = kernel::OffloadedRef {
        ref_id: "ref_tool_conv_a".to_string(),
        source: "tool:ego_browser_run".to_string(),
        preview: "preview A".to_string(),
        content: "full output A".to_string(),
        total_chars: 13,
        created_at: String::new(),
    };
    let ref_b = kernel::OffloadedRef {
        ref_id: "ref_tool_conv_b".to_string(),
        source: "tool:ssh_exec".to_string(),
        preview: "preview B".to_string(),
        content: "full output B".to_string(),
        total_chars: 13,
        created_at: String::new(),
    };

    store
        .save_offloaded_ref_for_conversation(Some(&conv_a.id), &ref_a)
        .expect("save ref A");
    store
        .save_offloaded_ref_for_conversation(Some(&conv_b.id), &ref_b)
        .expect("save ref B");
    assert_eq!(store.count_offloaded_refs().expect("count before"), 2);

    assert!(store.delete_conversation(&conv_a.id).expect("delete conv A"));
    assert_eq!(store.count_offloaded_refs().expect("count after"), 1);
    assert!(
        matches!(store.get_offloaded_ref("ref_tool_conv_a"), Err(kernel::AppError::NotFound(_))),
        "ref belonging to deleted conversation must be removed"
    );
    assert_eq!(
        store.get_offloaded_ref("ref_tool_conv_b").expect("ref B kept").content,
        "full output B"
    );
}

#[test]
fn d16_builtin_presets_upgrade_automatically_without_overwriting_custom_skills() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("presets_upgrade.db");

    // Seed an older DB (version 0 built-in copy + a user-customized override + a custom skill).
    {
        let conn = rusqlite::Connection::open(&db_path).expect("open raw db");
        conn.execute_batch(
            "
            CREATE TABLE scenario_presets (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                subtitle TEXT NOT NULL,
                icon TEXT NOT NULL,
                system_prompt TEXT NOT NULL,
                enabled_tools_json TEXT NOT NULL,
                default_model TEXT NOT NULL,
                sort_order INTEGER NOT NULL DEFAULT 0,
                builtin_version INTEGER NOT NULL DEFAULT 0,
                is_custom INTEGER NOT NULL DEFAULT 0
            );
            INSERT INTO scenario_presets
                (id, title, subtitle, icon, system_prompt, enabled_tools_json, default_model, sort_order, builtin_version, is_custom)
            VALUES
                ('code-review', 'Outdated Review', 'Old subtitle', 'code', 'Old outdated prompt', '[]', 'gpt-4', 0, 0, 0),
                ('academic-translation', 'My Custom Translator', 'Custom subtitle', 'languages', 'Custom user prompt', '[]', 'gpt-4.1', 1, 0, 1),
                ('my-custom-skill', 'Custom Skill', 'User created', 'sparkles', 'Do custom work', '[]', 'claude-sonnet-4', 99, 0, 1);
            ",
        )
        .expect("seed old presets");
    }

    let store = SqliteStore::open(&db_path).expect("open & upgrade presets");
    let latest_code_review = crate::presets::default_presets()
        .into_iter()
        .find(|p| p.id == "code-review")
        .expect("builtin code-review");

    // 1. Outdated unmodified built-in preset must be refreshed to latest version.
    let upgraded = store
        .get_preset("code-review")
        .expect("get code-review")
        .expect("exists");
    assert_eq!(upgraded.title, latest_code_review.title);
    assert_eq!(upgraded.system_prompt, latest_code_review.system_prompt);

    // 2. User-customized override (`is_custom = 1`) must NOT be overwritten.
    let customized = store
        .get_preset("academic-translation")
        .expect("get academic-translation")
        .expect("exists");
    assert_eq!(customized.title, "My Custom Translator");
    assert_eq!(customized.system_prompt, "Custom user prompt");

    // 3. User-created custom preset must be preserved, and missing built-ins seeded.
    let custom = store
        .get_preset("my-custom-skill")
        .expect("get custom")
        .expect("exists");
    assert_eq!(custom.title, "Custom Skill");
    assert!(store.get_preset("browser-research").expect("get").is_some());
}

