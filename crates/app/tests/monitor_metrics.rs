//! Goal Phase 1B integration tests:
//! - `#[track_caller]` / `AppError::bug` source_file:source_line propagation through `RunEngine`
//!   into `RunEvent::Error`, `run_trace`, and `telemetry_events`
//! - `SubmitFeedback` auto-packaged sanitized diagnostics (zero chat body, zero leaked secrets)
//! - `ListFeedback` / `UpdateFeedbackStatus` lifecycle & `GetMonitorDashboard` aggregation

use std::fs;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app::AppContext;
use chrono::Utc;
use kernel::{
    Command, Conversation, FeedbackReport, FeedbackStatus, GlobalConfig, RunEvent,
    MonitorDashboardSnapshot, RunStartedResponse, SendMessageRequest,
};
use serde_json::Value;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn spawn_corrupt_and_ok_gateway() -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind local gateway");
    let addr = listener.local_addr().expect("gateway addr");
    let handle = tokio::spawn(async move {
        // Request 1: corrupted SSE JSON -> deterministic Bug (NET-020 / NET-021) with file:line
        if let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = vec![0u8; 8192];
            let _n = sock.read(&mut buf).await;
            let body = "data: {corrupt-json-frame\n\n";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _w = sock.write_all(resp.as_bytes()).await;
        }
        // Request 2: healthy SSE response with usage tokens
        if let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = vec![0u8; 8192];
            let _n = sock.read(&mut buf).await;
            let body = concat!(
                "data: {\"choices\":[{\"delta\":{\"content\":\"All healthy!\"}}]}\n\n",
                "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":30,\"completion_tokens\":12}}\n\n",
                "data: [DONE]\n\n"
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _w = sock.write_all(resp.as_bytes()).await;
        }
    });
    (format!("http://{addr}/v1"), handle)
}

