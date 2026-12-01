use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;

use drivers::MockBrowserDriver;
use kernel::BrowserDriver;
use kernel::AppError;
use net::sync_gateway_models;
use kernel::{EventSink, RunDonePayload, RunEvent};
use crate::guard::AskGate;
use crate::run::RunEngine;
use super::{read_http_request, setup_runner_with_gateway};
use kernel::{
    GlobalConfig, RunPhase, RetryMessageRequest, RiskCategory, SendMessageRequest,
    SshHostConfig,
};
use drivers::MockSshExecutor;
use kernel::{SshRawOutput, Store};
use crate::tools::SshManager;
use store::SqliteStore;

#[tokio::test]
async fn openai_agentic_ssh_tool_loop_with_hitl_approval_and_offloading() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        // Turn 1: model calls high-risk SSH command on prod-app-01
        let (mut s1, _) = listener.accept().await.expect("accept 1");
        let req1 = read_http_request(&mut s1).await;
        assert!(req1.contains("\"tools\""));
        assert!(req1.contains("\"ssh_exec\""));
        let sse1 = concat!(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_ssh_1\",\"type\":\"function\",\"function\":{\"name\":\"ssh_exec\",\"arguments\":\"{\\\"profile_id\\\":\\\"prod-app-01\\\",\\\"command\\\":\\\"systemctl restart nginx\\\"}\"}}]}}]}\n\n",
            "data: [DONE]\n\n"
        );
        let resp1 = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            sse1.len(),
            sse1
        );
        s1.write_all(resp1.as_bytes()).await.expect("write 1");

        // Turn 2: model receives tool result (including offloaded ref) and outputs final answer
        let (mut s2, _) = listener.accept().await.expect("accept 2");
        let req2 = read_http_request(&mut s2).await;
        assert!(req2.contains("\"role\":\"tool\""));
        assert!(req2.contains("call_ssh_1"));
        assert!(req2.contains("fetch_ref("));
        let sse2 = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Nginx restarted cleanly and verbose logs were offloaded.\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        let resp2 = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            sse2.len(),
            sse2
        );
        s2.write_all(resp2.as_bytes()).await.expect("write 2");
    });

    let store = Arc::new(SqliteStore::open_in_memory().expect("sqlite"));
    let config = GlobalConfig {
        gateway_base_url: format!("http://{addr}/v1"),
        api_key: "sk-tool-test".to_string(),
        balance_usd: 10.0,
        default_model: "gpt-4.1".to_string(),
        ..Default::default()
    };
    store.save_config(&config).expect("save config");
        let browser: Arc<dyn BrowserDriver> = Arc::new(MockBrowserDriver::default());
    let approvals = Arc::new(AskGate::new());
    let mock_ssh = Arc::new(MockSshExecutor::new());
    // Produce oversized stdout (> 2400 chars) to exercise automatic offload store persistence.
    mock_ssh.set_next_output(SshRawOutput {
        exit_code: 0,
        stdout: "nginx-reload-log-line\n".repeat(200),
        stderr: String::new(),
        duration_ms: 42,
    });
    let ssh = Arc::new(SshManager::new(Arc::clone(&store) as Arc<dyn kernel::Store>,
        mock_ssh.clone() as Arc<dyn kernel::SshDriver>,
    ));
    // Explicitly seed test fixture profile (fresh DB no longer seeds example SSH hosts [T-02]).
    store
        .save_ssh_profile(&SshHostConfig {
            id: "prod-app-01".to_string(),
            alias: "prod-app-01".to_string(),
            label: "prod-app-01".to_string(),
            read_only_mode: true,
            updated_at: String::new(),
        })
        .expect("save test ssh fixture");
    // Connect prod-app-01 so ssh_tool_enabled activates for connected/readonly profiles.
    ssh.connect_profile("prod-app-01", true)
        .await
        .expect("connect mock ssh");
    let runner = RunEngine::new(Arc::new(net::HttpModelClient::default()) as Arc<dyn kernel::ModelClient>, Arc::clone(&store) as Arc<dyn kernel::Store>, browser, Arc::clone(&approvals), ssh);

    let conv = store
        .create_conversation(Some("SSH Ops".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");

    let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = Arc::clone(&events);
    let approvals_sink = Arc::clone(&approvals);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        if let RunEvent::AskRequired(ref req) = ev {
            assert_eq!(req.category, RiskCategory::HighRiskSsh);
            let _ = approvals_sink.resolve_approval(
                &req.request_id,
                true,
                Some("Approved in ops test".to_string()),
            );
        }
        events_sink.lock().expect("lock").push(ev);
    });

    let req = SendMessageRequest {
        conversation_id: conv.id,
        parent_id: None,
        content: "Restart nginx on prod-app-01".to_string(),
        model: Some("gpt-4.1".to_string()),
        skill_id: None,
        attachments: vec![],
        enable_thinking: false,
        enable_browser: false,
        reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
    };
    let (_started, prepared) = runner.prepare_send_message(&req).expect("prepare");
    let outcome = runner.execute_run(prepared, sink).await.expect("tool loop ok");

    assert!(outcome.content.contains("Nginx restarted cleanly"));
    assert!(store.count_stored_outputs().expect("count refs") >= 1);
    assert_eq!(mock_ssh.recorded_commands().len(), 1);

    let captured = events.lock().expect("lock").clone();
    assert!(captured.iter().any(|e| matches!(
        e,
        RunEvent::Phase(p) if p.phase == RunPhase::AwaitingApproval
    )));
    assert!(captured.iter().any(|e| matches!(
        e,
        RunEvent::AskResolved(r) if r.approved
    )));

    server.await.expect("server join");
}

