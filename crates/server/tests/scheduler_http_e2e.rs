//! Goal Phase 2B Full-Chain E2E Test (#139 E2E #2).
//!
//! Verifies end-to-end across HTTP shell + Background Tokio Scheduler + Real RunEngine +
//! DelegateRunner (`research_scientist` -> `fetch_ref` -> auto-spawned independent `verifier`):
//! 1. Import custom Research Skill via `POST /api/command` (`import_skills`) and verify export
//! 2. Verify 5-field Cron validation (rejects invalid 4-field Cron with `RUN-040`, computes &
//!    recomputes `nextRunAt` when Cron expression is edited)
//! 3. Create due scheduled job bound to imported Skill + `research_scientist` specialist role
//! 4. Real background Tokio scheduler wakes `RunEngine`; parent invokes `delegate` with
//!    `role: "research_scientist"` WITHOUT explicit `acceptance_criteria` -> proves default
//!    specialist acceptance criteria auto-spawns independent `verifier` after `fetch_ref` evidence
//! 5. Verifies `schedule_runs`, `run_trace` (`sub_run_start` for `research_scientist` & `verifier`,
//!    `delegate_verified`, `schedule_job_finished`), Skill `usageCount == 1`, conversation multi-tags,
//!    and `GET /api/monitor/summary`.

use std::collections::HashMap;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use app::AppContext;
use kernel::{
    AppErrorPayload, Command, Conversation, GlobalConfig, MonitorDashboardSnapshot, StoredOutput,
    Skill, ScheduleJob, ScheduleRunRecord, ScheduleTrigger, SkillCategory,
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
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect HTTP shell");
    let host = format!("127.0.0.1:{port}");
    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    if body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    for (k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    let mut bytes = req.into_bytes();
    bytes.extend_from_slice(body_bytes);
    stream.write_all(&bytes).await.expect("write req");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read resp");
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
    HttpResp {
        status,
        headers,
        body: decoded,
    }
}

fn decode_chunked(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    loop {
        let Some((len_hex, after)) = rest.split_once("\r\n") else {
            break;
        };
        let Ok(len) = usize::from_str_radix(len_hex.trim(), 16) else {
            break;
        };
        if len == 0 || after.len() < len {
            break;
        }
        out.push_str(&after[..len]);
        rest = after[len..].strip_prefix("\r\n").unwrap_or("");
    }
    out
}

fn sse_tool_call(call_id: &str, name: &str, args_json: &str) -> String {
    let chunk = json!({
        "choices": [{
            "delta": {
                "tool_calls": [{
                    "index": 0,
                    "id": call_id,
                    "type": "function",
                    "function": {
                        "name": name,
                        "arguments": args_json
                    }
                }]
            }
        }]
    });
    let usage = json!({
        "choices": [],
        "usage": { "prompt_tokens": 42, "completion_tokens": 18 }
    });
    format!("data: {chunk}\n\ndata: {usage}\n\ndata: [DONE]\n\n")
}

fn sse_text_reply(content: &str) -> String {
    let chunk = json!({
        "choices": [{
            "delta": { "content": content }
        }]
    });
    let usage = json!({
        "choices": [],
        "usage": { "prompt_tokens": 35, "completion_tokens": 16 }
    });
    format!("data: {chunk}\n\ndata: {usage}\n\ndata: [DONE]\n\n")
}

async fn spawn_phase2b_scripted_gateway(
    store_ref: Arc<dyn kernel::Store>,
) -> (String, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind scripted gateway");
    let addr = listener.local_addr().expect("gateway addr");
    let call_counter = Arc::new(AtomicUsize::new(0));
    let counter_clone = Arc::clone(&call_counter);

    // 5-step deterministic script:
    // 0: Parent turn -> delegates to `research_scientist` WITHOUT explicit acceptance_criteria
    // 1: `research_scientist` sub-run -> calls `fetch_ref` on `ref_phase2b_primary_01`
    // 2: `research_scientist` sub-run -> cites `ref_phase2b_primary_01` in structured finding
    // 3: Auto-spawned `verifier` sub-run -> approves with `passed: true`
    // 4: Parent turn -> emits final verified scheduled briefing
    let scripts: Vec<String> = vec![
        sse_tool_call(
            "call_delegate_scientist",
            "delegate",
            r#"{"task":"Inspect ref_phase2b_primary_01 and summarize primary findings.","role":"research_scientist"}"#,
        ),
        sse_tool_call(
            "call_fetch_primary",
            "fetch_ref",
            r#"{"ref_id":"ref_phase2b_primary_01"}"#,
        ),
        sse_text_reply(
            "Evidence verified from ref_phase2b_primary_01: reproducible benchmark latency dropped 38% under controlled load.",
        ),
        sse_text_reply(
            r#"{"passed":true,"criteria":[{"text":"Primary source verified","result":"met","checked":"ref_phase2b_primary_01"}],"rework":""}"#,
        ),
        sse_text_reply(
            "Scheduled Research Scientist briefing verified with ref_phase2b_primary_01.",
        ),
    ];

    let handle = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = vec![0u8; 32768];
            let Ok(n) = sock.read(&mut buf).await else {
                continue;
            };
            if n == 0 {
                continue;
            }
            let idx = counter_clone.fetch_add(1, Ordering::SeqCst);
            // Bind primary source evidence strictly to the auto-created scheduled conversation (P1 ownership).
            if idx == 0 {
                if let Ok(convs) = store_ref.list_conversations(Some("scheduled")) {
                    if let Some(conv) = convs.first() {
                        store_ref
                            .save_stored_output_for_conversation(
                                Some(&conv.id),
                                &StoredOutput {
                                    ref_id: "ref_phase2b_primary_01".to_string(),
                                    source: "benchmark_paper_2026".to_string(),
                                    preview: "Controlled latency benchmark report".to_string(),
                                    content: "Primary measurement: p95 latency decreased 38% across 5 independent trials.".to_string(),
                                    total_chars: 78,
                                    created_at: "2026-12-01T00:00:00Z".to_string(),
                                },
                            )
                            .expect("seed scheduled ref");
                    }
                }
            }
            let sse_body = scripts
                .get(idx)
                .cloned()
                .unwrap_or_else(|| sse_text_reply("Fallback completion."));
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse_body.len(),
                sse_body
            );
            if sock.write_all(resp.as_bytes()).await.is_err() {
                continue;
            }
        }
    });

    (format!("http://{addr}/v1"), call_counter, handle)
}

