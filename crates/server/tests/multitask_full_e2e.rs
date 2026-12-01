//! Goal Phase 3A Full-Scenario Multi-Task & Dual-Shell E2E Suite (#139 E2E #3).
//!
//! Verifies all 5 end-to-end production scenarios across BOTH the local loopback HTTP shell
//! (`POST /api/command`, `POST /api/telemetry/ingest`, `GET /api/monitor/summary`) AND the
//! direct `AppContext` (desktop shell backend) backed by shared SQLite storage:
//! 1. Research Science (`research_scientist`): `fetch_ref` -> auto-spawned independent `verifier`
//! 2. Software Engineering (`software_engineer`): attempt 1 missing evidence -> verifier reject ->
//!    rework attempt 2 (`fetch_ref`) -> verifier approve (`delegate_rework` + `delegate_verified`)
//! 3. Operations (`operations_specialist`): 5-field Cron `ScheduleJob` (`*/5 * * * *`) ->
//!    `run_schedule_job_now` -> `RunEngine` -> `operations_specialist` -> `fetch_ref` -> `verifier`
//! 4. Precise error feedback -> self-hosted telemetry ingest -> Monitor Dashboard hotspot
//!    aggregation with HTTP + Desktop dual-shell parity
//! 5. TodoList + parent/child `WorkTaskItem` dual-shell parity + real pure-fs `code_metrics`
//!    workspace scanner verification (zero `std::process::Command`, zero fabricated numbers).

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use app::code_metrics;
use app::AppContext;
use kernel::{
    CodeMetricsSnapshot, Command, Conversation, FeedbackReport, FeedbackStatus, GlobalConfig,
    MonitorDashboardSnapshot, StoredOutput, RunStartedResponse, RunTraceEvent, ScheduleJob,
    ScheduleRunRecord, ScheduleTrigger, SendMessageRequest, TodoItem, TodoPriority,
    VersionMilestone, WorkTaskItem, WorkTaskStatus,
};
use serde_json::{json, Value};
use server::{start_server_with_context, ServerConfig};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

struct HttpResp {
    status: u16,
    headers: HashMap<String, String>,
    body: String,
}

async fn raw_http(
    port: u16,
    method: &str,
    path: &str,
    extra_headers: &[(&str, &str)],
    body: Option<&str>,
) -> HttpResp {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.expect("connect HTTP shell");
    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    if body.is_some() {
        req.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", body_bytes.len()));
    }
    for (k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    let mut bytes = req.into_bytes();
    bytes.extend_from_slice(body_bytes);
    stream.write_all(&bytes).await.expect("write HTTP request");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read HTTP response");
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, body_part) = text.split_once("\r\n\r\n").expect("HTTP head/body");
    let mut lines = head.lines();
    let status = lines
        .next()
        .expect("status line")
        .split_whitespace()
        .nth(1)
        .expect("status code")
        .parse::<u16>()
        .expect("numeric status");
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let decoded = if headers
        .get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"))
    {
        decode_chunked(body_part)
    } else {
        body_part.to_string()
    };
    HttpResp { status, headers, body: decoded }
}

fn decode_chunked(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some((len_hex, after)) = rest.split_once("\r\n") {
        let Ok(len) = usize::from_str_radix(len_hex.trim(), 16) else { break; };
        if len == 0 || after.len() < len { break; }
        out.push_str(&after[..len]);
        rest = after[len..].strip_prefix("\r\n").unwrap_or("");
    }
    out
}

async fn post_cmd(port: u16, headers: &[(&str, &str)], cmd: &Command) -> HttpResp {
    let body = serde_json::to_string(cmd).expect("serialize command");
    raw_http(port, "POST", "/api/command", headers, Some(&body)).await
}

async fn unlock_http_shell(port: u16, access_code: &str) -> (String, String, String) {
    let origin = format!("http://127.0.0.1:{port}");
    let ex_resp = raw_http(
        port,
        "POST",
        "/api/auth/exchange",
        &[("Origin", origin.as_str())],
        Some(&json!({ "token": access_code }).to_string()),
    )
    .await;
    assert_eq!(ex_resp.status, 200, "unlock failed: {}", ex_resp.body);
    let cookie = ex_resp
        .headers
        .get("set-cookie")
        .expect("Set-Cookie header")
        .split(';')
        .next()
        .expect("cookie pair")
        .trim()
        .to_string();
    let ex_json: Value = serde_json::from_str(&ex_resp.body).expect("exchange json");
    let csrf = ex_json["csrfToken"].as_str().expect("csrfToken").to_string();
    (origin, cookie, csrf)
}

