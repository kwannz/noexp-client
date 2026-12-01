use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use chrono::Utc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;

use drivers::{MockBrowserDriver, MockSshExecutor};
use kernel::{
    AppError, AppResult, BrowserAction, BrowserDriver, BrowserExecResult, BrowserSpaceState,
    BrowserSpaceStatus, EventSink, GlobalConfig, RunEvent, StoredOutput, SendMessageRequest,
    SshHostConfig, SshRawOutput, Store, ToolCallRequest,
};
use net::HttpModelClient;
use store::SqliteStore;

use crate::guard::AskGate;
use crate::orchestrate::{
    compute_remaining_child_budget, wire_orchestrator, AdaptiveConcurrency, BatchToolScheduler,
    BuiltInRole, DelegateToolPayload,
};
use crate::run::{RunEngine, SubRunSpec};
use crate::tools::SshManager;

async fn read_http_req(socket: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0_u8; 4096];
    let mut content_len: Option<usize> = None;
    let mut header_end: Option<usize> = None;
    loop {
        let n = socket.read(&mut chunk).await.expect("read req");
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if header_end.is_none() {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let headers = String::from_utf8_lossy(&buf[..pos]);
                for line in headers.lines() {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            content_len = v.trim().parse::<usize>().ok();
                        }
                    }
                }
            }
        }
        if let Some(hend) = header_end {
            let expected = hend + content_len.unwrap_or(0);
            if buf.len() >= expected {
                break;
            }
        }
    }
    String::from_utf8_lossy(&buf).to_string()
}

fn sse_resp(sse: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        sse.len(),
        sse
    )
}

