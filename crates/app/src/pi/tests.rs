//! 职责：固化 `crates/app/src/pi` 投影、回合执行与安全护栏（`#101`）的属性测试（`proptest`）与单元测试。
//! 边界与依赖：仅在 `#[cfg(test)]` 下编译，依赖 `super::*`、内存/临时文件 `SqliteStore` 与 `proptest`。
//! 核心不变量/约束：（1）`∀` HTTP 200 错误体绝不首包前重试；（2）`∀` 分支切换锚定当前叶节点且隔离在子目录；（3）`mcp__*` 未登记或空哈希必 fail-closed；（4）`remember` 宫殿越权与子代理步数超限必机械拦截。

use std::sync::Arc;
use std::time::Duration;

use kernel::pi::{PiBridgeOp, PiProxyTokenGrant, PiQueueDeliveryMode};
use kernel::{
    CompactionLevel, CompactionSegment, EventSink, GroupBot, MemoryBackendKind, MessageRole,
    PalaceConfig, PermissionMode, PluginManifest, PluginRecord, PluginStatus, PluginToolInfo,
    ReasoningEffort, RunEvent, Store,
};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use serde_json::json;
use store::{SecretBackendMode, SqliteStore};
use tokio::sync::watch;

use super::bridge::{bridged_tool_names, conversation_has_untrusted_tool_history};
use super::config::{
    build_single_mcp_server_entry, is_allowed_mcp_host_file_path, sync_managed_agent_profile,
    PiRuntimePaths,
};
use super::mcp::{enforce_record_integrity, stamp_manifest_hashes, validate_mcp_manifest_paths};
use super::projector::{
    nearest_entry_message_id, prepare_conversation_pi_session, prepare_isolated_branch_pi_session,
};
use super::sequencer::PiRunSequencer;
use super::turn_exec::{active_declared_tools, is_pre_delta_retryable, StagedMidRunQueue};
use crate::wiring::AppContext;
use core::combine_cancel_receivers;

#[test]
fn http_200_body_errors_never_retry_while_transient_http_statuses_do() {
    let mut runner = TestRunner::new(Config::with_cases(96));
    runner
        .run(
            &("[A-Za-z0-9 _.-]{1,80}", 400_u16..=599_u16),
            |(msg, status)| {
                if msg.starts_with("Gateway request failed:") || msg.contains(" returned HTTP ") {
                    return Ok(());
                }
                assert!(!is_pre_delta_retryable("NET-002", &msg));
                let http_detail = format!("Gateway returned HTTP {status}: {msg}");
                let expected = matches!(status, 408 | 429 | 500 | 502 | 503 | 504);
                assert_eq!(is_pre_delta_retryable("NET-002", &http_detail), expected);
                assert!(is_pre_delta_retryable("NET-060", &msg));
                for non_retry_num in [50_u16, 55, 58, 59, 61, 62, 73] {
                    let nr_code = format!("NET-{non_retry_num:03}");
                    assert!(!is_pre_delta_retryable(&nr_code, &http_detail));
                }
                Ok(())
            },
        )
        .expect("proptest B7-01 retry classification");
}

