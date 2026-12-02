use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kernel::{
    AppError, CompactionLevel, EventSink, MessageRole, ModelSpec, RunEvent, SendMessageRequest,
    Store,
};
use store::SqliteStore;
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::context::compact_context;
use crate::prompt::{compile_prompt_with_segments, PromptCompileInput};
use crate::run::context_gather::{wait_for_post_turn_compaction, COMPACTING_STATUS_DETAIL};
use crate::run::RunEngine;
use crate::tests::{responses, setup_runner_with_gateway, terra_directory};

#[derive(Default)]
struct RecordingSink(Mutex<Vec<RunEvent>>);

impl RecordingSink {
    fn events(&self) -> Vec<RunEvent> {
        self.0.lock().expect("captured events").clone()
    }
}

impl EventSink for RecordingSink {
    fn emit(&self, event: RunEvent) {
        self.0.lock().expect("record phase").push(event);
    }
}

enum Reply {
    Text(&'static str),
    WithUsage(&'static str),
    /// Cut off by the gateway's output limit, so the reply is continued (OUT-CONT-01).
    OutputLimited(&'static str),
    /// The continuation request, which resent the whole context plus the cut-off text.
    ContinuationWithUsage(&'static str),
    Unavailable,
}

struct CompactionCase {
    _directory: tempfile::TempDir,
    store: Arc<SqliteStore>,
    runner: RunEngine,
    conversation: String,
    model: ModelSpec,
    requests: tokio::task::JoinHandle<Vec<responses::Request>>,
}

impl CompactionCase {
    async fn start(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("local model gateway");
        let (directory, store, runner) =
            setup_runner_with_gateway(listener.local_addr().expect("address"), 0, 0.0);
        let requests = tokio::spawn(async move {
            let (socket, request) = responses::read(&listener).await;
            assert_eq!(request.line, "GET /v1/models HTTP/1.1");
            responses::reply(socket, "200 OK", "application/json", &terra_directory()).await;
            let mut observed = Vec::new();
            for reply in replies {
                let (status, mime, body) = match reply {
                    Reply::Text(text) => (
                        "200 OK",
                        "text/event-stream",
                        responses::completed("resp_ctx", responses::message(text)),
                    ),
                    Reply::WithUsage(text) => {
                        let event = serde_json::json!({"type":"response.completed","response":{
                            "id":"resp_measured","status":"completed","output":responses::message(text),
                            "usage":{"input_tokens":4000,"output_tokens":20,"total_tokens":4020,
                                "input_tokens_details":{"cached_tokens":3072},
                                "output_tokens_details":{"reasoning_tokens":7}}
                        }});
                        ("200 OK", "text/event-stream", format!("data: {event}\n\n"))
                    }
                    Reply::OutputLimited(text) => {
                        let event = serde_json::json!({"type":"response.incomplete","response":{
                            "id":"resp_limited","status":"incomplete","output":responses::message(text),
                            "incomplete_details":{"reason":"max_output_tokens"},
                            "usage":{"input_tokens":4000,"output_tokens":20,"total_tokens":4020}
                        }});
                        ("200 OK", "text/event-stream", format!("data: {event}\n\n"))
                    }
                    Reply::ContinuationWithUsage(text) => {
                        let event = serde_json::json!({"type":"response.completed","response":{
                            "id":"resp_continued","status":"completed","output":responses::message(text),
                            "usage":{"input_tokens":4035,"output_tokens":15,"total_tokens":4050}
                        }});
                        ("200 OK", "text/event-stream", format!("data: {event}\n\n"))
                    }
                    Reply::Unavailable => (
                        "503 Service Unavailable",
                        "application/json",
                        r#"{"error":{"message":"compaction unavailable"}}"#.to_string(),
                    ),
                };
                let request = responses::serve(&listener, status, mime, &body).await;
                assert_eq!(request.body["model"], kernel::DEFAULT_MODEL_ID);
                assert!(request.has_bearer);
                observed.push(request);
            }
            observed
        });
        let model = runner
            .model_client
            .model_spec(
                &store.get_config().expect("config"),
                kernel::DEFAULT_MODEL_ID,
                false,
            )
            .await
            .expect("read real model directory");
        let conversation = store
            .create_conversation(Some("Context test".into()), None, None)
            .expect("conversation")
            .id;
        Self {
            _directory: directory,
            store,
            runner,
            conversation,
            model,
            requests,
        }
    }
}

/// `per_mille` thousandths of the model's context window, in tokens. The real directory carries no
/// window, so every case runs against the one NOEXP publishes for Terra.
fn share(model: &ModelSpec, per_mille: u32) -> usize {
    let window = model.context_window.expect("Terra's published window");
    (u64::from(window) * u64::from(per_mille) / 1000) as usize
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

/// CTX-ACCT-01 (pi `estimateContextTokens`): the context count is the gateway usage of the last
/// reply plus an estimate of every message after it; a compaction (here created and then
/// restored, so the path is unchanged) makes that usage stale and the count falls back to the
/// estimate of the whole path.
#[tokio::test]
async fn context_count_is_last_reported_usage_plus_trailing_estimate_until_compaction() {
    let case = CompactionCase::start(vec![Reply::WithUsage("Measured response.")]).await;
    // The real directory carries no window: Terra's is the one NOEXP publishes, not an estimate.
    assert_eq!(case.model.context_window, Some(1_050_000));
    assert!(!case.model.is_estimated);
    let request = crate::tests::message_request(&case.conversation, "Short measured message");
    let (_, work) = case
        .runner
        .prepare_send_message(&request)
        .expect("prepare measured run");
    let sink = Arc::new(RecordingSink::default());
    let result = case
        .runner
        .execute_run(work, sink.clone())
        .await
        .expect("run");
    assert_eq!(
        result.usage.expect("actual usage").prompt_tokens,
        Some(4000)
    );
    let done = sink
        .events()
        .into_iter()
        .find_map(|ev| match ev {
            RunEvent::Done(done) => Some(done.budget),
            _ => None,
        })
        .expect("live budget");
    assert_eq!(
        (done.context_window, done.window_is_estimated),
        (1_050_000, false)
    );
    assert_eq!(
        done.total_context_tokens, 4020,
        "the reply's own usage is the whole context"
    );
    assert_eq!(case.requests.await.expect("gateway requests").len(), 1);

    let stored = case
        .store
        .get_token_budget(&case.conversation)
        .expect("stored budget");
    assert_eq!(stored.total_context_tokens, 4020);

    let next = case
        .store
        .add_message_branch(
            &case.conversation,
            Some(result.message_id.clone()),
            MessageRole::User,
            None,
            "A follow-up question that has not been sent yet".into(),
            None,
            vec![],
            None,
        )
        .expect("follow-up");
    let follow_up = kernel::message_token_count(&next);
    let pending = case
        .store
        .get_token_budget(&case.conversation)
        .expect("budget with a trailing message");
    assert_eq!(pending.total_context_tokens, 4020 + follow_up);

    let path = case
        .store
        .get_active_path(&case.conversation)
        .expect("active path");
    let segment = case
        .store
        .save_compaction_segment(&kernel::CompactionSegment {
            id: String::new(),
            conversation_id: case.conversation.clone(),
            level: CompactionLevel::Summary,
            start_message_id: path[0].id.clone(),
            end_message_id: path[1].id.clone(),
            message_count: 2,
            original_tokens: 40,
            compacted_tokens: 10,
            saved_tokens: 30,
            summary_text: "Asked a short question; got a measured answer.".into(),
            restored: false,
            created_at: String::new(),
        })
        .expect("compaction");
    case.store
        .set_compaction_segment_restored(&case.conversation, &segment.id, true)
        .expect("restore");
    let after = case
        .store
        .get_token_budget(&case.conversation)
        .expect("budget after compaction");
    assert_eq!(
        (after.reported_context_tokens, after.total_context_tokens),
        (None, after.raw_total()),
        "usage from before the compaction no longer counts; the whole path is estimated"
    );
    assert_eq!(pending.reported_context_tokens, Some(4020));
    let reply = case
        .store
        .get_message_node(&result.message_id)
        .expect("reply")
        .token_usage
        .expect("reply usage");
    assert_eq!(
        (reply.cached_tokens, reply.reasoning_tokens),
        (Some(3072), Some(7)),
        "cached and reasoning tokens reach the stored reply"
    );
}

/// CTX-ACCT-01: a reply continued after the output limit took two requests, each resending the
/// whole context. The context count is the last request's own usage (pi `calculateContextTokens`
/// reads one request), not the two requests' usage added together.
#[tokio::test]
async fn a_continued_reply_counts_the_context_of_its_last_request_only() {
    let case = CompactionCase::start(vec![
        Reply::OutputLimited("First half"),
        Reply::ContinuationWithUsage(" and the second half."),
    ])
    .await;
    let request = crate::tests::message_request(&case.conversation, "Write a long answer");
    let (_, work) = case
        .runner
        .prepare_send_message(&request)
        .expect("prepare continued run");
    let sink = Arc::new(RecordingSink::default());
    let result = case
        .runner
        .execute_run(work, sink.clone())
        .await
        .expect("run");
    assert_eq!(
        result.usage.expect("run usage").prompt_tokens,
        Some(8035),
        "the run's usage still adds up both requests"
    );
    let done = sink
        .events()
        .into_iter()
        .find_map(|ev| match ev {
            RunEvent::Done(done) => Some(done.budget),
            _ => None,
        })
        .expect("live budget");
    assert_eq!(
        (done.reported_context_tokens, done.total_context_tokens),
        (Some(4050), 4050),
        "the context is what the continuation request measured"
    );
    let meter = sink
        .events()
        .into_iter()
        .rev()
        .find_map(|ev| match ev {
            RunEvent::UsageUpdate(usage) => Some(usage),
            _ => None,
        })
        .expect("usage meter update");
    assert_eq!(
        (meter.context_tokens, meter.input_tokens),
        (Some(4050), Some(8035)),
        "the usage meter shows the same context as the budget; its input is the run's sum"
    );
    assert_eq!(case.requests.await.expect("gateway requests").len(), 2);
    let stored = case
        .store
        .get_token_budget(&case.conversation)
        .expect("stored budget");
    assert_eq!(
        (stored.reported_context_tokens, stored.total_context_tokens),
        (Some(4050), 4050)
    );
}

/// GOV-045: the stored budget cannot see the compiled system prompt, so it reports the
/// system layer as unmeasured (0); the run's live budget carries the tokens of the Layer 1
/// protocol that was actually sent to the gateway.
#[tokio::test]
async fn gov045_system_prompt_tokens_come_from_the_compiled_prompt_only() {
    let case = CompactionCase::start(vec![Reply::Text("Measured.")]).await;
    let stored_before = case
        .store
        .get_token_budget(&case.conversation)
        .expect("stored budget before send");
    assert_eq!(
        stored_before.system_protocol_tokens, 0,
        "store must not guess the system prompt"
    );

    let request = crate::tests::message_request(&case.conversation, "Measure the system prompt");
    let (_, work) = case.runner.prepare_send_message(&request).expect("prepare");
    let sink = Arc::new(RecordingSink::default());
    case.runner
        .execute_run(work, sink.clone())
        .await
        .expect("run");
    let sent = case.requests.await.expect("gateway requests");
    let instructions = sent[0].body["instructions"]
        .as_str()
        .expect("sent system prompt");
    let runtime_line = instructions
        .lines()
        .find_map(|line| {
            line.strip_prefix("<runtime_info>")
                .and_then(|rest| rest.strip_suffix("</runtime_info>"))
        })
        .expect("runtime line in the sent prompt");
    let mode = case
        .store
        .get_conversation(&case.conversation)
        .expect("conversation")
        .permission_mode;
    let layer1 = crate::prompt::render_layer1_protocol(request.enable_thinking, mode, runtime_line);
    assert!(
        instructions.starts_with(&layer1),
        "Layer 1 rebuilt from the sent runtime line is what was sent"
    );

    let done = sink
        .events()
        .into_iter()
        .find_map(|ev| {
            if let RunEvent::Done(done) = ev {
                Some(done.budget)
            } else {
                None
            }
        })
        .expect("live budget");
    assert_eq!(
        done.system_protocol_tokens,
        kernel::estimate_tokens(&layer1)
    );
    let raw = done.system_protocol_tokens
        + done.global_rules_tokens
        + done.skill_tokens
        + done.summary_tokens
        + done.history_tokens
        + u32::try_from(done.rag_tokens).expect("rag fits");
    assert_eq!(
        (done.reported_context_tokens, done.total_context_tokens),
        (None, raw),
        "a reply without gateway usage leaves the total as the plain estimate"
    );

    let stored_after = case
        .store
        .get_token_budget(&case.conversation)
        .expect("stored budget after send");
    assert_eq!(
        stored_after.system_protocol_tokens, 0,
        "store still reports the system layer as unmeasured"
    );
    assert_eq!(stored_after.history_tokens, done.history_tokens);
}

#[tokio::test]
async fn single_message_exceeding_window_returns_explicit_invalid_input() {
    let CompactionCase {
        _directory: _dir,
        runner,
        conversation: conv_id,
        requests,
        model,
        ..
    } = CompactionCase::start(vec![]).await;
    let huge = "a".repeat(share(&model, 1_100) * 4);
    let (_started, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_id,
            parent_id: None,
            content: huge,
            attachments: vec![],
            model: None,
            skill_id: None,
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None,
            direct_delegations: Vec::new(),
            preload_skills: Vec::new(),
        })
        .expect("prepare");

    let err = runner
        .execute_run(prepared, Arc::new(RecordingSink::default()))
        .await
        .expect_err("single oversized message must fail explicitly");
    assert!(
        matches!(err, AppError::InvalidInput(ref message) if message.contains("Single message")),
        "expected an explicit oversized-message error, got {err:?}"
    );
    assert!(requests.await.expect("directory request").is_empty());
}

#[tokio::test]
async fn c03_compaction_failure_warns_when_fits_and_errors_when_overflows() {
    // Case A: ~87% of the window -> past the 85% default threshold (CTX-TRIG-01), so the
    // context is compacted before the request; the compaction fails but the context still fits
    // (<100%), so the run warns, sends uncompacted, creates ZERO fallback truncation segments and
    // does not try again after the run.
    let CompactionCase {
        _directory: _dir_a,
        store: store_a,
        runner: runner_a,
        conversation: conv_a,
        requests: requests_a,
        model: model_a,
    } = CompactionCase::start(vec![
        Reply::Unavailable,
        Reply::Text("Continued without truncation."),
    ])
    .await;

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
            share(&model_a, 218),
            &format!("t{i}"),
        ));
    }
    let sink_a = Arc::new(RecordingSink::default());
    let (_s, prep_a) = runner_a
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_a.clone(),
            parent_id: parent,
            content: "Latest user question".to_string(),
            attachments: vec![],
            model: None,
            skill_id: None,
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None,
            direct_delegations: Vec::new(),
            preload_skills: Vec::new(),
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

    // Case B: ~115% of the window -> compaction fails AND prompt overflows (>=100%) -> explicit error!
    let a = requests_a
        .await
        .expect("failed compaction and foreground requests");
    assert_eq!(a.len(), 2);
    assert!(a[0].body["instructions"]
        .as_str()
        .expect("compactor instructions")
        .contains("context summarization assistant"));
    let CompactionCase {
        _directory: _dir_b,
        store: store_b,
        runner: runner_b,
        conversation: conv_b,
        model,
        requests,
        ..
    } = CompactionCase::start(vec![Reply::Unavailable]).await;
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
            share(&model, 230),
            &format!("ov{i}"),
        ));
    }
    let cfg_b = store_b.get_config().expect("cfg");
    let view_b = store_b.get_tree_view(&conv_b).expect("view");
    let (_tx, mut cancel_rx) = watch::channel(false);
    let err_b = compact_context(
        store_b.as_ref(),
        runner_b.model_client.as_ref(),
        &cfg_b,
        &crate::tools::registry::SUMMARY_FILE_TOOLS,
        "",
        &conv_b,
        &view_b.active_path,
        0,
        model.context_window.expect("published window"),
        false,
        0,
        &crate::context::UnsentRunItems::default(),
        &mut cancel_rx,
    )
    .await
    .expect_err("C-03: overflowing prompt with failed compaction must return explicit error");
    assert!(matches!(err_b, AppError::Gateway(_)));
    assert!(err_b.to_string().contains("exceeds context window"));
    assert_eq!(requests.await.expect("failed compaction request").len(), 1);
}

