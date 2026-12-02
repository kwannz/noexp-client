//! CTX-OVF-01: a request the gateway refuses as larger than the model's context window is
//! compacted once and retried once (pi `_checkCompaction` overflow case), against a local
//! gateway speaking the real Responses protocol over a real socket.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio::net::TcpListener;

use kernel::{
    CompactionModelOverride, CompactionReserve, CompactionSettings, EventSink, MessageRole,
    RunEvent, Store,
};
use store::SqliteStore;

use crate::run::context_gather::wait_for_post_turn_compaction;
use crate::run::RunEngine;
use crate::tests::{message_request, responses, setup_runner_with_gateway};

#[path = "../../../../tests/support/agent_desktop_peer.rs"]
mod desktop;

const WINDOW: u32 = 1_050_000;
const OVERFLOW_MESSAGE: &str =
    "Your input exceeds the context window of this model. Please adjust your input and try again.";

#[derive(Default)]
struct RecordingSink(Mutex<Vec<RunEvent>>);

impl EventSink for RecordingSink {
    fn emit(&self, event: RunEvent) {
        self.0.lock().expect("record event").push(event);
    }
}

impl RecordingSink {
    /// `(reason, outcome, will_retry, saved_tokens > 0)` of every `compaction:end`, in order,
    /// after checking each one follows its `compaction:start` for the same run (CTX-UX-01).
    fn compaction_lifecycle(
        &self,
    ) -> Vec<(
        kernel::CompactionReason,
        kernel::CompactionOutcome,
        bool,
        bool,
    )> {
        let events = self.0.lock().expect("events");
        let mut open = None;
        let mut ended = Vec::new();
        for event in events.iter() {
            match event {
                RunEvent::CompactionStart(start) => {
                    assert!(open.is_none(), "one compaction at a time");
                    assert!(start.run_id.is_some(), "a run's compaction names the run");
                    open = Some((start.reason, start.run_id.clone(), start.will_retry));
                }
                RunEvent::CompactionEnd(end) => {
                    let (reason, run_id, announced_retry) =
                        open.take().expect("end follows its start");
                    assert_eq!((end.reason, end.run_id.clone()), (reason, run_id));
                    if end.outcome == kernel::CompactionOutcome::Compacted {
                        assert_eq!(
                            announced_retry, end.will_retry,
                            "the start says whether the request is sent again"
                        );
                    }
                    ended.push((
                        end.reason,
                        end.outcome,
                        end.will_retry,
                        end.saved_tokens.is_some_and(|saved| saved > 0),
                    ));
                }
                _ => {}
            }
        }
        assert!(open.is_none(), "every start has its end");
        ended
    }

    /// `(error code, terminal)` of every error event, in order.
    fn errors(&self) -> Vec<(String, bool)> {
        self.error_events()
            .into_iter()
            .map(|(code, terminal)| (code.expect("every run error is coded"), terminal))
            .collect()
    }

    /// Like [`Self::errors`], for runs that also show uncoded notices.
    fn error_events(&self) -> Vec<(Option<String>, bool)> {
        self.0
            .lock()
            .expect("events")
            .iter()
            .filter_map(|event| match event {
                RunEvent::Error(error) => Some((error.error_code.clone(), error.terminal)),
                _ => None,
            })
            .collect()
    }
}

/// The Responses failure the gateway streams when the input is larger than the window.
fn overflow(id: &str) -> String {
    let event = json!({"type":"response.failed","response":{"id":id,"status":"failed",
        "error":{"code":"context_length_exceeded","message":OVERFLOW_MESSAGE}}});
    format!("data: {event}\n\n")
}

/// A reply that says `text` and then calls a tool the run does not have.
fn text_then_call(id: &str, text: &str, call_id: &str) -> String {
    let output = json!([
        {"type":"message","id":format!("msg_{id}"),"role":"assistant","status":"completed",
            "content":[{"type":"output_text","text":text,"annotations":[]}]},
        {"type":"function_call","status":"completed","id":format!("fc_{call_id}"),
            "call_id":call_id,"name":"no_such_tool","arguments":"{}"}
    ]);
    responses::completed(id, output)
}

