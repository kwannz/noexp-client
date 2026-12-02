use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;
use tokio::net::TcpListener;

use drivers::{EgoLiteConfig, EgoLiteDriver, SystemSshExecutor};
use kernel::{
    AppError, AppResult, AskDecision, BrowserAction, BrowserControlState, BrowserDriver,
    BrowserExecResult, BrowserHandOffInfo, BrowserSpaceState, BrowserSpaceStatus, EventSink,
    GlobalConfig, MemoryBackendKind, MemoryEntry, MemorySource, MemoryStore, PalaceConfig,
    RunEvent, SendMessageRequest,
};
use net::HttpModelClient;
use store::{EmbeddedSqliteMemoryStore, SqliteStore};

use crate::guard::AskGate;
use crate::prompt::enhance_prompt_via_gateway;
use crate::run::RunEngine;
use crate::tests::noexp_store::{isolated_store, noexp_config};
use crate::tests::responses;
use crate::tools::SshManager;

fn engine(
    address: SocketAddr,
    store: &Arc<SqliteStore>,
    browser: Arc<dyn BrowserDriver>,
    approvals: Arc<AskGate>,
) -> RunEngine {
    let ssh = Arc::new(SshManager::new(
        store.clone(),
        Arc::new(SystemSshExecutor::default()),
    ));
    RunEngine::new(
        Arc::new(HttpModelClient::for_loopback(address).expect("HTTP transport")),
        store.clone(),
        browser,
        approvals,
        ssh,
    )
}

fn send(conversation_id: &str, content: &str, enable_browser: bool) -> SendMessageRequest {
    SendMessageRequest {
        conversation_id: conversation_id.to_string(),
        parent_id: None,
        content: content.to_string(),
        model: Some(kernel::DEFAULT_MODEL_ID.to_string()),
        skill_id: None,
        attachments: vec![],
        enable_thinking: false,
        enable_browser,
        reasoning_effort: None,
        direct_delegations: Vec::new(),
        preload_skills: Vec::new(),
    }
}

fn tool_names(body: &Value) -> Vec<String> {
    body["tools"]
        .as_array()
        .expect("Responses tools")
        .iter()
        .map(|tool| tool["name"].as_str().expect("tool name").to_string())
        .collect()
}

/// The prompt text the gateway actually received: Responses instructions plus every input item.
fn prompt_text(body: &Value) -> String {
    format!(
        "{}\n{}",
        body["instructions"]
            .as_str()
            .expect("Responses instructions"),
        body["input"]
    )
}

#[tokio::test]
async fn stage5_enhance_prompt_requires_api_key_and_sends_bearer_to_noexp_gateway() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let client = HttpModelClient::for_loopback(listener.local_addr().expect("addr"))
        .expect("HTTP transport");

    let keyless = GlobalConfig {
        api_key: String::new(),
        ..noexp_config()
    };
    let err = enhance_prompt_via_gateway(&client, &keyless, "fix my sql", None, None)
        .await
        .expect_err("an empty key must be rejected before contacting the gateway");
    assert_eq!(err.code(), "NET-030");
    assert!(
        tokio::time::timeout(Duration::from_millis(60), listener.accept())
            .await
            .is_err(),
        "a missing key must not open a gateway connection"
    );

    let server = tokio::spawn(async move {
        let sse = responses::streamed("resp_enhance", "", &["## Goal\nPolished SQL fix"], None);
        responses::serve(&listener, "200 OK", "text/event-stream", &sse).await
    });
    let enhanced = enhance_prompt_via_gateway(&client, &noexp_config(), "fix my sql", None, None)
        .await
        .expect("configured key must succeed");
    let request = server.await.expect("join");
    assert!(
        request.has_bearer,
        "the configured key must be sent as a bearer token"
    );
    assert_eq!(request.body["model"], kernel::DEFAULT_MODEL_ID);
    assert!(enhanced.enhanced_prompt.contains("Polished SQL fix"));
    assert_eq!(enhanced.model, kernel::DEFAULT_MODEL_ID);
}

