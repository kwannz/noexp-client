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
    send_recorded(runner, conversation, parent, content).await.0
}

/// [`send`] that also returns every event the run emitted.
async fn send_recorded(
    runner: &RunEngine,
    conversation: &str,
    parent: Option<String>,
    content: &str,
) -> (String, Vec<RunEvent>) {
    let mut request = message_request(conversation, content);
    request.parent_id = parent;
    let (_, prepared) = runner.prepare_send_message(&request).expect("prepare");
    let sink = Arc::new(RecordingSink::default());
    let message_id = runner
        .execute_run(prepared, sink.clone())
        .await
        .expect("run")
        .message_id;
    let events = std::mem::take(&mut *sink.0.lock().expect("events"));
    (message_id, events)
}

/// The non-terminal error events of a run, by code.
fn notices(events: &[RunEvent]) -> Vec<(Option<String>, String)> {
    events
        .iter()
        .filter_map(|event| match event {
            RunEvent::Error(error) if !error.terminal => {
                Some((error.error_code.clone(), error.message.clone()))
            }
            _ => None,
        })
        .collect()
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

/// A failed save of a run item reaches the user as the coded notice `CTX-022`, which the app
/// shows in the user's language; an uncoded English sentence could not be translated. The save
/// fails for real: the reply's node is deleted from the SQLite profile while its run is waiting
/// for the gateway, so every item it adds breaks the profile's foreign key.
#[tokio::test]
async fn a_run_item_that_cannot_be_saved_is_reported_with_its_code() {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("local model gateway");
    let (_dir, store, runner) =
        setup_runner_with_gateway(listener.local_addr().expect("address"), 0, 0.0);
    let conversation = store
        .create_conversation(Some("Refused".into()), None, None)
        .expect("conversation")
        .id;
    let (_, prepared) = runner
        .prepare_send_message(&message_request(&conversation, "Look it up."))
        .expect("prepare");
    let reply = prepared.assistant_message_id.clone();
    let profile = Arc::clone(&store);
    let peer = tokio::spawn(async move {
        let directory = responses::directory(&[kernel::DEFAULT_MODEL_ID]);
        let (socket, _) = responses::accept_with(&listener, &directory).await;
        assert!(profile
            .delete_message_node(&reply)
            .expect("delete the reply"));
        let call = tool_call("call_a", "no_such_tool", json!({}));
        responses::reply(socket, "200 OK", "text/event-stream", &call).await;
        let (socket, _) = responses::accept_with(&listener, &directory).await;
        let answer = responses::completed("resp_first", responses::message("First answer."));
        responses::reply(socket, "200 OK", "text/event-stream", &answer).await;
    });
    let sink = Arc::new(RecordingSink::default());
    let outcome = runner.execute_run(prepared, sink.clone()).await;
    assert!(
        outcome.is_err(),
        "the deleted reply's text cannot be saved either"
    );
    peer.await.expect("gateway served every request");

    let events = std::mem::take(&mut *sink.0.lock().expect("events"));
    let saved = notices(&events)
        .into_iter()
        .filter(|(code, _)| code.as_deref() == Some("CTX-022"))
        .collect::<Vec<_>>();
    assert_eq!(saved.len(), 2, "the call and its output: {events:?}");
    assert!(saved[0].1.contains("FOREIGN KEY"), "{saved:?}");
}

/// A reply whose stored run items alone no longer fit the window (a later model or a side
/// chat's smaller window) sends its text without them and says so (`CTX-023`), instead of
/// refusing every later request of the conversation.
#[tokio::test]
async fn a_reply_whose_run_items_do_not_fit_the_window_sends_its_text_without_them() {
    let (_dir, store, runner, requests, peer) = gateway(vec![
        responses::completed("resp_first", responses::message("First answer.")),
        responses::completed("resp_second", responses::message("Second answer.")),
    ])
    .await;
    let conversation = store
        .create_conversation(Some("Oversized".into()), None, None)
        .expect("conversation")
        .id;
    let reply = send(&runner, &conversation, None, "Look it up.").await;
    let window = kernel::published_context_window(kernel::DEFAULT_MODEL_ID).expect("window");
    for item in [
        RunItem::FunctionCall {
            call_id: "call_huge".into(),
            name: "read_file".into(),
            arguments: "{}".into(),
        },
        RunItem::FunctionCallOutput {
            call_id: "call_huge".into(),
            output: "x".repeat(window as usize * 4 + 4_000),
        },
    ] {
        store
            .append_run_item(&reply, "run-earlier", 1, &item)
            .expect("store an oversized item");
    }
    let (_, events) = send_recorded(&runner, &conversation, Some(reply), "And again?").await;
    peer.await.expect("gateway served every request");

    let requests = requests.lock().expect("requests").clone();
    assert_eq!(requests.len(), 2, "no summary request, no refusal");
    let next = requests[1]["input"].to_string();
    assert!(!next.contains("call_huge"), "the items are left out");
    assert!(next.contains("First answer."), "the reply's text is sent");
    assert!(next.contains("And again?"));
    let left_out = notices(&events)
        .into_iter()
        .filter(|(code, _)| code.as_deref() == Some("CTX-023"))
        .count();
    assert_eq!(left_out, 1, "{:?}", notices(&events));
}
