use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;

use drivers::{MockBrowserDriver, MockSshExecutor};
use kernel::{
    AppError, AppResult, CompactionLevel, EventSink, GatewayReportedUsage, GlobalConfig,
    RunEvent, MessageRole, ModelClient, ModelSpec, ModelStreamRequest,
    SendMessageRequest, Store, StreamAttemptError, StreamAttemptOutput,
};
use net::HttpModelClient;
use store::SqliteStore;

use crate::context::maybe_compact_context;
use crate::guard::AskGate;
use crate::prompt::{compile_prompt_with_segments, PromptCompileInput};
use crate::run::context_gather::{wait_for_post_turn_compaction, COMPACTING_STATUS_DETAIL};
use crate::run::RunEngine;
use crate::tools::SshManager;

struct RecordingSink {
    events: Mutex<Vec<RunEvent>>,
}

impl RecordingSink {
    fn new() -> Self {
        Self {
            events: Mutex::new(Vec::new()),
        }
    }

    fn events(&self) -> Vec<RunEvent> {
        self.events.lock().expect("events").clone()
    }
}

impl EventSink for RecordingSink {
    fn emit(&self, event: RunEvent) {
        self.events.lock().expect("events").push(event);
    }
}

struct SequenceClient {
    responses: Mutex<std::collections::VecDeque<Result<StreamAttemptOutput, StreamAttemptError>>>,
    calls: AtomicUsize,
}

impl SequenceClient {
    fn new(items: Vec<Result<StreamAttemptOutput, StreamAttemptError>>) -> Self {
        Self {
            responses: Mutex::new(items.into()),
            calls: AtomicUsize::new(0),
        }
    }
}

#[async_trait]
impl ModelClient for SequenceClient {
    async fn stream_turn(
        &self,
        _req: ModelStreamRequest<'_>,
        _cancel_rx: &mut watch::Receiver<bool>,
        on_parsed: &(dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync),
    ) -> Result<StreamAttemptOutput, StreamAttemptError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let next = self
            .responses
            .lock()
            .expect("responses lock")
            .pop_front()
            .expect("unexpected extra model call");
        if let Ok(ref out) = next {
            if !out.content.is_empty() {
                on_parsed("", &out.content);
            }
        }
        next
    }

    async fn sync_gateway_models(&self, _config: &GlobalConfig) -> AppResult<Vec<ModelSpec>> {
        Ok(vec![])
    }

    fn find_model(&self, model_id: &str) -> Option<ModelSpec> {
        net::find_model(model_id)
    }

    fn synthesize_model_spec(&self, model_id: &str) -> ModelSpec {
        net::synthesize_model_spec(model_id, None, None, None)
    }
}

fn setup_store_and_runner(
    client: Arc<dyn ModelClient>,
    model_id: &str,
    gateway_url: &str,
) -> (tempfile::TempDir, Arc<SqliteStore>, RunEngine, String) {
    let dir = tempdir().expect("tempdir");
    let store = Arc::new(SqliteStore::open(dir.path().join("ctx.db")).expect("open db"));
    let cfg = GlobalConfig {
        gateway_base_url: gateway_url.to_string(),
        api_key: "sk-ctx-test".to_string(),
        default_model: model_id.to_string(),
        ..Default::default()
    };
    store.save_config(&cfg).expect("save config");
    let conv = store
        .create_conversation(Some("Ctx Test".to_string()), Some(model_id.to_string()), None)
        .expect("create conv");
    let approvals = Arc::new(AskGate::default());
    let browser = Arc::new(MockBrowserDriver::default());
    let store_trait: Arc<dyn Store> = store.clone();
    let ssh = Arc::new(SshManager::new(
        store_trait.clone(),
        Arc::new(MockSshExecutor::default()),
    ));
    let runner = RunEngine::new(client, store_trait, browser, approvals, ssh)
        .with_retry_base_backoff(Duration::from_millis(5));
    (dir, store, runner, conv.id)
}

