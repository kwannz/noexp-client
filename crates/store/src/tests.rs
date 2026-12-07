//! 职责：验证真实 SQLite、配置、消息树、输出归属和本地密钥文件的存储行为。
//! 边界与依赖：使用 store 正式入口及临时数据库，不访问用户数据目录或系统凭据。
//! 核心不变量：持久化与重新打开结果一致，删除保持归属隔离，密钥不进入 SQLite。
use tempfile::tempdir;

use crate::SqliteStore;
use kernel::AppError;
use kernel::{Attachment, GlobalConfig, MessageRole, TokenUsage};

/// A skill as a user saves it; the app ships none (SEED-SKILLS-DEL-01).
fn user_skill(id: &str, title: &str, system_prompt: &str) -> kernel::Skill {
    kernel::Skill {
        id: id.to_string(),
        title: title.to_string(),
        subtitle: String::new(),
        icon: String::new(),
        system_prompt: system_prompt.to_string(),
        enabled_tools: vec![],
        default_model: kernel::DEFAULT_MODEL_ID.to_string(),
        category: kernel::SkillCategory::General,
        tags: vec!["Docs".to_string()],
        version: String::new(),
        recommended_role: None,
        allowed_tools: vec![],
        checklist: vec!["Link every change".to_string()],
        usage_count: 0,
        updated_at: String::new(),
    }
}

#[test]
fn schema_init_config_balance_and_presets() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("test.db");
    let store = SqliteStore::open_with_secret_mode(&db_path, crate::SecretBackendMode::File)
        .expect("open sqlite store");

    assert!(
        store.list_skills().expect("list skills").is_empty(),
        "a new database ships no skills (SEED-SKILLS-DEL-01)"
    );
    let saved_skill = store
        .save_skill(&user_skill("", "Release Notes", "Write release notes."))
        .expect("save user skill");
    let presets = store.list_skills().expect("list presets");
    assert_eq!(presets.len(), 1);
    assert_eq!(presets[0].id, saved_skill.id);
    for preset in &presets {
        let single = store
            .get_skill(&preset.id)
            .expect("get skill")
            .expect("listed skill exists");
        assert_eq!(
            &single, preset,
            "list and single-skill reads must map rows identically"
        );
    }
    assert!(store
        .get_skill("no-such-skill")
        .expect("get missing skill")
        .is_none());

    let mut cfg = store.get_config().expect("get default config");
    // ACCT-BAL-01: a fresh database has no stored balance column.
    let fresh_json = serde_json::to_value(&cfg).expect("config json");
    assert!(fresh_json.get("balanceUsd").is_none(), "{fresh_json}");
    assert!(!store
        .with_read(|c| crate::migrations::table_has_column(c, "global_config", "balance_usd"))
        .expect("table info"));

    cfg.gateway_base_url = format!("{}///", kernel::DEFAULT_GATEWAY_URL);
    cfg.api_key = "sk-test-12345".to_string();
    cfg.global_user_rules = "Respond concisely in Markdown.".to_string();
    let saved = store.save_config(&cfg).expect("save config");
    assert_eq!(saved.gateway_base_url, kernel::DEFAULT_GATEWAY_URL);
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

    // Re-open from disk to confirm persistence.
    drop(store);
    let reopened = SqliteStore::open_with_secret_mode(&db_path, crate::SecretBackendMode::File)
        .expect("reopen sqlite store");
    let persisted = reopened.get_config().expect("read persisted config");
    assert_eq!(persisted.gateway_base_url, kernel::DEFAULT_GATEWAY_URL);
    assert_eq!(persisted.api_key, "sk-test-12345");
    assert!(persisted.has_api_key);
    assert_eq!(persisted.api_key_hint.as_deref(), Some("sk-...2345"));

    // Remove the credential from this temporary test directory.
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
    let tree = store.clone();

    let conv = store
        .create_conversation(
            Some("Rust Lifetime Question".to_string()),
            Some(kernel::DEFAULT_MODEL_ID.into()),
            Some("skill-review".to_string()),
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

    let first_reply = tree
        .add_message_branch(
            &conv.id,
            Some(user_msg.id.clone()),
            MessageRole::Assistant,
            Some(kernel::DEFAULT_MODEL_ID.into()),
            "Claude explanation of lifetimes.".to_string(),
            Some("Thinking about variance and regions...".to_string()),
            vec![],
            Some(TokenUsage {
                prompt_tokens: Some(120),
                completion_tokens: Some(80),
                total_tokens: Some(200),
                cost_usd: Some(0.00156),
                cached_tokens: None,
                reasoning_tokens: None,
            }),
        )
        .expect("add claude reply");

    // In-place model retry creates sibling branch (< 1/2 >) under same user message
    let retry_reply = tree
        .add_message_branch(
            &conv.id,
            Some(user_msg.id.clone()),
            MessageRole::Assistant,
            Some(kernel::DEFAULT_MODEL_ID.into()),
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
        vec![first_reply.id.clone(), retry_reply.id.clone()]
    );
    assert_eq!(
        parent_node.active_child_id.as_deref(),
        Some(retry_reply.id.as_str())
    );
    assert_eq!(view.active_path.len(), 2);
    assert_eq!(view.active_path[1].id, retry_reply.id);

    // M13 #2: active-path-only loader returns only the active branch + persisted token_count,
    // excluding inactive sibling branches (`first_reply`).
    let active_only = store
        .get_active_path_nodes(&conv.id)
        .expect("get_active_path_nodes");
    assert_eq!(active_only.len(), 2);
    assert_eq!(active_only[0].id, user_msg.id);
    assert_eq!(active_only[1].id, retry_reply.id);
    assert!(active_only.iter().all(|n| n.token_count > 0));
    assert!(!active_only.iter().any(|n| n.id == first_reply.id));

    // Switch back to branch 1/2 (Claude)
    let switched = tree
        .switch_branch(&conv.id, &user_msg.id, &first_reply.id)
        .expect("switch to claude branch");
    assert_eq!(switched.active_path.len(), 2);
    assert_eq!(switched.active_path[1].id, first_reply.id);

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
    let tree = store.clone();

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
            Some(kernel::DEFAULT_MODEL_ID.into()),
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
        .fork_conversation(&orig.id, Some(&a1.id), &Vec::new)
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
    assert_eq!(
        orig_view.active_path[2].content,
        "Follow-up only in original"
    );

    let forked_after = tree.get_tree_view(&forked.id).expect("forked after");
    assert_eq!(forked_after.active_path.len(), 3);
    assert_eq!(
        forked_after.active_path[2].content,
        "Divergent branch in fork"
    );

    // Deleting original does not delete fork
    assert!(store.delete_conversation(&orig.id).expect("delete orig"));
    assert!(tree.get_tree_view(&forked.id).is_ok());
}