#[tokio::test]
async fn claude_agentic_browser_tool_hitl_rejection_halts_before_execution() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let req = read_http_request(&mut socket).await;
        assert!(req.contains("\"ego_browser_run\""));
        let sse = concat!(
            "event: message_start\n",
            "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":300,\"output_tokens\":0}}}\n\n",
            "event: content_block_start\n",
            "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_pay_1\",\"name\":\"ego_browser_run\",\"input\":{}}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"actions\\\":[{\\\"type\\\":\\\"click\\\",\\\"selector\\\":\\\"#pay-now-checkout\\\"}]}\"}}\n\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n"
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            sse.len(),
            sse
        );
        socket.write_all(resp.as_bytes()).await.expect("write");
    });

    let store = Arc::new(SqliteStore::open_in_memory().expect("sqlite"));
    let config = GlobalConfig {
        gateway_base_url: format!("http://{addr}/v1/messages"),
        api_key: "sk-claude-tool".to_string(),
        default_model: "claude-sonnet-4".to_string(),
        ..Default::default()
    };
    store.save_config(&config).expect("save");
        let browser: Arc<dyn BrowserDriver> = Arc::new(MockBrowserDriver::default());
    let approvals = Arc::new(AskGate::new());
    let ssh = Arc::new(SshManager::new(Arc::clone(&store) as Arc<dyn kernel::Store>,
        Arc::new(MockSshExecutor::new()),
    ));
    let runner = RunEngine::new(Arc::new(net::HttpModelClient::default()) as Arc<dyn kernel::ModelClient>, Arc::clone(&store) as Arc<dyn kernel::Store>, browser, Arc::clone(&approvals), ssh);

    let conv = store
        .create_conversation(
            Some("Checkout Guard".to_string()),
            Some("claude-sonnet-4".to_string()),
            None,
        )
        .expect("conv");

    let approvals_sink = Arc::clone(&approvals);
    let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = Arc::clone(&events);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        if let RunEvent::AskRequired(ref req) = ev {
            assert_eq!(req.category, RiskCategory::Payment);
            let _ = approvals_sink.resolve_approval(
                &req.request_id,
                false,
                Some("User blocked checkout".to_string()),
            );
        }
        events_sink.lock().expect("lock").push(ev);
    });

    let req = SendMessageRequest {
        conversation_id: conv.id,
        parent_id: None,
        content: "Click checkout button".to_string(),
        model: Some("claude-sonnet-4".to_string()),
        skill_id: None,
        attachments: vec![],
        enable_thinking: false,
        enable_browser: true,
        reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
    };
    let (_started, prepared) = runner.prepare_send_message(&req).expect("prepare");
    let err = runner
        .execute_run(prepared, sink)
        .await
        .expect_err("payment rejection should halt run");
    assert!(matches!(err, AppError::ApprovalRejected(_)));

    let captured = events.lock().expect("lock").clone();
    assert!(captured.iter().any(|e| matches!(
        e,
        RunEvent::AskResolved(r) if !r.approved
    )));
    assert!(captured.iter().any(|e| matches!(
        e,
        RunEvent::Error(e) if e.terminal
    )));

    server.await.expect("server join");
}