/// Scenario 1 (Section 6.3):
/// - Task delegated -> Verifier rejects verbal-only first attempt -> Code automatically triggers
///   1 rework passing exact feedback -> Worker uses tool to generate verifiable stored evidence ->
///   Verifier approves -> Parent completes with `status=completed`, `reworkCount=1`, verified `evidence`.
/// - Also verifies verbal-only completion WITHOUT acceptance_criteria is forced to `incomplete`.
#[tokio::test]
async fn scenario1_delegate_rework_once_then_pass_and_reject_evidence_free_completion() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let captured_reqs = Arc::new(Mutex::new(Vec::<String>::new()));
    let reqs_c = Arc::clone(&captured_reqs);

    let server = tokio::spawn(async move {
        let capture = |req_text: String| {
            reqs_c.lock().expect("lock").push(req_text);
        };
        // Req 1: Parent turn 1 -> calls delegate with acceptance_criteria
        let (mut s1, _) = listener.accept().await.expect("accept 1");
        capture(read_http_req(&mut s1).await);
        let sse1 = concat!(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_del_1\",\"type\":\"function\",\"function\":{\"name\":\"delegate\",\"arguments\":\"{\\\"task\\\":\\\"Check uptime on prod-1\\\",\\\"role\\\":\\\"operator\\\",\\\"acceptance_criteria\\\":\\\"Must report exact uptime from ssh_exec\\\"}\"}}]}}]}\n\n",
            "data: [DONE]\n\n"
        );
        s1.write_all(sse_resp(sse1).as_bytes()).await.expect("w1");

        // Req 2: Worker attempt 0 -> verbal-only claim without running ssh_exec
        let (mut s2, _) = listener.accept().await.expect("accept 2");
        capture(read_http_req(&mut s2).await);
        let sse2 = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Server looks fine (no tool called).\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        s2.write_all(sse_resp(sse2).as_bytes()).await.expect("w2");

        // Req 3: Verifier attempt 0 -> rejects with concrete v2 JSON rework feedback
        let (mut s3, _) = listener.accept().await.expect("accept 3");
        capture(read_http_req(&mut s3).await);
        let sse3 = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"{\\\"passed\\\":false,\\\"criteria\\\":[{\\\"text\\\":\\\"Must report exact uptime from ssh_exec\\\",\\\"result\\\":\\\"not_met\\\",\\\"checked\\\":\\\"no stored evidence\\\"}],\\\"rework\\\":\\\"Run uptime via ssh_exec on prod-1 to produce stored evidence.\\\"}\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        s3.write_all(sse_resp(sse3).as_bytes()).await.expect("w3");

        // Req 4: Worker rework attempt 1 -> calls ssh_exec(prod-1, uptime)
        let (mut s4, _) = listener.accept().await.expect("accept 4");
        capture(read_http_req(&mut s4).await);
        let sse4 = concat!(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_sub_ssh\",\"type\":\"function\",\"function\":{\"name\":\"ssh_exec\",\"arguments\":\"{\\\"profile_id\\\":\\\"prod-1\\\",\\\"command\\\":\\\"uptime\\\"}\"}}]}}]}\n\n",
            "data: [DONE]\n\n"
        );
        s4.write_all(sse_resp(sse4).as_bytes()).await.expect("w4");

        // Req 5: Worker rework attempt 1 turn 2 -> reports exact uptime
        let (mut s5, _) = listener.accept().await.expect("accept 5");
        capture(read_http_req(&mut s5).await);
        let sse5 = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"prod-1 uptime verified: up 99 days, load 0.05.\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        s5.write_all(sse_resp(sse5).as_bytes()).await.expect("w5");

        // Req 6: Verifier attempt 1 -> passes with valid v2 JSON
        let (mut s6, _) = listener.accept().await.expect("accept 6");
        capture(read_http_req(&mut s6).await);
        let sse6 = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"{\\\"passed\\\":true,\\\"criteria\\\":[{\\\"text\\\":\\\"Must report exact uptime from ssh_exec\\\",\\\"result\\\":\\\"met\\\",\\\"checked\\\":\\\"Verified with stored SSH output.\\\"}],\\\"rework\\\":\\\"\\\"}\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        s6.write_all(sse_resp(sse6).as_bytes()).await.expect("w6");

        // Req 7: Parent turn 2 -> receives DelegateOutput JSON and answers user
        let (mut s7, _) = listener.accept().await.expect("accept 7");
        capture(read_http_req(&mut s7).await);
        let sse7 = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Delegated operator confirmed prod-1 is up 99 days.\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        s7.write_all(sse_resp(sse7).as_bytes()).await.expect("w7");

        // Req 8 & 9: Second test (verbal-only delegate without acceptance_criteria -> forced Incomplete!)
        let (mut s8, _) = listener.accept().await.expect("accept 8");
        capture(read_http_req(&mut s8).await);
        let sse8 = concat!(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_del_no_ev\",\"type\":\"function\",\"function\":{\"name\":\"delegate\",\"arguments\":\"{\\\"task\\\":\\\"Summarize status\\\",\\\"role\\\":\\\"researcher\\\"}\"}}]}}]}\n\n",
            "data: [DONE]\n\n"
        );
        s8.write_all(sse_resp(sse8).as_bytes()).await.expect("w8");

        let (mut s9, _) = listener.accept().await.expect("accept 9");
        capture(read_http_req(&mut s9).await);
        let sse9 = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Completed verbally with zero tool evidence.\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        s9.write_all(sse_resp(sse9).as_bytes()).await.expect("w9");

        let (mut s10, _) = listener.accept().await.expect("accept 10");
        capture(read_http_req(&mut s10).await);
        let sse10 = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Noted incomplete due to missing evidence.\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        s10.write_all(sse_resp(sse10).as_bytes()).await.expect("w10");
    });

    let store = Arc::new(SqliteStore::open_in_memory().expect("db"));
    store
        .save_config(&GlobalConfig {
            gateway_base_url: format!("http://{addr}/v1"),
            api_key: "sk-s6".to_string(),
            default_model: "gpt-4.1".to_string(),
            ..Default::default()
        })
        .expect("cfg");
    store
        .save_ssh_profile(&SshHostConfig {
            id: "prod-1".to_string(),
            alias: "prod-1".to_string(),
            label: "Prod 1".to_string(),
            read_only_mode: true,
            updated_at: String::new(),
        })
        .expect("save ssh");
    let mock_ssh = Arc::new(MockSshExecutor::new());
    mock_ssh.set_next_output(SshRawOutput {
        exit_code: 0,
        stdout: "up 99 days, load average: 0.05, 0.04, 0.02\n".to_string(),
        stderr: String::new(),
        duration_ms: 12,
    });
    let ssh = Arc::new(SshManager::new(store.clone(), mock_ssh.clone()));
    ssh.connect_profile("prod-1", true).await.expect("connect");

    let runner = wire_orchestrator(RunEngine::new(
        Arc::new(HttpModelClient::default()),
        store.clone(),
        Arc::new(MockBrowserDriver::default()),
        Arc::new(AskGate::new()),
        ssh,
    ));

    let conv = store
        .create_conversation(Some("S6 Delegate".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");
    // Seed earlier parent history that MUST NOT leak into isolated sub-runs!
    store
        .add_message_branch(
            &conv.id,
            None,
            kernel::MessageRole::User,
            None,
            "PRIVATE_PARENT_HISTORY_SENTINEL_XYZ".to_string(),
            None,
            vec![],
            None,
        )
        .expect("seed history");

    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let (_, prep1) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "Please check prod-1 uptime via sub-agent".to_string(),
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prep1");
    let parent_run_id = prep1.run_id.clone();
    let out1 = runner.execute_run(prep1, sink.clone()).await.expect("run1");
    assert!(out1.content.contains("up 99 days"));

    // Run 2: verbal-only completion MUST be forced to Incomplete by code!
    let (_, prep2) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "Delegate a quick summary".to_string(),
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prep2");
    let _out2 = runner.execute_run(prep2, sink).await.expect("run2");

    let reqs = captured_reqs.lock().expect("lock");
    assert_eq!(reqs.len(), 10);
    // Root run exposes canonical `delegate` tool schema; isolated sub-runs MUST NOT expose `delegate`!
    assert!(
        reqs[0].contains("\"name\":\"delegate\""),
        "Root run with wire_orchestrator must expose delegate tool spec"
    );
    assert!(
        !reqs[1].contains("\"name\":\"delegate\""),
        "Worker sub-run must NEVER expose recursive delegate tool"
    );
    assert!(
        !reqs[2].contains("\"name\":\"delegate\""),
        "Verifier sub-run must NEVER expose recursive delegate tool"
    );
    // Isolated sub-run MUST use versioned L3 v2 role template and MUST NOT contain parent history!
    assert!(
        reqs[1].contains("[LAYER 3: ROLE — OPERATOR v2]"),
        "Worker sub-run must inject versioned operator_v2.md template at L3"
    );
    assert!(
        !reqs[1].contains("PRIVATE_PARENT_HISTORY_SENTINEL_XYZ"),
        "Sub-run must be isolated and MUST NOT receive parent conversation history"
    );
    // Rework brief MUST include verifier feedback!
    assert!(
        reqs[3].contains("Run uptime via ssh_exec on prod-1 to produce stored evidence."),
        "Rework attempt must include verifier feedback"
    );
    // Parent turn 2 received canonical DelegateToolPayload JSON: status=completed, rework_attempts=1, verified=true, ref_sub_ evidence!
    assert!(reqs[6].contains("\\\"status\\\":\\\"completed\\\""));
    assert!(reqs[6].contains("\\\"rework_attempts\\\":1"));
    assert!(reqs[6].contains("\\\"verified\\\":true"));
    assert!(reqs[6].contains("ref_sub_"));

    // Run 2 parent turn 2 received status=incomplete because worker produced zero stored evidence!
    assert!(
        reqs[9].contains("\\\"status\\\":\\\"incomplete\\\""),
        "Evidence-free verbal completion MUST be forced to status=incomplete, got: {}",
        reqs[9]
    );

    // Verify run_trace hierarchy (parent_run_id + role) AND delegate_completed payload!
    let all_traces = store
        .list_run_trace(None, Some(&conv.id), 200)
        .expect("traces");
    let child_traces: Vec<_> = all_traces
        .iter()
        .filter(|t| t.parent_run_id.as_deref() == Some(parent_run_id.as_str()))
        .collect();
    assert!(
        child_traces.iter().any(|t| t.role.as_deref() == Some("operator")),
        "run_trace must record operator sub-run with parent_run_id"
    );
    assert!(
        child_traces.iter().any(|t| t.role.as_deref() == Some("verifier")),
        "run_trace must record verifier sub-run with parent_run_id"
    );
    assert!(
        all_traces.iter().any(|t| t.event == "delegate_rework"),
        "run_trace must record delegate_rework event"
    );
    let completed_trace = all_traces
        .iter()
        .find(|t| t.run_id == parent_run_id && t.event == "delegate_completed")
        .expect("parent run_trace must record delegate_completed payload for UI");
    let parsed_payload: DelegateToolPayload =
        serde_json::from_str(&completed_trace.summary).expect("valid DelegateToolPayload JSON");
    assert_eq!(parsed_payload.role, BuiltInRole::Operator);
    assert_eq!(parsed_payload.rework_attempts, 1);
    assert_eq!(parsed_payload.verified, Some(true));
    assert!(!parsed_payload.result.evidence.is_empty());
    assert!(
        child_traces
            .iter()
            .any(|t| t.event == "sub_tool_done" && t.summary.contains("ref=ref_sub_")),
        "sub_tool_done trace must include ref=ref_sub_* tag for UI extraction"
    );
    assert!(
        child_traces
            .iter()
            .any(|t| t.role.as_deref() == Some("verifier") && t.event == "verifier_rejected"),
        "rejected verifier child run must record verifier_rejected failure event"
    );

    server.await.expect("join");
}

/// Scenario 2 (Section 6.3):
/// - Same-turn concurrent execution: `cap=1` vs `cap=3` produce byte-for-byte identical output
///   order even when later calls finish first; `cap=3` runs concurrently.
/// - HTTP 429 rate-limit response automatically decrements concurrency cap by 1 down to floor 1.
#[tokio::test]
async fn scenario2_same_turn_concurrency_cap1_vs_cap3_identical_order_and_429_throttle() {
    // 1. Direct scheduler comparison: cap=1 vs cap=3 with reverse completion delays
    let calls = vec![
        ToolCallRequest {
            id: "c0".to_string(),
            name: "fetch_ref".to_string(),
            arguments: r#"{"ref_id":"r0"}"#.to_string(),
        },
        ToolCallRequest {
            id: "c1".to_string(),
            name: "fetch_ref".to_string(),
            arguments: r#"{"ref_id":"r1"}"#.to_string(),
        },
        ToolCallRequest {
            id: "c2".to_string(),
            name: "fetch_ref".to_string(),
            arguments: r#"{"ref_id":"r2"}"#.to_string(),
        },
    ];
    let delays_ms = [60_u64, 30_u64, 5_u64];

    let sched_serial = BatchToolScheduler::new(1);
    let serial_out = sched_serial
        .execute_turn_calls("conv-1", calls.clone(), move |idx, tc| async move {
            tokio::time::sleep(Duration::from_millis(delays_ms[idx])).await;
            format!("{}:{}", tc.id, tc.arguments)
        })
        .await;

    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let active_c = Arc::clone(&active);
    let peak_c = Arc::clone(&peak);
    let sched_parallel = BatchToolScheduler::new(3);
    let parallel_out = sched_parallel
        .execute_turn_calls("conv-1", calls, move |idx, tc| {
            let a = Arc::clone(&active_c);
            let p = Arc::clone(&peak_c);
            async move {
                let now = a.fetch_add(1, Ordering::SeqCst) + 1;
                p.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(delays_ms[idx])).await;
                a.fetch_sub(1, Ordering::SeqCst);
                format!("{}:{}", tc.id, tc.arguments)
            }
        })
        .await;

    assert_eq!(
        serial_out, parallel_out,
        "cap=1 and cap=3 MUST produce byte-for-byte identical ordered outputs"
    );
    assert!(
        peak.load(Ordering::SeqCst) >= 2,
        "cap=3 should execute independent calls concurrently"
    );

    // 2. AdaptiveConcurrency unit check + real HTTP 429 integration on RunEngine
    let ctrl = AdaptiveConcurrency::default();
    assert_eq!(ctrl.current_cap(), 3);
    assert_eq!(ctrl.on_rate_limit(), (3, 2));
    assert_eq!(ctrl.on_rate_limit(), (2, 1));
    assert_eq!(ctrl.on_rate_limit(), (1, 1));

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        // Attempt 0: HTTP 429 Too Many Requests
        let (mut s1, _) = listener.accept().await.expect("accept 429");
        let _r1 = read_http_req(&mut s1).await;
        let body429 = r#"{"error":"rate limit exceeded"}"#;
        let resp429 = format!(
            "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 0\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body429.len(),
            body429
        );
        s1.write_all(resp429.as_bytes()).await.expect("w429");

        // Attempt 1: 200 OK
        let (mut s2, _) = listener.accept().await.expect("accept 200");
        let _r2 = read_http_req(&mut s2).await;
        let sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Recovered after 429.\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        s2.write_all(sse_resp(sse).as_bytes()).await.expect("w200");
    });

    let store = Arc::new(SqliteStore::open_in_memory().expect("db"));
    store
        .save_config(&GlobalConfig {
            gateway_base_url: format!("http://{addr}/v1"),
            api_key: "sk-429".to_string(),
            default_model: "gpt-4.1".to_string(),
            max_self_heal_retries: 2,
            ..Default::default()
        })
        .expect("cfg");
    let runner = RunEngine::new(
        Arc::new(HttpModelClient::default()),
        store.clone(),
        Arc::new(MockBrowserDriver::default()),
        Arc::new(AskGate::new()),
        Arc::new(SshManager::new(
            store.clone(),
            Arc::new(MockSshExecutor::new()),
        )),
    )
    .with_retry_base_backoff(Duration::from_millis(5));
    assert_eq!(runner.current_tool_concurrency(), 3);

    let conv = store
        .create_conversation(Some("429 Test".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");
    let (_, prep) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "trigger 429".to_string(),
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prep");
    let run_id = prep.run_id.clone();
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    runner.execute_run(prep, sink).await.expect("recovered");

    assert_eq!(
        runner.current_tool_concurrency(),
        2,
        "HTTP 429 MUST automatically decrement tool concurrency cap from 3 to 2"
    );
    let traces = store
        .list_run_trace(Some(&run_id), None, 50)
        .expect("traces");
    assert!(traces.iter().any(|t| t.event == "concurrency_throttled"));
    server.await.expect("join");
}

struct TrackingBrowser {
    spaces: Mutex<Vec<BrowserSpaceState>>,
    finish_calls: Mutex<Vec<String>>,
}

impl TrackingBrowser {
    fn new() -> Self {
        Self {
            spaces: Mutex::new(Vec::new()),
            finish_calls: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl BrowserDriver for TrackingBrowser {
    async fn allocate_space(
        &self,
        conversation_id: Option<String>,
    ) -> Result<BrowserSpaceState, AppError> {
        let sp = BrowserSpaceState {
            space_id: "sp-sub-1".to_string(),
            conversation_id,
            url: "https://docs.example.com".to_string(),
            title: "Docs".to_string(),
            status: BrowserSpaceStatus::Idle,
            last_snapshot_summary: None,
            screenshot_base64: None,
            notice: None,
            updated_at: String::new(),
        };
        self.spaces.lock().expect("lock").push(sp.clone());
        Ok(sp)
    }

    async fn release_space(&self, space_id: &str) -> Result<bool, AppError> {
        self.spaces
            .lock()
            .expect("lock")
            .retain(|s| s.space_id != space_id);
        Ok(true)
    }

    async fn list_spaces(&self) -> Result<Vec<BrowserSpaceState>, AppError> {
        Ok(self.spaces.lock().expect("lock").clone())
    }

    async fn execute_compound_actions(
        &self,
        space_id: &str,
        _actions: &[BrowserAction],
        _task_done_cleanup: bool,
    ) -> Result<BrowserExecResult, AppError> {
        Ok(BrowserExecResult {
            space_id: space_id.to_string(),
            url: "https://docs.example.com".to_string(),
            title: "Docs".to_string(),
            semantic_snapshot: "Example doc page body.".to_string(),
            screenshot_base64: None,
            step_logs: vec!["snapshot".to_string()],
            cleaned_up: false,
        })
    }

    async fn finish_space(&self, space_id: &str) -> AppResult<bool> {
        self.finish_calls
            .lock()
            .expect("lock")
            .push(space_id.to_string());
        self.release_space(space_id).await
    }
}

/// Scenario 3 (Section 6.3 & 6.7 L494):
/// - Sub-run limit clamping never exceeds parent remaining steps or duration.
/// - Same SSH host / same BrowserSpace calls serialize via KeyedResourceLocks while distinct hosts run concurrently.
/// - Cancelling parent `cancel_rx` cancels in-flight sub-run in < 1s.
/// - Sub-run normal completion NEVER calls `finish_space` on parent conversation browser space.
#[tokio::test]
async fn scenario3_limit_clamping_cascade_cancel_same_resource_queue_and_sub_run_no_finish_space() {
    // 1. Cumulative limit clamping across worker + verifier + rework
    let (steps, dur) = compute_remaining_child_budget(
        BuiltInRole::General,
        Some(12),
        Some(600),
        3,
        Duration::from_secs(45),
        0,
        Duration::from_secs(0),
    )
    .expect("initial budget available");
    assert_eq!(steps, 3, "must clamp to parent remaining steps");
    assert_eq!(dur, Duration::from_secs(45), "must clamp to parent remaining duration");

    let (steps_after, dur_after) = compute_remaining_child_budget(
        BuiltInRole::Verifier,
        None,
        None,
        3,
        Duration::from_secs(45),
        2,
        Duration::from_secs(20),
    )
    .expect("remaining budget after 2 steps / 20s");
    assert_eq!(steps_after, 1, "must subtract cumulative worker steps");
    assert_eq!(dur_after, Duration::from_secs(25), "must subtract elapsed time");

    assert!(
        compute_remaining_child_budget(
            BuiltInRole::General,
            None,
            None,
            3,
            Duration::from_secs(45),
            3,
            Duration::from_secs(10),
        )
        .is_none(),
        "must return None when cumulative steps exhaust parent remaining steps"
    );
    assert!(
        compute_remaining_child_budget(
            BuiltInRole::General,
            None,
            None,
            3,
            Duration::from_secs(45),
            1,
            Duration::from_secs(45),
        )
        .is_none(),
        "must return None when elapsed time exhausts parent remaining duration"
    );

    // 2. Same SSH host serialized, distinct SSH hosts concurrent
    let sched = BatchToolScheduler::new(3);
    let active_host_a = Arc::new(AtomicUsize::new(0));
    let peak_host_a = Arc::new(AtomicUsize::new(0));
    let active_total = Arc::new(AtomicUsize::new(0));
    let peak_total = Arc::new(AtomicUsize::new(0));

    let calls = vec![
        ToolCallRequest {
            id: "ssh-a1".to_string(),
            name: "ssh_exec".to_string(),
            arguments: r#"{"profile_id":"host-a","command":"uptime"}"#.to_string(),
        },
        ToolCallRequest {
            id: "ssh-a2".to_string(),
            name: "ssh_exec".to_string(),
            arguments: r#"{"profile_id":"host-a","command":"df -h"}"#.to_string(),
        },
        ToolCallRequest {
            id: "ssh-b1".to_string(),
            name: "ssh_exec".to_string(),
            arguments: r#"{"profile_id":"host-b","command":"uptime"}"#.to_string(),
        },
    ];
    let a_a = Arc::clone(&active_host_a);
    let p_a = Arc::clone(&peak_host_a);
    let a_t = Arc::clone(&active_total);
    let p_t = Arc::clone(&peak_total);

    let out = sched
        .execute_turn_calls("conv-q", calls, move |_idx, tc| {
            let a_a = Arc::clone(&a_a);
            let p_a = Arc::clone(&p_a);
            let a_t = Arc::clone(&a_t);
            let p_t = Arc::clone(&p_t);
            async move {
                let is_a = tc.arguments.contains("host-a");
                let tot = a_t.fetch_add(1, Ordering::SeqCst) + 1;
                p_t.fetch_max(tot, Ordering::SeqCst);
                if is_a {
                    let cur = a_a.fetch_add(1, Ordering::SeqCst) + 1;
                    p_a.fetch_max(cur, Ordering::SeqCst);
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
                if is_a {
                    a_a.fetch_sub(1, Ordering::SeqCst);
                }
                a_t.fetch_sub(1, Ordering::SeqCst);
                tc.id
            }
        })
        .await;
    assert_eq!(out, vec!["ssh-a1", "ssh-a2", "ssh-b1"]);
    assert_eq!(
        peak_host_a.load(Ordering::SeqCst),
        1,
        "Same SSH host calls MUST execute serially"
    );
    assert!(
        peak_total.load(Ordering::SeqCst) >= 2,
        "Distinct SSH hosts should execute concurrently"
    );

    // 3. Cascading parent cancel stops sub-run in < 1s + Sub-run never calls finish_space
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        // Sub-run A: normal completion (verifies finish_space is NOT called)
        let (mut s1, _) = listener.accept().await.expect("accept 1");
        let _r1 = read_http_req(&mut s1).await;
        let sse1 = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Sub-run finished cleanly.\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        s1.write_all(sse_resp(sse1).as_bytes()).await.expect("w1");

        // Sub-run B: hangs waiting for parent cancel
        let (mut s2, _) = listener.accept().await.expect("accept 2");
        let _r2 = read_http_req(&mut s2).await;
        tokio::time::sleep(Duration::from_secs(5)).await;
    });

    let store = Arc::new(SqliteStore::open_in_memory().expect("db"));
    store
        .save_config(&GlobalConfig {
            gateway_base_url: format!("http://{addr}/v1"),
            api_key: "sk-sub".to_string(),
            default_model: "gpt-4.1".to_string(),
            ..Default::default()
        })
        .expect("cfg");
    let conv = store
        .create_conversation(Some("Sub Cancel".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");
    let browser = Arc::new(TrackingBrowser::new());
    let _sp = browser
        .allocate_space(Some(conv.id.clone()))
        .await
        .expect("alloc parent space");

    let runner = RunEngine::new(
        Arc::new(HttpModelClient::default()),
        store.clone(),
        browser.clone(),
        Arc::new(AskGate::new()),
        Arc::new(SshManager::new(
            store.clone(),
            Arc::new(MockSshExecutor::new()),
        )),
    );
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

    // Sub-run A: completes normally -> parent browser space MUST remain open (finish_calls empty)!
    let (_tx_a, rx_a) = watch::channel(false);
    let out_a = runner
        .execute_sub_run(
            SubRunSpec {
                run_id: "sub-a".to_string(),
                parent_run_id: "parent-1".to_string(),
                conversation_id: conv.id.clone(),
                role: BuiltInRole::Researcher,
                custom_role: None,
                task_brief: "Brief A".to_string(),
                model_id: "gpt-4.1".to_string(),
                enable_thinking: false,
                enable_browser: true,
                parent_tainted_by_untrusted: false,
                max_steps: 4,
                max_duration: Duration::from_secs(30),
                cancel_rx: rx_a,
            },
            sink.clone(),
        )
        .await
        .expect("sub-run A ok");
    assert!(!out_a.cancelled);
    assert!(
        browser.finish_calls.lock().expect("lock").is_empty(),
        "Section 6.7 L494: sub-run normal completion MUST NOT call finish_space on parent browser space"
    );

    // Sub-run B: parent cancels after 40ms -> sub-run cancels in < 1s!
    let (tx_b, rx_b) = watch::channel(false);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(40)).await;
        let _sent = tx_b.send(true);
    });
    let started = Instant::now();
    let out_b = runner
        .execute_sub_run(
            SubRunSpec {
                run_id: "sub-b".to_string(),
                parent_run_id: "parent-1".to_string(),
                conversation_id: conv.id.clone(),
                role: BuiltInRole::Researcher,
                custom_role: None,
                task_brief: "Brief B".to_string(),
                model_id: "gpt-4.1".to_string(),
                enable_thinking: false,
                enable_browser: false,
                parent_tainted_by_untrusted: false,
                max_steps: 4,
                max_duration: Duration::from_secs(30),
                cancel_rx: rx_b,
            },
            sink,
        )
        .await
        .expect("sub-run B cancelled cleanly");
    assert!(out_b.cancelled);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "Cascading parent cancel must abort sub-run within 1s, took {:?}",
        started.elapsed()
    );
    server.abort();
}

/// Scenario 4 (Section 6.3):
/// A simple greeting completes in 1 turn with ZERO delegation and ZERO child runs.
#[tokio::test]
async fn scenario4_simple_greeting_triggers_zero_delegation() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let request_count = Arc::new(AtomicUsize::new(0));
    let count_c = Arc::clone(&request_count);

    let server = tokio::spawn(async move {
        let (mut s1, _) = listener.accept().await.expect("accept");
        let _r1 = read_http_req(&mut s1).await;
        count_c.fetch_add(1, Ordering::SeqCst);
        let sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hello! How can I help you today?\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        s1.write_all(sse_resp(sse).as_bytes()).await.expect("write");
    });

    let store = Arc::new(SqliteStore::open_in_memory().expect("db"));
    store
        .save_config(&GlobalConfig {
            gateway_base_url: format!("http://{addr}/v1"),
            api_key: "sk-hi".to_string(),
            default_model: "gpt-4.1".to_string(),
            ..Default::default()
        })
        .expect("cfg");
    let runner = wire_orchestrator(RunEngine::new(
        Arc::new(HttpModelClient::default()),
        store.clone(),
        Arc::new(MockBrowserDriver::default()),
        Arc::new(AskGate::new()),
        Arc::new(SshManager::new(
            store.clone(),
            Arc::new(MockSshExecutor::new()),
        )),
    ));
    let conv = store
        .create_conversation(Some("Greeting".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");
    let (_, prep) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "你好！".to_string(),
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prep");
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let out = runner.execute_run(prep, sink).await.expect("run ok");
    assert!(out.content.contains("Hello!"));
    assert_eq!(request_count.load(Ordering::SeqCst), 1);

    let traces = store
        .list_run_trace(None, Some(&conv.id), 100)
        .expect("traces");
    assert!(
        traces.iter().all(|t| t.parent_run_id.is_none()),
        "Simple greeting must trigger ZERO delegated child runs"
    );
    assert!(
        !traces.iter().any(|t| t.event.contains("delegate")),
        "Simple greeting must not emit delegate trace events"
    );
    server.await.expect("join");
}

#[test]
fn evidence_collector_accepts_only_real_stored_refs() {
    let store = SqliteStore::open_in_memory().expect("db");
    let conv_a = store
        .create_conversation(Some("Evidence A".to_string()), None, None)
        .expect("conv A");
    let conv_b = store
        .create_conversation(Some("Evidence B".to_string()), None, None)
        .expect("conv B");
    store
        .save_stored_output_for_conversation(
            Some(&conv_a.id),
            &StoredOutput {
                ref_id: "ref_sub_real01".to_string(),
                source: "sub_run:test:ssh_exec".to_string(),
                preview: "ok".to_string(),
                content: "full output".to_string(),
                total_chars: 11,
                created_at: Utc::now().to_rfc3339(),
            },
        )
        .expect("save ref");

    let refs = crate::orchestrate::collect_verified_evidence(
        &store,
        &conv_a.id,
        &[
            "ref_sub_fake99".to_string(),
            "artifact_fake_01".to_string(),
            "out_fake_02".to_string(),
        ],
        "Verified via ref_sub_real01 and hallucinated ref_tool_fake00 and artifact_hallucinated_9.",
    );
    assert_eq!(refs, vec!["ref_sub_real01".to_string()]);

    let cross_refs = crate::orchestrate::collect_verified_evidence(
        &store,
        &conv_b.id,
        &["ref_sub_real01".to_string()],
        "Attempted cross-conv evidence citation ref_sub_real01.",
    );
    assert!(
        cross_refs.is_empty(),
        "conversation B must never validate conversation A's stored ref as evidence"
    );
}