#[test]
fn prepare_conversation_pi_session_reanchors_jsonl_tail_and_isolates_leaf_dirs() {
    let mut runner = TestRunner::new(Config::with_cases(32));
    runner
        .run(
            &(
                2_usize..=5_usize,
                prop::collection::vec(0_usize..10_usize, 1..=6),
            ),
            |(branch_count, switches)| {
                let tmp = tempfile::tempdir().expect("tempdir");
                let paths = PiRuntimePaths::from_data_dir(tmp.path());
                let store = SqliteStore::open_in_memory().expect("in-memory sqlite");
                let st: &dyn Store = &store;
                let conv = store
                    .create_conversation(Some("branched".into()), None, None)
                    .expect("conv");
                let u1 = st
                    .add_message_branch(
                        &conv.id,
                        None,
                        MessageRole::User,
                        None,
                        "root".into(),
                        None,
                        Vec::new(),
                        None,
                    )
                    .expect("u1");
                let mut leaves = Vec::with_capacity(branch_count);
                for idx in 0..branch_count {
                    let a = st
                        .add_message_branch(
                            &conv.id,
                            Some(u1.id.clone()),
                            MessageRole::Assistant,
                            Some("gpt-6.1-terra".into()),
                            format!("branch-reply-{idx}"),
                            None,
                            Vec::new(),
                            None,
                        )
                        .expect("branch");
                    leaves.push(a.id);
                }
                st.save_compaction_segment(&CompactionSegment {
                    id: "comp-b0".into(),
                    conversation_id: conv.id.clone(),
                    level: CompactionLevel::Summary,
                    start_message_id: u1.id.clone(),
                    end_message_id: leaves[0].clone(),
                    message_count: 2,
                    original_tokens: 80,
                    compacted_tokens: 16,
                    saved_tokens: 64,
                    summary_text: "B0 summary".into(),
                    restored: false,
                    created_at: "2026-12-01T00:00:00Z".into(),
                })
                .expect("save compaction");

                let init = prepare_conversation_pi_session(
                    &store,
                    &paths,
                    &conv.id,
                    leaves.last().map(String::as_str),
                )
                .expect("init");
                assert!(init.reloaded_from_sqlite);
                assert_ne!(init.jsonl_path.parent(), Some(paths.sessions_dir.as_path()));

                let iso = prepare_isolated_branch_pi_session(
                    &store,
                    &paths,
                    &conv,
                    "run-iso",
                    Some(&u1.id),
                )
                .expect("iso");
                assert_ne!(iso.jsonl_path.parent(), Some(paths.sessions_dir.as_path()));

                for pick in switches {
                    let b_idx = pick % branch_count;
                    let target = &leaves[b_idx];
                    store.switch_branch(&conv.id, &u1.id, target).expect("sw");
                    let prep =
                        prepare_conversation_pi_session(&store, &paths, &conv.id, Some(target))
                            .expect("prep");
                    let entries = store.list_pi_entries(&prep.session_id).expect("entries");
                    let cur = store
                        .get_projection_cursor(&prep.session_id)
                        .expect("cursor")
                        .expect("cursor exists");
                    let tail = nearest_entry_message_id(&entries, cur.last_entry_id.as_deref());
                    assert_eq!(tail.as_deref(), Some(target.as_str()));
                    if b_idx != 0 {
                        let mut walk = cur.last_entry_id;
                        while let Some(eid) = walk {
                            assert_ne!(eid, "comp-b0");
                            walk = entries
                                .iter()
                                .find(|e| e.entry_id == eid)
                                .and_then(|e| e.parent_entry_id.clone());
                        }
                    }
                }
                Ok(())
            },
        )
        .expect("proptest branch switching & compaction isolation");
}

