//! Card 1 Item 4: Concurrency cap recovery after rate-limit (429) on the NOEXP Responses gateway.

#[allow(dead_code)]
#[path = "../../../tests/support/responses.rs"]
mod responses;

use std::sync::Arc;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;

use core::{AskGate, RunEngine, SshManager};
use drivers::{EgoLiteConfig, EgoLiteDriver, SystemSshExecutor};
use kernel::{EventSink, GatewayTransport, GlobalConfig, RunEvent, SendMessageRequest};
use net::HttpModelClient;
use store::{SecretBackendMode, SqliteStore};

async fn run_one_turn(runner: &RunEngine, conv_id: &str, text: &str) {
    let (_, prep) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_id.to_string(),
            parent_id: None,
            content: text.to_string(),
            model: Some(kernel::DEFAULT_MODEL_ID.to_string()),
            skill_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare send");
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    runner.execute_run(prep, sink).await.expect("execute run");
}

#[test]
fn concurrency_cap_decrements_on_429_and_recovers_by_one_every_5_consecutive_successes() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    // Script:
    // Run 1: 429 (cap 3->2), retry 429 (cap 2->1), retry 200 OK (success #1, cap still 1)
    // Runs 2..=4: 3 more 200 OK (successes #2,#3,#4 -> cap still 1)
    // Run 5: 200 OK (success #5 -> cap recovers 1->2!)
    // Runs 6..=9: 4 more 200 OK (successes #1..#4 -> cap still 2)
    // Run 10: 200 OK (success #5 -> cap recovers 2->3!)
    // Runs 11..=15: 5 more 200 OK (cap stays at default 3!)
    let server = tokio::spawn(async move {
        for req_idx in 0..17 {
            let (mut socket, request) = responses::accept(&listener).await;
            assert_eq!(request.body["model"], kernel::DEFAULT_MODEL_ID);
            if req_idx < 2 {
                let body = r#"{"error":{"message":"rate limit exceeded","type":"rate_limit_error"}}"#;
                let reply = format!(
                    "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 0\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(reply.as_bytes()).await.expect("write 429");
            } else {
                let sse = responses::streamed(
                    &format!("resp_{req_idx}"), "", &[&format!("turn-{req_idx}")], None,
                );
                responses::reply(socket, "200 OK", "text/event-stream", &sse).await;
            }
        }
    });

    let dir = tempfile::tempdir().expect("temp dir");
    let store = Arc::new(
        SqliteStore::open_with_secret_mode(dir.path().join("app.db"), SecretBackendMode::File)
            .expect("isolated SQLite"),
    );
    store
        .save_config(&GlobalConfig {
            gateway_transport: GatewayTransport::Http,
            api_key: "local-fixture-only".to_string(),
            max_self_heal_retries: 2,
            ..Default::default()
        })
        .expect("save config");

    let runner = RunEngine::new(
        Arc::new(HttpModelClient::for_loopback(addr).expect("HTTP transport")),
        store.clone(),
        Arc::new(EgoLiteDriver::new(EgoLiteConfig::test_isolated())),
        Arc::new(AskGate::new()),
        Arc::new(SshManager::new(
            store.clone(),
            Arc::new(SystemSshExecutor::default()),
        )),
    )
    .with_retry_base_backoff(Duration::from_millis(2));

    let conv = store
        .create_conversation(
            Some("Recovery".to_string()), Some(kernel::DEFAULT_MODEL_ID.to_string()), None,
        )
        .expect("conv");

    assert_eq!(runner.current_tool_concurrency(), 3);

    // Run 1: two 429s drop cap 3 -> 2 -> 1, then retry succeeds (streak = 1).
    run_one_turn(&runner, &conv.id, "run-1").await;
    assert_eq!(
        runner.current_tool_concurrency(),
        1,
        "two 429s must drop concurrency cap from 3 down to min 1"
    );

    // Runs 2..=4: successes #2, #3, #4 -> still 1.
    for i in 2..=4 {
        run_one_turn(&runner, &conv.id, &format!("run-{i}")).await;
        assert_eq!(
            runner.current_tool_concurrency(),
            1,
            "cap must stay 1 before 5th consecutive success (after run {i})"
        );
    }

    // Run 5: 5th consecutive success -> cap recovers 1 -> 2!
    run_one_turn(&runner, &conv.id, "run-5").await;
    assert_eq!(
        runner.current_tool_concurrency(),
        2,
        "cap must recover from 1 to 2 on the 5th consecutive success"
    );

    // Runs 6..=9: 4 more successes -> still 2.
    for i in 6..=9 {
        run_one_turn(&runner, &conv.id, &format!("run-{i}")).await;
        assert_eq!(runner.current_tool_concurrency(), 2);
    }

    // Run 10: 10th consecutive success -> cap recovers 2 -> 3!
    run_one_turn(&runner, &conv.id, "run-10").await;
    assert_eq!(
        runner.current_tool_concurrency(),
        3,
        "cap must recover from 2 to default 3 after 5 more consecutive successes"
    );

    // Runs 11..=15: cap must never exceed default 3.
    for i in 11..=15 {
        run_one_turn(&runner, &conv.id, &format!("run-{i}")).await;
        assert_eq!(runner.current_tool_concurrency(), 3);
    }

    server.await.expect("server join");
    });
}
