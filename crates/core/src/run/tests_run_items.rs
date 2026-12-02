//! CTX-ITEMS-01 (ADR-018 defect #2): a run's function calls and tool outputs are stored with its
//! reply and sent again in the next turn's request, against a local gateway speaking the real
//! Responses protocol and a real SQLite profile.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio::net::TcpListener;

use kernel::{EventSink, RunEvent, RunItem, NO_RESULT_PROVIDED};
use store::SqliteStore;

use crate::run::RunEngine;
use crate::tests::{message_request, responses, setup_runner_with_gateway, tool_call};

#[derive(Default)]
struct RecordingSink(Mutex<Vec<RunEvent>>);

impl EventSink for RecordingSink {
    fn emit(&self, event: RunEvent) {
        self.0.lock().expect("record event").push(event);
    }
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

/// Sends `content` below `parent` (a new conversation's first message when `None`) and returns
/// the reply's message id.
async fn send(
    runner: &RunEngine,
    conversation: &str,
    parent: Option<String>,
    content: &str,
) -> String {
    let mut request = message_request(conversation, content);
    request.parent_id = parent;
    let (_, prepared) = runner.prepare_send_message(&request).expect("prepare");
    runner
        .execute_run(prepared, Arc::new(RecordingSink::default()))
        .await
        .expect("run")
        .message_id
}

fn input(request: &Value) -> Vec<Value> {
    request["input"]
        .as_array()
        .expect("Responses input")
        .clone()
}

fn position(items: &[Value], wanted: impl Fn(&Value) -> bool) -> usize {
    items
        .iter()
        .position(wanted)
        .unwrap_or_else(|| panic!("item not in {items:?}"))
}

fn text_of(item: &Value) -> String {
    item["content"].to_string()
}

/// The defect: a run's tool calls and outputs were only in its own requests, so the next turn
/// saw the reply's text without what it was based on.
#[tokio::test]
async fn the_next_turn_sends_the_previous_runs_calls_and_outputs_before_its_reply() {
    let (_dir, store, runner, requests, peer) = gateway(vec![
        tool_call("call_a", "no_such_tool", json!({"path": "README.md"})),
        responses::completed("resp_first", responses::message("First answer.")),
        responses::completed("resp_second", responses::message("Second answer.")),
    ])
    .await;
    let conversation = store
        .create_conversation(Some("Items".into()), None, None)
        .expect("conversation")
        .id;
    let reply = send(&runner, &conversation, None, "Look it up.").await;
    send(&runner, &conversation, Some(reply.clone()), "And again?").await;
    peer.await.expect("gateway served every request");

    let requests = requests.lock().expect("requests").clone();
    assert_eq!(requests.len(), 3);
    let next = input(&requests[2]);
    let call = position(&next, |item| item["type"] == "function_call");
    assert_eq!(next[call]["call_id"], "call_a");
    assert_eq!(next[call]["name"], "no_such_tool");
    assert_eq!(next[call]["arguments"], r#"{"path":"README.md"}"#);
    assert!(next[call].get("id").is_none(), "no gateway item id");
    let output = &next[call + 1];
    assert_eq!(output["type"], "function_call_output");
    assert_eq!(output["call_id"], "call_a");
    assert!(output["output"]
        .as_str()
        .expect("tool output")
        .contains("Unknown tool 'no_such_tool'"));
    assert_eq!(next[call + 2]["role"], "assistant");
    assert!(text_of(&next[call + 2]).contains("First answer."));
    let question = position(&next, |item| text_of(item).contains("And again?"));
    assert!(question > call + 2);
    assert!(text_of(&next[call - 1]).contains("Look it up."));

    // The reply's count includes its items, so the budget counts what the request sends.
    let stored = store.run_items(&[reply.as_str()]).expect("stored items");
    let items_tokens: u32 = stored[&reply]
        .iter()
        .map(|record| record.item.estimated_tokens())
        .sum();
    let mut text_only = store.get_message_node(&reply).expect("reply");
    let counted = text_only.token_count;
    text_only.token_count = 0;
    assert_eq!(
        counted,
        kernel::estimate_message_tokens(&text_only) + items_tokens
    );
}

/// pi `transformMessages`: a stored call with no stored output (a run cancelled or refused in
/// the middle of its tool batch) is answered with "No result provided" right after its turn.
#[tokio::test]
async fn a_stored_call_without_its_output_is_sent_with_no_result_provided() {
    let (_dir, store, runner, requests, peer) = gateway(vec![
        tool_call("call_a", "no_such_tool", json!({})),
        responses::completed("resp_first", responses::message("First answer.")),
        responses::completed("resp_second", responses::message("Second answer.")),
    ])
    .await;
    let conversation = store
        .create_conversation(Some("Orphan".into()), None, None)
        .expect("conversation")
        .id;
    let reply = send(&runner, &conversation, None, "Look it up.").await;
    // A later request turn of the same reply whose call never got its output.
    store
        .append_run_item(
            &reply,
            "run-cancelled",
            9,
            &RunItem::FunctionCall {
                call_id: "call_lost".into(),
                name: "read_file".into(),
                arguments: "{}".into(),
            },
        )
        .expect("store the orphaned call");
    send(&runner, &conversation, Some(reply), "And again?").await;
    peer.await.expect("gateway served every request");

    let requests = requests.lock().expect("requests").clone();
    let next = input(&requests[2]);
    let lost = position(&next, |item| {
        item["type"] == "function_call" && item["call_id"] == "call_lost"
    });
    assert_eq!(next[lost + 1]["type"], "function_call_output");
    assert_eq!(next[lost + 1]["call_id"], "call_lost");
    assert_eq!(next[lost + 1]["output"], NO_RESULT_PROVIDED);
    assert_eq!(
        next.iter()
            .filter(|item| item["type"] == "function_call_output")
            .count(),
        2,
        "the answered call keeps its own output"
    );
}

/// A reply taken out of the context takes its run items with it.
#[tokio::test]
async fn a_muted_reply_does_not_send_its_run_items() {
    let (_dir, store, runner, requests, peer) = gateway(vec![
        tool_call("call_a", "no_such_tool", json!({})),
        responses::completed("resp_first", responses::message("First answer.")),
        responses::completed("resp_second", responses::message("Second answer.")),
    ])
    .await;
    let conversation = store
        .create_conversation(Some("Muted".into()), None, None)
        .expect("conversation")
        .id;
    let reply = send(&runner, &conversation, None, "Look it up.").await;
    store
        .set_message_muted(&conversation, &reply, true)
        .expect("mute the reply");
    send(&runner, &conversation, Some(reply), "And again?").await;
    peer.await.expect("gateway served every request");

    let requests = requests.lock().expect("requests").clone();
    let next = requests[2]["input"].to_string();
    assert!(!next.contains("call_a"), "{next}");
    assert!(!next.contains("First answer."));
}