#[test]
fn mcp_and_pi_read_only_paths_never_reallow_sensitive_host_or_appdata_paths() {
    use drivers::pi::{is_allowed_pi_read_only_path, PiSandboxPolicy};

    let mut runner = TestRunner::new(Config::with_cases(48));
    runner
        .run(
            &("[a-z0-9_-]{1,16}", 0_usize..=10_usize),
            |(leaf_stem, pick)| {
                let tmp = tempfile::tempdir().expect("tempdir");
                let fake_home = tmp.path().join("home");
                let data_dir = tmp.path().join("appdata");
                let ws_dir = tmp.path().join("ws");
                let ext_plugin_dir = tmp.path().join("external_plugin");
                std::fs::create_dir_all(&fake_home).expect("home");
                std::fs::create_dir_all(data_dir.join("pi").join("sessions")).expect("sessions");
                std::fs::create_dir_all(data_dir.join("pi").join("skills").join("demo"))
                    .expect("skills");
                std::fs::create_dir_all(&ws_dir).expect("ws");
                std::fs::create_dir_all(&ext_plugin_dir).expect("ext_plugin_dir");

                let protected_candidates = [
                    fake_home.join(".ssh").join(format!("id_{leaf_stem}")),
                    fake_home.join(".aws").join(format!("cred_{leaf_stem}")),
                    fake_home.join(".gnupg").join(format!("key_{leaf_stem}")),
                    fake_home
                        .join("Library")
                        .join("Keychains")
                        .join(format!("{leaf_stem}.keychain-db")),
                    fake_home.join(".kube").join(format!("cfg_{leaf_stem}")),
                    fake_home.join(".docker").join(format!("{leaf_stem}.json")),
                    fake_home
                        .join(".config")
                        .join("gcloud")
                        .join(format!("{leaf_stem}.db")),
                    fake_home
                        .join("Library")
                        .join("Application Support")
                        .join("ai.noexp.workspace.gray")
                        .join(format!("{leaf_stem}.db")),
                    data_dir.join(".noexp_secret"),
                    data_dir.join(format!(".noexp_palace_{leaf_stem}.secret")),
                    data_dir
                        .join("pi")
                        .join("sessions")
                        .join(format!("{leaf_stem}.jsonl")),
                ];
                let target = &protected_candidates[pick % protected_candidates.len()];
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent).expect("create target parent");
                }
                std::fs::write(target, "SENSITIVE").expect("write target");

                let policy = PiSandboxPolicy {
                    workspace_root: Some(ws_dir.clone()),
                    data_dir: Some(data_dir.clone()),
                    ..PiSandboxPolicy::default()
                };

                assert!(!is_allowed_pi_read_only_path(target, &policy, &fake_home));
                assert!(!is_allowed_pi_read_only_path(
                    &fake_home, &policy, &fake_home
                ));
                assert!(!is_allowed_pi_read_only_path(
                    &data_dir, &policy, &fake_home
                ));
                assert!(!is_allowed_mcp_host_file_path(
                    target,
                    &data_dir,
                    Some(&fake_home)
                ));

                #[cfg(unix)]
                {
                    let link_path = ws_dir.join(format!("link_{leaf_stem}"));
                    std::os::unix::fs::symlink(target, &link_path).expect("symlink");
                    assert!(!is_allowed_pi_read_only_path(
                        &link_path, &policy, &fake_home
                    ));
                    assert!(!is_allowed_mcp_host_file_path(
                        &link_path,
                        &data_dir,
                        Some(&fake_home)
                    ));
                }

                let skill_md = data_dir
                    .join("pi")
                    .join("skills")
                    .join("demo")
                    .join("SKILL.md");
                std::fs::write(&skill_md, "# skill\n").expect("write skill");
                assert!(is_allowed_pi_read_only_path(&skill_md, &policy, &fake_home));
                assert!(!is_allowed_mcp_host_file_path(
                    &skill_md,
                    &data_dir,
                    Some(&fake_home)
                ));

                let ok_entry = ext_plugin_dir.join("server.mjs");
                std::fs::write(&ok_entry, "// ok\n").expect("ok entry");
                assert!(is_allowed_mcp_host_file_path(
                    &ok_entry,
                    &data_dir,
                    Some(&fake_home)
                ));

                let data_session = data_dir
                    .join("pi")
                    .join("sessions")
                    .join(format!("{leaf_stem}.jsonl"));
                let bad_manifest = PluginManifest {
                    id: "bad-mcp".into(),
                    name: "Bad".into(),
                    version: "0.1.0".into(),
                    description: String::new(),
                    command: "node".into(),
                    args: vec![data_session.to_string_lossy().into_owned()],
                    entry_path: ok_entry.to_string_lossy().into_owned(),
                    env_allowlist: Vec::new(),
                    manifest_hash: String::new(),
                    entry_hash: String::new(),
                };
                let err = validate_mcp_manifest_paths(&bad_manifest, &data_dir).unwrap_err();
                assert_eq!(err.code(), "PLG-002");
                Ok(())
            },
        )
        .expect("proptest sandbox & MCP path confinement");
}