#[tokio::test]
async fn normal_chat_omits_tools_and_routes_claude_through_openai_aggregation_gateway() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let req = read_http_request(&mut socket).await;
        // Claude model on a generic OpenAI-compatible gateway must use /v1/chat/completions + Bearer.
        assert!(req.contains("POST /v1/chat/completions"));
        assert!(req
            .to_ascii_lowercase()
            .contains("authorization: bearer sk-test-gateway-key"));
        // Idle chat (browser off, SSH disconnected, 0 offloaded refs) must NOT expose browser/SSH/fetch_ref tools.
        assert!(!req.contains("\"ego_browser_run\""));
        assert!(!req.contains("\"ssh_exec\""));
        assert!(!req.contains("\"fetch_ref\""));

        let sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Routed via OpenAI gateway.\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            sse.len(),
            sse
        );
        socket.write_all(resp.as_bytes()).await.expect("write");
    });

    let (store, runner) =
        setup_runner_with_gateway(format!("http://{addr}/v1"), 1, 10.0);
    let conv = store
        .create_conversation(
            Some("Gateway Route".to_string()),
            Some("claude-sonnet-4".to_string()),
            None,
        )
        .expect("conv");

    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let req = SendMessageRequest {
        conversation_id: conv.id,
        parent_id: None,
        content: "Hello aggregation gateway".to_string(),
        model: Some("claude-sonnet-4".to_string()),
        skill_id: None,
        attachments: vec![],
        enable_thinking: false,
        enable_browser: false,
        reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
    };
    let (_started, prepared) = runner.prepare_send_message(&req).expect("prepare");
    let outcome = runner.execute_run(prepared, sink).await.expect("ok");
    assert_eq!(outcome.content, "Routed via OpenAI gateway.");

    server.await.expect("server join");
}


