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

use crate::run::RunEngine;
use crate::tests::{message_request, responses, setup_runner_with_gateway};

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
    /// `(error code, terminal)` of every error event, in order.
    fn errors(&self) -> Vec<(String, bool)> {
        self.0
            .lock()
            .expect("events")
            .iter()
            .filter_map(|event| match event {
                RunEvent::Error(error) => Some((
                    error.error_code.clone().expect("every run error is coded"),
                    error.terminal,
                )),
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

/// Keeps the threshold out of reach so only the overflow compacts, and keeps 2,000 tokens.
fn settings(store: &SqliteStore, enabled: bool) {
    let mut config = store.get_config().expect("config");
    config.compaction = CompactionSettings {
        enabled,
        keep_recent_tokens: 2_000,
        model_overrides: vec![CompactionModelOverride {
            model_id: kernel::DEFAULT_MODEL_ID.into(),
            reserve: CompactionReserve::Tokens(WINDOW - 1_000_000),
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
        .contains("SUMMARISE"));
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
}

/// pi: a second overflow after the one compact-and-retry gives a clear error, and the failed
/// reply is moved out of the context by a context edit while the history keeps it.
#[tokio::test]
async fn a_second_overflow_fails_clearly_and_its_reply_leaves_the_context() {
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

    // The history keeps the failed reply; the model no longer sees it.
    let reply = store.get_message_node(&failed_reply).expect("failed reply");
    assert_eq!(reply.content, "Checking the files first.");
    assert!(reply.muted_from_context, "a context edit omits the reply");
    let epoch_after_edit = store.context_epoch(&conversation).expect("epoch");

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
        !next_input.contains("Checking the files first."),
        "{next_input}"
    );

    // Unmuting the reply by hand returns it to the context: the latest edit wins.
    let restored = store
        .set_message_muted(&conversation, &failed_reply, false)
        .expect("unmute");
    assert!(!restored.muted_from_context);
    assert!(store.context_epoch(&conversation).expect("epoch") > epoch_after_edit);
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
