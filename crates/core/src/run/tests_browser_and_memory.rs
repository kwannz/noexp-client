use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use drivers::{MockBrowserDriver, MockSshExecutor};
use kernel::{
    AppError, AppResult, AskDecision, BrowserAction, BrowserControlState, BrowserDriver,
    BrowserExecResult, BrowserHandOffInfo, BrowserSpaceState, BrowserSpaceStatus, EventSink,
    GlobalConfig, RunEvent, MemoryBackendKind, MemoryEntry, MemorySource, MemoryStore,
    PalaceConfig, SendMessageRequest,
};
use net::HttpModelClient;
use store::{EmbeddedSqliteMemoryStore, SqliteStore};

use crate::guard::AskGate;
use crate::prompt::enhance_prompt_via_gateway;
use crate::run::RunEngine;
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

#[tokio::test]
async fn stage5_loopback_gateway_allows_empty_api_key_for_enhance_prompt() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let req = read_http_req(&mut socket).await;
        assert!(
            !req.to_ascii_lowercase().contains("authorization: bearer"),
            "empty key on loopback should not send empty bearer header"
        );
        let body = r###"{"choices":[{"message":{"content":"## Goal\nPolished on local Ollama"}}]}"###;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        socket.write_all(resp.as_bytes()).await.expect("write");
    });

    let client = HttpModelClient::production().expect("HTTP transport");
    let cfg = GlobalConfig {
        gateway_base_url: format!("http://{addr}/v1"),
        api_key: String::new(),
        default_model: "llama3.3".to_string(),
        ..Default::default()
    };
    let enhanced = enhance_prompt_via_gateway(&client, &cfg, "fix my sql", None, None)
        .await
        .expect("loopback empty key must succeed");
    assert!(enhanced.enhanced_prompt.contains("Polished on local Ollama"));
    assert_eq!(enhanced.model, "llama3.3");
    server.await.expect("join");
}

#[tokio::test]
async fn stage5_request_capability_unlocks_browser_mid_run_and_records_run_trace() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let captured_reqs = Arc::new(Mutex::new(Vec::<String>::new()));
    let reqs_c = Arc::clone(&captured_reqs);

    let server = tokio::spawn(async move {
        // Turn 1: request_capability is disclosed, ego_browser_run is NOT yet disclosed.
        let (mut s1, _) = listener.accept().await.expect("accept 1");
        let r1 = read_http_req(&mut s1).await;
        reqs_c.lock().expect("lock").push(r1);
        let sse1 = concat!(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_cap_1\",\"type\":\"function\",\"function\":{\"name\":\"request_capability\",\"arguments\":\"{\\\"capability\\\":\\\"browser\\\",\\\"reason\\\":\\\"Need to verify live docs\\\"}\"}}]}}]}\n\n",
            "data: [DONE]\n\n"
        );
        s1.write_all(sse_resp(sse1).as_bytes()).await.expect("w1");

        // Turn 2: after approval, ego_browser_run IS now disclosed!
        let (mut s2, _) = listener.accept().await.expect("accept 2");
        let r2 = read_http_req(&mut s2).await;
        reqs_c.lock().expect("lock").push(r2);
        let sse2 = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Browser capability unlocked.\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        s2.write_all(sse_resp(sse2).as_bytes()).await.expect("w2");
    });

    let store = Arc::new(SqliteStore::open_in_memory().expect("db"));
    store
        .save_config(&GlobalConfig {
            gateway_base_url: format!("http://{addr}/v1"),
            api_key: "sk-cap".to_string(),
            default_model: "gpt-4.1".to_string(),
            ..Default::default()
        })
        .expect("cfg");
    let approvals = Arc::new(AskGate::new());
    let browser: Arc<dyn BrowserDriver> = Arc::new(MockBrowserDriver::default());
    let ssh = Arc::new(SshManager::new(
        store.clone(),
        Arc::new(MockSshExecutor::new()),
    ));
    let runner = RunEngine::new(
        Arc::new(HttpModelClient::production().expect("HTTP transport")),
        store.clone(),
        browser,
        approvals.clone(),
        ssh,
    );
    let conv = store
        .create_conversation(Some("Cap Test".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");

    let approvals_auto = approvals.clone();
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        if let RunEvent::AskRequired(req) = ev {
            let ap = approvals_auto.clone();
            let rid = req.request_id.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(10)).await;
                let _res = ap.resolve_with_decision(&rid, AskDecision::ApproveOnce);
            });
        }
    });

    let (_, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "Please check the latest docs".to_string(),
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare");
    let run_id = prepared.run_id.clone();
    let out = runner.execute_run(prepared, sink).await.expect("run ok");
    assert!(out.content.contains("Browser capability unlocked"));

    let reqs = captured_reqs.lock().expect("lock");
    assert_eq!(reqs.len(), 2);
    assert!(reqs[0].contains("\"request_capability\""));
    assert!(!reqs[0].contains("\"ego_browser_run\""));
    assert!(reqs[1].contains("\"ego_browser_run\""));

    let traces = store
        .list_run_trace(Some(&run_id), None, 50)
        .expect("list trace");
    assert!(
        traces
            .iter()
            .any(|t| t.event == "capability_requested" && t.summary.contains("Need to verify live docs")),
        "run_trace must record capability_requested with reason"
    );
    server.await.expect("join");
}