/// Keeps the threshold out of reach so only the overflow compacts, and keeps 6,000 tokens.
fn settings(store: &SqliteStore, enabled: bool) {
    settings_with_threshold(store, enabled, 1_000_000);
}

/// Compacts past `threshold` tokens and keeps 6,000 tokens verbatim: the newest message, `[h3]`
/// and `[h2]`, so the cut lands on the `[h2]` user message and `[h0]`/`[h1]` are summarised in one
/// request (CTX-SUM-01: 2,000 would cut at the `[h3]` reply and add a split-turn request).
fn settings_with_threshold(store: &SqliteStore, enabled: bool, threshold: u32) {
    let mut config = store.get_config().expect("config");
    config.compaction = CompactionSettings {
        enabled,
        keep_recent_tokens: 6_000,
        model_overrides: vec![CompactionModelOverride {
            model_id: kernel::DEFAULT_MODEL_ID.into(),
            reserve: CompactionReserve::Tokens(WINDOW - threshold),
        }],
        ..CompactionSettings::default()
    };
    store
        .save_config(&config)
        .expect("save compaction settings");
}

/// Appends `count` alternating user/assistant messages of about `tokens` each, tagged `[h<i>]`.
fn history(store: &SqliteStore, conversation: &str, count: usize, tokens: usize) -> String {
    let mut parent = None;
    for index in 0..count {
        let role = if index % 2 == 0 {
            MessageRole::User
        } else {
            MessageRole::Assistant
        };
        let mut text = format!("[h{index}] ");
        while text.len() < tokens * 4 {
            text.push_str("abcd efgh ijkl mnop qrst uvwx yz01 2345 ");
        }
        text.truncate(tokens * 4);
        let node = store
            .add_message_branch(conversation, parent, role, None, text, None, vec![], None)
            .expect("history message");
        parent = Some(node.id);
    }
    parent.expect("at least one message")
}

async fn gateway(
    replies: Vec<String>,
) -> (
    tempfile::TempDir,
    Arc<SqliteStore>,
    RunEngine,
    Arc<Mutex<Vec<Value>>>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("local model gateway");
    let (directory, store, runner) =
        setup_runner_with_gateway(listener.local_addr().expect("address"), 0, 0.0);
    let (requests, peer) = responses::scripted_with(
        listener,
        responses::directory(&[kernel::DEFAULT_MODEL_ID]),
        replies,
    );
    (directory, store, runner, requests, peer)
}

fn conversation_with_history(store: &SqliteStore, title: &str) -> (String, String) {
    let conversation = store
        .create_conversation(Some(title.into()), None, None)
        .expect("conversation")
        .id;
    let parent = history(store, &conversation, 4, 5_000);
    (conversation, parent)
}

/// ADR-018 F: the gateway refuses the request after a tool batch as too large; the run
/// compacts once, says so, and the one retry carries the summary and this run's own items.
#[tokio::test]
async fn an_overflow_before_any_output_compacts_once_and_retries_once() {
    let (_dir, store, runner, requests, peer) = gateway(vec![
        responses::tool_call("call_a", "no_such_tool", "{}"),
        overflow("resp_overflow"),
        responses::completed(
            "resp_summary",
            responses::message("## Goal\n- Earlier work."),
        ),
        responses::completed("resp_done", responses::message("Done after recovery.")),
    ])
    .await;
    settings(&store, true);
    let (conversation, parent) = conversation_with_history(&store, "Overflow");
    let mut request = message_request(&conversation, "Look it up.");
    request.parent_id = Some(parent);
    let (_, prepared) = runner.prepare_send_message(&request).expect("prepare");
    let sink = Arc::new(RecordingSink::default());
    let outcome = runner
        .execute_run(prepared, sink.clone())
        .await
        .expect("the run recovers from the overflow");
    assert_eq!(outcome.content, "Done after recovery.");
    peer.await.expect("gateway served every request");

    let requests = requests.lock().expect("requests").clone();
    assert_eq!(requests.len(), 4, "tools, overflow, compaction, one retry");
    assert!(requests[1]["input"].to_string().contains("[h0]"));
    assert!(requests[2]["instructions"]
        .as_str()
        .expect("compactor instructions")
        .contains("context summarization assistant"));
    let retry = requests[3]["input"].to_string();
    assert!(retry.contains("COMPACTED CONTEXT SUMMARY"), "{retry}");
    assert!(!retry.contains("[h0]"), "older history is summarised");
    assert!(retry.contains("Look it up."));
    assert!(
        retry.contains("call_a") && retry.contains("Unknown tool 'no_such_tool'"),
        "this run's own items follow the summary"
    );
    assert_eq!(
        store
            .list_compaction_segments(&conversation)
            .expect("segments")
            .len(),
        1
    );
    assert_eq!(
        sink.errors(),
        vec![("CTX-019".to_string(), false)],
        "one notice for the overflow retry, no failure"
    );
    assert_eq!(
        sink.compaction_lifecycle(),
        vec![(
            kernel::CompactionReason::Overflow,
            kernel::CompactionOutcome::Compacted,
            true,
            true
        )],
        "the overflow compaction says the request is sent again"
    );
}