fn sse_tool_call(call_id: &str, name: &str, args_json: &str) -> String {
    let chunk = json!({
        "choices": [{ "delta": { "tool_calls": [{
            "index": 0, "id": call_id, "type": "function",
            "function": { "name": name, "arguments": args_json }
        }] } }]
    });
    let usage = json!({ "choices": [], "usage": { "prompt_tokens": 48, "completion_tokens": 22 } });
    format!("data: {chunk}\n\ndata: {usage}\n\ndata: [DONE]\n\n")
}

fn sse_text_reply(content: &str) -> String {
    let chunk = json!({ "choices": [{ "delta": { "content": content } }] });
    let usage = json!({ "choices": [], "usage": { "prompt_tokens": 36, "completion_tokens": 18 } });
    format!("data: {chunk}\n\ndata: {usage}\n\ndata: [DONE]\n\n")
}

async fn spawn_scripted_gateway(
    scripts: Vec<String>,
) -> (String, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.expect("bind scripted gateway");
    let addr = listener.local_addr().expect("gateway addr");
    let call_counter = Arc::new(AtomicUsize::new(0));
    let counter_clone = Arc::clone(&call_counter);
    let handle = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            // Drain full HTTP/1.1 request (headers + Content-Length body) before closing
            // so Linux loopback never sends TCP RST on unread request bytes.
            let mut req_bytes = Vec::with_capacity(4096);
            let mut chunk = [0u8; 4096];
            let mut header_end: Option<usize> = None;
            let mut content_len: usize = 0;
            loop {
                let Ok(n) = sock.read(&mut chunk).await else { break; };
                if n == 0 { break; }
                req_bytes.extend_from_slice(&chunk[..n]);
                if header_end.is_none() {
                    if let Some(pos) = req_bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                        let end = pos + 4;
                        header_end = Some(end);
                        let hdr = String::from_utf8_lossy(&req_bytes[..pos]);
                        for line in hdr.lines() {
                            if let Some((k, v)) = line.split_once(':') {
                                if k.trim().eq_ignore_ascii_case("content-length") {
                                    content_len = v.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                    }
                }
                if let Some(end) = header_end {
                    if req_bytes.len() >= end + content_len {
                        break;
                    }
                }
            }
            if req_bytes.is_empty() { continue; }
            let idx = counter_clone.fetch_add(1, Ordering::SeqCst);
            let sse_body = scripts.get(idx).cloned().unwrap_or_else(|| sse_text_reply("Fallback."));
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse_body.len(),
                sse_body
            );
            if sock.write_all(resp.as_bytes()).await.is_err() {
                continue;
            }
            let _ = sock.shutdown().await;
        }
    });
    (format!("http://{addr}/v1"), call_counter, handle)
}