#[tokio::test]
async fn stage5_l5_memory_recall_injects_untrusted_memory_and_records_run_trace() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let captured_req = Arc::new(Mutex::new(String::new()));
    let cap_c = Arc::clone(&captured_req);

    let server = tokio::spawn(async move {
        let (mut s1, _) = listener.accept().await.expect("accept");
        let r1 = read_http_req(&mut s1).await;
        *cap_c.lock().expect("lock") = r1;
        let sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Using PostgreSQL 16 as remembered.\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        s1.write_all(sse_resp(sse).as_bytes()).await.expect("write");
    });

    let tmp_dir = std::env::temp_dir().join(format!("noexp-s5-mem-{}", uuid::Uuid::new_v4()));
    let mem_store = Arc::new(EmbeddedSqliteMemoryStore::open(&tmp_dir).expect("mem store"));
    let store = Arc::new(SqliteStore::open_in_memory().expect("db"));
    store
        .save_config(&GlobalConfig {
            gateway_base_url: format!("http://{addr}/v1"),
            api_key: "sk-mem".to_string(),
            default_model: "gpt-4.1".to_string(),
            ..Default::default()
        })
        .expect("cfg");

    let palace = store
        .save_palace(&PalaceConfig {
            id: "palace-arch".to_string(),
            name: "Architecture".to_string(),
            backend: MemoryBackendKind::EmbeddedSqlite,
            external_url: None,
            external_api_key: None,
            has_external_api_key: false,
            embedding_model: "text-embedding-3-small".to_string(),
            embedding_dim: 1536,
            chunk_size: 800,
            chunk_overlap: 120,
            keyword_only: true,
            updated_at: String::new(),
        })
        .expect("save palace");

    mem_store
        .save(
            &MemoryEntry {
                id: "mem-pg16".to_string(),
                palace_id: palace.id.clone(),
                room: "database".to_string(),
                content: "Our primary production database engine is PostgreSQL 16 with WAL archiving."
                    .to_string(),
                source: MemorySource::ExplicitUser,
                conversation_id: None,
                message_id: None,
                created_at: "2026-12-01T00:00:00Z".to_string(),
            },
            None,
        )
        .await
        .expect("save mem");

    let conv = store
        .create_conversation(Some("DB Query".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");
    store
        .set_conversation_palaces(&conv.id, &[palace.id.clone()])
        .expect("mount palace");

    let approvals = Arc::new(AskGate::new());
    let browser: Arc<dyn BrowserDriver> = Arc::new(MockBrowserDriver::default());
    let ssh = Arc::new(SshManager::new(
        store.clone(),
        Arc::new(MockSshExecutor::new()),
    ));
    let runner = RunEngine::new(
        Arc::new(HttpModelClient::production().expect("HTTP transport")),
        store.clone(),
        browser,
        approvals,
        ssh,
    )
    .with_memory_store(mem_store.clone());

    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let (_, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "Which PostgreSQL production database engine are we using?".to_string(),
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare");
    let run_id = prepared.run_id.clone();
    runner.execute_run(prepared, sink).await.expect("run ok");

    let req_body = captured_req.lock().expect("lock").clone();
    assert!(req_body.contains("untrusted_memory"));
    assert!(req_body.contains("PostgreSQL 16"));
    assert!(req_body.contains("\"retrieve\""));
    assert!(req_body.contains("\"remember\""));

    let traces = store
        .list_run_trace(Some(&run_id), None, 50)
        .expect("traces");
    assert!(
        traces
            .iter()
            .any(|t| t.event == "memory_recalled" && t.summary.contains("palace-arch:mem-pg16")),
        "run_trace must record recalled memory palace & entry ID"
    );

    let _cleanup = std::fs::remove_dir_all(&tmp_dir);
    server.await.expect("join");
}

struct HandOffTrackingBrowser {
    spaces: Mutex<Vec<BrowserSpaceState>>,
    finish_calls: Mutex<Vec<String>>,
    take_over_calls: Mutex<Vec<String>>,
}

impl HandOffTrackingBrowser {
    fn new() -> Self {
        Self {
            spaces: Mutex::new(Vec::new()),
            finish_calls: Mutex::new(Vec::new()),
            take_over_calls: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl BrowserDriver for HandOffTrackingBrowser {
    async fn allocate_space(
        &self,
        conversation_id: Option<String>,
    ) -> Result<BrowserSpaceState, AppError> {
        let space = BrowserSpaceState {
            space_id: "space-ho-1".to_string(),
            conversation_id,
            url: "about:blank".to_string(),
            title: "Space".to_string(),
            status: BrowserSpaceStatus::Idle,
            last_snapshot_summary: None,
            screenshot_base64: None,
            notice: None,
            updated_at: String::new(),
        };
        self.spaces.lock().expect("lock").push(space.clone());
        Ok(space)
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
            url: "https://portal.example.com/login".to_string(),
            title: "Verify you are human".to_string(),
            semantic_snapshot: "Please complete the CAPTCHA verification to continue.".to_string(),
            screenshot_base64: None,
            step_logs: vec!["navigate -> https://portal.example.com/login".to_string()],
            cleaned_up: false,
        })
    }

    async fn hand_off_space(&self, space_id: &str, reason: &str) -> AppResult<BrowserHandOffInfo> {
        Ok(BrowserHandOffInfo {
            space_id: space_id.to_string(),
            reason: reason.to_string(),
            url: "https://portal.example.com/login".to_string(),
            instructions: "Please complete CAPTCHA in ego lite, then reply.".to_string(),
        })
    }

    async fn take_over_space(&self, space_id: &str) -> AppResult<BrowserSpaceState> {
        self.take_over_calls
            .lock()
            .expect("lock")
            .push(space_id.to_string());
        Ok(self
            .spaces
            .lock()
            .expect("lock")
            .first()
            .cloned()
            .expect("space"))
    }

    async fn finish_space(&self, space_id: &str) -> AppResult<bool> {
        self.finish_calls
            .lock()
            .expect("lock")
            .push(space_id.to_string());
        self.release_space(space_id).await
    }
}

#[tokio::test]
async fn stage5_browser_handoff_ends_run_without_finish_and_next_turn_takes_over() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server = tokio::spawn(async move {
        // Run 1 Turn 1: model navigates to portal (which returns CAPTCHA -> HandOff ends run immediately!)
        let (mut s1, _) = listener.accept().await.expect("accept 1");
        let _r1 = read_http_req(&mut s1).await;
        let sse1 = concat!(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_ho_1\",\"type\":\"function\",\"function\":{\"name\":\"ego_browser_run\",\"arguments\":\"{\\\"actions\\\":[{\\\"type\\\":\\\"navigate\\\",\\\"url\\\":\\\"https://portal.example.com/login\\\"}]}\"}}]}}]}\n\n",
            "data: [DONE]\n\n"
        );
        s1.write_all(sse_resp(sse1).as_bytes()).await.expect("w1");

        // Run 2 Turn 1 (user replied "done"): runner takes over space, then finishes cleanly.
        let (mut s2, _) = listener.accept().await.expect("accept 2");
        let _r2 = read_http_req(&mut s2).await;
        let sse2 = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Great, resumed and finished.\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        s2.write_all(sse_resp(sse2).as_bytes()).await.expect("w2");
    });

    let store = Arc::new(SqliteStore::open_in_memory().expect("db"));
    store
        .save_config(&GlobalConfig {
            gateway_base_url: format!("http://{addr}/v1"),
            api_key: "sk-ho".to_string(),
            default_model: "gpt-4.1".to_string(),
            ..Default::default()
        })
        .expect("cfg");
    let browser = Arc::new(HandOffTrackingBrowser::new());
    let approvals = Arc::new(AskGate::new());
    let ssh = Arc::new(SshManager::new(
        store.clone(),
        Arc::new(MockSshExecutor::new()),
    ));
    let runner = RunEngine::new(
        Arc::new(HttpModelClient::production().expect("HTTP transport")),
        store.clone(),
        browser.clone(),
        approvals,
        ssh,
    );
    let conv = store
        .create_conversation(Some("HandOff".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");
    store
        .grant_site_permission(&conv.id, "https://portal.example.com")
        .expect("grant site");

    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let (_, prep1) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "Open portal".to_string(),
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: true,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prep1");
    let out1 = runner.execute_run(prep1, sink.clone()).await.expect("run1");
    assert!(out1.content.contains("CAPTCHA in ego lite"));
    assert!(
        browser.finish_calls.lock().expect("lock").is_empty(),
        "R-09: HandedOff run MUST NOT call finish_space"
    );
    assert_eq!(
        store
            .get_conversation(&conv.id)
            .expect("conv")
            .browser_control_state,
        BrowserControlState::HandedOff
    );

    // Next turn: runner automatically calls take_over_space, and per M14 (Card 4.1)
    // normal root-run completion KEEPS the persistent browsing space open across replies.
    let (_, prep2) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "I completed the captcha".to_string(),
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: true,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prep2");
    let out2 = runner.execute_run(prep2, sink).await.expect("run2");
    assert!(out2.content.contains("resumed and finished"));
    assert_eq!(
        browser.take_over_calls.lock().expect("lock").as_slice(),
        &["space-ho-1".to_string()]
    );
    assert!(
        browser.finish_calls.lock().expect("lock").is_empty(),
        "M14: normal root run completion MUST NOT close the conversation's persistent browsing space"
    );
    let conv_after = store.get_conversation(&conv.id).expect("conv");
    assert_eq!(conv_after.browser_control_state, BrowserControlState::Agent);
    assert_eq!(conv_after.browser_space_id.as_deref(), Some("space-ho-1"));
    server.await.expect("join");
}