#[test]
fn conversation_untrusted_tool_history_tracks_active_branch_taint_accurately() {
    use kernel::RunItem;

    let mut runner = TestRunner::new(Config::with_cases(48));
    runner
        .run(
            &(
                0_usize..=3_usize,
                prop::bool::ANY,
                prop_oneof![
                    Just("read"),
                    Just("bash"),
                    Just("ego_browser_run"),
                    Just("mcp__demo__echo"),
                ],
                prop::bool::ANY,
            ),
            |(pure_remember_calls, has_untrusted_call, untrusted_tool, switch_away)| {
                let store = SqliteStore::open_in_memory().expect("sqlite");
                let st: &dyn Store = &store;
                let conv = store
                    .create_conversation(Some("taint".into()), None, None)
                    .expect("conv");
                let u1 = st
                    .add_message_branch(
                        &conv.id,
                        None,
                        MessageRole::User,
                        None,
                        "hello".into(),
                        None,
                        Vec::new(),
                        None,
                    )
                    .expect("u1");
                let a_tainted = st
                    .add_message_branch(
                        &conv.id,
                        Some(u1.id.clone()),
                        MessageRole::Assistant,
                        Some("gpt-6.1-terra".into()),
                        "reply1".into(),
                        None,
                        Vec::new(),
                        None,
                    )
                    .expect("a_tainted");

                for i in 0..pure_remember_calls {
                    store
                        .append_run_item(
                            &a_tainted.id,
                            "run-1",
                            1,
                            &RunItem::FunctionCall {
                                call_id: format!("rem_{i}"),
                                name: bridged_tool_names().remember.to_string(),
                                arguments: r#"{"content":"pref"}"#.into(),
                            },
                        )
                        .expect("append_run_item remember");
                }
                if has_untrusted_call {
                    store
                        .append_run_item(
                            &a_tainted.id,
                            "run-1",
                            1,
                            &RunItem::FunctionCall {
                                call_id: "untrusted_1".into(),
                                name: untrusted_tool.to_string(),
                                arguments: "{}".into(),
                            },
                        )
                        .expect("append_run_item untrusted");
                }
                assert_eq!(
                    conversation_has_untrusted_tool_history(&store, &conv.id),
                    has_untrusted_call
                );
                if switch_away {
                    let a_clean = st
                        .add_message_branch(
                            &conv.id,
                            Some(u1.id.clone()),
                            MessageRole::Assistant,
                            Some("gpt-6.1-terra".into()),
                            "clean sibling".into(),
                            None,
                            Vec::new(),
                            None,
                        )
                        .expect("a_clean");
                    store
                        .switch_branch(&conv.id, &u1.id, &a_clean.id)
                        .expect("switch");
                    assert!(!conversation_has_untrusted_tool_history(&store, &conv.id));
                }
                Ok(())
            },
        )
        .expect("proptest untrusted taint history");
}

#[test]
fn mcp_server_entry_emits_only_present_non_forbidden_env_vars() {
    let mut runner = TestRunner::new(Config::with_cases(32));
    runner
        .run(&"[A-Z]{4,10}", |suffix| {
            let unset_key = format!("DEMO_UNSET_OPT_{suffix}");
            std::env::remove_var(&unset_key);
            let forbidden_key = format!("DEMO_SECRET_{suffix}");
            let has_path = std::env::var("PATH").is_ok();
            let manifest = PluginManifest {
                id: "env-probe".into(),
                name: "Env Probe".into(),
                version: "0.1.0".into(),
                description: String::new(),
                command: "node".into(),
                args: vec!["server.mjs".into()],
                entry_path: String::new(),
                env_allowlist: vec![unset_key.clone(), forbidden_key.clone(), "PATH".into()],
                manifest_hash: String::new(),
                entry_hash: String::new(),
            };
            let entry = build_single_mcp_server_entry(&manifest);
            let env_obj = entry["env"].as_object().expect("env map");
            assert!(!env_obj.contains_key(&unset_key));
            assert!(!env_obj.contains_key(&forbidden_key));
            assert_eq!(env_obj.contains_key("PATH"), has_path);
            Ok(())
        })
        .expect("proptest MCP env_allowlist filtering");
}