#[tokio::test]
#[ignore = "Live gateway E2E test; set PRISM_LIVE_E2E_CONFIG=/path/to/config.json and run with --ignored --nocapture"]
async fn live_gateway_e2e_from_env() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct LiveE2eConfig {
        gateway_base_url: String,
        api_key: String,
        #[serde(default)]
        username: Option<String>,
        #[serde(default)]
        balance_usd: Option<f64>,
    }

    let cfg_path = std::env::var("PRISM_LIVE_E2E_CONFIG")
        .expect("PRISM_LIVE_E2E_CONFIG env var must point to a JSON file");
    let raw_json = std::fs::read_to_string(&cfg_path).expect("read PRISM_LIVE_E2E_CONFIG");
    let live: LiveE2eConfig =
        serde_json::from_str(&raw_json).expect("parse PRISM_LIVE_E2E_CONFIG JSON");
    assert!(
        !live.api_key.trim().is_empty(),
        "Live E2E config apiKey must not be empty"
    );

    let initial_balance = live.balance_usd.unwrap_or(2.0);
    let store = Arc::new(SqliteStore::open_in_memory().expect("open sqlite"));
        let browser: Arc<dyn BrowserDriver> = Arc::new(MockBrowserDriver::default());
    let approvals = Arc::new(AskGate::new());
    let ssh = Arc::new(SshManager::new(Arc::clone(&store) as Arc<dyn kernel::Store>,
        Arc::new(MockSshExecutor::new()),
    ));
    let runner = RunEngine::new(
        Arc::new(net::HttpModelClient::default()) as Arc<dyn kernel::ModelClient>,
        Arc::clone(&store) as Arc<dyn kernel::Store>,
        browser,
        approvals,
        ssh,
    );

    // 1. Save real gateway config in SQLite
    let config = GlobalConfig {
        gateway_base_url: live.gateway_base_url.clone(),
        api_key: live.api_key.clone(),
        global_user_rules: "Respond concisely in 1-2 sentences.".to_string(),
        balance_usd: initial_balance,
        default_model: "gpt-6-luna".to_string(),
        max_self_heal_retries: 2,
        ..GlobalConfig::default()
    };
    let saved_cfg = store.save_config(&config).expect("save_config");
    assert_eq!(saved_cfg.gateway_base_url, live.gateway_base_url.trim());

    // 2. Live GET /v1/models discovery
    let t_sync = Instant::now();
    let models = sync_gateway_models(net::HttpModelClient::default().client(), &saved_cfg)
        .await
        .expect("sync_gateway_models live");
    let sync_ms = t_sync.elapsed().as_millis();
    let model_ids: Vec<String> = models.iter().map(|m| m.id.clone()).collect();
    println!(
        "[E2E] user={} gateway={} synced {} models in {}ms: {:?}",
        live.username.as_deref().unwrap_or("unknown"),
        saved_cfg.gateway_base_url,
        models.len(),
        sync_ms,
        model_ids
    );
    let primary_model = if model_ids.iter().any(|m| m == "gpt-6-luna") {
        "gpt-6-luna".to_string()
    } else {
        model_ids
            .iter()
            .find(|m| m.to_ascii_lowercase().starts_with("gpt"))
            .cloned()
            .expect("gateway must expose at least one gpt* model")
    };
    let secondary_model = if model_ids.iter().any(|m| m == "gpt-6.1-terra") {
        "gpt-6.1-terra".to_string()
    } else {
        model_ids
            .iter()
            .find(|m| {
                m.as_str() != primary_model.as_str()
                    && m.to_ascii_lowercase().starts_with("gpt")
            })
            .cloned()
            .unwrap_or_else(|| primary_model.clone())
    };

    // 3. Live enhance_prompt_via_gateway
    let t_enh = Instant::now();
    let enhanced = crate::prompt::enhance_prompt_via_gateway(
        &net::HttpModelClient::default(),
        &saved_cfg,
        "Explain SQLite WAL mode in Rust",
        None,
        None,
    )
    .await
    .expect("enhance_prompt_via_gateway live");
    let enh_ms = t_enh.elapsed().as_millis();
    println!(
        "[E2E] enhance_prompt model={} ({}ms) len={} preview={:?}",
        enhanced.model,
        enh_ms,
        enhanced.enhanced_prompt.len(),
        enhanced.enhanced_prompt.chars().take(120).collect::<String>()
    );
    assert!(
        !enhanced.model.is_empty(),
        "enhance_prompt_via_gateway should use live gateway, not local fallback"
    );
    assert!(!enhanced.enhanced_prompt.trim().is_empty());

    // 4. Live streaming chat via spawn_send_message with primary GPT model
    let conv = store
        .create_conversation(
            Some("New Chat".to_string()),
            Some(primary_model.clone()),
            None,
        )
        .expect("create conversation");

    let (done_tx1, done_rx1) = tokio::sync::oneshot::channel::<Result<RunDonePayload, String>>();
    let done_tx1_cell = Arc::new(Mutex::new(Some(done_tx1)));
    let delta_chunks1 = Arc::new(AtomicUsize::new(0));
    let delta_chunks1_sink = Arc::clone(&delta_chunks1);
    let sink1: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| match ev {
        RunEvent::Delta(_) => {
            delta_chunks1_sink.fetch_add(1, Ordering::SeqCst);
        }
        RunEvent::Done(payload) => {
            if let Some(tx) = done_tx1_cell.lock().expect("lock").take() {
                let _ = tx.send(Ok(payload));
            }
        }
        RunEvent::Error(err) if err.terminal => {
            if let Some(tx) = done_tx1_cell.lock().expect("lock").take() {
                let _ = tx.send(Err(err.message));
            }
        }
        _ => {}
    });

    let t_send = Instant::now();
    let started1 = runner
        .spawn_send_message(
            SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "Reply in exactly one short sentence: what is 2 + 2 and why is SQLite WAL useful?".to_string(),
                model: Some(primary_model.clone()),
                skill_id: None,
                attachments: vec![],
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
            },
            sink1,
        )
        .expect("spawn_send_message");
    let done1 = tokio::time::timeout(Duration::from_secs(60), done_rx1)
        .await
        .expect("turn 1 timed out")
        .expect("turn 1 channel")
        .expect("turn 1 gateway succeeded");
    let send_ms = t_send.elapsed().as_millis();

    let msg1 = store
        .get_message_node(&started1.assistant_message_id)
        .expect("persisted msg1");
    let chunks1 = delta_chunks1.load(Ordering::SeqCst);
    println!(
        "[E2E] Turn 1 ({}) in {}ms: chunks={} tokens={} (in={} out={}) cost=${:.6} balance=${:.6} content={:?}",
        primary_model,
        send_ms,
        chunks1,
        done1.usage.total_tokens,
        done1.usage.prompt_tokens,
        done1.usage.completion_tokens,
        done1.usage.cost_usd,
        done1.balance_usd,
        msg1.content.chars().take(160).collect::<String>()
    );
    assert!(chunks1 > 0, "expected streamed harness:delta chunks");
    assert!(!msg1.content.trim().is_empty(), "persisted reply must be non-empty");
    assert!(done1.usage.total_tokens > 0, "expected total_tokens > 0");
    assert!(
        done1.balance_usd < initial_balance,
        "expected balance deducted from {} -> {}",
        initial_balance,
        done1.balance_usd
    );

    let updated_conv = store.get_conversation(&conv.id).expect("updated conv");
    assert_ne!(updated_conv.title, "New Chat", "auto-title should trigger");

    // 5. In-place sibling model switch via spawn_retry_message to secondary GPT model
    let (done_tx2, done_rx2) = tokio::sync::oneshot::channel::<Result<RunDonePayload, String>>();
    let done_tx2_cell = Arc::new(Mutex::new(Some(done_tx2)));
    let delta_chunks2 = Arc::new(AtomicUsize::new(0));
    let delta_chunks2_sink = Arc::clone(&delta_chunks2);
    let sink2: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| match ev {
        RunEvent::Delta(_) => {
            delta_chunks2_sink.fetch_add(1, Ordering::SeqCst);
        }
        RunEvent::Done(payload) => {
            if let Some(tx) = done_tx2_cell.lock().expect("lock").take() {
                let _ = tx.send(Ok(payload));
            }
        }
        RunEvent::Error(err) if err.terminal => {
            if let Some(tx) = done_tx2_cell.lock().expect("lock").take() {
                let _ = tx.send(Err(err.message));
            }
        }
        _ => {}
    });

    let t_retry = Instant::now();
    let started2 = runner
        .spawn_retry_message(
            RetryMessageRequest {
                conversation_id: conv.id.clone(),
                target_assistant_id: started1.assistant_message_id.clone(),
                model: secondary_model.clone(),
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None,
            },
            sink2,
        )
        .expect("spawn_retry_message");
    let done2 = tokio::time::timeout(Duration::from_secs(60), done_rx2)
        .await
        .expect("turn 2 timed out")
        .expect("turn 2 channel")
        .expect("turn 2 gateway succeeded");
    let retry_ms = t_retry.elapsed().as_millis();

    let msg2 = store
        .get_message_node(&started2.assistant_message_id)
        .expect("persisted msg2");
    let chunks2 = delta_chunks2.load(Ordering::SeqCst);
    println!(
        "[E2E] Turn 2 sibling ({}) in {}ms: chunks={} tokens={} cost=${:.6} balance=${:.6} content={:?}",
        secondary_model,
        retry_ms,
        chunks2,
        done2.usage.total_tokens,
        done2.usage.cost_usd,
        done2.balance_usd,
        msg2.content.chars().take(160).collect::<String>()
    );
    assert!(chunks2 > 0);
    assert!(!msg2.content.trim().is_empty());
    assert!(done2.usage.total_tokens > 0);
    assert!(done2.balance_usd <= done1.balance_usd);

    // Verify < 1/2 > sibling branch tree, switch_branch, fork_conversation, mute, and compact
    let user_msg_id = started1.user_message_id.expect("user_message_id");
    let view_after_retry = store.get_tree_view(&conv.id).expect("tree view");
    let parent_node = view_after_retry.nodes.get(&user_msg_id).expect("user parent");
    assert_eq!(parent_node.children_ids.len(), 2, "expected < 1/2 > sibling branches");
    assert_eq!(
        parent_node.active_child_id.as_deref(),
        Some(started2.assistant_message_id.as_str())
    );

    let switched = store
        .switch_branch(&conv.id, &user_msg_id, &started1.assistant_message_id)
        .expect("switch_branch back to 1/2");
    assert_eq!(
        switched.active_path.last().map(|n| n.id.as_str()),
        Some(started1.assistant_message_id.as_str())
    );

    let forked = store
        .fork_conversation(&conv.id, &started1.assistant_message_id)
        .expect("fork_conversation");
    let forked_view = store.get_tree_view(&forked.id).expect("forked view");
    assert_eq!(forked_view.active_path.len(), 2);

    let budget_muted = store
        .set_message_muted_and_budget(&conv.id, &started1.assistant_message_id, true)
        .expect("set_message_muted");
    assert!(budget_muted.muted_saved_tokens > 0);
    let _ = store
        .set_message_muted(&conv.id, &started1.assistant_message_id, false)
        .expect("unmute");

    let compacted = runner
        .compact_conversation_with_model(&conv.id)
        .await
        .expect("compact_conversation_with_model");
    assert!(
        compacted.budget.active_compactions_count >= 1,
        "expected active compaction segment after compact_conversation_with_model"
    );
    println!(
        "[E2E] ALL PASSED: branch <1/2> switch, fork ({}), mute (-{} tok), compact_conversation verified!",
        forked.id, budget_muted.muted_saved_tokens
    );
}