/// pi: a second overflow after the one compact-and-retry gives a clear error and writes no
/// context edit (`_checkCompaction` returns after `compaction_end`). The reply keeps the text of
/// the step that succeeded, and later requests still send it.
#[tokio::test]
async fn a_second_overflow_fails_clearly_and_keeps_the_successful_text_in_context() {
    let (_dir, store, runner, requests, peer) = gateway(vec![
        text_then_call("resp_tools", "Checking the files first.", "call_b"),
        overflow("resp_overflow_1"),
        responses::completed(
            "resp_summary",
            responses::message("## Goal\n- Earlier work."),
        ),
        overflow("resp_overflow_2"),
        responses::completed("resp_next", responses::message("Fresh answer.")),
    ])
    .await;
    settings(&store, true);
    let (conversation, parent) = conversation_with_history(&store, "Overflow twice");
    let mut request = message_request(&conversation, "Look it up.");
    request.parent_id = Some(parent);
    let (_, prepared) = runner.prepare_send_message(&request).expect("prepare");
    let failed_reply = prepared.assistant_message_id.clone();
    let sink = Arc::new(RecordingSink::default());
    let err = runner
        .execute_run(prepared, sink.clone())
        .await
        .expect_err("the second overflow ends the run");
    assert_eq!(err.code(), "CTX-020");
    assert!(
        err.to_string().contains("after one compact-and-retry"),
        "{err}"
    );
    assert_eq!(
        sink.errors(),
        vec![
            ("CTX-019".to_string(), false),
            ("CTX-020".to_string(), true)
        ]
    );
    assert_eq!(
        requests.lock().expect("requests").len(),
        4,
        "exactly one retry after the overflow"
    );

    let reply = store.get_message_node(&failed_reply).expect("failed reply");
    assert_eq!(reply.content, "Checking the files first.");
    assert!(
        !reply.muted_from_context,
        "text of a step that succeeded stays in the context"
    );

    let mut next = message_request(&conversation, "Try again.");
    next.parent_id = Some(failed_reply.clone());
    let (_, prepared) = runner.prepare_send_message(&next).expect("prepare next");
    runner
        .execute_run(prepared, Arc::new(RecordingSink::default()))
        .await
        .expect("next run");
    peer.await.expect("gateway served every request");
    let requests = requests.lock().expect("requests").clone();
    let next_input = requests[4]["input"].to_string();
    assert!(next_input.contains("Try again."));
    assert!(
        next_input.contains("Checking the files first."),
        "{next_input}"
    );
}