#[tokio::test]
async fn stage5_request_capability_unlocks_browser_mid_run_and_records_run_trace() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    // Turn 1: request_capability is disclosed, ego_browser_run is NOT yet disclosed.
    // Turn 2: after approval, ego_browser_run IS now disclosed.
    let (captured, server) = responses::scripted(
        listener,
        vec![
            responses::tool_call(
                "call_cap_1",
                "request_capability",
                r#"{"capability":"browser","reason":"Need to verify live docs"}"#,
            ),
            responses::streamed("resp_cap_done", "", &["Browser capability unlocked."], None),
        ],
    );

    let dir = tempfile::tempdir().expect("temp dir");
    let store = isolated_store(dir.path(), &noexp_config());
    let approvals = Arc::new(AskGate::new());
    // The capability is only offered when a browser is reachable but not yet enabled for the run.
    let browser = Arc::new(TrackingBrowser::new());
    assert!(browser.is_available().await);
    let runner = engine(addr, &store, browser.clone(), approvals.clone());
    let conv = store
        .create_conversation(
            Some("Cap Test".to_string()),
            Some(kernel::DEFAULT_MODEL_ID.to_string()),
            None,
        )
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
        .prepare_send_message(&send(&conv.id, "Please check the latest docs", false))
        .expect("prepare");
    let run_id = prepared.run_id.clone();
    let out = runner.execute_run(prepared, sink).await.expect("run ok");
    assert!(out.content.contains("Browser capability unlocked"));
    server.await.expect("join");

    let reqs = captured.lock().expect("lock");
    assert_eq!(reqs.len(), 2);
    let first = tool_names(&reqs[0]);
    let second = tool_names(&reqs[1]);
    assert!(
        first.iter().any(|name| name == "request_capability"),
        "turn 1 tools: {first:?}"
    );
    assert!(
        !first.iter().any(|name| name == "ego_browser_run"),
        "turn 1 tools: {first:?}"
    );
    assert!(
        second.iter().any(|name| name == "ego_browser_run"),
        "turn 2 tools: {second:?}"
    );
    assert!(
        reqs[1]["input"]
            .as_array()
            .expect("input")
            .iter()
            .any(|item| item["type"] == "function_call_output" && item["call_id"] == "call_cap_1"),
        "turn 2 must return the capability grant to the model"
    );

    let traces = store
        .list_run_trace(Some(&run_id), None, 50)
        .expect("list trace");
    assert!(
        traces
            .iter()
            .any(|t| t.event == "capability_requested"
                && t.summary.contains("Need to verify live docs")),
        "run_trace must record capability_requested with reason"
    );
}

#[tokio::test]
async fn stage5_l5_memory_recall_injects_untrusted_memory_and_records_run_trace() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let (captured, server) = responses::scripted(
        listener,
        vec![responses::streamed(
            "resp_mem",
            "",
            &["Using PostgreSQL 16 as remembered."],
            None,
        )],
    );

    let dir = tempfile::tempdir().expect("temp dir");
    let mem_store =
        Arc::new(EmbeddedSqliteMemoryStore::open(dir.path().join("palaces")).expect("mem store"));
    let store = isolated_store(dir.path(), &noexp_config());

    let palace = store
        .save_palace(&PalaceConfig {
            id: "palace-arch".to_string(),
            name: "Architecture".to_string(),
            backend: MemoryBackendKind::EmbeddedSqlite,
            external_url: None,
            external_api_key: None,
            has_external_api_key: false,
            chunk_size: 800,
            chunk_overlap: 120,
            updated_at: String::new(),
        })
        .expect("save palace");

    mem_store
        .save(&MemoryEntry {
            id: "mem-pg16".to_string(),
            palace_id: palace.id.clone(),
            room: "database".to_string(),
            content: "Our primary production database engine is PostgreSQL 16 with WAL archiving."
                .to_string(),
            source: MemorySource::ExplicitUser,
            conversation_id: None,
            message_id: None,
            created_at: "2026-12-01T00:00:00Z".to_string(),
        })
        .await
        .expect("save mem");

    let conv = store
        .create_conversation(
            Some("DB Query".to_string()),
            Some(kernel::DEFAULT_MODEL_ID.to_string()),
            None,
        )
        .expect("conv");
    store
        .set_conversation_palaces(&conv.id, &[palace.id.clone()])
        .expect("mount palace");

    let browser: Arc<dyn BrowserDriver> =
        Arc::new(EgoLiteDriver::new(EgoLiteConfig::test_isolated()));
    let runner = engine(addr, &store, browser, Arc::new(AskGate::new()))
        .with_memory_store(mem_store.clone());

    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let (_, prepared) = runner
        .prepare_send_message(&send(
            &conv.id,
            "Which PostgreSQL production database engine are we using?",
            false,
        ))
        .expect("prepare");
    let run_id = prepared.run_id.clone();
    runner.execute_run(prepared, sink).await.expect("run ok");
    server.await.expect("join");

    let reqs = captured.lock().expect("lock");
    assert_eq!(reqs.len(), 1);
    let prompt = prompt_text(&reqs[0]);
    let fenced = prompt
        .split("<untrusted_memory")
        .skip(1)
        .filter_map(|tail| tail.split("</untrusted_memory>").next())
        .any(|block| block.contains("PostgreSQL 16 with WAL archiving"));
    assert!(
        fenced,
        "recalled memory content must reach the model inside an untrusted_memory fence"
    );
    let tools = tool_names(&reqs[0]);
    assert!(
        tools.iter().any(|name| name == "retrieve"),
        "tools: {tools:?}"
    );
    assert!(
        tools.iter().any(|name| name == "remember"),
        "tools: {tools:?}"
    );

    let traces = store
        .list_run_trace(Some(&run_id), None, 50)
        .expect("traces");
    assert!(
        traces
            .iter()
            .any(|t| t.event == "memory_recalled" && t.summary.contains("palace-arch:mem-pg16")),
        "run_trace must record recalled memory palace & entry ID"
    );
}