#[test]
fn mute_from_context_and_layered_token_budget() {
    let store = SqliteStore::open_in_memory().expect("in-memory store");
    let tree = store.clone();

    let cfg = GlobalConfig {
        global_user_rules: "Always prefer zero-copy Rust idioms and explain trade-offs."
            .to_string(),
        ..GlobalConfig::default()
    };
    store.save_config(&cfg).expect("save rules");
    let skill = store
        .save_skill(&user_skill(
            "architecture-notes",
            "Architecture Notes",
            "State module boundaries, data contracts and failure recovery paths.",
        ))
        .expect("save user skill");

    let conv = store
        .create_conversation(
            Some("Context Test".to_string()),
            Some(kernel::DEFAULT_MODEL_ID.into()),
            Some(skill.id.clone()),
        )
        .expect("create conv");

    let m1 = tree
        .add_message_branch(
            &conv.id,
            None,
            MessageRole::User,
            None,
            "Please analyze this long architectural requirement in English and 中文混合内容测试。"
                .to_string(),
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
            Some(kernel::DEFAULT_MODEL_ID.into()),
            "Here is a thorough breakdown of the storage engine and context pipeline.".to_string(),
            None,
            vec![],
            None,
        )
        .expect("m2");

    let before = tree.get_token_budget(&conv.id).expect("budget before mute");
    // GOV-045: the system prompt is compiled by core; the store reports it as unmeasured.
    assert_eq!(before.system_protocol_tokens, 0);
    assert!(before.global_rules_tokens > 0);
    assert!(before.skill_tokens > 0);
    // No compaction segment yet, so nothing counts as summary (CTX-DEAD-01).
    assert_eq!(before.summary_tokens, 0);
    assert!(before.history_tokens > 0);
    assert_eq!(before.muted_saved_tokens, 0);
    // Terra's window is the one NOEXP publishes, not an estimate.
    assert_eq!(
        (before.context_window, before.window_is_estimated),
        (1_050_000, false)
    );
    assert_eq!(
        before.total_context_tokens,
        before.global_rules_tokens
            + before.skill_tokens
            + before.summary_tokens
            + before.history_tokens
    );

    // Mute m2 -> history decreases and muted_saved increases by the exact same delta
    let after = tree
        .set_message_muted_and_budget(&conv.id, &m2.id, true)
        .expect("mute m2");
    assert!(after.muted_saved_tokens > 0);
    assert_eq!(
        after.history_tokens + after.muted_saved_tokens,
        before.history_tokens
    );
    assert_eq!(
        after.total_context_tokens + after.muted_saved_tokens,
        before.total_context_tokens
    );

    // Unmuting restores exact original budget
    let restored = tree
        .set_message_muted_and_budget(&conv.id, &m2.id, false)
        .expect("unmute m2");
    assert_eq!(restored, before);
}