async fn post_cmd(
    port: u16,
    headers: &[(&str, &str)],
    cmd: &Command,
) -> HttpResp {
    let body = serde_json::to_string(cmd).expect("serialize command");
    raw_http(port, "POST", "/api/command", headers, Some(&body)).await
}

#[tokio::test]
async fn phase2b_skill_import_cron_scheduler_specialist_delegate_verifier_e2e() {
    let dir = tempdir().expect("tempdir");
    let dist_dir = dir.path().join("dist");
    fs::create_dir_all(&dist_dir).expect("dist dir");
    fs::write(
        dist_dir.join("index.html"),
        "<!doctype html><html><body>noexp</body></html>",
    )
    .expect("write index");

    let ctx = AppContext::open(dir.path().join("phase2b.db")).expect("open AppContext");
    let store_ref = Arc::clone(&ctx.store);
    let fast_scheduler = ctx.start_scheduler(Duration::from_millis(40));

    let cfg_srv = ServerConfig {
        db_path: dir.path().join("phase2b.db"),
        dist_dir: dist_dir.clone(),
        port: 0,
        ..ServerConfig::default()
    };
    let srv = start_server_with_context(ctx, cfg_srv.dist_dir, cfg_srv.port, None)
        .await
        .expect("start HTTP shell");
    let port = srv.port();
    let origin = format!("http://127.0.0.1:{port}");
    let access_code = srv.access_code().to_string();

    let (gw_url, gw_calls, gw_task) = spawn_phase2b_scripted_gateway(Arc::clone(&store_ref)).await;

    // Unlock HTTP shell via access_code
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
        .expect("Set-Cookie")
        .split(';')
        .next()
        .expect("cookie pair")
        .trim()
        .to_string();
    let ex_json: Value = serde_json::from_str(&ex_resp.body).expect("exchange json");
    let csrf = ex_json["csrfToken"].as_str().expect("csrfToken").to_string();
    let auth_headers = [
        ("Origin", origin.as_str()),
        ("Cookie", cookie.as_str()),
        ("X-Noexp-CSRF", csrf.as_str()),
    ];

    // Configure local scripted gateway
    let cfg_resp = post_cmd(port, &auth_headers, &Command::GetConfig).await;
    assert_eq!(cfg_resp.status, 200);
    let mut cfg: GlobalConfig = serde_json::from_str(&cfg_resp.body).expect("parse config");
    cfg.gateway_base_url = gw_url;
    cfg.max_self_heal_retries = 0;
    let save_cfg = post_cmd(port, &auth_headers, &Command::SaveConfig { config: cfg }).await;
    assert_eq!(save_cfg.status, 200);

    // 1. Import a custom Research Skill via HTTP shell and verify ExportSkills
    let imported_skill = Skill {
        id: "custom-arxiv-audit".to_string(),
        title: "ArXiv Citation Audit".to_string(),
        subtitle: "Verify primary experimental claims".to_string(),
        icon: "sparkles".to_string(),
        system_prompt: "Always delegate empirical verification to research_scientist and cite ref_* IDs.".to_string(),
        enabled_tools: vec!["fetch_ref".to_string()],
        default_model: "gpt-4.1".to_string(),
        category: SkillCategory::Research,
        tags: vec!["research".to_string(), "arxiv".to_string()],
        version: "1.0.0".to_string(),
        recommended_role: Some("research_scientist".to_string()),
        allowed_tools: vec!["fetch_ref".to_string(), "retrieve".to_string()],
        checklist: vec![
            "Fetch primary evidence ref".to_string(),
            "Require independent verifier sign-off".to_string(),
        ],
        usage_count: 0,
        updated_at: "2026-12-01T00:00:00Z".to_string(),
    };
    let import_resp = post_cmd(
        port,
        &auth_headers,
        &Command::ImportSkills {
            skills: vec![imported_skill],
        },
    )
    .await;
    assert_eq!(import_resp.status, 200, "import skill failed: {}", import_resp.body);

    let export_resp = post_cmd(port, &auth_headers, &Command::ExportSkills).await;
    assert_eq!(export_resp.status, 200);
    let all_skills: Vec<Skill> =
        serde_json::from_str(&export_resp.body).expect("parse exported skills");
    assert_eq!(all_skills.len(), 9, "8 curated built-ins + 1 imported skill");
    assert!(all_skills.iter().any(|s| s.id == "custom-arxiv-audit"));

    // 2. Verify 5-field Cron validation & next_run_at recomputation on edit
    let bad_cron_resp = post_cmd(
        port,
        &auth_headers,
        &Command::SaveScheduleJob {
            job: ScheduleJob {
                id: String::new(),
                name: "Invalid Cron Job".to_string(),
                prompt: "Should fail validation".to_string(),
                skill_id: None,
                role_id: None,
                conversation_id: None,
                model: None,
                timeout_secs: None,
                trigger: ScheduleTrigger::Cron {
                    expr: "0 9 * *".to_string(), // invalid 4-field cron
                },
                enabled: true,
                tags: vec![],
                next_run_at: None,
                last_run_at: None,
                last_status: None,
                run_count: 0,
                updated_at: String::new(),
            },
        },
    )
    .await;
    assert_eq!(bad_cron_resp.status, 400, "invalid 4-field cron must return 400");
    let bad_err: AppErrorPayload =
        serde_json::from_str(&bad_cron_resp.body).expect("parse AppErrorPayload");
    assert_eq!(bad_err.code, "RUN-040");
    assert!(bad_err.source_file.is_some());

    let cron_resp = post_cmd(
        port,
        &auth_headers,
        &Command::SaveScheduleJob {
            job: ScheduleJob {
                id: String::new(),
                name: "Weekday Research Cron".to_string(),
                prompt: "Run weekly check".to_string(),
                skill_id: Some("custom-arxiv-audit".to_string()),
                role_id: Some("research_scientist".to_string()),
                conversation_id: None,
                model: Some("gpt-4.1".to_string()),
                timeout_secs: None,
                trigger: ScheduleTrigger::Cron {
                    expr: "*/5 * * * *".to_string(),
                },
                enabled: true,
                tags: vec!["cron".to_string()],
                next_run_at: None,
                last_run_at: None,
                last_status: None,
                run_count: 0,
                updated_at: String::new(),
            },
        },
    )
    .await;
    assert_eq!(cron_resp.status, 200, "valid 5-field cron failed: {}", cron_resp.body);
    let mut cron_job: ScheduleJob = serde_json::from_str(&cron_resp.body).expect("parse cron job");
    let first_next = cron_job
        .next_run_at
        .clone()
        .expect("valid cron computes nextRunAt");
    cron_job.trigger = ScheduleTrigger::Cron {
        expr: "15 4 1 1 *".to_string(),
    };
    let updated_cron_resp = post_cmd(
        port,
        &auth_headers,
        &Command::SaveScheduleJob { job: cron_job },
    )
    .await;
    assert_eq!(updated_cron_resp.status, 200);
    let updated_cron: ScheduleJob =
        serde_json::from_str(&updated_cron_resp.body).expect("parse updated cron");
    assert_ne!(
        updated_cron.next_run_at.as_deref(),
        Some(first_next.as_str()),
        "editing Cron trigger must recompute nextRunAt"
    );

    // 3. Create due scheduled job bound to imported Skill + research_scientist specialist role
    let past_due = "2020-01-01T00:00:00Z".to_string();
    let due_resp = post_cmd(
        port,
        &auth_headers,
        &Command::SaveScheduleJob {
            job: ScheduleJob {
                id: String::new(),
                name: "Automated Research Scientist Audit".to_string(),
                prompt: "Audit ref_phase2b_primary_01 via research_scientist.".to_string(),
                skill_id: Some("custom-arxiv-audit".to_string()),
                role_id: Some("research_scientist".to_string()),
                conversation_id: None,
                model: Some("gpt-4.1".to_string()),
                timeout_secs: None,
                trigger: ScheduleTrigger::Interval { secs: 3600 },
                enabled: true,
                tags: vec!["research".to_string(), "e2e".to_string()],
                next_run_at: Some(past_due),
                last_run_at: None,
                last_status: None,
                run_count: 0,
                updated_at: String::new(),
            },
        },
    )
    .await;
    assert_eq!(due_resp.status, 200, "save due job failed: {}", due_resp.body);
    let due_job: ScheduleJob = serde_json::from_str(&due_resp.body).expect("parse due job");

    // 4. Wait for background Tokio scheduler to fire -> parent -> research_scientist -> fetch_ref -> verifier
    let mut runs: Vec<ScheduleRunRecord> = Vec::new();
    for _ in 0..100 {
        let r = post_cmd(
            port,
            &auth_headers,
            &Command::ListScheduleRuns {
                job_id: Some(due_job.id.clone()),
                limit: Some(10),
            },
        )
        .await;
        assert_eq!(r.status, 200);
        runs = serde_json::from_str(&r.body).expect("parse schedule runs");
        if !runs.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }

    assert_eq!(runs.len(), 1, "background scheduler must execute due job once");
    assert_eq!(runs[0].status, "completed", "run failed: {:?}", runs[0]);
    assert!(
        runs[0].summary.contains("ref_phase2b_primary_01"),
        "expected verified briefing in summary, got: {}",
        runs[0].summary
    );
    assert_eq!(
        gw_calls.load(Ordering::SeqCst),
        5,
        "expected exact 5 gateway calls: parent->delegate, scientist->fetch_ref, scientist->answer, auto-verifier->pass, parent->summary"
    );

    // 5. Inspect run_trace: verify specialist sub_run, auto-spawned verifier sub_run, delegate_verified, and schedule_job_finished
    let parent_run_id = runs[0].run_id.as_deref().expect("persisted parent runId");
    let all_traces = store_ref
        .list_run_trace(None, None, 200)
        .expect("list all run traces");
    assert!(
        all_traces
            .iter()
            .any(|t| t.run_id == parent_run_id && t.event == "schedule_job_finished"),
        "missing schedule_job_finished for parent run"
    );
    assert!(
        all_traces
            .iter()
            .any(|t| t.event == "sub_run_start" && t.role.as_deref() == Some("research_scientist")),
        "missing research_scientist sub_run_start trace"
    );
    assert!(
        all_traces
            .iter()
            .any(|t| t.event == "sub_run_start" && t.role.as_deref() == Some("verifier")),
        "missing auto-spawned verifier sub_run_start trace"
    );
    assert!(
        all_traces.iter().any(|t| t.run_id == parent_run_id
            && t.event == "delegate_verified"
            && t.summary.contains("role=research_scientist")
            && t.summary.contains("passed=true")
            && t.summary.contains("has_evidence=true")),
        "missing delegate_verified(passed=true, has_evidence=true) trace"
    );

    // 6. Verify Skill usage_count incremented & conversation multi-tags work over HTTP shell
    let refreshed_skill = store_ref
        .get_skill("custom-arxiv-audit")
        .expect("get preset")
        .expect("skill exists");
    assert_eq!(refreshed_skill.usage_count, 1);

    let conv_resp = post_cmd(
        port,
        &auth_headers,
        &Command::ListConversations {
            query: Some("scheduled".to_string()),
        },
    )
    .await;
    assert_eq!(conv_resp.status, 200);
    let convs: Vec<Conversation> = serde_json::from_str(&conv_resp.body).expect("parse convs");
    assert!(!convs.is_empty());
    let sched_conv_id = convs[0].id.clone();
    assert!(convs[0].tags.contains(&"scheduled".to_string()));
    assert!(convs[0].tags.contains(&"research".to_string()));

    let tag_resp = post_cmd(
        port,
        &auth_headers,
        &Command::UpdateConversationTags {
            conversation_id: sched_conv_id.clone(),
            tags: vec![
                "scheduled".to_string(),
                "research".to_string(),
                "verified".to_string(),
            ],
        },
    )
    .await;
    assert_eq!(tag_resp.status, 200);
    let tagged_conv: Conversation = serde_json::from_str(&tag_resp.body).expect("parse tagged");
    assert!(tagged_conv.tags.contains(&"verified".to_string()));

    // 7. Verify Monitor dashboard reflects the completed scheduled run
    let mon_resp = raw_http(port, "GET", "/api/monitor/summary", &auth_headers, None).await;
    assert_eq!(mon_resp.status, 200, "monitor summary failed: {}", mon_resp.body);
    let mon: MonitorDashboardSnapshot =
        serde_json::from_str(&mon_resp.body).expect("parse monitor summary");
    assert!(mon.total_runs >= 1, "expected total_runs >= 1, got {}", mon.total_runs);
    assert_eq!(
        mon.failed_runs, 0,
        "expected 0 failed runs, got {}",
        mon.failed_runs
    );

    fast_scheduler.shutdown().await;
    gw_task.abort();
    srv.shutdown().await.expect("shutdown server");
}