#[test]
fn phase1b_error_location_feedback_sanitization_and_monitor_dashboard_work_end_to_end() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio rt");

    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let db_path = dir.path().join("phase1b.db");

        // Plant a dated log file containing sensitive tokens to prove SubmitFeedback redacts them.
        let logs_dir = dir.path().join("logs");
        fs::create_dir_all(&logs_dir).expect("create logs dir");
        let today = Utc::now().date_naive().format("%Y-%m-%d").to_string();
        fs::write(
            logs_dir.join(format!("noexp-{today}.log")),
            concat!(
                "{\"level\":\"ERROR\",\"msg\":\"Authorization: Bearer sk-live-secret999 failed\"}\n",
                "{\"level\":\"WARN\",\"apiKey\":\"sk-secret-key-abc\",\"code\":\"NET-021\"}\n"
            ),
        )
        .expect("write log file");

        let ctx = AppContext::open(&db_path).expect("open AppContext");
        let (gw_url, gw_task) = spawn_corrupt_and_ok_gateway().await;

        let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let events_clone = Arc::clone(&events);
        let sink: Arc<dyn kernel::EventSink> = Arc::new(move |ev: RunEvent| {
            events_clone.lock().unwrap().push(ev);
        });

        // Configure local loopback gateway (no API key needed for loopback).
        let mut cfg: GlobalConfig = serde_json::from_value(
            ctx.dispatch(Command::GetConfig, Arc::clone(&sink))
                .await
                .expect("get config"),
        )
        .expect("parse config");
        cfg.gateway_base_url = gw_url;
        cfg.max_self_heal_retries = 0;
        ctx.dispatch(Command::SaveConfig { config: cfg }, Arc::clone(&sink))
            .await
            .expect("save config");

        let conv: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::CreateConversation {
                    title: Some("Monitor Test".to_string()),
                    active_model: Some("gpt-4.1".to_string()),
                    skill_id: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("create conv"),
        )
        .expect("parse conv");

        // 1. Trigger failing run (corrupt SSE -> deterministic AppError::Bug with file:line)
        let private_prompt = "PRIVATE_CHAT_BODY_MUST_NEVER_LEAK_IN_FEEDBACK";
        let started_fail: RunStartedResponse = serde_json::from_value(
            ctx.dispatch(
                Command::SendMessage {
                    req: SendMessageRequest {
                        conversation_id: conv.id.clone(),
                        parent_id: None,
                        content: private_prompt.to_string(),
                        model: Some("gpt-4.1".to_string()),
                        skill_id: None,
                        attachments: Vec::new(),
                        enable_thinking: false,
                        enable_browser: false,
                        reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("send fail msg"),
        )
        .expect("parse started_fail");

        // Wait briefly for terminal error event
        for _ in 0..50 {
            let has_terminal = events.lock().unwrap().iter().any(|e| {
                matches!(
                    e,
                    RunEvent::Error(p) if p.run_id == started_fail.run_id && p.terminal
                )
            });
            if has_terminal {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        let err_event = events
            .lock()
            .unwrap()
            .iter()
            .find_map(|e| match e {
                RunEvent::Error(p) if p.run_id == started_fail.run_id && p.terminal => {
                    Some(p.clone())
                }
                _ => None,
            })
            .expect("terminal RunEvent::Error emitted");
        assert!(
            err_event.error_code.as_deref().is_some_and(|c| c.starts_with("NET-")),
            "expected NET-* code, got: {:?}",
            err_event.error_code
        );
        assert!(
            err_event
                .source_file
                .as_deref()
                .is_some_and(|f| f.ends_with(".rs") && !f.contains('\\')),
            "expected normalized .rs source_file, got: {:?}",
            err_event.source_file
        );
        assert!(err_event.source_line.is_some_and(|l| l > 0));

        // 2. Trigger healthy run so total_runs & total_tokens increment
        let started_ok: RunStartedResponse = serde_json::from_value(
            ctx.dispatch(
                Command::SendMessage {
                    req: SendMessageRequest {
                        conversation_id: conv.id.clone(),
                        parent_id: None,
                        content: "Healthy turn".to_string(),
                        model: Some("gpt-4.1".to_string()),
                        skill_id: None,
                        attachments: Vec::new(),
                        enable_thinking: false,
                        enable_browser: false,
                        reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("send ok msg"),
        )
        .expect("parse started_ok");

        for _ in 0..50 {
            let has_done = events.lock().unwrap().iter().any(|e| {
                matches!(e, RunEvent::Done(p) if p.run_id == started_ok.run_id)
            });
            if has_done {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        gw_task.await.expect("gateway finished");

        // 3. Submit one-click feedback referencing the failed run
        let fb: FeedbackReport = serde_json::from_value(
            ctx.dispatch(
                Command::SubmitFeedback {
                    title: "SSE parse crash".to_string(),
                    description: "Failed with Bearer sk-user-typed-token-123".to_string(),
                    error_code: err_event.error_code.clone(),
                    source_file: err_event.source_file.clone(),
                    source_line: err_event.source_line,
                    module_path: Some("net::sse".to_string()),
                    run_id: Some(started_fail.run_id.clone()),
                    conversation_id: Some(conv.id.clone()),
                    tags: vec!["sse".to_string(), "regression".to_string()],
                },
                Arc::clone(&sink),
            )
            .await
            .expect("submit feedback"),
        )
        .expect("parse feedback");

        assert!(!fb.description.contains("sk-user-typed-token-123"));
        assert!(!fb.diagnostics_json.contains("sk-live-secret999"));
        assert!(!fb.diagnostics_json.contains("sk-secret-key-abc"));
        assert!(!fb.diagnostics_json.contains(private_prompt));
        let diag_json: Value =
            serde_json::from_str(&fb.diagnostics_json).expect("valid diagnostics_json");
        assert_eq!(diag_json["schema"], "noexp.feedback.diagnostics.v1");
        assert!(diag_json["runTraceCount"].as_u64().unwrap_or(0) >= 1);
        assert!(diag_json["recentLogs"].as_array().is_some_and(|a| !a.is_empty()));

        // 4. Query Monitor Dashboard -> real totals, error hotspot with file:line, buckets, feedback
        let dash: MonitorDashboardSnapshot = serde_json::from_value(
            ctx.dispatch(
                Command::GetMonitorDashboard {
                    window_hours: Some(24),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("get monitor dashboard"),
        )
        .expect("parse dashboard");
        assert!(dash.total_runs >= 2, "expected >=2 runs, got {}", dash.total_runs);
        assert!(dash.failed_runs >= 1, "expected >=1 failed run");
        assert_eq!(dash.open_feedback, 1);
        assert!(dash.total_tokens >= 42, "expected >=42 tokens, got {}", dash.total_tokens);
        assert!(!dash.hotspots.is_empty(), "expected populated error hotspots");
        assert!(dash.hotspots[0].source_file.as_deref().is_some_and(|f| f.ends_with(".rs")));
        assert!(dash.hotspots[0].source_line.is_some_and(|l| l > 0));
        assert!(!dash.buckets.is_empty());

        // 5. Filter & transition feedback status Open -> Triaged -> Resolved
        let filtered: Vec<FeedbackReport> = serde_json::from_value(
            ctx.dispatch(
                Command::ListFeedback {
                    status: Some(FeedbackStatus::Open),
                    tag: Some("sse".to_string()),
                    limit: Some(10),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("list feedback"),
        )
        .expect("parse feedback list");
        assert_eq!(filtered.len(), 1);

        ctx.dispatch(
            Command::UpdateFeedbackStatus {
                feedback_id: fb.id.clone(),
                status: FeedbackStatus::Resolved,
            },
            Arc::clone(&sink),
        )
        .await
        .expect("resolve feedback");

        let dash_after: MonitorDashboardSnapshot = serde_json::from_value(
            ctx.dispatch(
                Command::GetMonitorDashboard {
                    window_hours: Some(24),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("get monitor dashboard after resolve"),
        )
        .expect("parse dash_after");
        assert_eq!(dash_after.open_feedback, 0);
    });
}
