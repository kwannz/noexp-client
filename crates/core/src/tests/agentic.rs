use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;

use crate::guard::AskGate;
use crate::run::RunEngine;
use crate::tools::SshManager;
use kernel::{
    EventSink, ModelClient, RetryMessageRequest, RunDonePayload, RunEvent, SendMessageRequest,
    Store,
};
use store::SqliteStore;

use super::{accept_generation, setup_runner_with_gateway};

#[tokio::test]
async fn plain_responses_chat_omits_unavailable_tools() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        let (mut socket, req) = accept_generation(&listener).await;
        assert_eq!(
            req.authorization.as_deref(),
            Some("Bearer sk-test-gateway-key")
        );
        // Idle chat (browser off, SSH disconnected, 0 offloaded refs) must NOT expose browser/SSH/fetch_ref tools.
        let body = req.body.to_string();
        for hidden in ["ego_browser_run", "ssh_exec", "fetch_ref"] {
            assert!(
                !body.contains(&format!("\"{hidden}\"")),
                "{hidden} offered to an idle chat"
            );
        }

        let sse = concat!(
            "data: {\"type\":\"response.output_text.delta\",\"output_index\":1,\"content_index\":0,\"delta\":\"Received a Responses reply.\"}\n\n",
            "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_test\",\"status\":\"completed\",\"output\":[]}}\n\n"
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            sse.len(),
            sse
        );
        socket.write_all(resp.as_bytes()).await.expect("write");
    });

    let (_temp, store, runner) = setup_runner_with_gateway(addr, 1);
    let conv = store
        .create_conversation(
            Some("Gateway Route".to_string()),
            Some(kernel::DEFAULT_MODEL_ID.into()),
            None,
        )
        .expect("conv");

    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let req = SendMessageRequest {
        conversation_id: conv.id,
        parent_id: None,
        content: "Hello aggregation gateway".to_string(),
        model: Some(kernel::DEFAULT_MODEL_ID.into()),
        skill_id: None,
        attachments: vec![],
        enable_thinking: false,
        enable_browser: false,
        reasoning_effort: None,
        direct_delegations: Vec::new(),
        preload_skills: Vec::new(),
    };
    let (_started, prepared) = runner.prepare_send_message(&req).expect("prepare");
    let outcome = runner.execute_run(prepared, sink).await.expect("ok");
    assert_eq!(outcome.content, "Received a Responses reply.");

    server.await.expect("server join");
}

#[tokio::test]
#[ignore = "manual NOEXP acceptance with an application database and local file secret storage created for this run"]
async fn live_gateway_e2e_from_saved_acceptance_config() {
    let directory =
        std::env::var_os("NOEXP_ACCEPT_APP_DB").expect("temporary acceptance application database");
    let saved_cfg = SqliteStore::open_with_secret_mode(directory, store::SecretBackendMode::File)
        .expect("open saved acceptance configuration")
        .get_config()
        .expect("load runtime configuration");
    assert_eq!(saved_cfg.gateway_base_url, kernel::DEFAULT_GATEWAY_URL);
    assert!(saved_cfg.has_api_key);
    let store = Arc::new(SqliteStore::open_in_memory().expect("isolated run data"));
    store
        .save_config(&saved_cfg)
        .expect("set temporary run configuration");
    let client = Arc::new(net::HttpModelClient::production().expect("HTTP transport"));
    let models = client
        .sync_gateway_models(&saved_cfg)
        .await
        .expect("live model discovery");
    assert_eq!(
        models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        [kernel::DEFAULT_MODEL_ID]
    );
    let primary_model = kernel::DEFAULT_MODEL_ID.to_string();
    let secondary_model = primary_model.clone();
    let runner = RunEngine::new(
        client.clone(),
        store.clone(),
        Arc::new(drivers::EgoLiteDriver::new(
            drivers::EgoLiteConfig::test_isolated(),
        )),
        Arc::new(AskGate::new()),
        Arc::new(SshManager::new(
            store.clone(),
            Arc::new(drivers::SystemSshExecutor::default()),
        )),
    );

    // 3. Live enhance_prompt_via_gateway
    let enhanced = crate::prompt::enhance_prompt_via_gateway(
        client.as_ref(),
        &saved_cfg,
        "Explain SQLite WAL mode in Rust",
        None,
        None,
    )
    .await
    .expect("enhance_prompt_via_gateway live");
    assert_eq!(enhanced.model, kernel::DEFAULT_MODEL_ID);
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

    let msg1 = store
        .get_message_node(&started1.assistant_message_id)
        .expect("persisted msg1");
    let chunks1 = delta_chunks1.load(Ordering::SeqCst);
    assert!(chunks1 > 0);
    assert!(!msg1.content.trim().is_empty());
    assert_eq!(msg1.token_usage, done1.usage);
    // ACCT-BAL-01: `run:done` carries no balance.
    let done1_json = serde_json::to_value(&done1).expect("done json");
    assert!(done1_json.get("balanceUsd").is_none(), "{done1_json}");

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

    let msg2 = store
        .get_message_node(&started2.assistant_message_id)
        .expect("persisted msg2");
    let chunks2 = delta_chunks2.load(Ordering::SeqCst);
    assert!(chunks2 > 0);
    assert!(!msg2.content.trim().is_empty());
    assert_eq!(msg2.token_usage, done2.usage);
    let done2_json = serde_json::to_value(&done2).expect("done json");
    assert!(done2_json.get("balanceUsd").is_none(), "{done2_json}");

    // Verify < 1/2 > sibling branch tree, switch_branch, fork_conversation, mute, and compact
    let user_msg_id = started1.user_message_id.expect("user_message_id");
    let view_after_retry = store.get_tree_view(&conv.id).expect("tree view");
    let parent_node = view_after_retry
        .nodes
        .get(&user_msg_id)
        .expect("user parent");
    assert_eq!(
        parent_node.children_ids.len(),
        2,
        "expected < 1/2 > sibling branches"
    );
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
        .fork_conversation(&conv.id, Some(&started1.assistant_message_id), &Vec::new)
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
        .compact_conversation_with_model(&conv.id, None, Arc::new(|_: kernel::RunEvent| {}))
        .await
        .expect("compact_conversation_with_model");
    assert!(
        compacted.budget.active_compactions_count >= 1,
        "expected active compaction segment after compact_conversation_with_model"
    );
}