#[tokio::test]
async fn t07_model_backed_compaction_and_lossless_segment_restore() {
    let CompactionCase { _directory: _dir, store, runner, conversation: conv_id, model, requests } =
        CompactionCase::start(vec![
            Reply::Text("## Goal\n- Migrate SQLite schema.\n## Confirmed Facts\n- v005 landed.\n## Key State / Refs\n- ref_123"),
            // CTX-SUM-01: the newest 20,000 tokens end inside the msg4/msg5 turn, so msg4 is
            // summarised as that turn's start in a second request (pi split turn).
            Reply::Text("## Original Request\n- msg4."),
            Reply::Text("Proceeding with compacted context.")]).await;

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
            share(&model, 148),
            &format!("msg{i}"),
        ));
    }

    let (_started, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_id.clone(),
            parent_id: parent,
            content: "Continue task".to_string(),
            attachments: vec![],
            model: None,
            skill_id: None,
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None,
            direct_delegations: Vec::new(),
            preload_skills: Vec::new(),
        })
        .expect("prepare");

    let outcome = runner
        .execute_run(prepared, Arc::new(RecordingSink::default()))
        .await
        .expect("run compacting past the threshold before its request");
    assert_eq!(outcome.content, "Proceeding with compacted context.");
    wait_for_post_turn_compaction(&runner.compacting_conversations, &conv_id).await;

    let segments = store.list_compaction_segments(&conv_id).expect("segments");
    assert_eq!(segments.len(), 1);
    // CTX-DEAD-01: every model summary is one level, however large the summarised span.
    assert_eq!(segments[0].level, CompactionLevel::Summary);
    assert!(
        segments[0].saved_tokens as usize > share(&model, 390),
        "saved {}",
        segments[0].saved_tokens
    );
    assert!(!segments[0].restored);

    // Original messages were NEVER muted or deleted.
    let view = store.get_tree_view(&conv_id).expect("tree view");
    assert!(view.active_path.iter().all(|n| !n.muted_from_context));
    let observed_window = model.context_window.expect("published window");
    assert!(view.budget.total_context_tokens * 2 < observed_window);
    assert_eq!(view.budget.active_compactions_count, 1);
    assert_eq!(view.budget.compacted_saved_tokens, segments[0].saved_tokens);

    // Restoring the compacted segment immediately brings back original messages!
    store
        .set_compaction_segment_restored(&conv_id, &segments[0].id, true)
        .expect("restore segment");
    let restored_view = store.get_tree_view(&conv_id).expect("restored view");
    assert_eq!(restored_view.budget.active_compactions_count, 0);
    assert_eq!(restored_view.budget.compacted_saved_tokens, 0);
    assert!(
        u64::from(restored_view.budget.total_context_tokens) * 100
            > u64::from(observed_window) * 80
    );

    let cfg = store.get_config().expect("cfg");
    let restored_segments = store.list_compaction_segments(&conv_id).expect("segs");
    let compiled = compile_prompt_with_segments(&PromptCompileInput {
        config: &cfg,
        preset: None,
        active_path: &restored_view.active_path,
        segments: &restored_segments,
        rag_docs: &[],
        stored_outputs_count: 0,
        context_window: observed_window,
        reported: &[],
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
    assert_eq!(
        requests
            .await
            .expect("compaction and foreground requests")
            .len(),
        3
    );
}

#[tokio::test]
async fn compaction_before_the_request_emits_the_compacting_status_past_the_window() {
    // 5 turns of 22.6% = 113% of the published window, past the threshold (CTX-TRIG-01: any
    // crossing, not only an overflow): compacts BEFORE the main chat turn and emits
    // CompilingPrompt with detail "正在整理上下文".
    let CompactionCase {
        _directory: _dir,
        store,
        runner,
        conversation: conv_id,
        requests,
        model,
    } = CompactionCase::start(vec![
        Reply::Text("## Goal\n- Compacted overflow turns."),
        Reply::WithUsage("Main reply after sync overflow compaction."),
    ])
    .await;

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
            share(&model, 226),
            &format!("ovsync{i}"),
        ));
    }

    let sink = Arc::new(RecordingSink::default());
    let (_started, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_id.clone(),
            parent_id: parent,
            content: "Trigger overflow sync compaction".to_string(),
            attachments: vec![],
            model: None,
            skill_id: None,
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None,
            direct_delegations: Vec::new(),
            preload_skills: Vec::new(),
        })
        .expect("prepare");

    let outcome = runner
        .execute_run(prepared, sink.clone())
        .await
        .expect("overflow sync compaction + main turn must succeed");
    assert_eq!(
        outcome.content,
        "Main reply after sync overflow compaction."
    );
    assert!(
        sink.events().iter().any(|ev| matches!(
            ev,
            RunEvent::Phase(p) if p.detail.as_deref() == Some(COMPACTING_STATUS_DETAIL)
        )),
        "compaction before the request must emit '正在整理上下文' phase detail"
    );
    let segments = store.list_compaction_segments(&conv_id).expect("segments");
    assert_eq!(segments.len(), 1);
    // CTX-ACCT-01: the run's own compaction precedes the compiled prompt, so the reply's usage
    // measured the compacted context and anchors the count.
    assert_eq!(
        store
            .get_token_budget(&conv_id)
            .expect("stored budget")
            .reported_context_tokens,
        Some(4020)
    );
    let calls = requests.await.expect("compaction then foreground request");
    assert_eq!(calls.len(), 2);
    assert!(calls[0].body["instructions"]
        .as_str()
        .expect("compactor instructions")
        .contains("context summarization assistant"));
}

