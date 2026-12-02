//! CTX-CACHE-01: a conversation's requests carry its id as `prompt_cache_key`, and the budget
//! drawer reads the cache figures of the last request, including a gateway that refuses the key;
//! against a local gateway speaking the real Responses protocol over a real socket.

use std::sync::{Arc, Mutex};

use serde_json::json;
use tokio::net::TcpListener;

use kernel::{EventSink, LastRequestCache, PromptCacheKey, RunEvent, Store};

use crate::tests::{message_request, responses, setup_runner_with_gateway};

#[derive(Default)]
struct RecordingSink(Mutex<Vec<RunEvent>>);

impl EventSink for RecordingSink {
    fn emit(&self, event: RunEvent) {
        self.0.lock().expect("record event").push(event);
    }
}

impl RecordingSink {
    fn errors(&self) -> Vec<(Option<String>, bool)> {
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

fn sse(text: &str, input: u32, cached: u32) -> responses::Reply {
    let event = json!({"type":"response.completed","response":{"id":"resp","status":"completed",
        "output":responses::message(text),
        "usage":{"input_tokens":input,"output_tokens":10,"total_tokens":input + 10,
            "input_tokens_details":{"cached_tokens":cached}}}});
    responses::Reply {
        status: "200 OK",
        mime: "text/event-stream",
        body: format!("data: {event}\n\n"),
    }
}

#[tokio::test]
async fn the_conversation_id_is_the_cache_key_and_the_drawer_shows_the_last_request_cache() {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("local model gateway");
    let (_dir, store, runner) =
        setup_runner_with_gateway(listener.local_addr().expect("address"), 0, 0.0);
    let refused = json!({"error":{"type":"invalid_request_error","param":"prompt_cache_key",
        "message":"Unsupported parameter: 'prompt_cache_key'."}});
    let (requests, peer) = responses::queued(
        listener,
        vec![
            responses::Reply {
                status: "200 OK",
                mime: "application/json",
                body: responses::directory(&[kernel::DEFAULT_MODEL_ID]),
            },
            sse("First answer.", 900, 0),
            responses::Reply {
                status: "400 Bad Request",
                mime: "application/json",
                body: refused.to_string(),
            },
            sse("Second answer.", 1_200, 896),
            sse("Third answer.", 1_500, 1_152),
        ],
    );
    let conversation = store
        .create_conversation(Some("Cache".into()), None, None)
        .expect("conversation")
        .id;
    let mut parent = None;
    let mut sinks = Vec::new();
    for text in ["First question.", "Second question.", "Third question."] {
        let mut request = message_request(&conversation, text);
        request.parent_id = parent.clone();
        let (_, prepared) = runner.prepare_send_message(&request).expect("prepare");
        let reply = prepared.assistant_message_id.clone();
        let sink = Arc::new(RecordingSink::default());
        runner
            .execute_run(prepared, sink.clone())
            .await
            .expect("run completes");
        sinks.push(sink);
        parent = Some(reply);
        if text == "First question." {
            assert_eq!(
                store
                    .get_token_budget(&conversation)
                    .expect("budget")
                    .last_request_cache,
                Some(LastRequestCache {
                    input_tokens: Some(900),
                    cached_tokens: Some(0),
                    cache_key: PromptCacheKey::Sent,
                }),
                "the drawer shows the first request's cache figures"
            );
        }
    }
    peer.await.expect("gateway served every request");

    let requests = requests.lock().expect("requests");
    let keys: Vec<Option<&str>> = requests[1..]
        .iter()
        .map(|request| {
            request
                .body
                .get("prompt_cache_key")
                .and_then(|key| key.as_str())
        })
        .collect();
    assert_eq!(
        keys,
        vec![
            Some(conversation.as_str()),
            Some(conversation.as_str()),
            None,
            None
        ],
        "keyed until the gateway refuses it, then never again"
    );
    assert_eq!(sinks[0].errors(), vec![]);
    assert_eq!(
        sinks[1].errors(),
        vec![(Some("NET-024".to_string()), false)],
        "one non-terminal notice when the gateway refuses the key"
    );
    assert_eq!(sinks[2].errors(), vec![]);

    let budget = store.get_token_budget(&conversation).expect("budget");
    assert_eq!(
        budget.last_request_cache,
        Some(LastRequestCache {
            input_tokens: Some(1_500),
            cached_tokens: Some(1_152),
            cache_key: PromptCacheKey::Rejected,
        }),
        "the drawer says the gateway does not support the key and shows the cached tokens"
    );
}
