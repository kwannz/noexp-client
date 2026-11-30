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