/// Stage 4 acceptance benchmark: Terra's published 1,050,000-token window loaded with
/// ~90% of it in history against a local gateway speaking the real protocol.
/// Verifies:
/// 1. O(N) incremental turn budget computation using persisted `MessageNode.token_count`.
/// 2. One model summary before the request, past the 85% threshold, keeps only the newest
///    20,000 tokens verbatim and drops utilization below 50%.
/// 3. The subsequent main chat request sends the compacted summary instead of the ~900k raw turns.
#[tokio::test]
async fn benchmark_1m_window_900k_tokens_single_compaction_drops_below_50_pct() {
    let CompactionCase { _directory: _dir, store, runner, conversation: conv_id, model, requests } =
        CompactionCase::start(vec![
            Reply::Text("## Goal\n- Complete the 1M-token architecture audit.\n## Confirmed Facts\n- Verified earlier turns.\n## Key State / Refs\n- audit_ref_001"),
            // CTX-SUM-01: the cut keeps the turn_17 reply, so turn_16 is summarised as its turn's
            // start in a second request (pi split turn).
            Reply::Text("## Original Request\n- turn_16."),
            Reply::Text("Turn 1 completed after compacting at 90% utilization."),
            Reply::Text("1M-token benchmark turn completed cleanly after single compaction."),
        ]).await;
    let observed_window = model.context_window.expect("Terra's published window");
    // Populate 18 turns of 5% = ~90% of the published window.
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
            share(&model, 50),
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
        f64::from(pre_view.budget.total_context_tokens) * 100.0 / f64::from(observed_window) > 85.0,
        "expected >85% utilization before compaction, got {}",
        f64::from(pre_view.budget.total_context_tokens) * 100.0 / f64::from(observed_window)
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
            model: None,
            skill_id: None,
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None,
            direct_delegations: Vec::new(),
            preload_skills: Vec::new(),
        })
        .expect("prepare");

    let outcome_1 = runner
        .execute_run(prepared, Arc::new(RecordingSink::default()))
        .await
        .expect("1M-token turn 1 at 90% compacts past the 85% threshold, then sends");
    assert_eq!(
        outcome_1.content,
        "Turn 1 completed after compacting at 90% utilization."
    );
    wait_for_post_turn_compaction(&runner.compacting_conversations, &conv_id).await;

    let post_view = store.get_tree_view(&conv_id).expect("post view");
    assert_eq!(post_view.budget.active_compactions_count, 1);
    assert!(
        post_view.budget.total_context_tokens * 2 < observed_window,
        "single compaction must leave under half the observed window"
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
            model: None,
            skill_id: None,
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None,
            direct_delegations: Vec::new(),
            preload_skills: Vec::new(),
        })
        .expect("prepare 2");
    let outcome_2 = runner
        .execute_run(prepared2, Arc::new(RecordingSink::default()))
        .await
        .expect("follow-up turn should use compacted context");

    assert_eq!(
        outcome_2.content,
        "1M-token benchmark turn completed cleanly after single compaction."
    );

    let reqs: Vec<String> = requests
        .await
        .expect("real gateway requests")
        .into_iter()
        .map(|item| item.body.to_string())
        .collect();
    assert_eq!(
        reqs.len(),
        4,
        "expected compaction (history + split turn) + Turn 1 compacted main + Turn 2 compacted main"
    );
    assert!(reqs[0].contains("You are a context summarization assistant."));
    assert!(reqs[0].contains("<conversation>"));
    assert!(reqs[1].contains("## Original Request") && reqs[1].contains("[turn_16]"));
    assert!(reqs[2].contains("COMPACTED CONTEXT SUMMARY"));
    assert!(!reqs[2].contains("[turn_00]"));
    assert!(reqs[3].contains("COMPACTED CONTEXT SUMMARY"));
    assert!(
        !reqs[3].contains("[turn_00]"),
        "compacted older turn [turn_00] must be replaced by summary"
    );
    assert!(
        reqs[3].contains("[turn_17]"),
        "recent uncompacted turn [turn_17] must remain verbatim"
    );
    assert!(
        reqs[3].len() < share(&model, 500) * 4 + 100_000,
        "post-compaction main turn payload (<50% of the window, ~4 bytes per token) was {} bytes",
        reqs[3].len()
    );
}