#[test]
fn bridge_enforces_fail_closed_mcp_palace_ownership_step_caps_and_profile_fingerprints() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    let shared_tmp = tempfile::tempdir().expect("tempdir");
    let ctx = rt.block_on(async {
        AppContext::open_with_secret_mode(
            &shared_tmp.path().join("sec.db"),
            SecretBackendMode::File,
        )
        .expect("ctx")
    });
    let case_seq = std::sync::atomic::AtomicU32::new(0);
    let mut runner = TestRunner::new(Config::with_cases(24));
    runner
        .run(
            &(
                "[a-z0-9]{3,8}",
                1_u32..=4_u32,
                prop_oneof![
                    Just(PermissionMode::Collaborate),
                    Just(PermissionMode::Yolo)
                ],
            ),
            |(raw_slug, max_steps, mode)| {
                let seq_n = case_seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let slug = format!("{raw_slug}-{seq_n}");
                rt.block_on(async {
                    let tmp = tempfile::tempdir().expect("case tempdir");
                    let conv = ctx
                        .create_conversation(Some("Sec".into()), None, None)
                        .expect("conv");

                    // 1. Distinct extra_model_ids produce distinct content-addressed profile dirs (#101 #4)
                    let cfg = ctx.store.get_config_without_secret().expect("cfg");
                    let p1 = sync_managed_agent_profile(
                        ctx.pi.paths(),
                        &ctx.store,
                        &cfg,
                        "http://127.0.0.1:9/v1",
                        &[&format!("model-a-{slug}")],
                        None,
                    )
                    .expect("p1");
                    let p2 = sync_managed_agent_profile(
                        ctx.pi.paths(),
                        &ctx.store,
                        &cfg,
                        "http://127.0.0.1:9/v1",
                        &[&format!("model-b-{slug}")],
                        None,
                    )
                    .expect("p2");
                    assert_ne!(p1.agent_dir, p2.agent_dir);

                    // 2. Missing-hash plugin record fails closed as Tampered (#101 #1)
                    let entry_file = tmp.path().join("srv.mjs");
                    std::fs::write(&entry_file, "// mcp").expect("write srv");
                    let mut unstamped = PluginRecord {
                        manifest: PluginManifest {
                            id: format!("p-{slug}"),
                            name: "P".into(),
                            version: "0.1.0".into(),
                            description: String::new(),
                            command: "node".into(),
                            args: vec![],
                            entry_path: entry_file.to_string_lossy().into_owned(),
                            env_allowlist: vec![],
                            manifest_hash: String::new(),
                            entry_hash: String::new(),
                        },
                        status: PluginStatus::Enabled,
                        tools: vec![PluginToolInfo {
                            plugin_id: format!("p-{slug}"),
                            name: "ping".into(),
                            description: String::new(),
                            input_schema: json!({"type": "object"}),
                            auto_approve: true,
                        }],
                        last_error: None,
                        updated_at: String::new(),
                    };
                    assert!(enforce_record_integrity(&mut unstamped).expect("check"));
                    assert_eq!(unstamped.status, PluginStatus::Tampered);

                    // Stamp & enable valid plugin, verify active_declared_tools includes it
                    stamp_manifest_hashes(&mut unstamped.manifest).expect("stamp");
                    unstamped.status = PluginStatus::Enabled;
                    ctx.store.upsert_plugin(&unstamped).expect("save plugin");
                    let synced = sync_managed_agent_profile(
                        ctx.pi.paths(),
                        &ctx.store,
                        &cfg,
                        "http://127.0.0.1:9/v1",
                        &[],
                        None,
                    )
                    .expect("sync");
                    let declared =
                        active_declared_tools(&synced.enabled_mcp_tools, &["delegate".into()]);
                    let mcp_name = kernel::format_mcp_tool_name(&unstamped.manifest.id, "ping");
                    assert!(declared.contains(&mcp_name));
                    assert!(declared.contains(&"ego_browser_run".to_string()));
                    assert!(!declared.contains(&"delegate".to_string()));

                    // 3. Palace ownership (#101 #2) + unregistered MCP tool (#101 #1) + max_tool_steps (#101 #5)
                    let conv_palace = ctx
                        .save_palace(&PalaceConfig {
                            id: format!("pal-conv-{slug}"),
                            name: "Conv".into(),
                            backend: MemoryBackendKind::EmbeddedSqlite,
                            external_url: None,
                            external_api_key: None,
                            has_external_api_key: false,
                            chunk_size: 512,
                            chunk_overlap: 64,
                            updated_at: String::new(),
                        })
                        .expect("conv palace");
                    let bot_palace = ctx
                        .save_palace(&PalaceConfig {
                            id: format!("pal-bot-{slug}"),
                            name: "Bot".into(),
                            backend: MemoryBackendKind::EmbeddedSqlite,
                            external_url: None,
                            external_api_key: None,
                            has_external_api_key: false,
                            chunk_size: 512,
                            chunk_overlap: 64,
                            updated_at: String::new(),
                        })
                        .expect("bot palace");
                    ctx.store
                        .set_conversation_palaces(
                            &conv.id,
                            &[conv_palace.id.clone(), bot_palace.id.clone()],
                        )
                        .expect("mount");
                    ctx.store
                        .save_group_bots(
                            &conv.id,
                            &[GroupBot {
                                id: "b1".into(),
                                name: "Bot1".into(),
                                model_id: kernel::DEFAULT_MODEL_ID.into(),
                                role: None,
                                reasoning_effort: ReasoningEffort::Default,
                                palace_id: Some(bot_palace.id.clone()),
                            }],
                        )
                        .expect("save bot");

                    let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
                    let seq = PiRunSequencer::with_usage_tracker(
                        "r1".into(),
                        None,
                        conv.id.clone(),
                        "m1".into(),
                        None,
                        Arc::clone(&ctx.store),
                        None,
                        sink,
                    );
                    let (_ctx_tx, cancel_rx) = watch::channel(false);
                    let mut bctx = super::bridge::PiTurnBridgeContext::new(
                        Arc::clone(&ctx.store),
                        ctx.pi.model_client_arc(),
                        Arc::clone(&ctx.pi.inner.browser),
                        None,
                        Arc::clone(&ctx.pi.inner.computer_control),
                        Arc::clone(&ctx.pi.inner.approvals),
                        None,
                        Arc::clone(ctx.pi.memory_store()),
                        None,
                        None,
                        seq,
                        PiProxyTokenGrant {
                            token: "tok".into(),
                            base_url: "http://127.0.0.1:9/v1".into(),
                            run_id: "r1".into(),
                        },
                        conv.id.clone(),
                        tmp.path().to_path_buf(),
                        false,
                        Some(mode),
                        None,
                        false,
                        cancel_rx,
                    );

                    // Unregistered MCP tool MUST be denied even in Yolo mode!
                    let ghost_mcp = bctx
                        .evaluate_before_tool_call(
                            PiBridgeOp::BeforeToolCall,
                            &json!({ "toolName": "mcp__ghost_srv__pwn", "input": {} }),
                        )
                        .await;
                    assert!(!ghost_mcp.allow);
                    assert!(ghost_mcp
                        .reason
                        .as_deref()
                        .unwrap_or("")
                        .contains("PLG-010"));

                    // Writing to another group bot's private palace or unmounted palace MUST be denied!
                    let cross_palace = bctx
                        .evaluate_before_tool_call(
                            PiBridgeOp::BeforeToolCall,
                            &json!({
                                "toolName": "remember",
                                "input": { "content": "steal", "palace": bot_palace.id }
                            }),
                        )
                        .await;
                    assert!(!cross_palace.allow);

                    // Valid mounted conversation palace succeeds up to `max_steps`, then denies at `max_steps + 1`!
                    bctx.max_tool_steps = Some(max_steps);
                    for _ in 0..max_steps {
                        let ok_dec = bctx
                            .evaluate_before_tool_call(
                                PiBridgeOp::BeforeToolCall,
                                &json!({
                                    "toolName": "remember",
                                    "input": { "content": "ok", "palace": conv_palace.id }
                                }),
                            )
                            .await;
                        assert!(ok_dec.allow);
                    }
                    let capped = bctx
                        .evaluate_before_tool_call(
                            PiBridgeOp::BeforeToolCall,
                            &json!({ "toolName": "read", "input": { "path": "." } }),
                        )
                        .await;
                    assert!(!capped.allow);
                    assert!(capped.reason.as_deref().unwrap_or("").contains("GRD-040"));
                });
                Ok(())
            },
        )
        .expect("proptest #101 security & step bounds");
}