async fn wait_for_run_completed(port: u16, headers: &[(&str, &str)], run_id: &str) -> Vec<RunTraceEvent> {
    for _ in 0..150 {
        let resp = post_cmd(
            port,
            headers,
            &Command::GetRunTrace { run_id: Some(run_id.to_string()), conversation_id: None, limit: Some(200) },
        )
        .await;
        assert_eq!(resp.status, 200, "get_run_trace failed: {}", resp.body);
        let events: Vec<RunTraceEvent> = serde_json::from_str(&resp.body).expect("parse run trace");
        if events
            .iter()
            .any(|e| e.run_id == run_id && (e.event == "run_completed" || e.phase == "failed"))
        {
            return events;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    panic!("run {run_id} did not reach terminal state within timeout");
}

fn write_minimal_dist(dir: &std::path::Path) -> PathBuf {
    let dist = dir.join("dist");
    fs::create_dir_all(&dist).expect("create dist");
    fs::write(dist.join("index.html"), "<!doctype html><html><body>noexp</body></html>").expect("write index");
    dist
}

#[tokio::test]
async fn multitask_research_engineering_rework_and_ops_cron_e2e() {
    let dir = tempdir().expect("tempdir");
    let dist_dir = write_minimal_dist(dir.path());
    let db_path = dir.path().join("multitask.db");
    let ctx = AppContext::open(db_path.clone()).expect("open AppContext");
    let store_ref = Arc::clone(&ctx.store);

    let srv_cfg = ServerConfig { db_path, dist_dir, port: 0, ..ServerConfig::default() };
    let srv = start_server_with_context(ctx, srv_cfg.dist_dir, srv_cfg.port, None)
        .await
        .expect("start HTTP shell");
    let port = srv.port();
    let (origin, cookie, csrf) = unlock_http_shell(port, srv.access_code()).await;
    let auth_headers = [("Origin", origin.as_str()), ("Cookie", cookie.as_str()), ("X-Noexp-CSRF", csrf.as_str())];

    // Deterministic 17-turn gateway script: Research(5) + Engineer-Rework(7) + Ops-Cron(5)
    let scripts = vec![
        // Scenario 1: Research Scientist -> fetch_ref -> auto-verifier pass
        sse_tool_call("call_sc1_del", "delegate", r#"{"task":"Verify experimental claim in ref_research_paper_01.","role":"research_scientist"}"#),
        sse_tool_call("call_sc1_ref", "fetch_ref", r#"{"ref_id":"ref_research_paper_01"}"#),
        sse_text_reply("Verified from ref_research_paper_01: p99 error rate dropped from 1.8% to 0.2% (n=1200)."),
        sse_text_reply(r#"{"passed":true,"criteria":[{"text":"Primary source verified","result":"met","checked":"ref_research_paper_01"}],"rework":""}"#),
        sse_text_reply("Research synthesis complete and verified with ref_research_paper_01."),
        // Scenario 2: Software Engineer -> missing evidence -> verifier reject -> rework fetch_ref -> verifier approve
        sse_tool_call("call_sc2_del", "delegate", r#"{"task":"Verify build results in ref_build_log_01.","role":"software_engineer","acceptance_criteria":"Must fetch and cite ref_build_log_01 with exact test counts."}"#),
        sse_text_reply("All unit tests appear green based on prior expectations."),
        sse_text_reply(r#"{"passed":false,"criteria":[{"text":"Fetch ref_build_log_01","result":"not_met","checked":"none"}],"rework":"Missing stored evidence ref; fetch ref_build_log_01."}"#),
        sse_tool_call("call_sc2_ref", "fetch_ref", r#"{"ref_id":"ref_build_log_01"}"#),
        sse_text_reply("Rework verified via ref_build_log_01: 428 passed, 0 failed, 0 clippy warnings."),
        sse_text_reply(r#"{"passed":true,"criteria":[{"text":"Fetch ref_build_log_01","result":"met","checked":"ref_build_log_01"}],"rework":""}"#),
        sse_text_reply("Engineering sign-off completed after rework citing ref_build_log_01."),
        // Scenario 3: Operations Specialist via 5-field Cron ScheduleJob -> fetch_ref -> verifier pass
        sse_tool_call("call_sc3_del", "delegate", r#"{"task":"Audit production SLO metrics from ref_ops_metrics_01.","role":"operations_specialist"}"#),
        sse_tool_call("call_sc3_ref", "fetch_ref", r#"{"ref_id":"ref_ops_metrics_01"}"#),
        sse_text_reply("Ops audit verified from ref_ops_metrics_01: availability 99.98%, queue depth 0."),
        sse_text_reply(r#"{"passed":true,"criteria":[{"text":"Operations SLO verified","result":"met","checked":"ref_ops_metrics_01"}],"rework":""}"#),
        sse_text_reply("Scheduled operations digest complete citing ref_ops_metrics_01."),
    ];
    let (gw_url, gw_calls, gw_task) = spawn_scripted_gateway(scripts).await;

    let cfg_resp = post_cmd(port, &auth_headers, &Command::GetConfig).await;
    assert_eq!(cfg_resp.status, 200);
    let mut cfg: GlobalConfig = serde_json::from_str(&cfg_resp.body).expect("parse GlobalConfig");
    cfg.gateway_base_url = gw_url;
    cfg.max_self_heal_retries = 0;
    assert_eq!(post_cmd(port, &auth_headers, &Command::SaveConfig { config: cfg }).await.status, 200);

    // === Scenario 1: Research Scientist ===
    let c1: Conversation = serde_json::from_str(
        &post_cmd(port, &auth_headers, &Command::CreateConversation {
            title: Some("Research Audit".to_string()), active_model: Some("gpt-4.1".to_string()), skill_id: None,
        }).await.body,
    ).expect("parse conv1");
    store_ref
        .save_stored_output_for_conversation(
            Some(&c1.id),
            &StoredOutput {
                ref_id: "ref_research_paper_01".to_string(),
                source: "arxiv_2026_study".to_string(),
                preview: "Controlled study n=1200: p99 error rate fell from 1.8% to 0.2%.".to_string(),
                content: "Controlled study n=1200: p99 error rate fell from 1.8% to 0.2%.".to_string(),
                total_chars: 64,
                created_at: "2026-12-01T00:00:00Z".to_string(),
            },
        )
        .expect("seed c1 ref");
    let send1 = post_cmd(port, &auth_headers, &Command::SendMessage {
        req: SendMessageRequest {
            conversation_id: c1.id.clone(), parent_id: None,
            content: "Delegate empirical paper check on ref_research_paper_01.".to_string(),
            model: Some("gpt-4.1".to_string()), skill_id: None,
            attachments: vec![], enable_thinking: false, enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        },
    }).await;
    assert_eq!(send1.status, 200, "send1 failed: {}", send1.body);
    let run1: RunStartedResponse = serde_json::from_str(&send1.body).expect("parse run1");
    let trace1 = wait_for_run_completed(port, &auth_headers, &run1.run_id).await;
    assert!(trace1.iter().any(|t| t.event == "run_completed"));
    assert!(trace1.iter().any(|t| t.event == "delegate_verified"
        && t.summary.contains("role=research_scientist")
        && t.summary.contains("passed=true")
        && t.summary.contains("has_evidence=true")));
    let conv1_traces = store_ref.list_run_trace(None, Some(&c1.id), 200).expect("conv1 traces");
    assert!(conv1_traces.iter().any(|t| t.event == "sub_run_start" && t.role.as_deref() == Some("research_scientist")));
    assert!(conv1_traces.iter().any(|t| t.event == "sub_run_start" && t.role.as_deref() == Some("verifier")));

    // === Scenario 2: Software Engineer (reject -> rework once -> approve) ===
    let c2: Conversation = serde_json::from_str(
        &post_cmd(port, &auth_headers, &Command::CreateConversation {
            title: Some("Engineering Rework".to_string()), active_model: Some("gpt-4.1".to_string()), skill_id: None,
        }).await.body,
    ).expect("parse conv2");
    store_ref
        .save_stored_output_for_conversation(
            Some(&c2.id),
            &StoredOutput {
                ref_id: "ref_build_log_01".to_string(),
                source: "cargo_test_workspace".to_string(),
                preview: "test result: ok. 428 passed; 0 failed; 0 warnings.".to_string(),
                content: "test result: ok. 428 passed; 0 failed; 0 warnings.".to_string(),
                total_chars: 50,
                created_at: "2026-12-01T00:00:00Z".to_string(),
            },
        )
        .expect("seed c2 ref");
    let send2 = post_cmd(port, &auth_headers, &Command::SendMessage {
        req: SendMessageRequest {
            conversation_id: c2.id.clone(), parent_id: None,
            content: "Delegate engineering verification of ref_build_log_01.".to_string(),
            model: Some("gpt-4.1".to_string()), skill_id: None,
            attachments: vec![], enable_thinking: false, enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        },
    }).await;
    assert_eq!(send2.status, 200, "send2 failed: {}", send2.body);
    let run2: RunStartedResponse = serde_json::from_str(&send2.body).expect("parse run2");
    let trace2 = wait_for_run_completed(port, &auth_headers, &run2.run_id).await;
    assert!(
        trace2.iter().any(|t| t.event == "run_completed"),
        "trace2={trace2:#?}"
    );
    assert!(trace2.iter().any(|t| t.event == "delegate_rework"
        && t.summary.contains("role=software_engineer")
        && t.summary.contains("rework=1")));
    assert!(trace2.iter().any(|t| t.event == "delegate_verified"
        && t.summary.contains("role=software_engineer")
        && t.summary.contains("passed=true")
        && t.summary.contains("has_evidence=true")
        && t.summary.contains("rework=1")));
    let conv2_traces = store_ref.list_run_trace(None, Some(&c2.id), 200).expect("conv2 traces");
    assert!(conv2_traces.iter().any(|t| t.event == "verifier_rejected" && t.role.as_deref() == Some("verifier")));

    // === Scenario 3: Operations Specialist via 5-field Cron ScheduleJob ===
    let c3: Conversation = serde_json::from_str(
        &post_cmd(port, &auth_headers, &Command::CreateConversation {
            title: Some("Ops SLO Audit".to_string()), active_model: Some("gpt-4.1".to_string()), skill_id: None,
        }).await.body,
    ).expect("parse conv3");
    store_ref
        .save_stored_output_for_conversation(
            Some(&c3.id),
            &StoredOutput {
                ref_id: "ref_ops_metrics_01".to_string(),
                source: "prod_slo_snapshot".to_string(),
                preview: "availability=99.98% p95_ms=42 queue_depth=0 rollback_plan=verified".to_string(),
                content: "availability=99.98% p95_ms=42 queue_depth=0 rollback_plan=verified".to_string(),
                total_chars: 66,
                created_at: "2026-12-01T00:00:00Z".to_string(),
            },
        )
        .expect("seed c3 ref");
    let save_job = post_cmd(port, &auth_headers, &Command::SaveScheduleJob {
        job: ScheduleJob {
            id: String::new(), name: "Ops SLO 5-min Audit".to_string(),
            prompt: "Audit production SLO metrics from ref_ops_metrics_01.".to_string(),
            skill_id: None, role_id: Some("operations_specialist".to_string()),
            conversation_id: Some(c3.id.clone()), model: Some("gpt-4.1".to_string()), timeout_secs: None,
            trigger: ScheduleTrigger::Cron { expr: "*/5 * * * *".to_string() },
            enabled: true, tags: vec!["ops".to_string(), "cron".to_string()],
            next_run_at: None, last_run_at: None, last_status: None, run_count: 0, updated_at: String::new(),
        },
    }).await;
    assert_eq!(save_job.status, 200, "save ops cron failed: {}", save_job.body);
    let ops_job: ScheduleJob = serde_json::from_str(&save_job.body).expect("parse ops job");
    assert!(ops_job.next_run_at.is_some());

    let run_now = post_cmd(port, &auth_headers, &Command::RunScheduleJobNow { job_id: ops_job.id.clone() }).await;
    assert_eq!(run_now.status, 200, "run_schedule_job_now failed: {}", run_now.body);
    let ops_run: ScheduleRunRecord = serde_json::from_str(&run_now.body).expect("parse ops_run");
    assert_eq!(ops_run.status, "completed");
    assert!(ops_run.summary.contains("ref_ops_metrics_01"));
    let ops_run_id = ops_run.run_id.as_deref().expect("ops run_id");

    let runs_resp = post_cmd(port, &auth_headers, &Command::ListScheduleRuns {
        job_id: Some(ops_job.id.clone()), limit: Some(10),
    }).await;
    assert_eq!(runs_resp.status, 200);
    let persisted_runs: Vec<ScheduleRunRecord> = serde_json::from_str(&runs_resp.body).expect("parse runs");
    assert_eq!(persisted_runs.len(), 1);

    let all_traces = store_ref.list_run_trace(None, None, 400).expect("list all traces");
    assert!(all_traces.iter().any(|t| t.run_id == ops_run_id && t.event == "schedule_job_finished"));
    assert!(all_traces.iter().any(|t| t.event == "sub_run_start" && t.role.as_deref() == Some("operations_specialist")));
    assert!(all_traces.iter().any(|t| t.run_id == ops_run_id
        && t.event == "delegate_verified"
        && t.summary.contains("role=operations_specialist")
        && t.summary.contains("passed=true")
        && t.summary.contains("has_evidence=true")));
    assert_eq!(gw_calls.load(Ordering::SeqCst), 17);

    gw_task.abort();
    srv.shutdown().await.expect("shutdown server");
}

#[tokio::test]
async fn dual_shell_feedback_telemetry_tasks_and_code_metrics_e2e() {
    let dir = tempdir().expect("tempdir");
    let dist_dir = write_minimal_dist(dir.path());
    let db_path = dir.path().join("dual_shell.db");
    let server_ctx = AppContext::open(db_path.clone()).expect("open server AppContext");
    let desktop_ctx = AppContext::open(db_path.clone()).expect("open desktop AppContext");

    let srv_cfg = ServerConfig { db_path, dist_dir, port: 0, ..ServerConfig::default() };
    let srv = start_server_with_context(server_ctx, srv_cfg.dist_dir, srv_cfg.port, None)
        .await
        .expect("start HTTP shell");
    let port = srv.port();
    let (origin, cookie, csrf) = unlock_http_shell(port, srv.access_code()).await;
    let auth_headers = [("Origin", origin.as_str()), ("Cookie", cookie.as_str()), ("X-Noexp-CSRF", csrf.as_str())];

    // === Scenario 4: Feedback + Telemetry Ingest + Monitor Hotspot Dual-Shell Parity ===
    let fb_resp = post_cmd(port, &auth_headers, &Command::SubmitFeedback {
        title: "SSE framing timeout on reconnect".to_string(),
        description: "Stream dropped mid-chunk with NET-077.".to_string(),
        error_code: Some("NET-077".to_string()),
        source_file: Some("crates/net/src/sse.rs".to_string()),
        source_line: Some(218),
        module_path: Some("net::sse".to_string()),
        run_id: Some("run_e2e_hotspot_01".to_string()),
        conversation_id: None,
        tags: vec!["e2e".to_string(), "sse".to_string()],
    }).await;
    assert_eq!(fb_resp.status, 200, "submit_feedback failed: {}", fb_resp.body);
    let saved_fb: FeedbackReport = serde_json::from_str(&fb_resp.body).expect("parse FeedbackReport");
    assert_eq!(saved_fb.error_code.as_deref(), Some("NET-077"));
    assert_eq!(saved_fb.source_file.as_deref(), Some("crates/net/src/sse.rs"));
    assert_eq!(saved_fb.source_line, Some(218));

    let ingest_body = json!({
        "records": [
            { "event": "run_failed", "errorCode": "NET-077", "sourceFile": "crates/net/src/sse.rs", "sourceLine": 218, "modulePath": "net::sse", "durationMs": 410, "tokens": 120 },
            { "event": "run_failed", "errorCode": "NET-077", "sourceFile": "crates/net/src/sse.rs", "sourceLine": 218, "modulePath": "net::sse", "durationMs": 520, "tokens": 180 },
            { "event": "run_completed", "durationMs": 230, "tokens": 300 }
        ]
    });
    let ingest_resp = raw_http(port, "POST", "/api/telemetry/ingest", &auth_headers, Some(&ingest_body.to_string())).await;
    assert_eq!(ingest_resp.status, 200, "telemetry ingest failed: {}", ingest_resp.body);
    let ingest_json: Value = serde_json::from_str(&ingest_resp.body).expect("parse ingest");
    assert_eq!(ingest_json["accepted"].as_u64(), Some(3));

    let http_mon_resp = raw_http(port, "GET", "/api/monitor/summary?windowHours=24", &auth_headers, None).await;
    assert_eq!(http_mon_resp.status, 200);
    let http_mon: MonitorDashboardSnapshot = serde_json::from_str(&http_mon_resp.body).expect("parse HTTP monitor");
    let desktop_mon = desktop_ctx.get_monitor_dashboard(Some(24)).expect("desktop monitor");

    assert_eq!(http_mon.open_feedback, 1);
    assert_eq!(http_mon.open_feedback, desktop_mon.open_feedback);
    assert_eq!(http_mon.total_runs, desktop_mon.total_runs);
    assert_eq!(http_mon.failed_runs, desktop_mon.failed_runs);
    assert_eq!(http_mon.hotspots, desktop_mon.hotspots);
    assert_eq!(http_mon.recent_feedback.len(), 1);
    assert_eq!(http_mon.recent_feedback[0].id, desktop_mon.recent_feedback[0].id);
    let net_hotspot = http_mon.hotspots.iter().find(|h| h.error_code == "NET-077").expect("NET-077 hotspot");
    assert_eq!(net_hotspot.source_file.as_deref(), Some("crates/net/src/sse.rs"));
    assert_eq!(net_hotspot.source_line, Some(218));
    assert!(net_hotspot.count >= 2);

    assert_eq!(
        post_cmd(port, &auth_headers, &Command::UpdateFeedbackStatus {
            feedback_id: saved_fb.id.clone(), status: FeedbackStatus::Resolved,
        }).await.status,
        200
    );
    assert_eq!(desktop_ctx.get_monitor_dashboard(Some(24)).expect("desktop monitor").open_feedback, 0);

    // === Scenario 5: TodoList + Parent/Child WorkTaskItem Dual-Shell Parity & Real code_metrics ===
    let parent_resp = post_cmd(port, &auth_headers, &Command::SaveWorkTask {
        task: WorkTaskItem {
            id: String::new(), parent_id: None, title: "Ship Goal Phase 3 Release".to_string(),
            description: "Coordinate metrics, task center, and full E2E verification.".to_string(),
            status: WorkTaskStatus::InProgress, assigned_role: Some("software_engineer".to_string()),
            tags: vec!["release".to_string(), "p3".to_string()],
            acceptance_criteria: vec!["All 8 check gates green".to_string()],
            evidence_refs: vec!["ref_build_log_01".to_string()],
            linked_run_id: None, progress_pct: 50, created_at: String::new(), updated_at: String::new(),
        },
    }).await;
    assert_eq!(parent_resp.status, 200);
    let parent_task: WorkTaskItem = serde_json::from_str(&parent_resp.body).expect("parse parent task");

    for (title, status, role, pct) in [
        ("Verify pure-fs code_metrics scanner", WorkTaskStatus::Done, "research_scientist", 100),
        ("Run dual-shell regression matrix", WorkTaskStatus::InProgress, "operations_specialist", 50),
    ] {
        let r = post_cmd(port, &auth_headers, &Command::SaveWorkTask {
            task: WorkTaskItem {
                id: String::new(), parent_id: Some(parent_task.id.clone()), title: title.to_string(),
                description: String::new(), status, assigned_role: Some(role.to_string()),
                tags: vec!["p3".to_string()], acceptance_criteria: vec![], evidence_refs: vec![],
                linked_run_id: None, progress_pct: pct, created_at: String::new(), updated_at: String::new(),
            },
        }).await;
        assert_eq!(r.status, 200);
    }

    for (title, done, priority) in [
        ("Review CHANGELOG entries", true, TodoPriority::High),
        ("Tag release milestone v0.3.0", false, TodoPriority::Urgent),
    ] {
        let r = post_cmd(port, &auth_headers, &Command::SaveTodo {
            todo: TodoItem {
                id: String::new(), title: title.to_string(), done, priority,
                tags: vec!["release".to_string()], due_at: None,
                linked_task_id: Some(parent_task.id.clone()),
                created_at: String::new(), updated_at: String::new(),
            },
        }).await;
        assert_eq!(r.status, 200);
    }

    let http_tasks: Vec<WorkTaskItem> = serde_json::from_str(
        &post_cmd(port, &auth_headers, &Command::ListWorkTasks {
            status: None, assigned_role: None, tag: Some("p3".to_string()),
        }).await.body,
    ).expect("parse HTTP tasks");
    let desktop_tasks = desktop_ctx.list_work_tasks(None, None, Some("p3")).expect("desktop tasks");
    assert_eq!(http_tasks.len(), 3);
    assert_eq!(http_tasks, desktop_tasks);

    let http_todos: Vec<TodoItem> = serde_json::from_str(
        &post_cmd(port, &auth_headers, &Command::ListTodos {
            include_done: Some(true), tag: Some("release".to_string()),
        }).await.body,
    ).expect("parse HTTP todos");
    let desktop_todos = desktop_ctx.list_todos(true, Some("release")).expect("desktop todos");
    assert_eq!(http_todos.len(), 2);
    assert_eq!(http_todos, desktop_todos);

    // Real pure-fs `code_metrics` scanner against actual workspace root + Store
    let resolved_root = code_metrics::resolve_workspace_root();
    assert!(resolved_root.join("Cargo.toml").is_file());
    let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf();

    let detailed = code_metrics::collect_detailed_workspace_metrics(
        &workspace_root,
        Some(desktop_ctx.store.as_ref()),
    )
    .expect("collect_detailed_workspace_metrics");
    let snap = &detailed.snapshot;

    assert!(snap.total_files > 100);
    assert!(snap.rust_loc > 10_000);
    assert!(snap.ts_loc > 5_000);
    assert!(snap.test_loc > 2_000);
    assert!(snap.kernel_loc > 1_000 && snap.kernel_loc <= 1_500, "kernel_loc={}", snap.kernel_loc);
    assert!(snap.max_file_loc > 0 && snap.max_file_loc <= 1_000, "Rule 10: {}={}", snap.max_file_path, snap.max_file_loc);
    assert!(snap.generated_at.ends_with('Z'));
    assert!(snap.top_reused.iter().any(|m| m.module_path == "crates/kernel" && m.import_count > 10));
    assert!(snap.top_reused.iter().any(|m| m.module_path == "@/core/i18n" && m.import_count > 5));

    assert_eq!(detailed.completeness.tasks_total, 3);
    assert_eq!(detailed.completeness.tasks_done, 1);
    assert_eq!(detailed.completeness.todos_total, 2);
    assert_eq!(detailed.completeness.todos_done, 1);
    assert_eq!(detailed.completeness.rule17_score_pct, 100);
    assert!((60..=100).contains(&snap.completeness_pct));

    let direct_snap = code_metrics::collect_workspace_metrics(&workspace_root, desktop_ctx.store.as_ref())
        .expect("collect_workspace_metrics");
    assert_eq!(direct_snap.total_files, snap.total_files);
    assert_eq!(direct_snap.total_loc, snap.total_loc);
    assert_eq!(direct_snap.completeness_pct, snap.completeness_pct);

    // Dual-shell HTTP Command::GetCodeMetrics & Command::ListVersionMilestones parity
    let http_metrics_resp = post_cmd(port, &auth_headers, &Command::GetCodeMetrics).await;
    assert_eq!(http_metrics_resp.status, 200, "HTTP get_code_metrics failed: {}", http_metrics_resp.body);
    let http_metrics: CodeMetricsSnapshot =
        serde_json::from_str(&http_metrics_resp.body).expect("parse HTTP CodeMetricsSnapshot");
    let desktop_metrics = desktop_ctx.get_code_metrics().expect("desktop get_code_metrics");
    assert_eq!(http_metrics.total_loc, desktop_metrics.total_loc);
    assert_eq!(http_metrics.total_files, desktop_metrics.total_files);
    assert_eq!(http_metrics.kernel_loc, desktop_metrics.kernel_loc);
    assert!(http_metrics.kernel_loc > 1_000 && http_metrics.kernel_loc <= 1_500);
    assert!(http_metrics.total_loc > 10_000);
    assert!(!http_metrics.top_reused.is_empty());

    let http_milestones_resp =
        post_cmd(port, &auth_headers, &Command::ListVersionMilestones).await;
    assert_eq!(http_milestones_resp.status, 200);
    let http_milestones: Vec<VersionMilestone> =
        serde_json::from_str(&http_milestones_resp.body).expect("parse HTTP milestones");
    let desktop_milestones = desktop_ctx
        .list_version_milestones()
        .expect("desktop list_version_milestones");
    assert!(
        http_milestones.is_empty(),
        "fresh DB must not seed hardcoded version milestones"
    );
    assert_eq!(http_milestones, desktop_milestones);

    srv.shutdown().await.expect("shutdown server");
}
