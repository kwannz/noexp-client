use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use kernel::{
    AppError, ApprovalDecision, AskKind, Command, Conversation, ConversationTreeView,
    GlobalConfig, HarnessEvent, MessageRole, ModelSpec, RuleLayer, SshDriver, SshHostConfig,
};

use crate::wiring::AppContext;

#[test]
fn unified_command_dispatch_covers_config_models_conversations_and_ssh() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build tokio runtime");
    rt.block_on(async {
        let ctx = AppContext::open_in_memory().expect("open in-memory app context");
        let events: Arc<Mutex<Vec<HarnessEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let events_clone = Arc::clone(&events);
        let sink: Arc<dyn kernel::EventSink> = Arc::new(move |ev: HarnessEvent| {
            events_clone.lock().unwrap().push(ev);
        });

        // 1. Config & Models & Presets
        let cfg_val = ctx
            .dispatch(Command::GetConfig, Arc::clone(&sink))
            .await
            .expect("get_config");
        let mut cfg: GlobalConfig = serde_json::from_value(cfg_val).expect("parse GlobalConfig");
        assert_eq!(cfg.balance_usd, 0.0);

        cfg.global_user_rules = "Be concise".to_string();
        cfg.api_key = "sk-secret-dispatch-9911".to_string();
        let saved_val = ctx
            .dispatch(Command::SaveConfig { config: cfg }, Arc::clone(&sink))
            .await
            .expect("save_config");
        let saved: GlobalConfig = serde_json::from_value(saved_val).expect("parse saved config");
        assert_eq!(saved.global_user_rules, "Be concise");
        assert_eq!(
            saved.api_key, "",
            "S-04: save_config must never echo plaintext api_key to client"
        );
        assert!(saved.has_api_key);
        assert_eq!(saved.api_key_hint.as_deref(), Some("sk-...9911"));

        let fetched_val = ctx
            .dispatch(Command::GetConfig, Arc::clone(&sink))
            .await
            .expect("get_config after save");
        let fetched: GlobalConfig = serde_json::from_value(fetched_val).expect("parse fetched");
        assert_eq!(
            fetched.api_key, "",
            "S-04: get_config must never return plaintext api_key to client"
        );
        assert!(fetched.has_api_key);
        assert_eq!(fetched.api_key_hint.as_deref(), Some("sk-...9911"));

        let models_val = ctx
            .dispatch(Command::ListModels, Arc::clone(&sink))
            .await
            .expect("list_models");
        let models: Vec<ModelSpec> = serde_json::from_value(models_val).expect("parse models");
        assert!(!models.is_empty());

        let presets_val = ctx
            .dispatch(Command::ListPresets, Arc::clone(&sink))
            .await
            .expect("list_presets");
        assert!(presets_val.as_array().is_some_and(|a| !a.is_empty()));

        // 2. Conversation lifecycle via dispatch
        let conv_val = ctx
            .dispatch(
                Command::CreateConversation {
                    title: Some("Dispatch Test".to_string()),
                    active_model: Some("gpt-4.1".to_string()),
                    preset_id: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("create_conversation");
        let conv: Conversation = serde_json::from_value(conv_val).expect("parse Conversation");
        assert_eq!(conv.title, "Dispatch Test");

        let renamed_val = ctx
            .dispatch(
                Command::RenameConversation {
                    conversation_id: conv.id.clone(),
                    title: "Renamed Dispatch".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("rename_conversation");
        let renamed: Conversation = serde_json::from_value(renamed_val).expect("parse renamed");
        assert_eq!(renamed.title, "Renamed Dispatch");

        let tree_val = ctx
            .dispatch(
                Command::GetConversationTree {
                    conversation_id: conv.id.clone(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("get_conversation_tree");
        let tree: ConversationTreeView = serde_json::from_value(tree_val).expect("parse tree");
        assert_eq!(tree.conversation.id, conv.id);

        // 3. SSH host config save & event emission + delete
        let profile = SshHostConfig {
            id: "ssh-dispatch-1".to_string(),
            alias: "staging-01".to_string(),
            label: "Staging".to_string(),
            read_only_mode: true,
            updated_at: String::new(),
        };
        let saved_ssh = ctx
            .dispatch(Command::SaveSshProfile { profile }, Arc::clone(&sink))
            .await
            .expect("save_ssh_profile");
        assert_eq!(saved_ssh["id"], "ssh-dispatch-1");
        assert!(
            events.lock().unwrap().iter().any(|ev| matches!(
                ev,
                HarnessEvent::SshStatusUpdated(p) if p.id == "ssh-dispatch-1"
            )),
            "save_ssh_profile dispatch must emit SshStatusUpdated"
        );

        let deleted_ssh = ctx
            .dispatch(
                Command::DeleteSshProfile {
                    profile_id: "ssh-dispatch-1".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("delete_ssh_profile");
        assert_eq!(deleted_ssh, serde_json::Value::Bool(true));

        // 4. Pending approvals + cancel_run (non-existent run returns false)
        let pending = ctx
            .dispatch(Command::ListPendingApprovals, Arc::clone(&sink))
            .await
            .expect("list_pending_approvals");
        assert_eq!(pending.as_array().map(Vec::len), Some(0));

        let cancelled = ctx
            .dispatch(
                Command::CancelRun {
                    run_id: "nonexistent".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("cancel_run");
        assert_eq!(cancelled, serde_json::Value::Bool(false));

        let deleted_conv = ctx
            .dispatch(
                Command::DeleteConversation {
                    conversation_id: conv.id,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("delete_conversation");
        assert_eq!(deleted_conv, serde_json::Value::Bool(true));

        // 5. Diagnostics & client log reporting
        let trace = ctx
            .dispatch(
                Command::GetRunTrace {
                    run_id: None,
                    conversation_id: None,
                    limit: Some(50),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("get_run_trace");
        assert_eq!(trace.as_array().map(Vec::len), Some(0));

        let logged = ctx
            .dispatch(
                Command::ReportClientLog {
                    entry: kernel::ClientLogEntry {
                        level: "info".to_string(),
                        module: "UI-APP".to_string(),
                        event: "test_log".to_string(),
                        message: "client log wired".to_string(),
                        run_id: None,
                        error_code: None,
                        detail: None,
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("report_client_log");
        assert_eq!(logged, serde_json::Value::Bool(true));

        // 6. S-04: test_gateway_connection with an invalid draft key must NOT overwrite saved keychain secret
        let mut bad_draft = fetched.clone();
        bad_draft.gateway_base_url = "http://127.0.0.1:9/v1".to_string();
        bad_draft.api_key = "sk-temporary-bad-test-key".to_string();
        let test_res = ctx
            .dispatch(
                Command::TestGatewayConnection { config: bad_draft },
                Arc::clone(&sink),
            )
            .await;
        assert!(
            test_res.is_err(),
            "unreachable gateway test should return error"
        );
        let after_test = ctx
            .store
            .get_config()
            .expect("read stored config after test");
        assert_eq!(
            after_test.api_key, "sk-secret-dispatch-9911",
            "S-04: failed test_gateway_connection must never mutate stored keychain secret"
        );
    });
}

#[test]
fn s07_app_context_routes_unknown_ssh_host_through_ask_gate_before_persisting_known_hosts() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build runtime");
    rt.block_on(async {
        let ctx = AppContext::open_in_memory().expect("open in-memory app context");
        let events: Arc<Mutex<Vec<HarnessEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let events_c = Arc::clone(&events);
        let sink: Arc<dyn kernel::EventSink> = Arc::new(move |ev: HarnessEvent| {
            events_c.lock().unwrap().push(ev);
        });

        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        let tmp = std::env::temp_dir().join(format!(
            "noexp-s07-known-hosts-{}-{nonce}",
            std::process::id()
        ));
        let known_hosts = tmp.join("known_hosts");
        let kh_approve = known_hosts.clone();

        let scanned = drivers::ssh::ScannedHostKey {
            host: "10.20.30.40".to_string(),
            port: 22,
            key_type: "ssh-ed25519".to_string(),
            fingerprint: "SHA256:Stage4CVerifiedFingerprint".to_string(),
            known_hosts_line: "10.20.30.40 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIStage4C"
                .to_string(),
        };

        // 1. User approves via dispatch(ResolveApproval) -> writes known_hosts with 0600!
        let ctx_approver = ctx.clone();
        let sink_approver = Arc::clone(&sink);
        let approver = tokio::spawn(async move {
            for _ in 0..40 {
                let pending = ctx_approver.list_pending_approvals();
                if let Some(req) = pending.first() {
                    assert_eq!(req.kind, AskKind::TrustHost);
                    assert_eq!(req.rule_layer, Some(RuleLayer::Fixed));
                    assert!(req
                        .matched_snippet
                        .as_deref()
                        .is_some_and(|s| s.contains("SHA256:Stage4CVerifiedFingerprint")));
                    ctx_approver
                        .dispatch(
                            Command::ResolveApproval {
                                request_id: req.request_id.clone(),
                                approved: true,
                                note: None,
                                decision: Some(ApprovalDecision::ApproveOnce),
                            },
                            sink_approver,
                        )
                        .await
                        .expect("resolve trust host");
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("never saw pending TrustHost approval");
        });

        let ok = ctx
            .try_trust_unknown_ssh_host_with_hooks(
                "prod-01",
                "conv-s07",
                sink.as_ref(),
                async move { Ok(scanned) },
                move |ch| {
                    let entry = drivers::ssh::ScannedHostKey {
                        host: ch.host.clone(),
                        port: ch.port,
                        key_type: ch.key_type.clone(),
                        fingerprint: ch.fingerprint.clone(),
                        known_hosts_line: ch.known_hosts_line.clone(),
                    };
                    drivers::ssh::append_trusted_host_key(&kh_approve, &entry)
                },
            )
            .await
            .expect("approved trust succeeds");
        approver.await.expect("approver join");
        assert!(ok);
        let written = std::fs::read_to_string(&known_hosts).expect("read known_hosts");
        assert!(written.contains("10.20.30.40 ssh-ed25519"));
        std::fs::remove_dir_all(&tmp).expect("cleanup s07 temp dir");
    });
}

#[test]
fn t07_dispatch_compact_conversation_uses_model_backed_compaction() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build runtime");
    rt.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut buf = vec![0_u8; 8192];
            let _bytes = socket.read(&mut buf).await.expect("read request");
            let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"## Goal & Constraints\\n- Keep DB lean.\\n\\n## Confirmed Facts\\n- Verified via model.\"}}]}\n\ndata: [DONE]\n\n";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse.len(),
                sse
            );
            socket.write_all(resp.as_bytes()).await.expect("write");
        });

        let ctx = AppContext::open_in_memory().expect("open in-memory app context");
        let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: HarnessEvent| {});
        let mut cfg = ctx.store.get_config().expect("cfg");
        cfg.gateway_base_url = format!("http://{addr}/v1");
        cfg.api_key = "sk-compact-live".to_string();
        cfg.default_model = "gpt-4.1".to_string();
        ctx.store.save_config(&cfg).expect("save cfg");

        let conv = ctx
            .create_conversation(
                Some("Manual Compact".to_string()),
                Some("gpt-4.1".to_string()),
                None,
            )
            .expect("create conv");
        let m1 = ctx
            .store
            .add_message_branch(
                &conv.id,
                None,
                MessageRole::User,
                None,
                "Explain SQLite WAL mode in great detail.".repeat(20),
                None,
                vec![],
                None,
            )
            .expect("m1");
        let m2 = ctx
            .store
            .add_message_branch(
                &conv.id,
                Some(m1.id),
                MessageRole::Assistant,
                Some("gpt-4.1".to_string()),
                "SQLite WAL uses an append-only write-ahead log.".repeat(20),
                None,
                vec![],
                None,
            )
            .expect("m2");
        let _m3 = ctx
            .store
            .add_message_branch(
                &conv.id,
                Some(m2.id),
                MessageRole::User,
                None,
                "Now show checkpoint tuning.".to_string(),
                None,
                vec![],
                None,
            )
            .expect("m3");

        let val = ctx
            .dispatch(
                Command::CompactConversation {
                    conversation_id: conv.id.clone(),
                },
                sink,
            )
            .await
            .expect("manual compact via model");
        server.await.expect("server join");

        let tree: ConversationTreeView = serde_json::from_value(val).expect("parse tree");
        assert_eq!(tree.budget.active_compactions_count, 1);
        assert!(tree.budget.compacted_saved_tokens > 0);
        let segs = ctx.list_compaction_segments(&conv.id).expect("list segs");
        assert_eq!(segs.len(), 1);
        assert!(segs[0].summary_text.contains("Verified via model."));
    });
}

#[cfg(unix)]
#[test]
fn s06_socket_dir_is_user_isolated_and_rejects_symlinks() {
    use std::os::unix::fs::symlink;

    let default_dir = drivers::ssh::client::default_ssh_socket_dir();
    let dir_str = default_dir.to_string_lossy();
    assert!(
        dir_str.starts_with("/tmp/noexp-ssh-") && dir_str.len() == "/tmp/noexp-ssh-".len() + 8,
        "expected per-user hashed socket dir, got {dir_str}"
    );
    let sock = drivers::ssh::client::control_socket_path_for(&default_dir, "prod-very-long-alias-name");
    assert!(
        sock.to_string_lossy().len() < 64,
        "ControlPath must stay well below 104-byte Unix sun_path limit, got {}",
        sock.display()
    );

    // Symlink at socket_dir must be rejected before spawning ssh.
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("time")
        .as_nanos();
    let tmp = std::env::temp_dir().join(format!(
        "noexp-symlink-test-{}-{nonce}",
        std::process::id()
    ));
    let real_target = tmp.join("real");
    let link_path = tmp.join("sock-link");
    std::fs::create_dir_all(&real_target).expect("mkdir");
    symlink(&real_target, &link_path).expect("symlink");

    let exec = drivers::SystemSshExecutor::new("/usr/bin/ssh", 5, link_path, None);
    let host = SshHostConfig {
        id: "demo-id".to_string(),
        alias: "demo-host".to_string(),
        label: "Demo".to_string(),
        read_only_mode: true,
        updated_at: String::new(),
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    let err = rt
        .block_on(exec.connect(&host))
        .expect_err("symlink socket dir must be rejected");
    assert!(
        matches!(err, AppError::Coded { ref code, .. } if code == "SSH-004"),
        "expected SSH-004 error on symlink socket dir, got {err:?}"
    );
    std::fs::remove_dir_all(&tmp).expect("cleanup symlink temp dir");
}

#[test]
fn stage5_dispatch_palace_secrets_crud_auto_cascade_and_manual_browser_ssrf_guard() {
    use kernel::{
        BrowserAction, BrowserExecRequest, EventSink, MemoryBackendKind, MemoryEntry, MemorySource,
        PalaceConfig,
    };

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    rt.block_on(async {

    let tmp = tempfile::tempdir().expect("tempdir");
    let db_path = tmp.path().join("noexp.db");
    let ctx = AppContext::open(&db_path).expect("open app ctx");
    let events = Arc::new(std::sync::Mutex::new(Vec::<HarnessEvent>::new()));
    let events_c = Arc::clone(&events);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: HarnessEvent| {
        events_c.lock().expect("lock").push(ev);
    });

    // 1. Save palace with external_api_key -> stored in secret store, redacted on read.
    let saved_val = ctx
        .dispatch(
            Command::SavePalace {
                palace: PalaceConfig {
                    id: "p-main".to_string(),
                    name: "Main Palace".to_string(),
                    backend: MemoryBackendKind::EmbeddedSqlite,
                    external_url: None,
                    external_api_key: Some("qdrant-secret-999".to_string()),
                    has_external_api_key: false,
                    embedding_model: "text-embedding-3-small".to_string(),
                    embedding_dim: 1536,
                    chunk_size: 800,
                    chunk_overlap: 120,
                    keyword_only: true,
                    updated_at: String::new(),
                },
            },
            Arc::clone(&sink),
        )
        .await
        .expect("save palace");
    let saved: PalaceConfig = serde_json::from_value(saved_val).expect("parse saved palace");
    assert_eq!(saved.id, "p-main");
    assert!(saved.external_api_key.is_none());
    assert!(saved.has_external_api_key);

    // 2. Mount palace & verify ListMountedPalaces
    let conv = ctx
        .create_conversation(Some("Stage5 App".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");
    let _mounted = ctx
        .dispatch(
            Command::MountPalaces {
                conversation_id: conv.id.clone(),
                palace_ids: vec!["p-main".to_string()],
            },
            Arc::clone(&sink),
        )
        .await
        .expect("mount");
    let listed_mounts_val = ctx
        .dispatch(
            Command::ListMountedPalaces {
                conversation_id: conv.id.clone(),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("list mounted");
    let listed_mounts: Vec<kernel::ConversationPalaceMount> =
        serde_json::from_value(listed_mounts_val).expect("parse mounts");
    assert_eq!(listed_mounts.len(), 1);
    assert_eq!(listed_mounts[0].palace_id, "p-main");

    // 3. Remember explicit + auto-distilled entries, export/rebuild, then delete conversation
    let explicit_val = ctx
        .dispatch(
            Command::RememberEntry {
                palace_id: "p-main".to_string(),
                room: "prefs".to_string(),
                content: "Always write Rust unit tests".to_string(),
                conversation_id: Some(conv.id.clone()),
                message_id: None,
                source: MemorySource::ExplicitUser,
            },
            Arc::clone(&sink),
        )
        .await
        .expect("remember explicit");
    let explicit: MemoryEntry = serde_json::from_value(explicit_val).expect("parse explicit");

    let _auto_val = ctx
        .dispatch(
            Command::RememberEntry {
                palace_id: "p-main".to_string(),
                room: "prefs".to_string(),
                content: "Temporary auto distilled preference".to_string(),
                conversation_id: Some(conv.id.clone()),
                message_id: None,
                source: MemorySource::AutoDistill,
            },
            Arc::clone(&sink),
        )
        .await
        .expect("remember auto");

    let rebuilt = ctx
        .dispatch(
            Command::RebuildPalaceIndex {
                palace_id: "p-main".to_string(),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("rebuild");
    assert_eq!(rebuilt.as_u64(), Some(2));

    // Delete conversation -> AutoDistill deleted, ExplicitUser preserved!
    let _deleted = ctx
        .dispatch(
            Command::DeleteConversation {
                conversation_id: conv.id.clone(),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("delete conv");
    let exported_val = ctx
        .dispatch(
            Command::ExportPalace {
                palace_id: "p-main".to_string(),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("export");
    let exported: Vec<MemoryEntry> = serde_json::from_value(exported_val).expect("parse exported");
    assert_eq!(exported.len(), 1);
    assert_eq!(exported[0].id, explicit.id);

    // 4. Manual execute_browser_script routes through run_guarded_browser_actions and blocks SSRF (S-09/S-10)
    let space = ctx
        .allocate_browser_space_with_profile(None, None, sink.as_ref())
        .await
        .expect("allocate space");
    let ssrf_err = ctx
        .dispatch(
            Command::ExecuteBrowserScript {
                req: BrowserExecRequest {
                    space_id: space.space_id,
                    conversation_id: None,
                    actions: vec![BrowserAction::Navigate {
                        url: "http://127.0.0.1:8080/admin".to_string(),
                    }],
                    task_done_cleanup: false,
                },
            },
            Arc::clone(&sink),
        )
        .await
        .expect_err("manual execute_browser_script must block loopback SSRF");
    assert!(
        ssrf_err.to_string().contains("BRW-020") || ssrf_err.to_string().to_lowercase().contains("private"),
        "expected SSRF error, got: {ssrf_err}"
    );
    });
}

#[test]
fn stage7a_dispatch_plugins_rules_roles_telemetry_and_diagnose() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio rt");
    rt.block_on(async {
        let ctx = AppContext::open_in_memory().expect("in-memory ctx");
        let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: HarnessEvent| {});

        // 1. Plugin two-step registration lifecycle backed by real Node MCP demo plugin
        let demo_server = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("examples")
            .join("mcp-demo-plugin")
            .join("server.mjs");
        let demo_path_str = demo_server.to_string_lossy().to_string();
        let reg_val = ctx
            .dispatch(
                Command::RegisterPluginManifest {
                    manifest: kernel::PluginManifest {
                        id: "sample-mcp".to_string(),
                        name: "Sample MCP".to_string(),
                        version: "0.1.0".to_string(),
                        description: "Sample stdio MCP plugin".to_string(),
                        command: "node".to_string(),
                        args: vec![demo_path_str.clone()],
                        entry_path: demo_path_str,
                        env_allowlist: vec!["PATH".to_string()],
                        manifest_hash: String::new(),
                        entry_hash: String::new(),
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("register plugin");
        let reg: kernel::PluginRecord = serde_json::from_value(reg_val).expect("parse plugin");
        assert_eq!(reg.status, kernel::PluginStatus::ManifestPending);
        assert_eq!(reg.manifest.manifest_hash.len(), 64);
        assert_eq!(reg.manifest.entry_hash.len(), 64);

        let started_val = ctx
            .dispatch(
                Command::ApprovePluginStart {
                    plugin_id: "sample-mcp".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("approve start");
        let started: kernel::PluginRecord =
            serde_json::from_value(started_val).expect("parse started");
        assert_eq!(started.status, kernel::PluginStatus::ToolsPending);
        assert!(
            started.tools.iter().any(|t| t.name == "echo_text"),
            "approve_plugin_start must discover real MCP demo plugin tools"
        );

        let enabled_val = ctx
            .dispatch(
                Command::EnablePluginTools {
                    plugin_id: "sample-mcp".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("enable tools");
        let enabled: kernel::PluginRecord =
            serde_json::from_value(enabled_val).expect("parse enabled");
        assert_eq!(enabled.status, kernel::PluginStatus::Enabled);

        // 2. Guard rules: Fixed rule exceptions MUST be rejected; Default exceptions & Ask/Deny rules pass
        let fixed_err = ctx
            .dispatch(
                Command::SaveRuleException {
                    exception: kernel::GuardRuleException {
                        id: String::new(),
                        rule_id: "floor_payment_keyword".to_string(),
                        scope: "https://shop.example".to_string(),
                        note: "Attempted bypass".to_string(),
                        created_at: String::new(),
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect_err("Fixed rule exception must be rejected");
        assert!(fixed_err.to_string().to_lowercase().contains("fixed"));

        ctx.dispatch(
            Command::SaveRuleException {
                exception: kernel::GuardRuleException {
                    id: String::new(),
                    rule_id: "default_external_submit_keyword".to_string(),
                    scope: "https://staging.example".to_string(),
                    note: "Staging form".to_string(),
                    created_at: String::new(),
                },
            },
            Arc::clone(&sink),
        )
        .await
        .expect("Default rule exception allowed");

        ctx.dispatch(
            Command::SaveUserGuardRule {
                rule: kernel::UserGuardRule {
                    id: String::new(),
                    name: "Deny drop table".to_string(),
                    target: "ssh".to_string(),
                    pattern: "DROP TABLE".to_string(),
                    action: kernel::UserRuleAction::Deny,
                    enabled: true,
                    updated_at: String::new(),
                },
            },
            Arc::clone(&sink),
        )
        .await
        .expect("Save user guard rule");

        let rules_val = ctx
            .dispatch(Command::ListGuardRules, Arc::clone(&sink))
            .await
            .expect("list guard rules");
        let snap: kernel::GuardRulesSnapshot =
            serde_json::from_value(rules_val).expect("parse guard rules snapshot");
        assert!(!snap.fixed_rules.is_empty());
        assert_eq!(snap.exceptions.len(), 1);
        assert_eq!(snap.user_rules.len(), 1);

        let reset_val = ctx
            .dispatch(Command::ResetGuardRules, Arc::clone(&sink))
            .await
            .expect("reset rules");
        let reset_snap: kernel::GuardRulesSnapshot =
            serde_json::from_value(reset_val).expect("parse reset snapshot");
        assert!(reset_snap.exceptions.is_empty());
        assert!(reset_snap.user_rules.is_empty());

        // 3. Agent roles: 5 built-ins read-only, unknown tools rejected, valid custom role saved
        let bad_tool_err = ctx
            .dispatch(
                Command::SaveCustomRole {
                    role: kernel::CustomRoleConfig {
                        id: "custom-bad".to_string(),
                        name: "Bad Role".to_string(),
                        description: "Invalid tool".to_string(),
                        system_prompt: "Test".to_string(),
                        allowed_tools: vec!["nonexistent_tool".to_string()],
                        max_tool_steps: 4,
                        max_duration_secs: 30,
                        updated_at: String::new(),
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect_err("unknown tool in custom role must be rejected");
        assert!(bad_tool_err.to_string().contains("nonexistent_tool"));

        ctx.dispatch(
            Command::SaveCustomRole {
                role: kernel::CustomRoleConfig {
                    id: "custom-reviewer".to_string(),
                    name: "Code Reviewer".to_string(),
                    description: "Read-only review".to_string(),
                    system_prompt: "Review carefully.".to_string(),
                    allowed_tools: vec!["fetch_ref".to_string(), "retrieve".to_string()],
                    max_tool_steps: 6,
                    max_duration_secs: 60,
                    updated_at: String::new(),
                },
            },
            Arc::clone(&sink),
        )
        .await
        .expect("save valid custom role");

        let roles_val = ctx
            .dispatch(Command::ListAgentRoles, Arc::clone(&sink))
            .await
            .expect("list roles");
        let roles: Vec<kernel::AgentRoleInfo> =
            serde_json::from_value(roles_val).expect("parse roles");
        assert_eq!(roles.len(), 6);
        assert_eq!(roles.iter().filter(|r| r.is_builtin).count(), 5);

        // 4. Telemetry defaults to Off & configurable endpoint + preview
        let tel_val = ctx
            .dispatch(Command::GetTelemetryConfig, Arc::clone(&sink))
            .await
            .expect("get telemetry");
        let tel: kernel::TelemetryConfig = serde_json::from_value(tel_val).expect("parse tel");
        assert_eq!(tel.mode, kernel::TelemetryMode::Off);

        let prev_val = ctx
            .dispatch(
                Command::PreviewTelemetryPayload {
                    mode: Some(kernel::TelemetryMode::FullLogs),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("preview telemetry");
        let prev: kernel::TelemetryPreview =
            serde_json::from_value(prev_val).expect("parse preview");
        assert!(prev.warning.is_some());

        // 5. Diagnose report runs all 7 HealthProbes cleanly & guard rule changes are in run_trace
        let diag_val = ctx
            .dispatch(Command::RunDiagnose, Arc::clone(&sink))
            .await
            .expect("run diagnose");
        let diag: kernel::DiagnoseReport =
            serde_json::from_value(diag_val).expect("parse diagnose");
        let subsystems: Vec<&str> = diag.items.iter().map(|i| i.subsystem.as_str()).collect();
        for expected in [
            "store",
            "keychain",
            "gateway",
            "memory_palaces",
            "browser",
            "ssh",
            "plugins",
        ] {
            assert!(
                subsystems.contains(&expected),
                "Diagnose report missing HealthProbe '{expected}', got: {subsystems:?}"
            );
        }
        let rule_traces = ctx
            .store
            .list_run_trace(None, Some("system"), 50)
            .expect("rule traces");
        assert!(rule_traces.iter().any(|t| t.event == "guard_rule_saved"));
        assert!(rule_traces.iter().any(|t| t.event == "guard_rules_reset"));

        // Cleanly disable the demo MCP plugin child process.
        let disabled_val = ctx
            .dispatch(
                Command::DisablePlugin {
                    plugin_id: "sample-mcp".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("disable plugin");
        let disabled: kernel::PluginRecord =
            serde_json::from_value(disabled_val).expect("parse disabled");
        assert_eq!(disabled.status, kernel::PluginStatus::Disabled);
    });
}