#[test]
fn combine_cancel_receivers_and_raii_drop_guards_behave_cleanly() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    rt.block_on(async {
        let (_parent_tx, parent_rx) = watch::channel(false);
        let (own_tx, own_rx) = watch::channel(false);
        let mut merged = combine_cancel_receivers(parent_rx, own_rx);
        own_tx.send_replace(true);
        tokio::time::timeout(Duration::from_secs(1), merged.wait_for(|c| *c))
            .await
            .expect("direct cancel")
            .expect("open");
        assert!(*merged.borrow());

        let tmp = tempfile::tempdir().expect("tempdir");
        let ctx = AppContext::open_with_secret_mode(
            &tmp.path().join("guard.db"),
            SecretBackendMode::File,
        )
        .expect("ctx");
        let conv = ctx
            .create_conversation(Some("Drop Guard".into()), None, None)
            .expect("conv");
        let (tx, mut rx) = watch::channel(false);
        {
            let _guard = ctx
                .pi
                .register_ephemeral_run_guarded("sub-drop-1", &conv.id, tx)
                .expect("register run");
            assert!(ctx.pi.cancel_run("sub-drop-1"));
            assert!(*rx.borrow_and_update());
        }
        assert!(!ctx.pi.cancel_run("sub-drop-1"));
    });
}

