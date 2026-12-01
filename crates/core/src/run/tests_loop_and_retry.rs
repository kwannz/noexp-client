use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use tempfile::tempdir;
use tokio::sync::watch;

use drivers::{MockBrowserDriver, MockSshExecutor};
use kernel::{
    AppError, AppResult, EventSink, GatewayReportedUsage, GlobalConfig, RunEvent, RunPhase,
    ModelClient, ModelSpec, ModelStreamRequest, SendMessageRequest, Store,
    StreamAttemptError, StreamAttemptOutput, ToolCallRequest,
};
use store::SqliteStore;

use crate::guard::AskGate;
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
        self.events.lock().expect("events lock").clone()
    }
}

impl EventSink for RecordingSink {
    fn emit(&self, event: RunEvent) {
        self.events.lock().expect("events lock").push(event);
    }
}

enum ScriptStep {
    Return(Result<StreamAttemptOutput, StreamAttemptError>),
    StreamThenFail {
        delta: String,
        error: StreamAttemptError,
    },
    Panic(String),
    AssertToolLessAndReturn(StreamAttemptOutput),
}

struct ScriptedModelClient {
    steps: Mutex<VecDeque<ScriptStep>>,
    call_count: AtomicUsize,
    saw_tool_less_wrap_up: AtomicBool,
}

impl ScriptedModelClient {
    fn new(steps: Vec<ScriptStep>) -> Self {
        Self {
            steps: Mutex::new(steps.into()),
            call_count: AtomicUsize::new(0),
            saw_tool_less_wrap_up: AtomicBool::new(false),
        }
    }
}

#[async_trait]
impl ModelClient for ScriptedModelClient {
    async fn stream_turn(
        &self,
        req: ModelStreamRequest<'_>,
        _cancel_rx: &mut watch::Receiver<bool>,
        on_parsed: &(dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync),
    ) -> Result<StreamAttemptOutput, StreamAttemptError> {
        self.call_count.fetch_add(1, Ordering::SeqCst);
        let step = self
            .steps
            .lock()
            .expect("steps lock")
            .pop_front()
            .expect("unexpected extra model call");
        match step {
            ScriptStep::Return(Ok(out)) => {
                if !out.reasoning.is_empty() || !out.content.is_empty() {
                    on_parsed(&out.reasoning, &out.content);
                }
                Ok(out)
            }
            ScriptStep::Return(Err(err)) => Err(err),
            ScriptStep::StreamThenFail { delta, error } => {
                on_parsed("", &delta);
                Err(error)
            }
            ScriptStep::Panic(msg) => panic!("{msg}"),
            ScriptStep::AssertToolLessAndReturn(out) => {
                assert!(
                    req.openai_tools.is_empty() && req.claude_tools.is_empty(),
                    "R-02 wrap-up call MUST have no tools enabled"
                );
                self.saw_tool_less_wrap_up.store(true, Ordering::SeqCst);
                if !out.content.is_empty() {
                    on_parsed("", &out.content);
                }
                Ok(out)
            }
        }
    }

    async fn sync_gateway_models(&self, _config: &GlobalConfig) -> AppResult<Vec<ModelSpec>> {
        Ok(vec![self.synthesize_model_spec("gpt-4.1")])
    }

    fn find_model(&self, model_id: &str) -> Option<ModelSpec> {
        net::find_model(model_id)
    }

    fn synthesize_model_spec(&self, model_id: &str) -> ModelSpec {
        net::synthesize_model_spec(model_id, None, None, None)
    }
}