struct TrackingBrowser {
    spaces: Mutex<Vec<BrowserSpaceState>>,
    finish_calls: Mutex<Vec<String>>,
    take_over_calls: Mutex<Vec<String>>,
}

impl TrackingBrowser {
    fn new() -> Self {
        Self {
            spaces: Mutex::new(Vec::new()),
            finish_calls: Mutex::new(Vec::new()),
            take_over_calls: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl BrowserDriver for TrackingBrowser {
    async fn allocate_space_with_profile(
        &self,
        conversation_id: Option<String>,
        _profile_id: Option<String>,
    ) -> kernel::AppResult<kernel::BrowserSpaceState> {
        self.allocate_space(conversation_id).await
    }
    async fn is_available(&self) -> bool {
        true
    }
    async fn execute_compound_actions_on_page(
        &self,
        space_id: &str,
        _page_label: Option<&str>,
        actions: &[kernel::BrowserAction],
        task_done_cleanup: bool,
        _capture_screenshot: bool,
    ) -> kernel::AppResult<kernel::BrowserExecResult> {
        self.execute_compound_actions(space_id, actions, task_done_cleanup)
            .await
    }
    async fn allocate_page(&self, _space_id: &str) -> kernel::AppResult<String> {
        unreachable!("allocate_page is outside this test")
    }
    async fn close_page(&self, _space_id: &str, _page_label: &str) -> kernel::AppResult<bool> {
        unreachable!("close_page is outside this test")
    }
    async fn set_space_status(
        &self,
        _space_id: &str,
        _status: kernel::BrowserSpaceStatus,
    ) -> kernel::AppResult<()> {
        Ok(())
    }
    async fn list_profiles(&self) -> kernel::AppResult<Vec<kernel::BrowserProfileInfo>> {
        unreachable!("list_profiles is outside this test")
    }
    async fn pick_element(&self, _space_id: &str) -> kernel::AppResult<serde_json::Value> {
        unreachable!("pick_element is outside this test")
    }
    async fn cancel_active(&self, _space_id: &str) -> kernel::AppResult<bool> {
        unreachable!("cancel_active is outside this test")
    }
    async fn health_check(&self) -> kernel::AppResult<String> {
        unreachable!("health_check is outside this test")
    }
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
    // Run 1: the model navigates to a portal that answers with a CAPTCHA, so HandOff ends the run.
    // Run 2 (user replied "done"): the runner takes over the space, then finishes cleanly.
    let (captured, server) = responses::scripted(
        listener,
        vec![
            responses::tool_call(
                "call_ho_1",
                "ego_browser_run",
                r#"{"actions":[{"type":"navigate","url":"https://portal.example.com/login"}]}"#,
            ),
            responses::streamed("resp_ho_done", "", &["Great, resumed and finished."], None),
        ],
    );

    let dir = tempfile::tempdir().expect("temp dir");
    let store = isolated_store(dir.path(), &noexp_config());
    let browser = Arc::new(TrackingBrowser::new());
    let runner = engine(addr, &store, browser.clone(), Arc::new(AskGate::new()));
    let conv = store
        .create_conversation(
            Some("HandOff".to_string()),
            Some(kernel::DEFAULT_MODEL_ID.to_string()),
            None,
        )
        .expect("conv");
    store
        .grant_site_permission(&conv.id, "https://portal.example.com")
        .expect("grant site");

    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let (_, prep1) = runner
        .prepare_send_message(&send(&conv.id, "Open portal", true))
        .expect("prep1");
    let out1 = runner.execute_run(prep1, sink.clone()).await.expect("run1");
    assert!(out1.content.contains("CAPTCHA in ego lite"));
    assert_eq!(
        captured.lock().expect("lock").len(),
        1,
        "HandOff must end run 1 without asking the model for another turn"
    );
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
        .prepare_send_message(&send(&conv.id, "I completed the captcha", true))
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