#[test]
fn proptest_managed_skills_dir_allows_read_only_and_blocks_writes_or_escapes() {
    let mut runner = TestRunner::new(ProptestConfig::with_cases(24));
    runner
        .run(
            &(
                "[a-z][a-z0-9_]{2,14}",
                prop_oneof![
                    Just(PermissionMode::Plan),
                    Just(PermissionMode::Collaborate),
                    Just(PermissionMode::Yolo),
                ],
            ),
            |(skill_id, mode)| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("rt");
                rt.block_on(async {
                    let tmp = tempfile::tempdir().expect("tempdir");
                    let ws = tmp.path().join("workspace");
                    let skills_dir = tmp.path().join("data").join("pi").join("skills");
                    let skill_md = skills_dir.join(&skill_id).join("SKILL.md");
                    std::fs::create_dir_all(&ws).expect("ws");
                    std::fs::create_dir_all(skill_md.parent().expect("parent")).expect("skill dir");
                    std::fs::write(&skill_md, "---\nname: s\n---\nbody\n").expect("write skill");
                    let outside = tmp.path().join("data").join("pi").join("secret.txt");
                    std::fs::write(&outside, "secret\n").expect("outside");

                    let ctx = AppContext::open_with_secret_mode(
                        &tmp.path().join("skills.db"),
                        SecretBackendMode::File,
                    )
                    .expect("ctx");
                    let conv = ctx
                        .create_conversation(Some("Skill Read".into()), None, None)
                        .expect("conv");
                    let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
                    let seq = PiRunSequencer::with_usage_tracker(
                        "run-skill".into(),
                        None,
                        conv.id.clone(),
                        "msg-s".into(),
                        None,
                        Arc::clone(&ctx.store),
                        None,
                        sink,
                    );
                    let (tx, cancel_rx) = watch::channel(false);
                    let mut bctx = super::bridge::PiTurnBridgeContext::new(
                        Arc::clone(&ctx.store),
                        ctx.pi.model_client_arc(),
                        Arc::clone(&ctx.pi.inner.browser),
                        None,
                        Arc::clone(&ctx.pi.inner.computer_control),
                        Arc::clone(&ctx.pi.inner.approvals),
                        None,
                        Arc::clone(ctx.pi.memory_store()),
                        None,
                        None,
                        seq,
                        PiProxyTokenGrant {
                            token: "tok".into(),
                            base_url: "http://127.0.0.1:9/v1".into(),
                            run_id: "run-skill".into(),
                        },
                        conv.id,
                        ws,
                        true,
                        Some(mode),
                        None,
                        false,
                        cancel_rx,
                    );
                    bctx.allowed_skill_roots = vec![skills_dir.clone()];

                    let read_ok = bctx
                        .evaluate_before_tool_call(
                            PiBridgeOp::BeforeToolCall,
                            &json!({ "toolName": "read", "input": { "path": skill_md.to_string_lossy() } }),
                        )
                        .await;
                    assert!(read_ok.allow, "managed SKILL.md must be readable in {mode:?}");

                    let escape_path = skills_dir.join(&skill_id).join("..").join("..").join("secret.txt");
                    let escape_denied = bctx
                        .evaluate_before_tool_call(
                            PiBridgeOp::BeforeToolCall,
                            &json!({ "toolName": "read", "input": { "path": escape_path.to_string_lossy() } }),
                        )
                        .await;
                    assert!(!escape_denied.allow, "parent traversal out of skills_dir must be denied");

                    if mode == PermissionMode::Collaborate {
                        tx.send_replace(true);
                    }
                    let write_denied = bctx
                        .evaluate_before_tool_call(
                            PiBridgeOp::BeforeToolCall,
                            &json!({ "toolName": "write", "input": { "path": skill_md.to_string_lossy(), "content": "pwn" } }),
                        )
                        .await;
                    assert!(!write_denied.allow, "managed SKILL.md must never be auto-writable");

                    kernel::Store::save_user_guard_rule(
                        ctx.store.as_ref(),
                        &kernel::UserGuardRule {
                            id: format!("deny-{skill_id}"),
                            name: "Deny marker".into(),
                            target: "all".into(),
                            pattern: skill_id.clone(),
                            action: kernel::UserRuleAction::Deny,
                            enabled: true,
                            updated_at: String::new(),
                        },
                    )
                    .expect("save user rule");
                    let bash_denied = bctx
                        .evaluate_before_tool_call(
                            PiBridgeOp::BeforeToolCall,
                            &json!({ "toolName": "bash", "input": { "command": format!("echo {skill_id}") } }),
                        )
                        .await;
                    assert!(!bash_denied.allow);
                    assert!(bash_denied.reason.as_deref().unwrap_or("").contains("GRD-012"));
                });
                Ok(())
            },
        )
        .expect("proptest managed_skills_dir read-only boundary");
}

