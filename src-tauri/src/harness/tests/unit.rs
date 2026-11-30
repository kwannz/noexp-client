use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::error::AppError;
use crate::harness::catalog::synthesize_model_spec;
use crate::harness::events::{EventSink, HarnessEvent};
use crate::harness::loop_guard::LoopGuard;
use crate::harness::protocol::{
    build_claude_message_content, build_claude_tools, build_openai_message_content,
    build_openai_tools, ToolCallRequest,
};
use crate::harness::runner::PreparedRun;
use crate::harness::tests::{read_http_request, setup_runner_with_gateway};
use crate::harness::think_tags::ThinkStreamParser;
use crate::models::{Attachment, HarnessPhase, RetryMessageRequest, SendMessageRequest};
use crate::prompt::CompiledMessage;

#[test]
fn think_stream_parser_handles_arbitrary_chunk_splits_and_utf8() {
    let mut parser = ThinkStreamParser::new();
    let chunks = [
        "Intro ",
        "<t",
        "hi",
        "nk>深度思",
        "考 step 1",
        "</th",
        "in",
        "k>Final ",
        "<div>HTML</div>",
        " answer!",
    ];

    let mut reasoning = String::new();
    let mut content = String::new();
    for c in chunks {
        let parsed = parser.push_content(c);
        reasoning.push_str(&parsed.reasoning);
        content.push_str(&parsed.content);
    }
    let tail = parser.finish();
    reasoning.push_str(&tail.reasoning);
    content.push_str(&tail.content);

    assert_eq!(reasoning, "深度思考 step 1");
    assert_eq!(content, "Intro Final <div>HTML</div> answer!");
}

