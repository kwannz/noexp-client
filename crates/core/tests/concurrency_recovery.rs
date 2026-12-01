//! Card 1 Item 4: Concurrency cap recovery after rate-limit (429) and per-gateway isolation.

use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use core::{AskGate, RunEngine, SshManager};
use drivers::{MockBrowserDriver, MockSshExecutor};
use kernel::{EventSink, GlobalConfig, RunEvent, SendMessageRequest};
use net::HttpModelClient;
use store::SqliteStore;

async fn read_http_req(sock: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    loop {
        let n = sock.read(&mut tmp).await.expect("read req");
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..pos]);
            let content_len = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    if k.eq_ignore_ascii_case("content-length") {
                        v.trim().parse::<usize>().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            if buf.len() >= pos + 4 + content_len {
                break;
            }
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn sse_ok_response(text: &str) -> String {
    let body = format!(
        "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{text}\"}}}}]}}\n\ndata: [DONE]\n\n"
    );
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    )
}

fn rate_limit_429_response() -> String {
    let body = r#"{"error":{"message":"rate limit exceeded","type":"rate_limit_error"}}"#;
    format!(
        "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 0\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    )
}

async fn run_one_turn(runner: &RunEngine, conv_id: &str, text: &str) {
    let (_, prep) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_id.to_string(),
            parent_id: None,
            content: text.to_string(),
            model: Some("gpt-4.1".to_string()),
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
            let (mut sock, _) = listener.accept().await.expect("accept");
            let _req = read_http_req(&mut sock).await;
            let resp = if req_idx < 2 {
                rate_limit_429_response()
            } else {
                sse_ok_response(&format!("turn-{req_idx}"))
            };
            sock.write_all(resp.as_bytes()).await.expect("write resp");
        }
    });

    let store = Arc::new(SqliteStore::open_in_memory().expect("db"));
    store
        .save_config(&GlobalConfig {
            gateway_base_url: format!("http://{addr}/v1"),
            api_key: "sk-recovery".to_string(),
            default_model: "gpt-4.1".to_string(),
            max_self_heal_retries: 2,
            ..Default::default()
        })
        .expect("save config");

    let runner = RunEngine::new(
        Arc::new(HttpModelClient::production().expect("HTTP transport")),
        store.clone(),
        Arc::new(MockBrowserDriver::default()),
        Arc::new(AskGate::new()),
        Arc::new(SshManager::new(
            store.clone(),
            Arc::new(MockSshExecutor::new()),
        )),
    )
    .with_retry_base_backoff(Duration::from_millis(2));

    let conv = store
        .create_conversation(Some("Recovery".to_string()), Some("gpt-4.1".to_string()), None)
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