fn setup_runner(
    client: Arc<dyn ModelClient>,
) -> (
    tempfile::TempDir,
    Arc<SqliteStore>,
    Arc<AskGate>,
    RunEngine,
    String,
) {
    let dir = tempdir().expect("tempdir");
    let store = Arc::new(SqliteStore::open(dir.path().join("stage4.db")).expect("open db"));
    let cfg = GlobalConfig {
        gateway_base_url: "http://127.0.0.1:1/v1".to_string(),
        api_key: "sk-stage4-test".to_string(),
        default_model: "gpt-4.1".to_string(),
        ..Default::default()
    };
    store.save_config(&cfg).expect("save config");
    let conv = store
        .create_conversation(Some("Stage4 Test".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("create conv");

    let approvals = Arc::new(AskGate::default());
    let browser = Arc::new(MockBrowserDriver::default());
    let ssh_store: Arc<dyn Store> = store.clone();
    let ssh = Arc::new(SshManager::new(
        ssh_store.clone(),
        Arc::new(MockSshExecutor::default()),
    ));
    let runner = RunEngine::new(client, ssh_store, browser, approvals.clone(), ssh)
        .with_retry_base_backoff(Duration::from_millis(10));
    (dir, store, approvals, runner, conv.id)
}

#[tokio::test]
async fn h1_panic_during_run_recovers_as_bug_with_terminal_events_and_trace() {
    let client = Arc::new(ScriptedModelClient::new(vec![ScriptStep::Panic(
        "simulated parser panic".to_string(),
    )]));
    let (_dir, store, _approvals, runner, conv_id) = setup_runner(client);
    let sink = Arc::new(RecordingSink::new());

    let (started, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_id,
            parent_id: None,
            content: "Trigger panic".to_string(),
            attachments: vec![],
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare");

    let err = runner
        .execute_run(prepared, sink.clone())
        .await
        .expect_err("panic must convert to AppError::Bug");

    assert!(
        matches!(err, AppError::Bug { ref code, .. } if code == "RUN-900"),
        "expected RUN-900 Bug error, got {err:?}"
    );

    let events = sink.events();
    let terminal_phases: Vec<RunPhase> = events
        .iter()
        .filter_map(|e| match e {
            RunEvent::Phase(p)
                if matches!(
                    p.phase,
                    RunPhase::Completed | RunPhase::Cancelled | RunPhase::Failed
                ) =>
            {
                Some(p.phase)
            }
            _ => None,
        })
        .collect();
    assert_eq!(terminal_phases, vec![RunPhase::Failed]);
    assert!(events
        .iter()
        .any(|e| matches!(e, RunEvent::Error(err) if err.terminal)));

    let traces = store
        .list_run_trace(Some(&started.run_id), None, 200)
        .expect("list run trace");
    assert!(
        traces
            .iter()
            .any(|t| t.event == "run_panic_recovered" && t.error_code.as_deref() == Some("RUN-900")),
        "expected run_panic_recovered trace entry, got {traces:?}"
    );
}

#[tokio::test]
async fn h2_partial_output_preserved_on_approval_rejection_and_mid_run_panic() {
    // Part A: Turn 1 emits partial text + browser payment action -> approval rejected -> text preserved!
    let client = Arc::new(ScriptedModelClient::new(vec![ScriptStep::Return(Ok(
        StreamAttemptOutput {
            content: "Verified cart summary before checkout.".to_string(),
            reasoning: "Need user confirmation for payment.".to_string(),
            tool_calls: vec![ToolCallRequest {
                id: "call_pay".to_string(),
                name: "ego_browser_run".to_string(),
                arguments: r##"{"actions":[{"type":"click","selector":"#pay-now-btn"}]}"##
                    .to_string(),
            }],
            reported_usage: GatewayReportedUsage::default(),
            cancelled: false,
            warnings: Vec::new(),
        },
    ))]));
    let (_dir, store, approvals, runner, conv_id) = setup_runner(client);
    let sink = Arc::new(RecordingSink::new());

    let (started, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_id.clone(),
            parent_id: None,
            content: "Checkout".to_string(),
            attachments: vec![],
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            enable_thinking: false,
            enable_browser: true,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare");

    let approvals_clone = approvals.clone();
    let reject_task = tokio::spawn(async move {
        for _ in 0..40 {
            let pending = approvals_clone.list_pending();
            if let Some(req) = pending.first() {
                approvals_clone
                    .resolve_approval(&req.request_id, false, None)
                    .expect("reject approval");
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("never saw pending approval request");
    });

    let err = runner
        .execute_run(prepared, sink)
        .await
        .expect_err("rejection must fail");
    reject_task.await.expect("reject join");
    assert!(matches!(err, AppError::ApprovalRejected(_)));

    let saved = store
        .get_message_node(&started.assistant_message_id)
        .expect("saved node");
    assert_eq!(saved.content, "Verified cart summary before checkout.");
    assert_eq!(
        saved.reasoning.as_deref(),
        Some("Need user confirmation for payment.")
    );

    // Part B: Turn 1 emits partial text + safe tool call, Turn 2 panics -> Turn 1 text preserved!
    let client_panic = Arc::new(ScriptedModelClient::new(vec![
        ScriptStep::Return(Ok(StreamAttemptOutput {
            content: "Turn 1 verified output.".to_string(),
            reasoning: String::new(),
            tool_calls: vec![ToolCallRequest {
                id: "call_snap".to_string(),
                name: "ego_browser_run".to_string(),
                arguments: r#"{"actions":[{"type":"snapshot"}]}"#.to_string(),
            }],
            reported_usage: GatewayReportedUsage::default(),
            cancelled: false,
            warnings: Vec::new(),
        })),
        ScriptStep::Panic("boom on turn 2".to_string()),
    ]));
    let (_dir2, store2, _approvals2, runner2, conv_id2) = setup_runner(client_panic);
    let (started2, prepared2) = runner2
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_id2,
            parent_id: None,
            content: "Snapshot then panic".to_string(),
            attachments: vec![],
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            enable_thinking: false,
            enable_browser: true,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare2");

    let err2 = runner2
        .execute_run(prepared2, Arc::new(RecordingSink::new()))
        .await
        .expect_err("panic must return Bug");
    assert!(matches!(err2, AppError::Bug { .. }));
    let saved2 = store2
        .get_message_node(&started2.assistant_message_id)
        .expect("saved2");
    assert_eq!(saved2.content, "Turn 1 verified output.");
}

#[tokio::test]
async fn h3_cancel_interrupts_retry_backoff_promptly() {
    let client = Arc::new(ScriptedModelClient::new(vec![ScriptStep::Return(Err(
        StreamAttemptError {
            error: AppError::Gateway(
                "Gateway returned HTTP 429 (retry-after: 5s): rate limited".to_string(),
            ),
            retryable: true,
            partial_content: "partial before 429".to_string(),
            partial_reasoning: String::new(),
        },
    ))]));
    let (_dir, _store, _approvals, runner, conv_id) = setup_runner(client);
    let sink = Arc::new(RecordingSink::new());

    let (started, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_id,
            parent_id: None,
            content: "Wait on backoff".to_string(),
            attachments: vec![],
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare");

    let runner_cancel = runner.clone();
    let run_id = started.run_id.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(runner_cancel.cancel_run(&run_id));
    });

    let t0 = Instant::now();
    let outcome = runner
        .execute_run(prepared, sink.clone())
        .await
        .expect("cancel returns Ok(cancelled)");
    let elapsed = t0.elapsed();

    assert!(outcome.cancelled);
    assert!(
        elapsed < Duration::from_millis(600),
        "cancel should interrupt 5s Retry-After sleep promptly, took {elapsed:?}"
    );
    assert!(sink.events().iter().any(|e| matches!(
        e,
        RunEvent::Phase(p) if p.phase == RunPhase::Cancelled
    )));
}

#[tokio::test]
async fn h4_r04_retry_emits_attempt_reset_and_preserves_prior_turn_output() {
    let client = Arc::new(ScriptedModelClient::new(vec![
        // Turn 1: emits text + safe tool call
        ScriptStep::Return(Ok(StreamAttemptOutput {
            content: "Turn 1 done. ".to_string(),
            reasoning: String::new(),
            tool_calls: vec![ToolCallRequest {
                id: "call_1".to_string(),
                name: "ego_browser_run".to_string(),
                arguments: r#"{"actions":[{"type":"snapshot"}]}"#.to_string(),
            }],
            reported_usage: GatewayReportedUsage::default(),
            cancelled: false,
            warnings: Vec::new(),
        })),
        // Turn 2, attempt 0: streams partial text then fails transiently
        ScriptStep::StreamThenFail {
            delta: "stale-attempt-0-text".to_string(),
            error: StreamAttemptError {
                error: AppError::Gateway("Gateway returned HTTP 503: temporary".to_string()),
                retryable: true,
                partial_content: "stale-attempt-0-text".to_string(),
                partial_reasoning: String::new(),
            },
        },
        // Turn 2, attempt 1: succeeds cleanly
        ScriptStep::Return(Ok(StreamAttemptOutput {
            content: "Turn 2 final answer.".to_string(),
            reasoning: String::new(),
            tool_calls: vec![],
            reported_usage: GatewayReportedUsage::default(),
            cancelled: false,
            warnings: Vec::new(),
        })),
    ]));
    let (_dir, store, _approvals, runner, conv_id) = setup_runner(client);
    let sink = Arc::new(RecordingSink::new());

    let (started, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_id,
            parent_id: None,
            content: "Multi-turn retry".to_string(),
            attachments: vec![],
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            enable_thinking: false,
            enable_browser: true,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare");

    let outcome = runner
        .execute_run(prepared, sink.clone())
        .await
        .expect("run should recover on retry");
    assert_eq!(outcome.content, "Turn 1 done. Turn 2 final answer.");

    let events = sink.events();
    let resets: Vec<(u32, u32)> = events
        .iter()
        .filter_map(|e| match e {
            RunEvent::AttemptReset(p) => Some((p.turn, p.attempt)),
            _ => None,
        })
        .collect();
    assert_eq!(
        resets,
        vec![(2, 1)],
        "H4/R-04: retry on turn 2 must emit AttemptReset(turn=2, attempt=1)"
    );

    let persisted = store
        .get_message_node(&started.assistant_message_id)
        .expect("persisted node");
    assert_eq!(persisted.content, "Turn 1 done. Turn 2 final answer.");
    assert!(!persisted.content.contains("stale-attempt-0-text"));

    // H5: verify run_trace has monotonic seq covering compiling -> streaming -> tool -> self_healing -> completed
    let traces = store
        .list_run_trace(Some(&started.run_id), None, 200)
        .expect("list run trace");
    for pair in traces.windows(2) {
        assert!(pair[0].seq < pair[1].seq, "run_trace seq must be strictly increasing");
    }
    let phases: Vec<&str> = traces.iter().map(|t| t.phase.as_str()).collect();
    assert!(phases.contains(&"compiling_prompt"));
    assert!(phases.contains(&"streaming"));
    assert!(phases.contains(&"executing_tool"));
    assert!(phases.contains(&"self_healing"));
    assert_eq!(phases.last().copied(), Some("completed"));
}

#[tokio::test]
async fn r02_loop_limit_triggers_tool_less_wrap_up_and_preserves_prior_output() {
    let repeated_call = ToolCallRequest {
        id: "call_dup".to_string(),
        name: "ego_browser_run".to_string(),
        arguments: r#"{"steps":[{"action":"snapshot"}]}"#.to_string(),
    };
    let client = Arc::new(ScriptedModelClient::new(vec![
        // Repeat 1 (allowed)
        ScriptStep::Return(Ok(StreamAttemptOutput {
            content: "Initial check complete.".to_string(),
            reasoning: String::new(),
            tool_calls: vec![repeated_call.clone()],
            reported_usage: GatewayReportedUsage::default(),
            cancelled: false,
            warnings: Vec::new(),
        })),
        // Repeat 2 (allowed; max_repeat_signature == 2)
        ScriptStep::Return(Ok(StreamAttemptOutput {
            content: String::new(),
            reasoning: String::new(),
            tool_calls: vec![repeated_call.clone()],
            reported_usage: GatewayReportedUsage::default(),
            cancelled: false,
            warnings: Vec::new(),
        })),
        // Repeat 3 (triggers LoopBroken -> tool-less wrap-up!)
        ScriptStep::Return(Ok(StreamAttemptOutput {
            content: String::new(),
            reasoning: String::new(),
            tool_calls: vec![repeated_call],
            reported_usage: GatewayReportedUsage::default(),
            cancelled: false,
            warnings: Vec::new(),
        })),
        // Wrap-up turn (MUST have zero tools)
        ScriptStep::AssertToolLessAndReturn(StreamAttemptOutput {
            content: "Limit reached: summarized findings so far.".to_string(),
            reasoning: String::new(),
            tool_calls: vec![],
            reported_usage: GatewayReportedUsage::default(),
            cancelled: false,
            warnings: Vec::new(),
        }),
    ]));
    let client_ref = client.clone();
    let (_dir, store, _approvals, runner, conv_id) = setup_runner(client);
    let sink = Arc::new(RecordingSink::new());

    let (started, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv_id,
            parent_id: None,
            content: "Keep checking".to_string(),
            attachments: vec![],
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            enable_thinking: false,
            enable_browser: true,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare");

    let outcome = runner
        .execute_run(prepared, sink)
        .await
        .expect("loop limit wrap-up should complete cleanly");

    assert!(client_ref.saw_tool_less_wrap_up.load(Ordering::SeqCst));
    assert!(outcome.content.contains("Initial check complete."));
    assert!(outcome
        .content
        .contains("Limit reached: summarized findings so far."));

    let saved = store
        .get_message_node(&started.assistant_message_id)
        .expect("saved node");
    assert_eq!(saved.content, outcome.content);

    let traces = store
        .list_run_trace(Some(&started.run_id), None, 200)
        .expect("list run trace");
    assert!(
        traces.iter().any(|t| t.event == "loop_limit_wrap_up"),
        "expected loop_limit_wrap_up trace event"
    );
}