#[test]
fn loop_guard_breaks_on_max_steps_and_duplicate_signatures() {
    let mut guard_steps = LoopGuard::new(3, 5);
    assert!(guard_steps.record_step("ssh_exec", r#"{"command":"uptime"}"#).is_ok());
    assert!(guard_steps.record_step("ssh_exec", r#"{"command":"df -h"}"#).is_ok());
    assert!(guard_steps.record_step("ssh_exec", r#"{"command":"free -m"}"#).is_ok());
    let err = guard_steps
        .record_step("ssh_exec", r#"{"command":"ps aux"}"#)
        .expect_err("step 4 should break loop");
    assert!(matches!(err, AppError::LoopBroken(_)));

    // Duplicate detection canonicalizes JSON key order
    let mut guard_dup = LoopGuard::new(8, 2);
    assert!(guard_dup
        .record_step("ssh_exec", r#"{"profile_id":"p1","command":"uptime"}"#)
        .is_ok());
    assert!(guard_dup
        .record_step("ssh_exec", r#"{"command":"uptime","profile_id":"p1"}"#)
        .is_ok());
    let dup_err = guard_dup
        .record_step("ssh_exec", r#"{"profile_id": "p1", "command": "uptime"}"#)
        .expect_err("3rd identical call should trip circuit breaker");
    assert!(matches!(dup_err, AppError::LoopBroken(_)));
}

#[test]
fn spawn_outside_tokio_runtime_returns_internal_error_without_panicking() {
    let (store, tree, runner) =
        setup_runner_with_gateway("https://api.openai.com/v1".to_string(), 1, 10.0);
    let conv = store
        .create_conversation(Some("Sync Guard".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});

    let send_err = runner
        .spawn_send_message(
            SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "Hello outside runtime".to_string(),
                model: Some("gpt-4.1".to_string()),
                preset_id: None,
                attachments: vec![],
                enable_thinking: false,
                enable_browser: false,
            },
            Arc::clone(&sink),
        )
        .expect_err("must return typed error outside Tokio runtime");
    assert!(matches!(send_err, AppError::Internal(_)));

    // Confirm no orphan message nodes were persisted when runtime guard fails.
    let view = tree.get_tree_view(&conv.id).expect("tree view");
    assert!(view.nodes.is_empty());

    let retry_err = runner
        .spawn_retry_message(
            RetryMessageRequest {
                conversation_id: conv.id,
                target_assistant_id: "non-existent".to_string(),
                model: "gpt-4.1".to_string(),
                enable_thinking: false,
                enable_browser: false,
            },
            sink,
        )
        .expect_err("retry must return typed error outside Tokio runtime");
    assert!(matches!(retry_err, AppError::Internal(_)));
}

#[test]
fn multimodal_payloads_serialize_images_for_openai_and_claude() {
    let msg = CompiledMessage {
        role: "user".to_string(),
        content: "Describe this screenshot".to_string(),
        attachments: vec![Attachment {
            id: "img-1".to_string(),
            kind: "image".to_string(),
            name: "shot.png".to_string(),
            mime_type: "image/png".to_string(),
            data_url_or_path: "data:image/png;base64,iVBORw0KGgo=".to_string(),
            size_bytes: 128,
        }],
    };

    let openai_val = build_openai_message_content(&msg);
    let openai_arr = openai_val.as_array().expect("openai array");
    assert_eq!(openai_arr.len(), 2);
    assert_eq!(openai_arr[0]["type"], "text");
    assert_eq!(openai_arr[1]["type"], "image_url");
    assert_eq!(
        openai_arr[1]["image_url"]["url"],
        "data:image/png;base64,iVBORw0KGgo="
    );

    let claude_val = build_claude_message_content(&msg);
    let claude_arr = claude_val.as_array().expect("claude array");
    assert_eq!(claude_arr.len(), 2);
    assert_eq!(claude_arr[0]["type"], "text");
    assert_eq!(claude_arr[1]["type"], "image");
    assert_eq!(claude_arr[1]["source"]["type"], "base64");
    assert_eq!(claude_arr[1]["source"]["media_type"], "image/png");
    assert_eq!(claude_arr[1]["source"]["data"], "iVBORw0KGgo=");
}


#[test]
fn test_synthesize_model_spec_preserves_display_name_and_billing() {
    let luna = synthesize_model_spec("gpt-6-luna", Some("GPT-6 Luna"), Some("openai"), None);
    assert_eq!(luna.id, "gpt-6-luna");
    assert_eq!(luna.name, "GPT-6 Luna");
    assert_eq!(luna.provider, "openai");
    assert!((luna.billing_multiplier - 0.2).abs() < f64::EPSILON);
    assert!(luna.tags.contains(&"Fast".to_string()));

    let astra =
        synthesize_model_spec("gpt-6.2-astra", Some("GPT-6.2 Astra"), Some("openai"), Some(256_000));
    assert_eq!(astra.name, "GPT-6.2 Astra");
    assert_eq!(astra.context_window, 256_000);
    assert!((astra.billing_multiplier - 2.5).abs() < f64::EPSILON);
}

#[tokio::test]
async fn browser_tool_declarations_and_execution_reject_eval_js() {
    let openai_json = serde_json::to_string(&build_openai_tools(true, false, false))
        .expect("serialize openai tools");
    assert!(
        !openai_json.contains("eval_js"),
        "OpenAI tool declaration must not advertise eval_js"
    );
    let claude_json = serde_json::to_string(&build_claude_tools(true, false, false))
        .expect("serialize claude tools");
    assert!(
        !claude_json.contains("eval_js"),
        "Claude tool declaration must not advertise eval_js"
    );

    let (store, _tree, runner) =
        setup_runner_with_gateway("http://127.0.0.1:1/v1".to_string(), 0, 10.0);
    let conv = store
        .create_conversation(Some("S-03 Test".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");
    let (cancel_tx, cancel_rx) = watch::channel(false);
    let _keep_tx = cancel_tx;
    let mut prepared = PreparedRun {
        run_id: "run-s03".to_string(),
        conversation_id: conv.id,
        assistant_message_id: "msg-s03".to_string(),
        model_id: "gpt-4.1".to_string(),
        preset_id: None,
        enable_thinking: false,
        enable_browser: true,
        cancel_rx,
    };
    let tc = ToolCallRequest {
        id: "call_eval_1".to_string(),
        name: "ego_browser_run".to_string(),
        arguments: r#"{"actions":[{"type":"eval_js","script":"document.title"}]}"#.to_string(),
    };
    let events = Arc::new(Mutex::new(Vec::<HarnessEvent>::new()));
    let events_clone = Arc::clone(&events);
    let sink = move |ev: HarnessEvent| {
        events_clone.lock().unwrap().push(ev);
    };

    let res = runner.run_browser_tool(&tc, &mut prepared, &sink).await;
    match res {
        Err(AppError::InvalidInput(_)) => {}
        Err(other) => panic!("expected AppError::InvalidInput, got {other:?}"),
        Ok(_) => panic!("run_browser_tool must reject eval_js"),
    }
    assert!(
        events.lock().unwrap().is_empty(),
        "rejected eval_js must not allocate space or emit approval events"
    );
}

#[tokio::test]
async fn early_return_error_paths_always_emit_terminal_error_and_failed_phase() {
    // Case 1: Pre-compile DB failure (`get_tree_view` fails after prepare because conversation was deleted).
    let (store, _tree, runner) =
        setup_runner_with_gateway("http://127.0.0.1:1/v1".to_string(), 0, 10.0);
    let conv = store
        .create_conversation(Some("R-01 Pre-Compile".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");
    let (_started, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "hello".to_string(),
            model: Some("gpt-4.1".to_string()),
            preset_id: None,
            attachments: Vec::new(),
            enable_thinking: false,
            enable_browser: false,
        })
        .expect("prepare");
    store.delete_conversation(&conv.id).expect("delete conv");

    let events = Arc::new(Mutex::new(Vec::<HarnessEvent>::new()));
    let events_clone = Arc::clone(&events);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: HarnessEvent| {
        events_clone.lock().unwrap().push(ev);
    });

    let err = runner
        .execute_run(prepared, sink)
        .await
        .expect_err("deleted conversation must fail execute_run");
    assert!(matches!(err, AppError::NotFound(_)));

    let recorded = events.lock().unwrap().clone();
    let terminal_errors = recorded
        .iter()
        .filter(|ev| matches!(ev, HarnessEvent::Error(p) if p.terminal))
        .count();
    let failed_phases = recorded
        .iter()
        .filter(|ev| matches!(ev, HarnessEvent::Phase(p) if p.phase == HarnessPhase::Failed))
        .count();
    assert_eq!(
        terminal_errors, 1,
        "pre-compile early error must emit exactly one terminal Error event"
    );
    assert_eq!(
        failed_phases, 1,
        "pre-compile early error must emit exactly one Failed Phase event"
    );
    assert!(
        matches!(
            recorded.last(),
            Some(HarnessEvent::Phase(p)) if p.phase == HarnessPhase::Failed
        ),
        "Failed phase must be the final event emitted on early failure"
    );

    // Case 2: `finalize_completed` failure when conversation is deleted mid-stream.
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let (store2, _tree2, runner2) =
        setup_runner_with_gateway(format!("http://{addr}/v1"), 0, 10.0);
    let conv2 = store2
        .create_conversation(Some("R-01 Finalize".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv2");
    let (_started2, prepared2) = runner2
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv2.id.clone(),
            parent_id: None,
            content: "stream then disappear".to_string(),
            model: Some("gpt-4.1".to_string()),
            preset_id: None,
            attachments: Vec::new(),
            enable_thinking: false,
            enable_browser: false,
        })
        .expect("prepare2");

    let store2_for_server = Arc::clone(&store2);
    let conv2_id_for_server = conv2.id.clone();
    let server_task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let _req = read_http_request(&mut socket).await;
        // Delete conversation mid-stream so finalize_completed's DB update fails via `?`.
        store2_for_server
            .delete_conversation(&conv2_id_for_server)
            .expect("delete conv2 mid-stream");
        let sse_body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"partial ok\"}}]}\n\n",
            "data: [DONE]\n\n"
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            sse_body.len(),
            sse_body
        );
        socket.write_all(resp.as_bytes()).await.expect("write sse");
    });

    let events2 = Arc::new(Mutex::new(Vec::<HarnessEvent>::new()));
    let events2_clone = Arc::clone(&events2);
    let sink2: Arc<dyn EventSink> = Arc::new(move |ev: HarnessEvent| {
        events2_clone.lock().unwrap().push(ev);
    });

    let err2 = runner2
        .execute_run(prepared2, sink2)
        .await
        .expect_err("finalize_completed DB failure must return Err");
    server_task.await.expect("server task");
    assert!(matches!(err2, AppError::NotFound(_)));

    let recorded2 = events2.lock().unwrap().clone();
    assert_eq!(
        recorded2
            .iter()
            .filter(|ev| matches!(ev, HarnessEvent::Error(p) if p.terminal))
            .count(),
        1,
        "finalize_completed error must emit exactly one terminal Error event"
    );
    assert!(
        matches!(
            recorded2.last(),
            Some(HarnessEvent::Phase(p)) if p.phase == HarnessPhase::Failed
        ),
        "finalize_completed error must end with Failed phase"
    );

    // Case 3: Already-handled error (empty API key) must not duplicate terminal events.
    let (store3, _tree3, runner3) =
        setup_runner_with_gateway("http://127.0.0.1:1/v1".to_string(), 0, 10.0);
    let mut cfg3 = store3.get_config().expect("cfg3");
    cfg3.api_key = String::new();
    store3.save_config(&cfg3).expect("save cfg3");
    let conv3 = store3
        .create_conversation(Some("R-01 NoDup".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv3");
    let (_started3, prepared3) = runner3
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv3.id,
            parent_id: None,
            content: "hi".to_string(),
            model: Some("gpt-4.1".to_string()),
            preset_id: None,
            attachments: Vec::new(),
            enable_thinking: false,
            enable_browser: false,
        })
        .expect("prepare3");
    let events3 = Arc::new(Mutex::new(Vec::<HarnessEvent>::new()));
    let events3_clone = Arc::clone(&events3);
    let sink3: Arc<dyn EventSink> = Arc::new(move |ev: HarnessEvent| {
        events3_clone.lock().unwrap().push(ev);
    });
    let _ = runner3
        .execute_run(prepared3, sink3)
        .await
        .expect_err("empty key must fail");
    let recorded3 = events3.lock().unwrap().clone();
    assert_eq!(
        recorded3
            .iter()
            .filter(|ev| matches!(ev, HarnessEvent::Error(p) if p.terminal))
            .count(),
        1,
        "handled error must not emit duplicate terminal Error events"
    );
    assert_eq!(
        recorded3
            .iter()
            .filter(|ev| matches!(ev, HarnessEvent::Phase(p) if p.phase == HarnessPhase::Failed))
            .count(),
        1,
        "handled error must not emit duplicate Failed Phase events"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spawn_send_message_defers_fast_fail_terminal_events_past_return() {
    let (store, _tree, runner) =
        setup_runner_with_gateway("http://127.0.0.1:1/v1".to_string(), 0, 10.0);
    let mut cfg = store.get_config().expect("cfg");
    cfg.api_key = String::new();
    store.save_config(&cfg).expect("save empty api_key");
    let conv = store
        .create_conversation(Some("R-01 Spawn Defer".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");

    let events = Arc::new(Mutex::new(Vec::<HarnessEvent>::new()));
    let terminal_notify = Arc::new(tokio::sync::Notify::new());
    let events_clone = Arc::clone(&events);
    let notify_clone = Arc::clone(&terminal_notify);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: HarnessEvent| {
        let is_failed =
            matches!(&ev, HarnessEvent::Phase(p) if p.phase == HarnessPhase::Failed);
        events_clone.lock().unwrap().push(ev);
        if is_failed {
            notify_clone.notify_one();
        }
    });

    let started = runner
        .spawn_send_message(
            SendMessageRequest {
                conversation_id: conv.id,
                parent_id: None,
                content: "trigger fast fail".to_string(),
                model: Some("gpt-4.1".to_string()),
                preset_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
            },
            sink,
        )
        .expect("spawn_send_message should return RunStartedResponse");

    // Simulate IPC response marshalling/delivery window on the caller thread before
    // the frontend sets `activeRunId = started.runId`.
    std::thread::sleep(Duration::from_millis(2));
    {
        let immediate = events.lock().unwrap();
        assert!(
            !immediate.iter().any(|ev| {
                matches!(ev, HarnessEvent::Error(p) if p.terminal)
                    || matches!(ev, HarnessEvent::Phase(p) if p.phase == HarnessPhase::Failed)
            }),
            "spawn_send_message must defer fast-fail terminal events until after RunStartedResponse returns"
        );
    }

    tokio::time::timeout(Duration::from_secs(2), terminal_notify.notified())
        .await
        .expect("terminal Failed phase must arrive asynchronously");

    let recorded = events.lock().unwrap().clone();
    assert_eq!(
        recorded
            .iter()
            .filter(|ev| matches!(ev, HarnessEvent::Error(p) if p.terminal && p.run_id == started.run_id))
            .count(),
        1,
        "must emit exactly one terminal Error event for the spawned run"
    );
    assert_eq!(
        recorded
            .iter()
            .filter(|ev| matches!(ev, HarnessEvent::Phase(p) if p.phase == HarnessPhase::Failed && p.run_id == started.run_id))
            .count(),
        1,
        "must emit exactly one Failed Phase event for the spawned run"
    );
    assert!(
        matches!(
            recorded.last(),
            Some(HarnessEvent::Phase(p)) if p.phase == HarnessPhase::Failed && p.run_id == started.run_id
        ),
        "Failed phase must be the final event emitted for the spawned run"
    );
}

#[test]
fn a05_production_driver_and_runner_sources_contain_no_mock_structs() {
    for (name, src) in [
        ("browser/ego_lite.rs", include_str!("../../browser/ego_lite.rs")),
        ("ssh/client.rs", include_str!("../../ssh/client.rs")),
        ("harness/runner.rs", include_str!("../runner.rs")),
    ] {
        assert!(
            !src.contains("struct Mock"),
            "{name} must not define Mock* structs in production source [A-05]"
        );
    }
}

#[test]
fn a06_removed_dead_functions_are_absent_from_core_and_drivers() {
    let checks = [
        ("harness/runner.rs", include_str!("../runner.rs"), "fn with_client("),
        ("browser/ego_lite.rs", include_str!("../../browser/ego_lite.rs"), "fn hand_off_space("),
        ("browser/script.rs", include_str!("../../browser/script.rs"), "fn build_handoff_script("),
        ("ssh/client.rs", include_str!("../../ssh/client.rs"), "fn with_binary("),
        ("harness/guardrails.rs", include_str!("../guardrails.rs"), "fn await_request("),
        ("browser/tests/mock.rs", include_str!("../../browser/tests/mock.rs"), "fn fail_next_with("),
        ("ssh/tests/mock.rs", include_str!("../../ssh/tests/mock.rs"), "fn set_probe_error("),
    ];
    for (file, src, needle) in checks {
        assert!(
            !src.contains(needle),
            "{file} must not retain dead function `{needle}` [A-06]"
        );
    }
}