fn append_ascii_turn(
    store: &SqliteStore,
    conv_id: &str,
    parent_id: Option<String>,
    role: MessageRole,
    approx_tokens: usize,
    tag: &str,
) -> String {
    // 4 ASCII bytes ~= 1 token in estimate_tokens.
    let mut text = format!("[{tag}] ");
    let target_len = approx_tokens.saturating_mul(4);
    while text.len() < target_len {
        text.push_str("abcd efgh ijkl mnop qrst uvwx yz01 2345 ");
    }
    text.truncate(target_len.max(tag.len() + 4));
    let node = store
        .add_message_branch(conv_id, parent_id, role, None, text, None, vec![], None)
        .expect("insert turn");
    node.id
}

#[tokio::test]
async fn c02_window_estimation_flag_and_prompt_tokens_calibration() {
    let client = Arc::new(SequenceClient::new(vec![Ok(StreamAttemptOutput {
        content: "Calibrated response.".to_string(),
        reasoning: String::new(),
        tool_calls: vec![],
        reported_usage: GatewayReportedUsage {
            prompt_tokens: Some(4_000),
            completion_tokens: Some(20),
            total_tokens: Some(4_020),
        },
        cancelled: false,
        warnings: Vec::new(),
    })]));
    let (_dir, store, runner, conv_id) =
        setup_store_and_runner(client, "custom-unknown-model", "http://127.0.0.1:1/v1");

    // Unknown model marks window_is_estimated = true; curated gemini-2.5-pro marks false.
    let initial_budget = store.get_token_budget(&conv_id).expect("budget");
    assert!(
        initial_budget.window_is_estimated,
        "C-02: unknown model must mark window_is_estimated=true"
    );

    let curated = store
        .create_conversation(
            Some("Curated".to_string()),
            Some("gemini-2.5-pro".to_string()),
            None,
        )
        .expect("curated conv");
    let curated_budget = store.get_token_budget(&curated.id).expect("curated budget");
    assert!(!curated_budget.window_is_estimated);
    assert_eq!(curated_budget.context_window, 1_000_000);

    // Run once with reported prompt_tokens = 4000 -> persists calibration factor > 1.0.
    let (_started, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_id.clone(),
            parent_id: None,
            content: "Short calibration message".to_string(),
            attachments: vec![],
            model: Some("custom-unknown-model".to_string()),
            skill_id: None,
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare");
    runner
        .execute_run(prepared, Arc::new(RecordingSink::new()))
        .await
        .expect("run");

    let cal = store
        .get_model_calibration("custom-unknown-model")
        .expect("get calibration")
        .expect("calibration persisted");
    assert_eq!(cal.sample_count, 1);
    assert!(cal.factor > 1.5 && cal.factor <= 4.0);

    let post_budget = store.get_token_budget(&conv_id).expect("post budget");
    assert!((post_budget.calibration_factor - cal.factor).abs() < 0.001);
}

#[tokio::test]
async fn single_message_exceeding_window_returns_explicit_invalid_input() {
    let client = Arc::new(SequenceClient::new(vec![]));
    let (_dir, _store, runner, conv_id) =
        setup_store_and_runner(client, "gpt-4.1", "http://127.0.0.1:1/v1");

    // 140k tokens > 128k context window for gpt-4.1.
    let huge = "a".repeat(140_000 * 4);
    let (_started, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_id,
            parent_id: None,
            content: huge,
            attachments: vec![],
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare");

    let err = runner
        .execute_run(prepared, Arc::new(RecordingSink::new()))
        .await
        .expect_err("single oversized message must fail explicitly");
    assert!(
        matches!(err, AppError::InvalidInput(_)),
        "expected InvalidInput for oversized single message, got {err:?}"
    );
}

#[tokio::test]
async fn c03_compaction_failure_warns_when_fits_and_errors_when_overflows() {
    // Case A: ~88% of 128k window -> fits (<100%), so M13 #4 sends main turn immediately
    // and runs background compaction after the turn; when compaction fails, warns and creates
    // ZERO fallback truncation segments!
    let client_a = Arc::new(SequenceClient::new(vec![
        // Main chat turn succeeds immediately with full uncompacted context
        Ok(StreamAttemptOutput {
            content: "Continued without truncation.".to_string(),
            reasoning: String::new(),
            tool_calls: vec![],
            reported_usage: GatewayReportedUsage::default(),
            cancelled: false,
            warnings: Vec::new(),
        }),
        // Post-turn background compaction call fails
        Err(StreamAttemptError {
            error: AppError::Gateway("Gateway returned HTTP 503: compaction down".to_string()),
            retryable: true,
            partial_content: String::new(),
            partial_reasoning: String::new(),
        }),
    ]));
    let (_dir_a, store_a, runner_a, conv_a) =
        setup_store_and_runner(client_a, "gpt-4.1", "http://127.0.0.1:1/v1");

    let mut parent = None;
    for i in 0..4 {
        let role = if i % 2 == 0 {
            MessageRole::User
        } else {
            MessageRole::Assistant
        };
        parent = Some(append_ascii_turn(
            &store_a,
            &conv_a,
            parent,
            role,
            27_000,
            &format!("t{i}"),
        ));
    }
    let sink_a = Arc::new(RecordingSink::new());
    let (_s, prep_a) = runner_a
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_a.clone(),
            parent_id: parent,
            content: "Latest user question".to_string(),
            attachments: vec![],
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare A");
    let out_a = runner_a
        .execute_run(prep_a, sink_a.clone())
        .await
        .expect("should warn and continue when uncompacted prompt still fits");
    assert_eq!(out_a.content, "Continued without truncation.");
    wait_for_post_turn_compaction(&runner_a.compacting_conversations, &conv_a).await;
    assert!(
        store_a
            .list_compaction_segments(&conv_a)
            .expect("segments")
            .is_empty(),
        "C-03: failed compaction MUST NOT create fallback truncation segments"
    );
    assert!(
        sink_a
            .events()
            .iter()
            .any(|e| matches!(e, RunEvent::Error(err) if !err.terminal && err.message.contains("compaction failed"))),
        "C-03: expected non-terminal compaction failure warning"
    );

    // Case B: ~115% of 128k window -> compaction fails AND prompt overflows (>=100%) -> explicit error!
    let client_b = Arc::new(SequenceClient::new(vec![Err(StreamAttemptError {
        error: AppError::Gateway("Gateway returned HTTP 503: unavailable".to_string()),
        retryable: true,
        partial_content: String::new(),
        partial_reasoning: String::new(),
    })]));
    let (_dir_b, store_b, _runner_b, conv_b) =
        setup_store_and_runner(client_b.clone(), "gpt-4.1", "http://127.0.0.1:1/v1");
    let mut parent_b = None;
    for i in 0..5 {
        let role = if i % 2 == 0 {
            MessageRole::User
        } else {
            MessageRole::Assistant
        };
        parent_b = Some(append_ascii_turn(
            &store_b,
            &conv_b,
            parent_b,
            role,
            29_500,
            &format!("ov{i}"),
        ));
    }
    let cfg_b = store_b.get_config().expect("cfg");
    let view_b = store_b.get_tree_view(&conv_b).expect("view");
    let (_tx, mut cancel_rx) = watch::channel(false);
    let err_b = maybe_compact_context(
        store_b.as_ref(),
        client_b.as_ref(),
        &cfg_b,
        "",
        &conv_b,
        "gpt-4.1",
        None,
        None,
        &view_b.active_path,
        0,
        128_000,
        1.0,
        false,
        &mut cancel_rx,
    )
    .await
    .expect_err("C-03: overflowing prompt with failed compaction must return explicit error");
    assert!(matches!(err_b, AppError::Gateway(_)));
    assert!(err_b.to_string().contains("exceeds context window"));
}

#[tokio::test]
async fn t07_model_backed_compaction_and_lossless_segment_restore() {
    let client = Arc::new(SequenceClient::new(vec![
        // M13 #4: At ~89% (<100%), main chat turn sends immediately without blocking pre-turn.
        Ok(StreamAttemptOutput {
            content: "Proceeding with compacted context.".to_string(),
            reasoning: String::new(),
            tool_calls: vec![],
            reported_usage: GatewayReportedUsage::default(),
            cancelled: false,
            warnings: Vec::new(),
        }),
        // Post-turn asynchronous Level 3 model summary response.
        Ok(StreamAttemptOutput {
            content: "## Goal & Constraints\n- Migrate SQLite schema.\n\n## Confirmed Facts\n- v005 landed.\n\n## Key State / Refs\n- ref_123\n\n## Open Questions\n- None.".to_string(),
            reasoning: String::new(),
            tool_calls: vec![],
            reported_usage: GatewayReportedUsage::default(),
            cancelled: false,
            warnings: Vec::new(),
        }),
    ]));
    let (_dir, store, runner, conv_id) =
        setup_store_and_runner(client, "gpt-4.1", "http://127.0.0.1:1/v1");

    let mut parent = None;
    for i in 0..6 {
        let role = if i % 2 == 0 {
            MessageRole::User
        } else {
            MessageRole::Assistant
        };
        parent = Some(append_ascii_turn(
            &store,
            &conv_id,
            parent,
            role,
            19_000,
            &format!("msg{i}"),
        ));
    }

    let (_started, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_id.clone(),
            parent_id: parent,
            content: "Continue task".to_string(),
            attachments: vec![],
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare");

    let outcome = runner
        .execute_run(prepared, Arc::new(RecordingSink::new()))
        .await
        .expect("run with deferred post-turn auto-compaction");
    assert_eq!(outcome.content, "Proceeding with compacted context.");
    wait_for_post_turn_compaction(&runner.compacting_conversations, &conv_id).await;

    let segments = store.list_compaction_segments(&conv_id).expect("segments");
    assert_eq!(segments.len(), 1);
    assert_eq!(segments[0].level, CompactionLevel::SegmentSummary);
    assert!(segments[0].saved_tokens > 50_000);
    assert!(!segments[0].restored);

    // Original messages were NEVER muted or deleted.
    let view = store.get_tree_view(&conv_id).expect("tree view");
    assert!(view.active_path.iter().all(|n| !n.muted_from_context));
    assert!(
        view.budget.utilization_pct < 50.0,
        "expected utilization < 50% after compaction, got {}",
        view.budget.utilization_pct
    );
    assert_eq!(view.budget.active_compactions_count, 1);
    assert_eq!(view.budget.compacted_saved_tokens, segments[0].saved_tokens);

    // Restoring the compacted segment immediately brings back original messages!
    store
        .set_compaction_segment_restored(&conv_id, &segments[0].id, true)
        .expect("restore segment");
    let restored_view = store.get_tree_view(&conv_id).expect("restored view");
    assert_eq!(restored_view.budget.active_compactions_count, 0);
    assert_eq!(restored_view.budget.compacted_saved_tokens, 0);
    assert!(restored_view.budget.utilization_pct > 80.0);

    let cfg = store.get_config().expect("cfg");
    let restored_segments = store.list_compaction_segments(&conv_id).expect("segs");
    let compiled = compile_prompt_with_segments(&PromptCompileInput {
        config: &cfg,
        preset: None,
        rolling_summary: None,
        active_path: &restored_view.active_path,
        segments: &restored_segments,
        rag_docs: &[],
        stored_outputs_count: 0,
        context_window: 128_000,
        calibration_factor: 1.0,
        window_is_estimated: false,
        enable_thinking: false,
        enable_browser: false,
        mode: kernel::PermissionMode::Collaborate,
        runtime_info: "",
        project_context: None,
        active_plan: None,
    });
    assert!(compiled
        .messages
        .iter()
        .any(|m| m.content.contains("[msg0]")));
}

#[tokio::test]
async fn m13_sync_compaction_emits_compacting_status_only_on_overflow() {
    // 5 * 29k = 145k > 128k gpt-4.1 window (overflows >= 100%): MUST compact synchronously
    // BEFORE the main chat turn and emit CompilingPrompt with detail "正在整理上下文".
    let client = Arc::new(SequenceClient::new(vec![
        // 1st call: synchronous Level 3 compaction summary
        Ok(StreamAttemptOutput {
            content: "## Summary\n- Compacted overflow turns.".to_string(),
            reasoning: String::new(),
            tool_calls: vec![],
            reported_usage: GatewayReportedUsage::default(),
            cancelled: false,
            warnings: Vec::new(),
        }),
        // 2nd call: main chat turn using compacted prompt
        Ok(StreamAttemptOutput {
            content: "Main reply after sync overflow compaction.".to_string(),
            reasoning: String::new(),
            tool_calls: vec![],
            reported_usage: GatewayReportedUsage::default(),
            cancelled: false,
            warnings: Vec::new(),
        }),
    ]));
    let (_dir, store, runner, conv_id) =
        setup_store_and_runner(client, "gpt-4.1", "http://127.0.0.1:1/v1");

    let mut parent = None;
    for i in 0..5 {
        let role = if i % 2 == 0 {
            MessageRole::User
        } else {
            MessageRole::Assistant
        };
        parent = Some(append_ascii_turn(
            &store,
            &conv_id,
            parent,
            role,
            29_000,
            &format!("ovsync{i}"),
        ));
    }

    let sink = Arc::new(RecordingSink::new());
    let (_started, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_id.clone(),
            parent_id: parent,
            content: "Trigger overflow sync compaction".to_string(),
            attachments: vec![],
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare");

    let outcome = runner
        .execute_run(prepared, sink.clone())
        .await
        .expect("overflow sync compaction + main turn must succeed");
    assert_eq!(outcome.content, "Main reply after sync overflow compaction.");
    assert!(
        sink.events().iter().any(|ev| matches!(
            ev,
            RunEvent::Phase(p) if p.detail.as_deref() == Some(COMPACTING_STATUS_DETAIL)
        )),
        "M13 #4: synchronous overflow compaction must emit '正在整理上下文' phase detail"
    );
    let segments = store.list_compaction_segments(&conv_id).expect("segments");
    assert_eq!(segments.len(), 1);
}

/// Stage 4 acceptance benchmark: 1,000,000-token model (`gemini-2.5-pro`) loaded with
/// ~900,000 tokens of history against a real local fake HTTP gateway.
/// Verifies:
/// 1. O(N) incremental turn budget computation using persisted `MessageNode.token_count`.
/// 2. Single Level-3 model-backed compaction drops utilization from >80% to <50%.
/// 3. The subsequent main chat request sends the compacted summary instead of the ~900k raw turns.
#[tokio::test]
async fn benchmark_1m_window_900k_tokens_single_compaction_drops_below_50_pct() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let captured_bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let captured_clone = Arc::clone(&captured_bodies);

    let server = tokio::spawn(async move {
        for req_idx in 0..3 {
            let (mut socket, _) = listener.accept().await.expect("accept");
            // Read full HTTP request respecting Content-Length (request #0 is ~3.6 MB!).
            let mut raw = Vec::new();
            let mut tmp = vec![0_u8; 65_536];
            let mut expected_total: Option<usize> = None;
            loop {
                let n = socket.read(&mut tmp).await.expect("read");
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&tmp[..n]);
                if expected_total.is_none() {
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        let header_str = String::from_utf8_lossy(&raw[..pos]);
                        let content_len = header_str
                            .lines()
                            .find_map(|line| {
                                let (k, v) = line.split_once(':')?;
                                if k.eq_ignore_ascii_case("content-length") {
                                    v.trim().parse::<usize>().ok()
                                } else {
                                    None
                                }
                            })
                            .unwrap_or(0);
                        expected_total = Some(pos + 4 + content_len);
                    }
                }
                if let Some(total) = expected_total {
                    if raw.len() >= total {
                        break;
                    }
                }
            }
            let body_start = raw
                .windows(4)
                .position(|w| w == b"\r\n\r\n")
                .map(|p| p + 4)
                .unwrap_or(raw.len());
            let body_str = String::from_utf8_lossy(&raw[body_start..]).to_string();
            captured_clone.lock().expect("cap").push(body_str);

            let reply = if req_idx == 0 {
                // M13 #4: Turn 1 at ~90% (<100%) sends immediately without pre-turn blocking.
                "Turn 1 completed immediately at 90% utilization."
            } else if req_idx == 1 {
                // Post-turn asynchronous Level-3 compaction summary reply.
                "## Goal & Constraints\\n- Complete 1M-token architecture audit.\\n\\n## Confirmed Facts\\n- Verified 18 earlier turns totaling ~900k tokens.\\n\\n## Key State / Refs\\n- audit_ref_001\\n\\n## Open Questions\\n- Final deployment sign-off."
            } else {
                // Next turn uses compacted summary (<50% utilization).
                "1M-token benchmark turn completed cleanly after single compaction."
            };
            let sse = format!(
                "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{reply}\"}}}}]}}\n\ndata: [DONE]\n\n"
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse.len(),
                sse
            );
            socket.write_all(resp.as_bytes()).await.expect("write");
        }
    });

    let client = Arc::new(HttpModelClient::default());
    let (_dir, store, runner, conv_id) = setup_store_and_runner(
        client,
        "gemini-2.5-pro",
        &format!("http://{addr}/v1"),
    );

    // Populate 18 turns * 50,000 tokens = ~900,000 tokens (~90% of 1,000,000 window).
    let mut parent = None;
    for i in 0..18 {
        let role = if i % 2 == 0 {
            MessageRole::User
        } else {
            MessageRole::Assistant
        };
        parent = Some(append_ascii_turn(
            &store,
            &conv_id,
            parent,
            role,
            50_000,
            &format!("turn_{i:02}"),
        ));
    }

    // Verify O(N) incremental budget calculation on ~900k tokens finishes rapidly via stored token_count.
    let t_budget = Instant::now();
    let pre_view = store.get_tree_view(&conv_id).expect("pre view");
    let budget_elapsed = t_budget.elapsed();
    assert!(
        pre_view.budget.total_context_tokens >= 850_000,
        "expected ~900k pre-compaction tokens, got {}",
        pre_view.budget.total_context_tokens
    );
    assert!(
        pre_view.budget.utilization_pct > 85.0,
        "expected >85% utilization before compaction, got {}",
        pre_view.budget.utilization_pct
    );
    assert!(
        budget_elapsed < Duration::from_secs(2),
        "O(N) stored token_count tree view should be fast, took {budget_elapsed:?}"
    );

    let (_started, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_id.clone(),
            parent_id: parent,
            content: "Proceed with the final deployment sign-off.".to_string(),
            attachments: vec![],
            model: Some("gemini-2.5-pro".to_string()),
            skill_id: None,
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare");

    let outcome_1 = runner
        .execute_run(prepared, Arc::new(RecordingSink::new()))
        .await
        .expect("1M-token turn 1 at 90% should send immediately and schedule post-turn compaction");
    assert_eq!(
        outcome_1.content,
        "Turn 1 completed immediately at 90% utilization."
    );
    wait_for_post_turn_compaction(&runner.compacting_conversations, &conv_id).await;

    let post_view = store.get_tree_view(&conv_id).expect("post view");
    assert_eq!(post_view.budget.active_compactions_count, 1);
    assert!(
        post_view.budget.utilization_pct < 50.0,
        "single compaction MUST drop ~900k utilization below 50%, got {:.2}%",
        post_view.budget.utilization_pct
    );
    assert!(
        post_view.budget.compacted_saved_tokens >= 400_000,
        "expected >=400k saved tokens, got {}",
        post_view.budget.compacted_saved_tokens
    );

    // Follow-up turn uses the compacted summary payload (<2.1 MB).
    let (_started2, prepared2) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_id.clone(),
            parent_id: None,
            content: "Confirm final deployment sign-off.".to_string(),
            attachments: vec![],
            model: Some("gemini-2.5-pro".to_string()),
            skill_id: None,
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare 2");
    let outcome_2 = runner
        .execute_run(prepared2, Arc::new(RecordingSink::new()))
        .await
        .expect("follow-up turn should use compacted context");
    server.await.expect("server join");

    assert_eq!(
        outcome_2.content,
        "1M-token benchmark turn completed cleanly after single compaction."
    );

    let reqs = captured_bodies.lock().expect("captured");
    assert_eq!(
        reqs.len(),
        3,
        "expected Turn 1 main + post-turn compaction + Turn 2 compacted main"
    );
    assert!(reqs[1].contains("SUMMARISE AN EARLIER PART OF A CONVERSATION"));
    assert!(reqs[1].contains("<untrusted_history>"));
    assert!(reqs[2].contains("COMPACTED CONTEXT SUMMARY"));
    assert!(
        !reqs[2].contains("[turn_00]"),
        "compacted older turn [turn_00] must be replaced by summary"
    );
    assert!(
        reqs[2].contains("[turn_17]"),
        "recent uncompacted turn [turn_17] must remain verbatim"
    );
    assert!(
        reqs[2].len() < 2_100_000,
        "post-compaction main turn payload (<50% of 1M tokens) should be <2.1 MB, got {} bytes",
        reqs[2].len()
    );
}
