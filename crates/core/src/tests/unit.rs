use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::sync::watch;

use kernel::AppError;
use net::synthesize_model_spec;
use kernel::{EventSink, RunEvent};
use crate::run::LoopGuard;
use kernel::ToolCallRequest;
use crate::run::protocol_helpers::{build_claude_message_content, build_openai_message_content};
use crate::tools::spec::{build_claude_tools, build_openai_tools};
use crate::run::PreparedRun;
use super::{read_http_request, setup_runner_with_gateway};
use net::ThinkStreamParser;
use kernel::{Attachment, RunPhase, RetryMessageRequest, SendMessageRequest, Store};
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
    let (store, runner) =
        setup_runner_with_gateway("https://api.openai.com/v1".to_string(), 1, 10.0);
    let conv = store
        .create_conversation(Some("Sync Guard".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

    let send_err = runner
        .spawn_send_message(
            SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "Hello outside runtime".to_string(),
                model: Some("gpt-4.1".to_string()),
                skill_id: None,
                attachments: vec![],
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
            },
            Arc::clone(&sink),
        )
        .expect_err("must return typed error outside Tokio runtime");
    assert!(matches!(send_err, AppError::Internal(_)));

    // Confirm no orphan message nodes were persisted when runtime guard fails.
    let view = store.get_tree_view(&conv.id).expect("tree view");
    assert!(view.nodes.is_empty());

    let retry_err = runner
        .spawn_retry_message(
            RetryMessageRequest {
                conversation_id: conv.id,
                target_assistant_id: "non-existent".to_string(),
                model: "gpt-4.1".to_string(),
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None,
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

    let (store, runner) =
        setup_runner_with_gateway("https://api.example.com/v1".to_string(), 0, 10.0);
    let conv = store
        .create_conversation(Some("S-03 Test".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");
    let (cancel_tx, cancel_rx) = watch::channel(false);
    let _keep_tx = cancel_tx;
    let mut prepared = PreparedRun {
        run_id: "run-s03".to_string(),
        parent_run_id: None,
        role: None,
        conversation_id: conv.id,
        assistant_message_id: "msg-s03".to_string(),
        model_id: "gpt-4.1".to_string(),
        skill_id: None,
        enable_thinking: false,
        reasoning_effort: kernel::ReasoningEffort::Default,
        enable_browser: true,
        direct_delegations: Vec::new(),
        preload_skills: Vec::new(),
        should_refine_title: false,
        cancel_rx,
        enqueued_at: std::time::Instant::now(),
    };
    let tc = ToolCallRequest {
        id: "call_eval_1".to_string(),
        name: "ego_browser_run".to_string(),
        arguments: r#"{"actions":[{"type":"eval_js","script":"document.title"}]}"#.to_string(),
    };
    let events = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
    let events_clone = Arc::clone(&events);
    let sink = move |ev: RunEvent| {
        events_clone.lock().unwrap().push(ev);
    };

    let empty_palaces: Vec<String> = Vec::new();
    let empty_kw = std::collections::HashSet::new();
    let mut tool_ctx = crate::tools::browser_ssh::ToolExecContext {
        store: runner.store.as_ref(),
        browser: runner.browser.as_ref(),
        approvals: runner.approvals.as_ref(),
        ssh: runner.ssh.as_ref(),
        memory_store: None,
        embedder: None,
        plugin_host: None,
        plugin_snapshot: None,
        plugin_guard_policy: None,
        mounted_palace_ids: &empty_palaces,
        keyword_only_palaces: &empty_kw,
        tainted_by_untrusted: false,
        untrusted_sources: &[],
        run_id: &prepared.run_id,
        conversation_id: &prepared.conversation_id,
        message_id: &prepared.assistant_message_id,
        browser_space_override: None,
        browser_page_label: None,
        cancel_rx: &mut prepared.cancel_rx,
    };
    let res = tool_ctx.run_browser_tool(&tc, &sink).await;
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
    let (store, runner) =
        setup_runner_with_gateway("https://api.example.com/v1".to_string(), 0, 10.0);
    let conv = store
        .create_conversation(Some("R-01 Pre-Compile".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");
    let (_started, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "hello".to_string(),
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            attachments: Vec::new(),
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare");
    store.delete_conversation(&conv.id).expect("delete conv");

    let events = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
    let events_clone = Arc::clone(&events);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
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
        .filter(|ev| matches!(ev, RunEvent::Error(p) if p.terminal))
        .count();
    let failed_phases = recorded
        .iter()
        .filter(|ev| matches!(ev, RunEvent::Phase(p) if p.phase == RunPhase::Failed))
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
            Some(RunEvent::Phase(p)) if p.phase == RunPhase::Failed
        ),
        "Failed phase must be the final event emitted on early failure"
    );

    // Case 2: `finalize_completed` failure when conversation is deleted mid-stream.
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let (store2, runner2) =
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
            skill_id: None,
            attachments: Vec::new(),
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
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

    let events2 = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
    let events2_clone = Arc::clone(&events2);
    let sink2: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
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
            .filter(|ev| matches!(ev, RunEvent::Error(p) if p.terminal))
            .count(),
        1,
        "finalize_completed error must emit exactly one terminal Error event"
    );
    assert!(
        matches!(
            recorded2.last(),
            Some(RunEvent::Phase(p)) if p.phase == RunPhase::Failed
        ),
        "finalize_completed error must end with Failed phase"
    );

    // Case 3: Already-handled error (empty API key) must not duplicate terminal events.
    let (store3, runner3) =
        setup_runner_with_gateway("http://127.0.0.1:1/v1".to_string(), 0, 10.0);
    let mut cfg3 = store3.get_config().expect("cfg3");
    cfg3.api_key = String::new();
    cfg3.has_api_key = false;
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
            skill_id: None,
            attachments: Vec::new(),
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare3");
    let events3 = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
    let events3_clone = Arc::clone(&events3);
    let sink3: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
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
            .filter(|ev| matches!(ev, RunEvent::Error(p) if p.terminal))
            .count(),
        1,
        "handled error must not emit duplicate terminal Error events"
    );
    assert_eq!(
        recorded3
            .iter()
            .filter(|ev| matches!(ev, RunEvent::Phase(p) if p.phase == RunPhase::Failed))
            .count(),
        1,
        "handled error must not emit duplicate Failed Phase events"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spawn_send_message_defers_fast_fail_terminal_events_past_return() {
    let (store, runner) =
        setup_runner_with_gateway("https://api.example.com/v1".to_string(), 0, 10.0);
    let mut cfg = store.get_config().expect("cfg");
    cfg.api_key = String::new();
    cfg.has_api_key = false;
    store.save_config(&cfg).expect("save empty api_key");
    let conv = store
        .create_conversation(Some("R-01 Spawn Defer".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");

    let events = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
    let terminal_notify = Arc::new(tokio::sync::Notify::new());
    let events_clone = Arc::clone(&events);
    let notify_clone = Arc::clone(&terminal_notify);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        let is_failed =
            matches!(&ev, RunEvent::Phase(p) if p.phase == RunPhase::Failed);
        events_clone.lock().unwrap().push(ev);
        if is_failed {
            notify_clone.notify_one();
        }
    });

    let (started, start_gate) = runner
        .spawn_send_message_gated(
            SendMessageRequest {
                conversation_id: conv.id,
                parent_id: None,
                content: "trigger fast fail".to_string(),
                model: Some("gpt-4.1".to_string()),
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
            },
            sink,
        )
        .expect("spawn_send_message_gated should return RunStartedResponse");

    // Simulate IPC response marshalling/delivery window on the caller thread before
    // releasing the explicit start gate (zero artificial sleep on the send hot path).
    std::thread::sleep(Duration::from_millis(2));
    {
        let immediate = events.lock().unwrap();
        assert!(
            !immediate.iter().any(|ev| {
                matches!(ev, RunEvent::Error(p) if p.terminal)
                    || matches!(ev, RunEvent::Phase(p) if p.phase == RunPhase::Failed)
            }),
            "spawn_send_message_gated must hold fast-fail terminal events until start_gate is released"
        );
    }

    let released_at = std::time::Instant::now();
    start_gate.release();

    tokio::time::timeout(Duration::from_secs(2), terminal_notify.notified())
        .await
        .expect("terminal Failed phase must arrive asynchronously");
    assert!(
        released_at.elapsed() < Duration::from_millis(100),
        "terminal Failed phase should fire promptly once start_gate releases"
    );

    let recorded = events.lock().unwrap().clone();
    assert_eq!(
        recorded
            .iter()
            .filter(|ev| matches!(ev, RunEvent::Error(p) if p.terminal && p.run_id == started.run_id))
            .count(),
        1,
        "must emit exactly one terminal Error event for the spawned run"
    );
    assert_eq!(
        recorded
            .iter()
            .filter(|ev| matches!(ev, RunEvent::Phase(p) if p.phase == RunPhase::Failed && p.run_id == started.run_id))
            .count(),
        1,
        "must emit exactly one Failed Phase event for the spawned run"
    );
    assert!(
        matches!(
            recorded.last(),
            Some(RunEvent::Phase(p)) if p.phase == RunPhase::Failed && p.run_id == started.run_id
        ),
        "Failed phase must be the final event emitted for the spawned run"
    );
}

#[test]
fn a05_production_driver_and_runner_sources_contain_no_mock_structs() {
    for (name, src) in [
        ("browser/ego_lite.rs", include_str!("../../../drivers/src/ego/ego_lite.rs")),
        ("ssh/client.rs", include_str!("../../../drivers/src/ssh/client.rs")),
        ("harness/runner.rs", include_str!("../run/runner.rs")),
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
        ("harness/runner.rs", include_str!("../run/runner.rs"), "fn with_client("),
        ("browser/script.rs", include_str!("../../../drivers/src/ego/script.rs"), "fn build_handoff_script("),
        ("ssh/client.rs", include_str!("../../../drivers/src/ssh/client.rs"), "fn with_binary("),
        ("harness/guardrails.rs", include_str!("../guard/guardrails.rs"), "fn await_request("),
        ("browser/tests/mock.rs", include_str!("../../../drivers/src/ego/tests/mock.rs"), "fn fail_next_with("),
        ("ssh/tests/mock.rs", include_str!("../../../drivers/src/ssh/tests/mock.rs"), "fn set_probe_error("),
    ];
    for (file, src, needle) in checks {
        assert!(
            !src.contains(needle),
            "{file} must not retain dead function `{needle}` [A-06]"
        );
    }
}



// --- Migrated core unit tests (token estimator, RAG, SSH manager) ---
use crate::context::calculate_token_budget;
use kernel::{estimate_tokens, BrowserAction, RiskCategory};
use net::find_model;

#[test]
fn token_estimator_and_shared_dto_serialization() {
    assert_eq!(estimate_tokens(""), 0);
    assert_eq!(estimate_tokens("   "), 0);
    assert!(estimate_tokens("hello world") >= 3);
    assert!(estimate_tokens("人工智能桌面工作区") >= 9);

    let budget = calculate_token_budget("sys", "rules", Some("preset"), None, &[], 1000);
    assert_eq!(budget.context_window, 1000);
    assert!(budget.utilization_pct > 0.0);

    // Verify camelCase & snake_case DTO contracts and known metadata lookup
    assert!(find_model("claude-sonnet-4").is_some_and(|m| !m.is_estimated));
    assert!(find_model("unknown-live-model").is_none());
    let risk_json = serde_json::to_string(&RiskCategory::CaptchaOr2fa).expect("serialize risk");
    assert_eq!(risk_json, "\"captcha_or_2fa\"");

    let action = BrowserAction::Snapshot {
        max_chars: Some(4000),
    };
    let action_json = serde_json::to_string(&action).expect("serialize action");
    assert!(action_json.contains("\"type\":\"snapshot\""));

    let err_json = serde_json::to_string(&kernel::AppError::NotFound("conv-1".to_string()))
        .expect("serialize AppError");
    assert!(err_json.contains("\"code\":\"STO-404\""));
    assert!(err_json.contains("\"class\":\"user_fixable\""));

    let ssh_risk_json =
        serde_json::to_string(&RiskCategory::HighRiskSsh).expect("serialize high_risk_ssh");
    assert_eq!(ssh_risk_json, "\"high_risk_ssh\"");

    let loop_err_json = serde_json::to_string(&kernel::AppError::LoopBroken("stuck".to_string()))
        .expect("serialize loop_broken");
    assert!(loop_err_json.contains("\"code\":\"RUN-508\""));
}

#[test]
fn rag_rrf_mmr_and_utf8_offload() {
    use crate::context::store_large_output;
    use crate::context::{mmr_select, rrf_fuse};
    use kernel::{MemoryEntry, MemorySearchHit, MemorySource};

    let make_hit = |id: &str, content: &str, tokens: usize, score: f32, vec: Vec<f32>| {
        MemorySearchHit {
            entry: MemoryEntry {
                id: id.to_string(),
                palace_id: "palace-test".to_string(),
                room: "kb".to_string(),
                content: content.to_string(),
                source: MemorySource::ExplicitUser,
                conversation_id: None,
                message_id: None,
                created_at: String::new(),
            },
            tokens,
            score,
            vec,
        }
    };

    let list_a = vec![
        make_hit(
            "doc-1",
            "Rust tokio async cancellation guide",
            40,
            0.9,
            vec![1.0, 0.0],
        ),
        make_hit(
            "doc-2",
            "SQLite WAL concurrency patterns",
            50,
            0.7,
            vec![0.0, 1.0],
        ),
    ];
    let list_b = vec![
        make_hit(
            "doc-2",
            "SQLite WAL concurrency patterns",
            50,
            0.95,
            vec![0.0, 1.0],
        ),
        make_hit(
            "doc-1-dup",
            "Rust tokio async cancellation guide duplicate",
            40,
            0.85,
            vec![1.0, 0.0],
        ),
    ];

    let fused = rrf_fuse(&[list_a, list_b], 60.0, 10);
    assert_eq!(fused.len(), 3);
    // doc-2 appears in both lists (rank 2 + rank 1) so it should rank first
    assert_eq!(fused[0].entry.id, "doc-2");

    // Budget of 95 fits doc-2 (50) + one of the 40-token docs, preferring diversity
    let selected = mmr_select(&fused, 0.6, 95);
    assert_eq!(selected.len(), 2);
    let total_tokens: usize = selected.iter().map(|d| d.tokens).sum();
    assert!(total_tokens <= 95);

    // UTF-8 CJK char-safe offload
    let cjk_payload = "日志头部信息：系统运行正常。".repeat(30);
    let (summary, offloaded) = store_large_output("ref_test_01", &cjk_payload, 80);
    assert!(offloaded);
    assert!(summary.contains("fetch_ref(\"ref_test_01\")"));

    let (small, small_offloaded) = store_large_output("ref_small", "short output", 80);
    assert!(!small_offloaded);
    assert_eq!(small, "short output");
}


#[tokio::test]
async fn ssh_manager_crud_connect_and_auto_offload() {
    use std::sync::Arc;
    use kernel::{SshDriver, SshHostConfig, SshHostState, SshRawOutput, Store};
    use drivers::MockSshExecutor;
    use crate::tools::SshManager;

    let sqlite = Arc::new(store::SqliteStore::open_in_memory().expect("in-memory store"));
    let store: Arc<dyn Store> = sqlite.clone();
    let mock = Arc::new(MockSshExecutor::new());
    let mgr = SshManager::new(Arc::clone(&store), mock.clone() as Arc<dyn SshDriver>);

    // Fresh storage must start with zero SSH hosts ([T-02]); create test fixture explicitly.
    assert!(mgr.list_profiles().await.expect("list initial profiles").is_empty());
    mgr.save_profile(&SshHostConfig {
        id: "prod-app-01".to_string(),
        alias: "prod-app-01".to_string(),
        label: "prod-app-01".to_string(),
        read_only_mode: true,
        updated_at: String::new(),
    })
    .await
    .expect("save test ssh profile");

    let profiles = mgr.list_profiles().await.expect("list profiles");
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].id, "prod-app-01");
    assert_eq!(profiles[0].state, SshHostState::Disconnected);

    // Connect in readonly mode
    let connected = mgr
        .connect_profile("prod-app-01", true)
        .await
        .expect("connect readonly");
    assert_eq!(connected.state, SshHostState::Connected);
    assert!(connected.read_only_mode);

    // Execute large output -> auto-offloaded to SQLite offloaded_refs
    let huge_log = "2026-11-30 INFO worker healthy\n".repeat(200);
    mock.set_next_output(SshRawOutput {
        exit_code: 0,
        stdout: huge_log.clone(),
        stderr: String::new(),
        duration_ms: 42,
    });

    let exec = mgr
        .execute_command_for_conversation(None, "prod-app-01", "journalctl -n 200", 300, None)
        .await
        .expect("exec ssh");
    let ref_id = exec
        .stored_output_id
        .as_deref()
        .expect("oversized stdout offloaded");
    assert!(exec.stdout.contains(&format!("fetch_ref(\"{ref_id}\")")));

    let fetched = store.get_stored_output(ref_id).expect("fetch offloaded ref");
    assert!(fetched.content.contains(&huge_log));
    assert_eq!(store.count_stored_outputs().expect("count refs"), 1);

    // Disconnect
    let disconnected = mgr
        .disconnect_profile("prod-app-01")
        .await
        .expect("disconnect");
    assert_eq!(disconnected.state, SshHostState::Disconnected);
}

#[tokio::test]
async fn r11_runner_records_ordered_run_trace_events_with_error_codes() {
    let (store, runner) =
        setup_runner_with_gateway("https://api.example.com/v1".to_string(), 0, 10.0);
    let mut cfg = store.get_config().expect("cfg");
    cfg.api_key = String::new();
    cfg.has_api_key = false;
    store.save_config(&cfg).expect("clear api key");

    let conv = store
        .create_conversation(Some("Trace Test".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");
    let (started, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "hello".to_string(),
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare");

    let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
    let err = runner
        .execute_run(prepared, sink)
        .await
        .expect_err("missing API key must fail");
    assert_eq!(err.code(), "NET-001");

    let traces = store
        .list_run_trace(Some(&started.run_id), None, 50)
        .expect("list run trace");
    assert!(
        traces.len() >= 2,
        "expected run_start and config_error trace events, got: {traces:?}"
    );
    assert_eq!(traces[0].event, "run_start");
    assert_eq!(traces[0].seq, 1);
    assert_eq!(traces[1].event, "config_error");
    assert_eq!(traces[1].error_code.as_deref(), Some("NET-001"));
    assert_eq!(traces[1].phase, "failed");
}