#[test]
fn compact_conversation_and_preset_update() {
    let store = SqliteStore::open_in_memory().expect("in-memory store");
    let tree = store.clone();

    let conv = store
        .create_conversation(
            Some("Ops Incident".to_string()),
            None,
            Some("skill-review".to_string()),
        )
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
            format!(
                "Turn {i} diagnostic output referencing fetch_ref(\"ref_ssh_1234\") and details."
            )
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
        level: kernel::CompactionLevel::Summary,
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

    assert!(store
        .delete_conversation(&conv_a.id)
        .expect("delete conv A"));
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
fn s04_local_secret_file_is_primary_private_and_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("local.db");
    let store =
        SqliteStore::open_with_secret_mode(&db_path, crate::SecretBackendMode::File).unwrap();
    let mut config = store.get_config().unwrap();
    assert!(!config.keychain_degraded);
    config.api_key = "local-test-secret-7777".into();
    let saved = store.save_config(&config).unwrap();
    assert!(saved.has_api_key);
    assert!(!saved.keychain_degraded);
    assert_eq!(saved.api_key_hint.as_deref(), Some("loc...7777"));
    let path = dir.path().join(".noexp_secret");
    assert!(path.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    drop(store);
    let reopened =
        SqliteStore::open_with_secret_mode(&db_path, crate::SecretBackendMode::File).unwrap();
    assert_eq!(reopened.get_config().unwrap().api_key, config.api_key);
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

    let all = store
        .list_run_trace(None, None, 100)
        .expect("list all trace");
    assert_eq!(
        all.len(),
        2,
        "expired >30d row must be automatically pruned"
    );
    assert!(all.iter().all(|e| e.run_id != "run-old"));

    let by_parent = store
        .list_run_trace(Some("run-parent"), None, 100)
        .expect("list by parent run_id");
    assert_eq!(by_parent.len(), 2);
    assert_eq!(by_parent[0].run_id, "run-parent");
    assert_eq!(by_parent[1].run_id, "run-child");
    assert_eq!(by_parent[1].parent_run_id.as_deref(), Some("run-parent"));
}

#[test]
fn malformed_tags_json_row_reads_back_with_empty_tags() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store =
        SqliteStore::open_with_secret_mode(dir.path().join("t.db"), crate::SecretBackendMode::File)
            .expect("open store");
    let conv = store
        .create_conversation(Some("corrupt tags".into()), None, None)
        .expect("create conversation");
    store
        .lock_conn()
        .expect("lock")
        .execute(
            "UPDATE conversations SET tags_json = ?1 WHERE id = ?2",
            rusqlite::params!["[\"ok\", not-json", conv.id],
        )
        .expect("corrupt tags_json");
    let read = store
        .get_conversation(&conv.id)
        .expect("row still readable");
    assert_eq!(read.id, conv.id);
    assert!(read.tags.is_empty());
}

#[test]
fn malformed_plugin_args_json_row_is_a_storage_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store =
        SqliteStore::open_with_secret_mode(dir.path().join("t.db"), crate::SecretBackendMode::File)
            .expect("open store");
    store
        .lock_conn()
        .expect("lock")
        .execute(
            "INSERT INTO plugins (id, name, version, description, command, args_json, entry_path, updated_at)
             VALUES ('p1', 'p', '1.0.0', 'd', 'node', '{broken', 'index.js', '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("insert corrupt plugin row");
    match store.get_plugin("p1").expect_err("corrupt args_json") {
        kernel::AppError::Storage(msg) => assert!(msg.contains("plugins.args_json")),
        other => panic!("expected Storage error, got {other:?}"),
    }
}

#[test]
fn provider_catalog_models_satisfy_config_validation_and_can_replace_factory_defaults() {
    let store = SqliteStore::open_in_memory().expect("open in-memory store");
    let provider = kernel::ModelProviderConfig {
        id: "deepseek".into(),
        name: "DeepSeek".into(),
        base_url: kernel::DEFAULT_DEEPSEEK_BASE_URL.into(),
        api_kind: kernel::ProviderApiKind::OpenAiCompletions,
        enabled: true,
        api_key: String::new(),
        has_api_key: false,
    };
    store
        .save_model_providers(&[provider])
        .expect("save provider");
    let spec = kernel::ModelSpec {
        id: "deepseek/deepseek-chat".into(),
        name: "deepseek-chat".into(),
        provider: "DeepSeek".into(),
        provider_id: "deepseek".into(),
        context_window: Some(128_000),
        kind: kernel::ModelKind::Chat,
        is_estimated: false,
        supported_efforts: Vec::new(),
        default_effort: None,
        unsupported_efforts: Vec::new(),
    };
    store
        .save_provider_catalog_cache("deepseek", &[spec])
        .expect("save provider catalog");
    store
        .require_offered_chat_model("deepseek/deepseek-chat")
        .expect("provider model is offered");

    store
        .adopt_provider_default_model("deepseek/deepseek-chat")
        .expect("adopt provider default");
    let config = store.get_config().expect("config");
    assert_eq!(config.default_model, "deepseek/deepseek-chat");
    assert_eq!(
        config.auxiliary_model.as_deref(),
        Some("deepseek/deepseek-chat")
    );
    assert_eq!(
        config.commit_model.as_deref(),
        Some("deepseek/deepseek-chat")
    );
    store
        .save_config(&config)
        .expect("provider default remains savable");
}