/// pi resets `_overflowRecoveryAttempted` after every reply that did not end in an error: a run
/// that recovered once and then went on with successful steps meets a fresh overflow with a
/// fresh compact-and-retry, not with "failed after one compact-and-retry attempt". Here the
/// first compaction already summarised all older history, so the second one has nothing left
/// to summarise and the run ends saying exactly that.
#[tokio::test]
async fn a_fresh_overflow_after_successful_steps_gets_its_own_recovery() {
    let (_dir, store, runner, requests, peer) = gateway(vec![
        responses::tool_call("call_a", "no_such_tool", r#"{"step":1}"#),
        overflow("resp_overflow_1"),
        responses::completed(
            "resp_summary_1",
            responses::message("## Goal\n- Earlier work."),
        ),
        responses::tool_call("call_b", "no_such_tool", r#"{"step":2}"#),
        responses::tool_call("call_c", "no_such_tool", r#"{"step":3}"#),
        overflow("resp_overflow_2"),
    ])
    .await;
    settings(&store, true);
    let (conversation, parent) = conversation_with_history(&store, "Overflow, steps, overflow");
    let mut request = message_request(&conversation, "Look it up.");
    request.parent_id = Some(parent);
    let (_, prepared) = runner.prepare_send_message(&request).expect("prepare");
    let sink = Arc::new(RecordingSink::default());
    let err = runner
        .execute_run(prepared, sink.clone())
        .await
        .expect_err("nothing is left to compact for the second overflow");
    peer.await.expect("gateway served every request");
    assert_eq!(err.code(), "CTX-020");
    let message = err.to_string();
    assert!(
        message.contains("Context overflow recovery failed: ")
            && message.contains("nothing was compacted")
            && !message.contains("after one compact-and-retry"),
        "{message}"
    );
    assert_eq!(
        sink.errors(),
        vec![
            ("CTX-019".to_string(), false),
            ("CTX-019".to_string(), false),
            ("CTX-020".to_string(), true)
        ],
        "each overflow is announced as a compact-and-retry"
    );
    assert_eq!(requests.lock().expect("requests").len(), 6);
}

/// pi `_checkCompaction` gates the overflow case only on `enabled` and on the one recovery
/// attempt: an earlier compaction of this reply that failed does not stop the overflow's own
/// compaction (the context may have changed since). Here the compaction before the request
/// fails at the gateway, the request overflows, and the overflow's compaction succeeds.
#[tokio::test]
async fn an_overflow_after_a_failed_compaction_still_compacts_once_and_retries_once() {
    let failed_summary = json!({"type":"response.failed","response":{"id":"resp_summary_1",
        "status":"failed","error":{"code":"invalid_request_error","message":"summary refused"}}});
    let (_dir, store, runner, requests, peer) = gateway(vec![
        format!("data: {failed_summary}\n\n"),
        overflow("resp_overflow"),
        responses::completed(
            "resp_summary_2",
            responses::message("## Goal\n- Earlier work."),
        ),
        responses::completed("resp_done", responses::message("Done after recovery.")),
    ])
    .await;
    settings_with_threshold(&store, true, 15_000);
    let (conversation, parent) = conversation_with_history(&store, "Overflow after failure");
    let mut request = message_request(&conversation, "Look it up.");
    request.parent_id = Some(parent);
    let (_, prepared) = runner.prepare_send_message(&request).expect("prepare");
    let sink = Arc::new(RecordingSink::default());
    let outcome = runner
        .execute_run(prepared, sink.clone())
        .await
        .expect("the overflow's own compaction recovers the run");
    assert_eq!(outcome.content, "Done after recovery.");
    peer.await.expect("gateway served every request");
    let requests = requests.lock().expect("requests").clone();
    assert_eq!(
        requests.len(),
        4,
        "failed compaction, overflow, compaction, retry"
    );
    assert!(requests[2]["instructions"]
        .as_str()
        .expect("compactor instructions")
        .contains("context summarization assistant"));
    assert!(requests[3]["input"]
        .to_string()
        .contains("COMPACTED CONTEXT SUMMARY"));
    let errors = sink.error_events();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(
        !errors[0].1,
        "the failed compaction is a notice: {errors:?}"
    );
    assert_eq!(
        errors[1],
        (Some("CTX-019".to_string()), false),
        "{errors:?}"
    );
}

/// A desktop screenshot is shown to the model for one request. When that request overflows
/// before any output the model never saw it, so the one retry after the compaction still
/// carries the image, and only after a request the model answered is it replaced.
#[tokio::test]
async fn the_retry_after_an_overflow_still_shows_the_screenshot_the_model_never_saw() {
    let (dir, store, runner, requests, peer) = gateway(vec![
        responses::tool_call(
            "call_shot",
            crate::tools::registry::COMPUTER_SCREENSHOT_TOOL_NAME,
            r#"{"app":"Calculator"}"#,
        ),
        overflow("resp_overflow"),
        responses::completed(
            "resp_summary",
            responses::message("## Goal\n- Earlier work."),
        ),
        responses::completed("resp_done", responses::message("I see the calculator.")),
    ])
    .await;
    let desk = desktop::DesktopPeer::start(
        dir.path(),
        vec![desktop::window(
            "w-10",
            "Calculator",
            "Calculator",
            10,
            true,
        )],
    );
    let runner = runner.with_computer_driver(Arc::new(desk.driver()));
    settings(&store, true);
    let (conversation, parent) = conversation_with_history(&store, "Overflow with screenshot");
    store
        .grant_conversation_capability(&conversation, kernel::CapabilityKind::Computer)
        .expect("grant computer");
    let approvals = Arc::clone(&runner.approvals);
    let approver = tokio::spawn(async move {
        loop {
            if let Some(ask) = approvals.list_pending().into_iter().next() {
                approvals
                    .resolve_with_decision(&ask.request_id, kernel::AskDecision::ApproveOnce)
                    .expect("approve window access");
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    });
    let mut request = message_request(&conversation, "What is on screen?");
    request.parent_id = Some(parent);
    let (_, prepared) = runner.prepare_send_message(&request).expect("prepare");
    let outcome = runner
        .execute_run(prepared, Arc::new(RecordingSink::default()))
        .await
        .expect("the run recovers from the overflow");
    assert_eq!(outcome.content, "I see the calculator.");
    approver.await.expect("window access approved");
    peer.await.expect("gateway served every request");
    let requests = requests.lock().expect("requests").clone();
    assert_eq!(requests.len(), 4);
    let refused = requests[1]["input"].to_string();
    assert!(refused.contains("input_image"));
    let retry = requests[3]["input"].to_string();
    assert!(retry.contains("COMPACTED CONTEXT SUMMARY"));
    assert!(
        retry.contains("input_image") && !retry.contains("shown for one turn"),
        "the retry still carries the screenshot"
    );
}

fn silent_overflow_usage() -> Value {
    json!({"input_tokens": WINDOW + 50_000, "output_tokens": 5, "total_tokens": WINDOW + 50_005})
}

fn silent_overflow_trace(store: &SqliteStore, conversation: &str) -> Vec<String> {
    store
        .list_run_trace(None, Some(conversation), 200)
        .expect("trace")
        .into_iter()
        .filter(|event| event.error_code.as_deref() == Some("CTX-021"))
        .map(|event| event.event)
        .collect()
}

/// pi case 2: the gateway answered a request whose reported input is past the model's window.
/// The reply is kept and not retried, the user is told (`CTX-021`, not terminal), and the
/// conversation is compacted for the overflow right after the run.
#[tokio::test]
async fn a_silent_overflow_keeps_the_reply_says_so_and_compacts_after_the_run() {
    let (_dir, store, runner, requests, peer) = gateway(vec![
        responses::streamed(
            "resp_full",
            "",
            &["Answer from a full window."],
            Some(silent_overflow_usage()),
        ),
        responses::completed(
            "resp_summary",
            responses::message("## Goal\n- Earlier work."),
        ),
    ])
    .await;
    settings(&store, true);
    let (conversation, parent) = conversation_with_history(&store, "Silent overflow");
    let mut request = message_request(&conversation, "Look it up.");
    request.parent_id = Some(parent);
    let (_, prepared) = runner.prepare_send_message(&request).expect("prepare");
    let sink = Arc::new(RecordingSink::default());
    let outcome = runner
        .execute_run(prepared, sink.clone())
        .await
        .expect("a silent overflow keeps the reply");
    assert_eq!(outcome.content, "Answer from a full window.");
    assert_eq!(sink.errors(), vec![("CTX-021".to_string(), false)]);
    wait_for_post_turn_compaction(&runner.compacting_conversations, &conversation).await;
    peer.await.expect("gateway served every request");
    let requests = requests.lock().expect("requests").clone();
    assert_eq!(
        requests.len(),
        2,
        "the reply, then the compaction; no retry"
    );
    assert!(requests[1]["instructions"]
        .as_str()
        .expect("compactor instructions")
        .contains("context summarization assistant"));
    assert_eq!(
        store
            .list_compaction_segments(&conversation)
            .expect("segments")
            .len(),
        1
    );
    assert_eq!(
        sink.compaction_lifecycle(),
        vec![(
            kernel::CompactionReason::Overflow,
            kernel::CompactionOutcome::Compacted,
            false,
            true
        )],
        "the compaction after the run sends nothing again"
    );
    let trace = silent_overflow_trace(&store, &conversation);
    assert!(
        trace.contains(&"silent_context_overflow".to_string()),
        "{trace:?}"
    );
    assert!(
        trace.contains(&"compaction_after_silent_overflow".to_string()),
        "{trace:?}"
    );
}

/// The same inside a tool loop: the overflow compacts before the next request, whatever the
/// threshold says, and that request carries the summary and this run's own items.
#[tokio::test]
async fn a_silent_overflow_inside_a_tool_loop_compacts_before_the_next_request() {
    let call = json!([{"type":"function_call","status":"completed","id":"fc_call_s",
        "call_id":"call_s","name":"no_such_tool","arguments":"{}"}]);
    let event = json!({"type":"response.completed","response":{"id":"resp_call","status":"completed",
        "output":call,"usage":silent_overflow_usage()}});
    let (_dir, store, runner, requests, peer) = gateway(vec![
        format!("data: {event}\n\n"),
        responses::completed(
            "resp_summary",
            responses::message("## Goal\n- Earlier work."),
        ),
        responses::completed("resp_done", responses::message("Done.")),
    ])
    .await;
    settings(&store, true);
    let (conversation, parent) = conversation_with_history(&store, "Silent overflow in tools");
    let mut request = message_request(&conversation, "Look it up.");
    request.parent_id = Some(parent);
    let (_, prepared) = runner.prepare_send_message(&request).expect("prepare");
    let sink = Arc::new(RecordingSink::default());
    let outcome = runner
        .execute_run(prepared, sink.clone())
        .await
        .expect("the run goes on after a silent overflow");
    assert_eq!(outcome.content, "Done.");
    peer.await.expect("gateway served every request");
    assert_eq!(sink.errors(), vec![("CTX-021".to_string(), false)]);
    let requests = requests.lock().expect("requests").clone();
    assert_eq!(requests.len(), 3);
    let next = requests[2]["input"].to_string();
    assert!(next.contains("COMPACTED CONTEXT SUMMARY"), "{next}");
    assert!(next.contains("call_s"), "{next}");
    let trace = silent_overflow_trace(&store, &conversation);
    assert!(
        trace.contains(&"compaction_after_silent_overflow".to_string()),
        "{trace:?}"
    );
}

/// pi `enabled: false`: with automatic compaction off an overflow is not recovered; the run
/// fails with the gateway's overflow, classified as such, after a single request.
#[tokio::test]
async fn with_automatic_compaction_off_an_overflow_fails_without_a_retry() {
    let (_dir, store, runner, requests, peer) = gateway(vec![overflow("resp_overflow")]).await;
    settings(&store, false);
    let (conversation, parent) = conversation_with_history(&store, "Overflow off");
    let mut request = message_request(&conversation, "Look it up.");
    request.parent_id = Some(parent);
    let (_, prepared) = runner.prepare_send_message(&request).expect("prepare");
    let sink = Arc::new(RecordingSink::default());
    let err = runner
        .execute_run(prepared, sink.clone())
        .await
        .expect_err("no recovery when compaction is off");
    assert_eq!(err.code(), kernel::CONTEXT_OVERFLOW_CODE);
    assert!(
        err.to_string().contains("exceeds the context window"),
        "{err}"
    );
    peer.await.expect("gateway served every request");
    assert_eq!(requests.lock().expect("requests").len(), 1);
    assert!(store
        .list_compaction_segments(&conversation)
        .expect("segments")
        .is_empty());
    assert_eq!(
        sink.errors(),
        vec![(kernel::CONTEXT_OVERFLOW_CODE.to_string(), true)]
    );
}