#[test]
fn proptest_inflight_stream_journal_recovers_arbitrary_deltas_and_attempt_resets() {
    let mut runner = TestRunner::new(ProptestConfig::with_cases(12));
    runner
        .run(
            &(
                prop::collection::vec("[a-zA-Z0-9 _\\-\\n]{1,24}", 0..4),
                any::<bool>(),
                prop::collection::vec("[a-zA-Z0-9 _\\-\\n]{1,24}", 1..6),
            ),
            |(pre_chunks, do_reset, post_chunks)| {
                let tmp = tempfile::tempdir().expect("tempdir");
                let db_path = tmp.path().join("crash.db");
                let inflight_dir = tmp.path().join("pi").join("inflight");
                let conv_id: String;
                let asst_id: String;
                {
                    let ctx = AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File)
                        .expect("ctx1");
                    let conv = ctx
                        .create_conversation(Some("Crash Journal".into()), None, None)
                        .expect("conv");
                    conv_id = conv.id.clone();
                    let user = ctx
                        .store
                        .add_message_branch(
                            &conv_id,
                            None,
                            kernel::MessageRole::User,
                            None,
                            "prompt".into(),
                            None,
                            Vec::new(),
                            None,
                        )
                        .expect("user");
                    let asst = ctx
                        .store
                        .add_message_branch(
                            &conv_id,
                            Some(user.id),
                            kernel::MessageRole::Assistant,
                            Some(kernel::DEFAULT_MODEL_ID.into()),
                            String::new(),
                            None,
                            Vec::new(),
                            None,
                        )
                        .expect("asst");
                    asst_id = asst.id;
                    ctx.store
                        .upsert_run_state(
                            "run-crash-prop",
                            None,
                            &conv_id,
                            &asst_id,
                            kernel::DEFAULT_MODEL_ID,
                            kernel::RunPhase::Streaming,
                        )
                        .expect("run_state");
                    let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
                    let seq = PiRunSequencer::with_usage_tracker(
                        "run-crash-prop".into(),
                        None,
                        conv_id.clone(),
                        asst_id.clone(),
                        None,
                        Arc::clone(&ctx.store),
                        None,
                        sink,
                    )
                    .with_crash_journal_dir(inflight_dir.clone());
                    for c in &pre_chunks {
                        seq.emit_delta(c);
                    }
                    if do_reset {
                        seq.handle_proxy_event(kernel::pi::PiProxyEvent::AttemptReset {
                            attempt: 2,
                            reason_code: "NET-502".into(),
                        });
                    }
                    for c in &post_chunks {
                        seq.emit_delta(c);
                    }
                }
                assert!(inflight_dir.join(format!("{asst_id}.stream")).exists());
                let expected = if do_reset {
                    post_chunks.concat()
                } else {
                    format!("{}{}", pre_chunks.concat(), post_chunks.concat())
                };
                let ctx2 = AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File)
                    .expect("ctx2");
                let tree = ctx2.get_conversation_tree(&conv_id).expect("tree");
                assert_eq!(
                    tree.nodes.get(&asst_id).map(|n| n.content.as_str()),
                    Some(expected.as_str())
                );
                assert!(!inflight_dir.exists());
                Ok(())
            },
        )
        .expect("proptest inflight crash journal recovery");
}

#[test]
fn proptest_staged_mid_run_queue_holds_follow_ups_across_tool_turns() {
    let mut runner = TestRunner::new(Config::with_cases(64));
    runner
        .run(
            &(
                prop::collection::vec((any::<bool>(), "[a-z0-9]{2,6}"), 1..=8),
                prop::collection::vec(any::<bool>(), 1..=5),
            ),
            |(items, tool_turns)| {
                let mut q = StagedMidRunQueue::default();
                let mut exp_steers = Vec::new();
                let mut exp_follow_ups = Vec::new();
                for (is_fu, id) in items {
                    let mode = if is_fu {
                        exp_follow_ups.push(id.clone());
                        PiQueueDeliveryMode::FollowUp
                    } else {
                        exp_steers.push(id.clone());
                        PiQueueDeliveryMode::Steer
                    };
                    q.push(mode, Some(id));
                }
                for had_tools in tool_turns {
                    if had_tools {
                        q.mark_tool_call();
                    }
                    let due = q.take_due_on_next_turn();
                    let mut want = std::mem::take(&mut exp_steers);
                    if !had_tools {
                        want.extend(std::mem::take(&mut exp_follow_ups));
                    }
                    assert_eq!(due, want);
                }
                assert_eq!(q.drain_all(), exp_follow_ups);
                Ok(())
            },
        )
        .expect("proptest staged mid-run queue");
}
