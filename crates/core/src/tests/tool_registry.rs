//! CORE-02: the main run and a delegated sub-run dispatch tool calls through the one registry, so a
//! read-only tool returns the same result to both, over a real loopback Responses peer.

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use kernel::{EventSink, RunEvent, StoredOutput};
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::run::SubRunSpec;
use crate::tools::delegate::BuiltInRole;
use crate::tools::registry::{lookup, FETCH_REF_TOOL_NAME};

use super::{message_request, responses, setup_runner_with_gateway, terra_directory};

fn offered_tools(body: &Value) -> Vec<String> {
    body["tools"]
        .as_array()
        .expect("tools offered to the model")
        .iter()
        .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
        .collect()
}

fn call_output(body: &Value, call_id: &str) -> String {
    body["input"]
        .as_array()
        .expect("Responses input")
        .iter()
        .find(|item| item["type"] == "function_call_output" && item["call_id"] == call_id)
        .unwrap_or_else(|| panic!("tool output for {call_id}"))["output"]
        .as_str()
        .expect("output text")
        .to_owned()
}

#[tokio::test]
async fn a_sub_run_gets_the_same_fetch_ref_result_as_the_main_run() {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback gateway");
    let address = listener.local_addr().expect("gateway address");
    let args = json!({ "ref_id": "ref_tool_core02" }).to_string();
    let (captured, peer) = responses::scripted_with(
        listener,
        terra_directory(),
        vec![
            responses::tool_call("call_main", FETCH_REF_TOOL_NAME, &args),
            responses::streamed("resp_main_done", "", &["Main run read it."], None),
            responses::tool_call("call_sub", FETCH_REF_TOOL_NAME, &args),
            responses::streamed("resp_sub_done", "", &["Sub-run read it."], None),
        ],
    );
    let (_dir, store, runner) = setup_runner_with_gateway(address, 0, 10.0);
    let conv = store
        .create_conversation(
            Some("Registry parity".into()),
            Some(kernel::DEFAULT_MODEL_ID.into()),
            None,
        )
        .expect("conversation");
    let content = "CORE02-STORED-PAYLOAD line one\nline two";
    store
        .save_stored_output_for_conversation(
            Some(&conv.id),
            &StoredOutput {
                ref_id: "ref_tool_core02".into(),
                source: "tool:workspace_terminal_exec".into(),
                preview: "CORE02-STORED-PAYLOAD".into(),
                content: content.into(),
                total_chars: content.chars().count(),
                created_at: Utc::now().to_rfc3339(),
            },
        )
        .expect("stored output owned by the conversation");
    let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});

    let (_, prepared) = runner
        .prepare_send_message(&message_request(&conv.id, "Read the stored output."))
        .expect("prepare main run");
    let main_run_id = prepared.run_id.clone();
    let main = runner
        .execute_run(prepared, Arc::clone(&sink))
        .await
        .expect("main run");
    assert_eq!(main.content, "Main run read it.");

    let (_cancel, cancel_rx) = watch::channel(false);
    let sub = runner
        .execute_sub_run(
            SubRunSpec {
                run_id: "sub-core02".into(),
                parent_run_id: main_run_id,
                conversation_id: conv.id.clone(),
                role: BuiltInRole::Researcher,
                custom_role: None,
                task_brief: "Read the stored output.".into(),
                model_id: kernel::DEFAULT_MODEL_ID.into(),
                enable_thinking: false,
                enable_browser: false,
                parent_tainted_by_untrusted: false,
                max_steps: 4,
                max_duration: Duration::from_secs(30),
                cancel_rx,
            },
            sink,
        )
        .await
        .expect("sub-run");
    assert!(!sub.cancelled);
    peer.await.expect("loopback gateway served every turn");

    let requests = captured.lock().expect("captured requests");
    assert_eq!(requests.len(), 4);
    for (turn, label) in [(0, "main run"), (2, "sub-run")] {
        let offered = offered_tools(&requests[turn]);
        assert!(
            offered.iter().any(|name| name == FETCH_REF_TOOL_NAME),
            "{label} offers {offered:?}"
        );
        for name in offered {
            assert!(
                lookup(&name).is_some(),
                "{label} offered unregistered '{name}'"
            );
        }
    }
    let main_output = call_output(&requests[1], "call_main");
    let sub_output = call_output(&requests[3], "call_sub");
    assert!(
        main_output.contains("CORE02-STORED-PAYLOAD line one\\nline two")
            || main_output.contains("CORE02-STORED-PAYLOAD line one\nline two"),
        "main run got the stored content: {main_output}"
    );
    assert_eq!(sub_output, main_output);
}
