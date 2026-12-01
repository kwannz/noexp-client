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

    let presets = store.list_skills().expect("list presets");
    assert_eq!(presets.len(), 8);
    assert!(presets.iter().any(|p| p.id == "code-review"));
    assert!(presets.iter().any(|p| p.id == "browser-research"));
    assert!(presets.iter().any(|p| p.id == "literature-hypothesis"));
    assert!(presets.iter().any(|p| p.id == "ops-health-audit"));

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
    assert_eq!(persisted.api_key, "sk-test-12345");
    assert!(persisted.has_api_key);
    assert_eq!(persisted.api_key_hint.as_deref(), Some("sk-...2345"));
    assert!((persisted.balance_usd - 0.0).abs() < 1e-9);

    // Clean up test credential from host keychain/fallback.
    let mut cleared = persisted;
    cleared.api_key.clear();
    cleared.has_api_key = false;
    let cleared = reopened.save_config(&cleared).expect("clear test api key");
    assert!(!cleared.has_api_key);
    assert!(cleared.api_key.is_empty());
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

    // M13 #2: active-path-only loader returns only the active branch + persisted token_count,
    // excluding inactive sibling branches (`reply_claude`).
    let active_only = store
        .get_active_path_nodes(&conv.id)
        .expect("get_active_path_nodes");
    assert_eq!(active_only.len(), 2);
    assert_eq!(active_only[0].id, user_msg.id);
    assert_eq!(active_only[1].id, reply_gpt.id);
    assert!(active_only.iter().all(|n| n.token_count > 0));
    assert!(!active_only.iter().any(|n| n.id == reply_claude.id));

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
    assert!(before.skill_tokens > 0);
    assert!(before.summary_tokens > 0);
    assert!(before.history_tokens > 0);
    assert_eq!(before.muted_saved_tokens, 0);
    assert_eq!(before.context_window, 200_000);
    assert_eq!(
        before.total_context_tokens,
        before.system_protocol_tokens
            + before.global_rules_tokens
            + before.skill_tokens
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
        .update_conversation_skill(&conv.id, None)
        .expect("clear preset");
    assert!(cleared.skill_id.is_none());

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
    assert_eq!(before.budget.active_compactions_count, 0);

    let seg = kernel::CompactionSegment {
        id: "seg-test-1".to_string(),
        conversation_id: conv.id.clone(),
        level: kernel::CompactionLevel::SegmentSummary,
        start_message_id: before.active_path[0].id.clone(),
        end_message_id: before.active_path[1].id.clone(),
        message_count: 2,
        original_tokens: before.active_path[0].token_count + before.active_path[1].token_count,
        compacted_tokens: 18,
        saved_tokens: (before.active_path[0].token_count + before.active_path[1].token_count)
            .saturating_sub(18),
        summary_text: "## Goal & Constraints\n- Investigate high CPU on prod-app-01.".to_string(),
        restored: false,
        created_at: String::new(),
    };
    store.save_compaction_segment(&seg).expect("save segment");

    let after = tree.get_tree_view(&conv.id).expect("after compact");
    assert!(!after.active_path[0].muted_from_context);
    assert!(!after.active_path[1].muted_from_context);
    assert_eq!(after.budget.active_compactions_count, 1);
    assert!(after.budget.compacted_saved_tokens > 0);
    assert!(after.budget.summary_tokens >= 18);
    assert!(after.budget.history_tokens < before.budget.history_tokens);

    store
        .set_compaction_segment_restored(&conv.id, "seg-test-1", true)
        .expect("restore segment");
    let restored = tree.get_tree_view(&conv.id).expect("after restore");
    assert_eq!(restored.budget.active_compactions_count, 0);
    assert_eq!(restored.budget.compacted_saved_tokens, 0);
    assert_eq!(restored.budget.history_tokens, before.budget.history_tokens);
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

    let ref_a = kernel::StoredOutput {
        ref_id: "ref_tool_conv_a".to_string(),
        source: "tool:ego_browser_run".to_string(),
        preview: "preview A".to_string(),
        content: "full output A".to_string(),
        total_chars: 13,
        created_at: String::new(),
    };
    let ref_b = kernel::StoredOutput {
        ref_id: "ref_tool_conv_b".to_string(),
        source: "tool:ssh_exec".to_string(),
        preview: "preview B".to_string(),
        content: "full output B".to_string(),
        total_chars: 13,
        created_at: String::new(),
    };

    store
        .save_stored_output_for_conversation(Some(&conv_a.id), &ref_a)
        .expect("save ref A");
    store
        .save_stored_output_for_conversation(Some(&conv_b.id), &ref_b)
        .expect("save ref B");
    assert_eq!(store.count_stored_outputs().expect("count before"), 2);
    assert_eq!(
        store
            .count_stored_outputs_for_conversation(&conv_a.id)
            .expect("count conv A"),
        1
    );
    assert_eq!(
        store
            .count_stored_outputs_for_conversation(&conv_b.id)
            .expect("count conv B"),
        1
    );
    // P1: Cross-conversation AND omitted-conversation reads MUST be rejected with NotFound (STO-404),
    // without leaking existence.
    let cross_err = store
        .get_stored_output_for_conversation(&conv_b.id, "ref_tool_conv_a")
        .expect_err("conv B must not read conv A stored output");
    assert_eq!(cross_err.code(), "STO-404");
    assert!(matches!(cross_err, kernel::AppError::NotFound(_)));
    let omitted_err = store
        .get_stored_output("ref_tool_conv_a")
        .expect_err("omitting conversation_id must NOT read conversation-owned stored output");
    assert_eq!(omitted_err.code(), "STO-404");
    assert!(matches!(omitted_err, kernel::AppError::NotFound(_)));
    assert_eq!(
        store
            .get_stored_output_for_conversation(&conv_a.id, "ref_tool_conv_a")
            .expect("owner conv A reads own ref")
            .content,
        "full output A"
    );

    // Standalone (unscoped) stored output (conversation_id IS NULL) is readable only unscoped.
    let ref_standalone = kernel::StoredOutput {
        ref_id: "ref_term_standalone".to_string(),
        source: "terminal_exec".to_string(),
        preview: "standalone".to_string(),
        content: "standalone terminal output".to_string(),
        total_chars: 26,
        created_at: String::new(),
    };
    store
        .save_stored_output_for_conversation(None, &ref_standalone)
        .expect("save standalone ref");
    assert_eq!(
        store
            .get_stored_output("ref_term_standalone")
            .expect("unscoped read accesses standalone row")
            .content,
        "standalone terminal output"
    );
    assert!(
        matches!(
            store.get_stored_output_for_conversation(&conv_a.id, "ref_term_standalone"),
            Err(kernel::AppError::NotFound(_))
        ),
        "conversation-scoped read must not match standalone NULL row"
    );

    assert!(store.delete_conversation(&conv_a.id).expect("delete conv A"));
    assert_eq!(store.count_stored_outputs().expect("count after"), 2);
    assert!(
        matches!(
            store.get_stored_output_for_conversation(&conv_a.id, "ref_tool_conv_a"),
            Err(kernel::AppError::NotFound(_))
        ),
        "ref belonging to deleted conversation must be removed"
    );
    assert_eq!(
        store
            .get_stored_output_for_conversation(&conv_b.id, "ref_tool_conv_b")
            .expect("ref B kept for owner B")
            .content,
        "full output B"
    );
    assert!(
        matches!(
            store.get_stored_output("ref_tool_conv_b"),
            Err(kernel::AppError::NotFound(_))
        ),
        "omitted conversation_id must still reject surviving conv B ref"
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
    let latest_code_review = crate::builtin_skills::default_skills()
        .into_iter()
        .find(|p| p.id == "code-review")
        .expect("builtin code-review");

    // 1. Outdated unmodified built-in preset must be refreshed to latest version.
    let upgraded = store
        .get_skill("code-review")
        .expect("get code-review")
        .expect("exists");
    assert_eq!(upgraded.title, latest_code_review.title);
    assert_eq!(upgraded.system_prompt, latest_code_review.system_prompt);

    // 2. User-customized override (`is_custom = 1`) must NOT be overwritten.
    let customized = store
        .get_skill("academic-translation")
        .expect("get academic-translation")
        .expect("exists");
    assert_eq!(customized.title, "My Custom Translator");
    assert_eq!(customized.system_prompt, "Custom user prompt");

    // 3. User-created custom preset must be preserved, and missing built-ins seeded.
    let custom = store
        .get_skill("my-custom-skill")
        .expect("get custom")
        .expect("exists");
    assert_eq!(custom.title, "Custom Skill");
    assert!(store.get_skill("browser-research").expect("get").is_some());
}

#[test]
fn s04_migrates_legacy_plaintext_key_out_of_sqlite_and_never_writes_plaintext_back() {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use crate::{KeyringProvider, KeyringSecretStore};

    #[derive(Default)]
    struct FakeKeyring {
        entries: Mutex<HashMap<(String, String), String>>,
    }

    impl KeyringProvider for FakeKeyring {
        fn get_password(&self, service: &str, account: &str) -> Result<Option<String>, String> {
            Ok(self
                .entries
                .lock()
                .unwrap()
                .get(&(service.to_string(), account.to_string()))
                .cloned())
        }

        fn set_password(&self, service: &str, account: &str, secret: &str) -> Result<(), String> {
            self.entries
                .lock()
                .unwrap()
                .insert((service.to_string(), account.to_string()), secret.to_string());
            Ok(())
        }

        fn delete_password(&self, service: &str, account: &str) -> Result<(), String> {
            self.entries
                .lock()
                .unwrap()
                .remove(&(service.to_string(), account.to_string()));
            Ok(())
        }
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("legacy_secret.db");

    // Seed a legacy DB with a plaintext API key stored directly in SQLite.
    {
        let conn = rusqlite::Connection::open(&db_path).expect("open raw db");
        conn.execute_batch(
            "
            CREATE TABLE global_config (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                gateway_base_url TEXT NOT NULL,
                api_key TEXT NOT NULL,
                global_user_rules TEXT NOT NULL,
                balance_usd REAL NOT NULL,
                default_model TEXT NOT NULL,
                max_self_heal_retries INTEGER NOT NULL DEFAULT 2
            );
            INSERT INTO global_config (id, gateway_base_url, api_key, global_user_rules, balance_usd, default_model, max_self_heal_retries)
            VALUES (1, 'https://api.openai.com/v1', 'sk-legacy-plaintext-9988', 'rules', 5.0, 'gpt-4.1', 2);
            ",
        )
        .expect("seed legacy config");
    }

    let fake_keyring = Arc::new(FakeKeyring::default());
    let backend = Arc::new(KeyringSecretStore::with_provider(
        "ai.noexp.workspace",
        "test_account",
        dir.path().join(".noexp_secret"),
        fake_keyring.clone(),
    ));

    let store = SqliteStore::open_with_secret_backend(&db_path, backend).expect("open migrated db");
    let cfg = store.get_config().expect("get migrated config");
    assert_eq!(cfg.api_key, "sk-legacy-plaintext-9988");
    assert!(cfg.has_api_key);
    assert_eq!(cfg.api_key_hint.as_deref(), Some("sk-...9988"));
    assert!(!cfg.keychain_degraded);

    // SQLite column MUST be scrubbed immediately upon migration.
    {
        let conn = rusqlite::Connection::open(&db_path).expect("inspect raw sqlite");
        let raw_key: String = conn
            .query_row("SELECT api_key FROM global_config WHERE id = 1", [], |row| {
                row.get(0)
            })
            .expect("query raw api_key");
        assert_eq!(raw_key, "", "legacy plaintext api_key must be scrubbed from SQLite");
    }

    // Editing other settings with empty api_key + has_api_key=true preserves the stored key.
    let mut updated = cfg.clone();
    updated.api_key.clear();
    updated.has_api_key = true;
    updated.global_user_rules = "Updated rules".to_string();
    let after_rules = store.save_config(&updated).expect("save rules");
    assert_eq!(after_rules.api_key, "sk-legacy-plaintext-9988");
    assert!(after_rules.has_api_key);

    // Saving a new API key updates keyring and keeps SQLite column empty.
    let mut rotated = after_rules.clone();
    rotated.api_key = "sk-rotated-key-4321".to_string();
    let after_rotate = store.save_config(&rotated).expect("rotate key");
    assert_eq!(after_rotate.api_key, "sk-rotated-key-4321");
    assert_eq!(after_rotate.api_key_hint.as_deref(), Some("sk-...4321"));
    {
        let conn = rusqlite::Connection::open(&db_path).expect("inspect raw sqlite");
        let raw_key: String = conn
            .query_row("SELECT api_key FROM global_config WHERE id = 1", [], |row| {
                row.get(0)
            })
            .expect("query raw api_key");
        assert_eq!(raw_key, "", "save_config must never write plaintext api_key into SQLite");
    }

    // Explicitly clearing with empty api_key + has_api_key=false removes the secret.
    let mut cleared = after_rotate;
    cleared.api_key.clear();
    cleared.has_api_key = false;
    let after_clear = store.save_config(&cleared).expect("clear key");
    assert!(!after_clear.has_api_key);
    assert!(after_clear.api_key.is_empty());
    assert!(after_clear.api_key_hint.is_none());
}

#[test]
fn s04_unavailable_keyring_explicitly_degrades_to_0600_file_and_sets_flag() {
    use std::sync::Arc;

    use crate::{KeyringProvider, KeyringSecretStore};

    struct UnavailableKeyring;

    impl KeyringProvider for UnavailableKeyring {
        fn get_password(&self, _service: &str, _account: &str) -> Result<Option<String>, String> {
            Err("D-Bus secret service unavailable".to_string())
        }

        fn set_password(&self, _service: &str, _account: &str, _secret: &str) -> Result<(), String> {
            Err("D-Bus secret service unavailable".to_string())
        }

        fn delete_password(&self, _service: &str, _account: &str) -> Result<(), String> {
            Err("D-Bus secret service unavailable".to_string())
        }
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("degraded.db");
    let fallback_path = dir.path().join(".noexp_secret");
    let backend = Arc::new(KeyringSecretStore::with_provider(
        "ai.noexp.workspace",
        "degraded_test",
        fallback_path.clone(),
        Arc::new(UnavailableKeyring),
    ));

    let store = SqliteStore::open_with_secret_backend(&db_path, backend).expect("open store");
    let mut cfg = store.get_config().expect("get initial config");
    assert!(cfg.keychain_degraded, "unavailable keyring must surface keychain_degraded=true");

    cfg.api_key = "sk-fallback-secret-7777".to_string();
    let saved = store.save_config(&cfg).expect("save via fallback");
    assert!(saved.keychain_degraded);
    assert!(saved.has_api_key);
    assert_eq!(saved.api_key, "sk-fallback-secret-7777");
    assert_eq!(saved.api_key_hint.as_deref(), Some("sk-...7777"));
    assert!(fallback_path.exists(), "fallback secret file must be created");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&fallback_path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "fallback secret file must enforce 0600 permissions");
    }

    // Reopening with the same degraded provider reads the secret back from the 0600 file.
    drop(store);
    let backend2 = Arc::new(KeyringSecretStore::with_provider(
        "ai.noexp.workspace",
        "degraded_test",
        fallback_path.clone(),
        Arc::new(UnavailableKeyring),
    ));
    let reopened =
        SqliteStore::open_with_secret_backend(&db_path, backend2).expect("reopen store");
    let reloaded = reopened.get_config().expect("reload config");
    assert!(reloaded.keychain_degraded);
    assert_eq!(reloaded.api_key, "sk-fallback-secret-7777");
}

#[test]
fn r11_run_trace_persists_ordered_events_and_prunes_older_than_30_days() {
    use chrono::{Duration, Utc};
    use kernel::RunTraceEvent;

    let store = SqliteStore::open_in_memory().expect("open in-memory store");
    let old_ts = (Utc::now() - Duration::days(35)).to_rfc3339();
    let fresh_ts = Utc::now().to_rfc3339();

    // Seed an expired 35-day-old trace event.
    store
        .append_run_trace(&RunTraceEvent {
            run_id: "run-old".to_string(),
            parent_run_id: None,
            conversation_id: "conv-1".to_string(),
            seq: 2,
            ts: old_ts,
            phase: "completed".to_string(),
            turn: 1,
            attempt: 0,
            step: 0,
            role: Some("assistant".to_string()),
            event: "run_completed".to_string(),
            error_code: None,
            summary: "ancient run".to_string(),
        })
        .expect("insert old trace");

    // Starting a new run (`seq == 1`) triggers automatic 30-day retention pruning.
    store
        .append_run_trace(&RunTraceEvent {
            run_id: "run-parent".to_string(),
            parent_run_id: None,
            conversation_id: "conv-1".to_string(),
            seq: 1,
            ts: fresh_ts.clone(),
            phase: "compiling_prompt".to_string(),
            turn: 0,
            attempt: 0,
            step: 0,
            role: Some("assistant".to_string()),
            event: "run_start".to_string(),
            error_code: None,
            summary: "model=gpt-4.1".to_string(),
        })
        .expect("insert fresh parent trace");

    // Child run linked via `parent_run_id` is returned together when querying parent `run_id`.
    store
        .append_run_trace(&RunTraceEvent {
            run_id: "run-child".to_string(),
            parent_run_id: Some("run-parent".to_string()),
            conversation_id: "conv-1".to_string(),
            seq: 2,
            ts: fresh_ts,
            phase: "executing_tool".to_string(),
            turn: 1,
            attempt: 0,
            step: 1,
            role: Some("subagent".to_string()),
            event: "tool_done".to_string(),
            error_code: None,
            summary: "tool=ego_browser_run".to_string(),
        })
        .expect("insert child trace");

    let all = store.list_run_trace(None, None, 100).expect("list all trace");
    assert_eq!(all.len(), 2, "expired >30d row must be automatically pruned");
    assert!(all.iter().all(|e| e.run_id != "run-old"));

    let by_parent = store
        .list_run_trace(Some("run-parent"), None, 100)
        .expect("list by parent run_id");
    assert_eq!(by_parent.len(), 2);
    assert_eq!(by_parent[0].run_id, "run-parent");
    assert_eq!(by_parent[1].run_id, "run-child");
    assert_eq!(by_parent[1].parent_run_id.as_deref(), Some("run-parent"));
}

