pub mod browser;
pub mod commands;
pub mod context;
pub mod error;
pub mod harness;
pub mod models;
pub mod prompt;
pub mod ssh;
pub mod storage;

use tauri::Manager;

use crate::commands::AppState;
use crate::storage::SqliteStore;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let db_path = data_dir.join("prism_workspace.db");
            let store = SqliteStore::open(db_path)
                .map_err(|err| Box::new(err) as Box<dyn std::error::Error>)?;
            app.manage(AppState::new(store));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_config,
            commands::save_config,
            commands::list_models,
            commands::sync_gateway_models,
            commands::list_presets,
            commands::list_conversations,
            commands::create_conversation,
            commands::rename_conversation,
            commands::update_conversation_model,
            commands::update_conversation_preset,
            commands::compact_conversation,
            commands::delete_conversation,
            commands::get_conversation_tree,
            commands::switch_branch,
            commands::fork_conversation,
            commands::set_message_muted,
            commands::get_token_budget,
            commands::fetch_offloaded_ref,
            commands::rag_fuse_and_select,
            commands::enhance_prompt,
            commands::send_message,
            commands::retry_message_with_model,
            commands::cancel_run,
            commands::list_browser_spaces,
            commands::check_browser_health,
            commands::allocate_browser_space,
            commands::release_browser_space,
            commands::execute_browser_script,
            commands::resolve_approval,
            commands::list_pending_approvals,
            commands::list_ssh_profiles,
            commands::save_ssh_profile,
            commands::delete_ssh_profile,
            commands::connect_ssh_profile,
            commands::disconnect_ssh_profile,
            commands::execute_ssh_command,
        ]);

    if let Err(err) = builder.run(tauri::generate_context!()) {
        eprintln!("Prism AI Workspace failed to start: {err}");
    }
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use crate::context::{calculate_token_budget, estimate_tokens, TreeEngine};
    use crate::error::AppError;
    use crate::models::{
        default_models, Attachment, BrowserAction, GlobalConfig, MessageRole, RiskCategory,
        TokenUsage,
    };
    use crate::storage::SqliteStore;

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
    fn token_estimator_and_shared_dto_serialization() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("   "), 0);
        assert!(estimate_tokens("hello world") >= 3);
        assert!(estimate_tokens("人工智能桌面工作区") >= 9);

        let budget = calculate_token_budget("sys", "rules", Some("preset"), None, &[], 1000);
        assert_eq!(budget.context_window, 1000);
        assert!(budget.utilization_pct > 0.0);

        // Verify camelCase & snake_case DTO contracts
        assert_eq!(default_models().len(), 5);
        let risk_json = serde_json::to_string(&RiskCategory::CaptchaOr2fa).expect("serialize risk");
        assert_eq!(risk_json, "\"captcha_or_2fa\"");

        let action = BrowserAction::Snapshot {
            max_chars: Some(4000),
        };
        let action_json = serde_json::to_string(&action).expect("serialize action");
        assert!(action_json.contains("\"type\":\"snapshot\""));

        let err_json = serde_json::to_string(&AppError::NotFound("conv-1".to_string()))
            .expect("serialize AppError");
        assert!(err_json.contains("\"code\":\"not_found\""));

        let ssh_risk_json =
            serde_json::to_string(&RiskCategory::HighRiskSsh).expect("serialize high_risk_ssh");
        assert_eq!(ssh_risk_json, "\"high_risk_ssh\"");

        let loop_err_json = serde_json::to_string(&AppError::LoopBroken("stuck".to_string()))
            .expect("serialize loop_broken");
        assert!(loop_err_json.contains("\"code\":\"loop_broken\""));
    }

    #[test]
    fn rag_rrf_mmr_and_utf8_offload() {
        use crate::context::{mmr_select, offload_large_output, rrf_fuse};
        use crate::models::RagDoc;

        let list_a = vec![
            RagDoc {
                id: "doc-1".to_string(),
                source: "kb".to_string(),
                content: "Rust tokio async cancellation guide".to_string(),
                tokens: 40,
                score: 0.9,
                vec: vec![1.0, 0.0],
            },
            RagDoc {
                id: "doc-2".to_string(),
                source: "kb".to_string(),
                content: "SQLite WAL concurrency patterns".to_string(),
                tokens: 50,
                score: 0.7,
                vec: vec![0.0, 1.0],
            },
        ];
        let list_b = vec![
            RagDoc {
                id: "doc-2".to_string(),
                source: "kb".to_string(),
                content: "SQLite WAL concurrency patterns".to_string(),
                tokens: 50,
                score: 0.95,
                vec: vec![0.0, 1.0],
            },
            RagDoc {
                id: "doc-1-dup".to_string(),
                source: "kb".to_string(),
                content: "Rust tokio async cancellation guide duplicate".to_string(),
                tokens: 40,
                score: 0.85,
                vec: vec![1.0, 0.0],
            },
        ];

        let fused = rrf_fuse(&[list_a, list_b], 60.0, 10);
        assert_eq!(fused.len(), 3);
        // doc-2 appears in both lists (rank 2 + rank 1) so it should rank first
        assert_eq!(fused[0].id, "doc-2");

        // Budget of 95 fits doc-2 (50) + one of the 40-token docs, preferring diversity
        let selected = mmr_select(&fused, 0.6, 95);
        assert_eq!(selected.len(), 2);
        let total_tokens: usize = selected.iter().map(|d| d.tokens).sum();
        assert!(total_tokens <= 95);

        // UTF-8 CJK char-safe offload
        let cjk_payload = "日志头部信息：系统运行正常。".repeat(30);
        let (summary, offloaded) = offload_large_output("ref_test_01", &cjk_payload, 80);
        assert!(offloaded);
        assert!(summary.contains("fetch_ref(\"ref_test_01\")"));

        let (small, small_offloaded) = offload_large_output("ref_small", "short output", 80);
        assert!(!small_offloaded);
        assert_eq!(small, "short output");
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

    #[tokio::test]
    async fn ssh_manager_crud_connect_and_auto_offload() {
        use std::sync::Arc;
        use crate::models::{SshProfile, SshStatus};
        use crate::ssh::{MockSshExecutor, SshManager, SshRawOutput};

        let store = Arc::new(SqliteStore::open_in_memory().expect("in-memory store"));
        let mock = Arc::new(MockSshExecutor::new());
        let mgr = SshManager::new(Arc::clone(&store), mock.clone());

        // Fresh storage must start with zero SSH hosts ([T-02]); create test fixture explicitly.
        assert!(mgr.list_profiles().expect("list initial profiles").is_empty());
        mgr.save_profile(&SshProfile {
            id: "prod-app-01".to_string(),
            label: "prod-app-01".to_string(),
            host: "10.0.1.42".to_string(),
            port: 22,
            username: "ops".to_string(),
            identity_file: None,
            read_only_mode: true,
            status: SshStatus::Disconnected,
            last_error: None,
            updated_at: String::new(),
        })
        .expect("save test ssh profile");

        let profiles = mgr.list_profiles().expect("list profiles");
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].id, "prod-app-01");
        assert_eq!(profiles[0].status, SshStatus::Disconnected);

        // Connect in readonly mode
        let connected = mgr
            .connect_profile("prod-app-01", true)
            .await
            .expect("connect readonly");
        assert_eq!(connected.status, SshStatus::Readonly);
        assert!(connected.read_only_mode);

        // Execute large output -> auto-offloaded to SQLite offloaded_refs
        let huge_log = "2026-11-30 INFO worker healthy\n".repeat(200);
        mock.set_next_output(SshRawOutput {
            exit_code: 0,
            stdout: huge_log.clone(),
            stderr: String::new(),
            duration_ms: 42,
        });

        let exec = mgr
            .execute_command("prod-app-01", "journalctl -n 200", 300)
            .await
            .expect("exec ssh");
        let ref_id = exec
            .offloaded_ref_id
            .as_deref()
            .expect("oversized stdout offloaded");
        assert!(exec.stdout.contains(&format!("fetch_ref(\"{ref_id}\")")));

        let fetched = store.get_offloaded_ref(ref_id).expect("fetch offloaded ref");
        assert!(fetched.content.contains(&huge_log));
        assert_eq!(store.count_offloaded_refs().expect("count refs"), 1);

        // Disconnect
        let disconnected = mgr
            .disconnect_profile("prod-app-01")
            .expect("disconnect");
        assert_eq!(disconnected.status, SshStatus::Disconnected);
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
}
