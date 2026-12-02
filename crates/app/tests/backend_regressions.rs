//! Regression tests for Track 2 audit hardening fixes:
//! 1. `save_workflow_plan` aligns read-only `PermissionMode::Plan` even with steps;
//!    `Verify` routes `PermissionVerdict::Ask` through `AskGate` (approve & deny paths).
//! 2. Unbound terminal `AllowSessionPrefix` key consistency (`"terminal"`) +
//!    `delete_conversation` clears session prefixes.
//! 3. `scheduler::execute_schedule_job_with_timeout` cancels orphan runs on timeout.
//! 4. `spawn_background_event_forwarder` forwards `BackgroundTaskUpdated`,
//!    `AskRequired`, `AskResolved`, `Done`, and `Error` (and NOT `Delta`).
//! 5. `concurrency.rs` FIFO same-turn `[workspace_read_file, workspace_write_file]`,
//!    `runner.rs` `request_capability` refresh retains `workspace_*`,
//!    `strict_grounding` audits full `total_content` + emits `AttemptReset`,
//!    and `sub_run.rs` injects `AGENTS.md`, shares parent `RunGroundingLedger`,
//!    tracks `BackgroundTaskKind::SubAgent` without clobbering parent `Phase`,
//!    and supports direct `<1s` `CancelBackgroundTask("sub:<id>")`.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;

use app::scheduler::execute_schedule_job_with_timeout;
use app::AppContext;
use kernel::{
    AskDecision, AskKind, AskRequest, AskResolvedPayload, BackgroundTaskKind, BackgroundTaskStatus,
    EventSink, GlobalConfig, PermissionMode, RiskCategory, RunDeltaPayload, RunDonePayload,
    RunErrorPayload, RunEvent, ScheduleJob, ScheduleTrigger, SendMessageRequest,
    TerminalExecRequest, TokenBudget, TokenUsage, WorkflowPlanStep, WorkflowStage, WorkflowState,
    DEFAULT_MODEL_ID,
};
use serde_json::{json, Value};
use tempfile::tempdir;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};

/// Real application wired to the loopback Responses gateway, with the run policy this file exercises.
fn application(data: &Path, listener: &TcpListener, strict_grounding: bool) -> Arc<AppContext> {
    let ctx = support::context(
        data,
        listener.local_addr().expect("gateway address"),
        "temporary-test-value",
    );
    let mut cfg: GlobalConfig = ctx.store.get_config().expect("get config");
    cfg.default_permission_mode = PermissionMode::Yolo;
    cfg.strict_grounding = strict_grounding;
    ctx.store.save_config(&cfg).expect("save config");
    Arc::new(ctx)
}

fn call(call_id: &str, name: &str, arguments: Value) -> Value {
    json!({"type":"function_call","status":"completed","id":format!("fc_{call_id}"),
        "call_id":call_id,"name":name,"arguments":arguments.to_string()})
}

/// One completed Responses turn carrying optional assistant text followed by several function calls.
fn turn(id: &str, text: Option<&str>, calls: Vec<Value>) -> String {
    let mut output = text
        .map(|t| responses::message(t)[0].clone())
        .into_iter()
        .collect::<Vec<_>>();
    output.extend(calls);
    responses::completed(id, Value::Array(output))
}

fn text_turn(id: &str, text: &str) -> String {
    responses::streamed(id, "", &[text], None)
}

/// Accept one Responses request, send stream headers, and never produce an event until stopped.
async fn hold_open(listener: &TcpListener, stop: &AtomicBool) -> Value {
    let (socket, request) = responses::accept(listener).await;
    hold(socket, stop).await;
    request.body
}

async fn hold(mut socket: TcpStream, stop: &AtomicBool) {
    socket
        .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n")
        .await
        .expect("stream headers");
    let start = Instant::now();
    while !stop.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(10) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn tool_names(body: &Value) -> Vec<String> {
    body["tools"]
        .as_array()
        .map(|tools| {
            tools
                .iter()
                .filter_map(|t| t["name"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn item_text(item: &Value) -> String {
    item["content"]
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default()
}

fn tool_output<'a>(body: &'a Value, call_id: &str) -> Option<&'a str> {
    body["input"]
        .as_array()?
        .iter()
        .find(|i| i["type"] == "function_call_output" && i["call_id"] == call_id)
        .and_then(|i| i["output"].as_str())
}

fn send(conversation_id: &str, content: &str) -> SendMessageRequest {
    SendMessageRequest {
        conversation_id: conversation_id.to_string(),
        parent_id: None,
        content: content.to_string(),
        model: Some(DEFAULT_MODEL_ID.to_string()),
        skill_id: None,
        attachments: Vec::new(),
        enable_thinking: false,
        enable_browser: false,
        reasoning_effort: None,
        direct_delegations: Vec::new(),
        preload_skills: Vec::new(),
    }
}

#[test]
fn workflow_save_aligns_plan_mode_verify_uses_ask_gate_and_unbound_terminal_prefix_matches() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio current_thread runtime");

    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let ctx = Arc::new(AppContext::open_in_memory().expect("open AppContext"));
        let noop_sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

        // Start conversation in Auto mode
        let conv = ctx
            .create_conversation(Some("Plan Align".to_string()), None, None)
            .expect("create conv");
        ctx.store
            .update_conversation_permission(&conv.id, PermissionMode::Yolo)
            .expect("set yolo");
        ctx.bind_workspace(&conv.id, Some(&dir.path().to_string_lossy()))
            .expect("bind workspace");

        // 1. SaveWorkflowPlan WITH steps must STILL align conversation permission to Plan (read-only)
        let saved = ctx
            .save_workflow_plan(WorkflowState {
                conversation_id: conv.id.clone(),
                stage: WorkflowStage::Plan,
                summary: "Verify AskGate".to_string(),
                steps: vec![WorkflowPlanStep {
                    id: "s1".to_string(),
                    title: "Run check".to_string(),
                    done: false,
                    verify_cmd: Some("echo ask-gate-verified".to_string()),
                    ..Default::default()
                }],
                ..Default::default()
            })
            .expect("save plan");
        assert_eq!(saved.stage, WorkflowStage::AwaitingApproval);
        let reloaded = ctx.store.get_conversation(&conv.id).expect("reload conv");
        assert_eq!(
            reloaded.permission_mode,
            PermissionMode::Plan,
            "save_workflow_plan with steps must align conversation to read-only Plan mode"
        );

        // 2. Approve upgrades from Plan -> Supervised (default_permission_mode)
        let approved = ctx
            .approve_workflow_plan(&conv.id, None)
            .await
            .expect("approve plan");
        assert_eq!(approved.stage, WorkflowStage::Execute);
        let after_approve = ctx.store.get_conversation(&conv.id).expect("after approve");
        assert_eq!(after_approve.permission_mode, PermissionMode::Collaborate);

        // 3. Verify in Supervised mode routes PermissionVerdict::Ask through AskGate
        let ask_count = Arc::new(AtomicUsize::new(0));
        let ask_count_c = Arc::clone(&ask_count);
        let ctx_c = Arc::clone(&ctx);
        let approve_sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::AskRequired(req) = ev {
                ask_count_c.fetch_add(1, Ordering::SeqCst);
                let prefix = req
                    .matched_snippet
                    .clone()
                    .unwrap_or_else(|| "echo".to_string());
                let noop: Arc<dyn EventSink> = Arc::new(|_e: RunEvent| {});
                let _ok = ctx_c.resolve_ask_with_decision(
                    &req.request_id,
                    true,
                    None,
                    Some(AskDecision::AllowSessionPrefix { prefix }),
                    noop.as_ref(),
                );
            }
        });
        let verified = ctx
            .advance_workflow_stage_async(&conv.id, WorkflowStage::Verify, approve_sink)
            .await
            .expect("verify stage");
        assert_eq!(ask_count.load(Ordering::SeqCst), 1);
        assert!(verified.steps[0].done);
        assert!(verified
            .verified_commands
            .iter()
            .any(|c| c.contains("echo ask-gate-verified")));
        assert!(
            !ctx.approval_gate
                .session_allowed_prefixes(&conv.id)
                .is_empty(),
            "AllowSessionPrefix must record prefix under conversation_id"
        );

        // 4. delete_conversation clears session prefixes
        ctx.delete_conversation(&conv.id)
            .await
            .expect("delete conv");
        assert!(
            ctx.approval_gate
                .session_allowed_prefixes(&conv.id)
                .is_empty(),
            "delete_conversation must clear session allowed prefixes"
        );

        // 5. Unbound terminal rejects arbitrary cwd (GRD-034) and shares "terminal" session key
        let rejected_cwd = ctx
            .execute_terminal_command(
                TerminalExecRequest {
                    exec_id: None,
                    conversation_id: None,
                    cwd: Some(dir.path().to_string_lossy().to_string()),
                    command: "echo should-reject".to_string(),
                    timeout_secs: Some(10),
                },
                Arc::clone(&noop_sink),
            )
            .await
            .expect_err("unbound terminal with arbitrary cwd must be rejected");
        assert_eq!(rejected_cwd.code(), "GRD-034");

        let unbound_asks = Arc::new(AtomicUsize::new(0));
        let unbound_asks_c = Arc::clone(&unbound_asks);
        let ctx_u = Arc::clone(&ctx);
        let unbound_sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::AskRequired(req) = ev {
                assert_eq!(req.conversation_id, "terminal");
                unbound_asks_c.fetch_add(1, Ordering::SeqCst);
                let prefix = req
                    .matched_snippet
                    .clone()
                    .unwrap_or_else(|| "echo".to_string());
                let noop: Arc<dyn EventSink> = Arc::new(|_e: RunEvent| {});
                let _ok = ctx_u.resolve_ask_with_decision(
                    &req.request_id,
                    true,
                    None,
                    Some(AskDecision::AllowSessionPrefix { prefix }),
                    noop.as_ref(),
                );
            }
        });
        let r1 = ctx
            .execute_terminal_command(
                TerminalExecRequest {
                    exec_id: None,
                    conversation_id: None,
                    cwd: None,
                    command: "echo unbound-1 first".to_string(),
                    timeout_secs: Some(10),
                },
                Arc::clone(&unbound_sink),
            )
            .await
            .expect("first unbound exec");
        assert_eq!(r1.exit_code, 0);
        assert_eq!(unbound_asks.load(Ordering::SeqCst), 1);

        // Second matching-prefix command with conversation_id: None must NOT prompt again
        let r2 = ctx
            .execute_terminal_command(
                TerminalExecRequest {
                    exec_id: None,
                    conversation_id: None,
                    cwd: None,
                    command: "echo unbound-1 second".to_string(),
                    timeout_secs: Some(10),
                },
                noop_sink,
            )
            .await
            .expect("second unbound exec without prompt");
        assert_eq!(r2.exit_code, 0);
        assert_eq!(unbound_asks.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn scheduler_timeout_cancels_orphan_run_and_desktop_forwarder_delivers_scheduler_events() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio current_thread runtime");

    rt.block_on(async {
        let data = tempdir().expect("data tempdir");
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind hanging gateway");
        let ctx = application(data.path(), &listener, false);

        // 1. Desktop background event forwarder delivers BackgroundTaskUpdated,
        //    AskRequired, AskResolved, Done, Error — and drops Delta
        let received = Arc::new(Mutex::new(Vec::<&'static str>::new()));
        let rec_c = Arc::clone(&received);
        let desktop_sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            rec_c.lock().expect("lock").push(ev.event_name());
        });
        ctx.spawn_background_event_forwarder(desktop_sink);
        tokio::task::yield_now().await;

        let bcast = ctx.broadcast_sink();
        bcast.emit(RunEvent::Delta(RunDeltaPayload {
            run_id: "r1".to_string(),
            conversation_id: "c1".to_string(),
            message_id: "m1".to_string(),
            delta: "ignored".to_string(),
            seq: Some(1),
        }));
        bcast.emit(RunEvent::AskRequired(AskRequest {
            request_id: "req-1".to_string(),
            conversation_id: "c1".to_string(),
            space_id: None,
            kind: AskKind::GuardAction,
            category: RiskCategory::ExternalSubmit,
            summary: "approve?".to_string(),
            why_asked: "policy".to_string(),
            rule_id: None,
            rule_layer: None,
            matched_snippet: None,
            merged_items: Vec::new(),
            target_url: None,
            actions_preview: Vec::new(),
            created_at: String::new(),
        }));
        bcast.emit(RunEvent::AskResolved(AskResolvedPayload {
            request_id: "req-1".to_string(),
            approved: true,
            note: None,
        }));
        bcast.emit(RunEvent::Done(RunDonePayload {
            run_id: "r1".to_string(),
            conversation_id: "c1".to_string(),
            message_id: "m1".to_string(),
            usage: Some(TokenUsage {
                prompt_tokens: Some(10),
                completion_tokens: Some(5),
                total_tokens: Some(15),
                cost_usd: Some(0.0),
                cached_tokens: None,
                reasoning_tokens: None,
            }),
            balance_usd: 0.0,
            budget: TokenBudget {
                system_protocol_tokens: 0,
                global_rules_tokens: 0,
                skill_tokens: 0,
                history_tokens: 0,
                muted_saved_tokens: 0,
                compacted_saved_tokens: 0,
                active_compactions_count: 0,
                summary_tokens: 0,
                rag_tokens: 0,
                stored_outputs_count: 0,
                total_context_tokens: 0,
                context_window: 128_000,
                utilization_pct: 0.0,
                reported_context_tokens: None,
                trailing_estimate_tokens: 0,
                window_is_estimated: false,
                last_request_cache: None,
                superseded_compaction_ids: Vec::new(),
            },
            reasoning_duration_ms: None,
            grounding_warnings: Vec::new(),
            seq: Some(2),
            terminal: true,
        }));
        bcast.emit(RunEvent::Error(RunErrorPayload {
            run_id: "r1".to_string(),
            conversation_id: "c1".to_string(),
            message_id: "m1".to_string(),
            message: "boom".to_string(),
            retry_attempt: None,
            terminal: true,
            error_code: Some("SCH-011".to_string()),
            source_file: None,
            source_line: None,
            module_path: None,
            seq: Some(3),
            error_class: None,
        }));
        tokio::time::sleep(Duration::from_millis(50)).await;
        let names = received.lock().expect("lock").clone();
        assert!(names.contains(&"ask:required"));
        assert!(names.contains(&"ask:resolved"));
        assert!(names.contains(&"run:done"));
        assert!(names.contains(&"run:error"));
        assert!(!names.contains(&"run:delta"));

        // 2. Scheduler timeout cancels the underlying RunEngine run (no orphan run)
        let stop_server = Arc::new(AtomicBool::new(false));
        let stop_c = Arc::clone(&stop_server);
        let server_handle = tokio::spawn(async move { hold_open(&listener, &stop_c).await });

        let job = ctx
            .store
            .save_schedule_job(&ScheduleJob {
                id: String::new(),
                name: "Timeout Cancel Job".to_string(),
                prompt: "hang forever".to_string(),
                trigger: ScheduleTrigger::Interval { secs: 60 },
                enabled: true,
                conversation_id: None,
                model: Some(DEFAULT_MODEL_ID.to_string()),
                timeout_secs: None,
                skill_id: None,
                role_id: None,
                tags: Vec::new(),
                next_run_at: Some("2026-01-01T00:00:00Z".to_string()),
                last_run_at: None,
                last_status: None,
                run_count: 0,
                updated_at: String::new(),
            })
            .expect("save schedule job");

        let started = Instant::now();
        let rec = execute_schedule_job_with_timeout(
            &ctx,
            &job.id,
            "manual",
            None,
            Duration::from_millis(250),
        )
        .await
        .expect("schedule timeout returns record");
        assert_eq!(rec.status, "timed_out");
        assert_eq!(rec.error_code.as_deref(), Some("SCH-011"));
        assert!(started.elapsed() < Duration::from_secs(2));

        // Wait briefly for cancelled run to unwind and exit `active_runs`
        let run_id = rec.run_id.expect("run_id recorded");
        let mut exited = false;
        for _ in 0..30 {
            if !ctx.runner.cancel_run(&run_id) {
                exited = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        assert!(
            exited,
            "Timed-out scheduled run must be cancelled and removed from active_runs"
        );
        stop_server.store(true, Ordering::SeqCst);
        let held = tokio::time::timeout(Duration::from_secs(2), server_handle)
            .await
            .expect("the timed-out run reached the gateway")
            .expect("hanging gateway task");
        assert!(
            held["input"]
                .as_array()
                .expect("Responses input")
                .iter()
                .any(|i| item_text(i).contains("hang forever")),
            "the held Responses stream must belong to the scheduled job's run"
        );
    });
}

#[test]
fn runner_concurrency_fifo_capability_refresh_and_strict_grounding_attempt_reset() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio current_thread runtime");

    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        fs::write(dir.path().join("AGENTS.md"), "PROJECT_ANCHOR_MARKER_V041\n")
            .expect("write AGENTS.md");
        fs::write(dir.path().join("target.txt"), "before\n").expect("write target.txt");

        // Turn 1: ungrounded claim text plus [workspace_read_file, workspace_write_file] in the SAME
        //         turn, AND request_capability(browser) to trigger a tool refresh.
        let turn1 = turn("resp_turn1", Some("All tests passed!"), vec![
            call("call_read", "workspace_read_file", json!({"path":"target.txt"})),
            call("call_write", "workspace_write_file", json!({"path":"target.txt","content":"after\n"})),
            call("call_cap", "request_capability",
                json!({"capability":"browser","reason":"verify refresh retains workspace tools"})),
        ]);
        // Turn 2: no tool calls, benign text "Done." -> strict_grounding MUST STILL catch
        //         "All tests passed!" from Turn 1 in full `total_content` and emit AttemptReset.
        let turn2 = text_turn("resp_turn2", " Done.");
        // Turn 3 (after strict retry): honest response stating tests were not run.
        let turn3 = text_turn("resp_turn3", "Updated `target.txt`. Did not run tests.");

        let data = tempdir().expect("data tempdir");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind scripted gateway");
        let ctx = application(data.path(), &listener, true);
        let (captured_reqs, gateway) = responses::scripted(listener, vec![turn1, turn2, turn3]);

        let conv = ctx
            .create_conversation(Some("Runner Fixes".to_string()), Some(DEFAULT_MODEL_ID.to_string()), None)
            .expect("create conv");
        ctx.bind_workspace(&conv.id, Some(&dir.path().to_string_lossy()))
            .expect("bind workspace");

        let events = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
        let ev_c = Arc::clone(&events);
        let ctx_c = Arc::clone(&ctx);
        let done_notify = Arc::new(tokio::sync::Notify::new());
        let done_c = Arc::clone(&done_notify);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::AskRequired(ref req) = ev {
                let noop: Arc<dyn EventSink> = Arc::new(|_e: RunEvent| {});
                let _ok = ctx_c.resolve_ask_with_decision(
                    &req.request_id,
                    true,
                    None,
                    Some(AskDecision::ApproveOnce),
                    noop.as_ref(),
                );
            }
            let is_done = matches!(ev, RunEvent::Done(_) | RunEvent::Error(_));
            ev_c.lock().expect("lock").push(ev);
            if is_done {
                done_c.notify_one();
            }
        });

        let _started = ctx
            .send_message(send(&conv.id, "Edit target.txt and check tools"), sink)
            .expect("send message");

        tokio::time::timeout(Duration::from_secs(5), done_notify.notified())
            .await
            .expect("run finishes");
        tokio::time::timeout(Duration::from_secs(2), gateway)
            .await
            .expect("all scripted turns were requested")
            .expect("gateway task");

        // 1. Same-turn [read, write] succeeded FIFO without GRD-040 race
        assert_eq!(
            fs::read_to_string(dir.path().join("target.txt")).expect("read target"),
            "after\n"
        );

        // 2. Request 2 (after request_capability refresh) STILL includes workspace_* tools!
        let reqs = captured_reqs.lock().expect("lock reqs").clone();
        assert_eq!(reqs.len(), 3, "expected 3 gateway turns (initial + refresh + strict retry)");
        let refreshed = tool_names(&reqs[1]);
        assert!(
            ["workspace_read_file", "workspace_write_file", "workspace_terminal_exec"]
                .iter()
                .all(|name| refreshed.iter().any(|t| t == name)),
            "request_capability tool refresh MUST retain workspace_* tools, got {refreshed:?}"
        );

        // 3. Strict grounding audited full total_content (catching Turn 1's claim on Turn 2),
        //    emitted AttemptReset(turn=2, attempt=2), and cleared warnings on Turn 3!
        let evs = events.lock().expect("lock events").clone();
        assert!(
            evs.iter()
                .any(|e| matches!(e, RunEvent::AttemptReset(p) if p.turn == 2 && p.attempt == 2)),
            "strict_grounding retry MUST emit AttemptReset(turn=2, attempt=2)"
        );
        let done_payload = evs
            .iter()
            .find_map(|e| match e {
                RunEvent::Done(p) => Some(p.clone()),
                _ => None,
            })
            .expect("Done payload emitted");
        assert!(
            done_payload.grounding_warnings.is_empty(),
            "honest post-retry response should have 0 warnings, got {:?}",
            done_payload.grounding_warnings
        );
    });
}

#[test]
fn sub_run_injects_project_context_shares_ledger_tracks_subagent_and_cancels_directly() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio current_thread runtime");

    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        fs::write(dir.path().join("AGENTS.md"), "SUB_RUN_ANCHOR_9981\n").expect("write AGENTS.md");
        fs::write(dir.path().join("existing.rs"), "fn main() {}\n").expect("write existing.rs");

        // Parent Turn 1 delegates to software_engineer ->
        // Sub-run Turn 1 attempts workspace_write_file on unread existing.rs (must hit GRD-040) ->
        // Sub-run Turn 2 reads then writes existing.rs (Read-Before-Edit via the shared ledger).
        let replies = vec![
            // Parent turn 1: delegate
            responses::tool_call("call_del", "delegate",
                &json!({"role":"software_engineer","task":"Update existing.rs"}).to_string()),
            // Sub-run turn 1: write unread existing.rs -> blocked with GRD-040
            responses::tool_call("sub_w1", "workspace_write_file",
                &json!({"path":"existing.rs","content":"fn main() { println!(\"v2\"); }\n"}).to_string()),
            // Sub-run turn 2: read then write existing.rs -> succeeds and records edit in SHARED parent ledger
            turn("resp_sub_rw", None, vec![
                call("sub_r1", "workspace_read_file", json!({"path":"existing.rs"})),
                call("sub_w2", "workspace_write_file",
                    json!({"path":"existing.rs","content":"fn main() { /* updated */ }\n"})),
            ]),
            // Sub-run turn 3: conclude
            text_turn("resp_sub_done", "Updated existing.rs successfully."),
            // Independent Verifier sub-run (auto-invoked for SoftwareEngineer): approve with M8 v2 JSON
            text_turn("resp_verifier", &json!({"passed":true,"criteria":[{"text":"Verified edit",
                "result":"met","checked":"existing.rs"}],"rework":""}).to_string()),
            // Parent turn 2: claims `existing.rs` was updated -> MUST pass parent Grounding Gate via shared ledger
            text_turn("resp_parent_done", "Updated `existing.rs` via delegated engineer."),
        ];
        let data = tempdir().expect("data tempdir");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind scripted gateway");
        let ctx = application(data.path(), &listener, false);
        let captured_reqs = Arc::new(Mutex::new(Vec::<Value>::new()));
        let stop_hang = Arc::new(AtomicBool::new(false));
        let (captured, stop) = (Arc::clone(&captured_reqs), Arc::clone(&stop_hang));
        // Scripted turns for the delegated run; the directly cancelled sub-run's request is held open.
        let gateway = tokio::spawn(async move {
            let mut replies = replies.into_iter();
            loop {
                let (socket, request) = responses::accept(&listener).await;
                if request.body.to_string().contains("hang until directly cancelled") {
                    hold(socket, &stop).await;
                    return request.body;
                }
                captured.lock().expect("capture request").push(request.body);
                let body = replies.next().expect("no more scripted turns for the delegated run");
                responses::reply(socket, "200 OK", "text/event-stream", &body).await;
            }
        });

        let conv = ctx
            .create_conversation(Some("SubAgent Wiring".to_string()), Some(DEFAULT_MODEL_ID.to_string()), None)
            .expect("create conv");
        ctx.bind_workspace(&conv.id, Some(&dir.path().to_string_lossy()))
            .expect("bind workspace");

        let events = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
        let ev_c = Arc::clone(&events);
        let done_notify = Arc::new(tokio::sync::Notify::new());
        let done_c = Arc::clone(&done_notify);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            let is_done = matches!(
                ev,
                RunEvent::Done(_) | RunEvent::Error(RunErrorPayload { terminal: true, .. })
            );
            ev_c.lock().expect("lock").push(ev);
            if is_done {
                done_c.notify_one();
            }
        });

        let started = ctx
            .send_message(send(&conv.id, "Delegate update of existing.rs"), sink)
            .expect("send message");

        tokio::time::timeout(Duration::from_secs(5), done_notify.notified())
            .await
            .expect("delegated run finishes");

        let reqs = captured_reqs.lock().expect("lock reqs").clone();
        assert!(reqs.len() >= 5, "expected at least 5 gateway turns, got {}", reqs.len());
        // 1. Sub-run request (reqs[1]) isolates `<untrusted_project_context layer="L4">` in a `role: "user"`
        //    input item, NEVER in the instructions or a system item (S-08 / M20 §1).
        let sub_payload = &reqs[1];
        let leaks = |c: &str| {
            c.contains(r#"<untrusted_project_context layer="L4">"#)
                || c.contains("</untrusted_project_context>")
                || c.contains("SUB_RUN_ANCHOR_9981")
        };
        let sub_items = sub_payload["input"].as_array().expect("sub Responses input");
        assert!(
            !leaks(sub_payload["instructions"].as_str().unwrap_or(""))
                && sub_items.iter().filter(|m| m["role"] == "system" || m["role"] == "developer")
                    .all(|m| !leaks(&item_text(m))),
            "S-08 violation: sub_run system prompt must never include project context"
        );
        let ctx_pos = sub_items.iter().position(|m| m["role"] == "user" && {
            let c = item_text(m);
            c.contains(r#"<untrusted_project_context layer="L4">"#) && c.contains("SUB_RUN_ANCHOR_9981")
        }).expect("sub_run role=user <untrusted_project_context layer=\"L4\">");
        let brief_pos = sub_items.iter().position(|m| m["role"] == "user" && {
            let c = item_text(m);
            !c.is_empty() && !c.starts_with("<untrusted_project_context")
        }).expect("sub_run brief");
        assert!(ctx_pos < brief_pos, "project context ({ctx_pos}) must precede brief ({brief_pos})");
        // 2. Sub-run Turn 1 unread write was rejected with GRD-040 (visible in reqs[2] tool result)
        let rejected = tool_output(&reqs[2], "sub_w1").expect("sub_w1 function_call_output in reqs[2]");
        assert!(
            rejected.contains("GRD-040"),
            "sub_run must enforce Read-Before-Edit GRD-040 via shared RunGroundingLedger, got {rejected}"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("existing.rs")).expect("read existing.rs"),
            "fn main() { /* updated */ }\n"
        );

        // 3. Parent completion gate saw sub-run's edit in shared ledger -> ZERO grounding warnings!
        let evs = events.lock().expect("lock events").clone();
        let done_payload = evs
            .iter()
            .find_map(|e| match e {
                RunEvent::Done(p) => Some(p.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("parent Done event missing; events={evs:?}"));
        assert!(
            done_payload.grounding_warnings.is_empty(),
            "parent Grounding Gate must see sub-run edit receipts, got {:?}",
            done_payload.grounding_warnings
        );

        // 4. BackgroundTaskTracker recorded BackgroundTaskKind::SubAgent as Completed
        let tasks = ctx.list_background_tasks().expect("list bg tasks");
        assert!(
            tasks.iter().any(|t| {
                t.kind == BackgroundTaskKind::SubAgent
                    && t.status == BackgroundTaskStatus::Completed
                    && t.conversation_id.as_deref() == Some(conv.id.as_str())
            }),
            "delegated sub-run must register and complete as BackgroundTaskKind::SubAgent, got {:?}",
            tasks
        );

        // 5. Raw sub-run Phase events MUST NOT leak past AgentRunTrackingSink to parent UI
        assert!(
            !evs.iter()
                .any(|e| matches!(e, RunEvent::Phase(p) if p.run_id != started.run_id)),
            "sub-agent Phase events must not clobber parent run's Phase stream"
        );

        // 6. Direct cancellation of an in-flight sub-run via `runner.cancel_run(&sub_run_id)` completes <1s
        let (_parent_tx, parent_rx) = tokio::sync::watch::channel(false);
        let sub_id = "sub-direct-cancel-1".to_string();
        let runner_c = ctx.runner.clone();
        let sub_id_c = sub_id.clone();
        let cancel_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(40)).await;
            for _ in 0..40 {
                if runner_c.cancel_run(&sub_id_c) {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            false
        });
        let t0 = Instant::now();
        let sub_out = ctx
            .runner
            .execute_sub_run(
                core::run::SubRunSpec {
                    run_id: sub_id,
                    parent_run_id: "parent-not-cancelled".to_string(),
                    conversation_id: conv.id.clone(),
                    role: core::tools::delegate::BuiltInRole::Researcher,
                    custom_role: None,
                    task_brief: "hang until directly cancelled".to_string(),
                    model_id: DEFAULT_MODEL_ID.to_string(),
                    enable_thinking: false,
                    enable_browser: false,
                    parent_tainted_by_untrusted: false,
                    max_steps: 2,
                    max_duration: Duration::from_secs(30),
                    cancel_rx: parent_rx,
                },
                Arc::new(|_ev: RunEvent| {}),
            )
            .await
            .expect("direct sub cancel returns Ok");
        let cancelled_flag = cancel_task.await.expect("cancel task join");
        assert!(cancelled_flag, "runner.cancel_run(&sub_run_id) must find active sub-run");
        assert!(sub_out.cancelled, "sub_run must report cancelled=true");
        assert!(
            t0.elapsed() < Duration::from_secs(1),
            "direct sub_run cancel must finish <1s, took {:?}",
            t0.elapsed()
        );
        stop_hang.store(true, Ordering::SeqCst);
        let held = tokio::time::timeout(Duration::from_secs(2), gateway)
            .await
            .expect("the cancelled sub-run's request reached the gateway")
            .expect("gateway task");
        assert!(held.to_string().contains("hang until directly cancelled"));
    });
}

#[test]
fn loop_limit_wrap_up_audits_grounding_and_emits_warnings() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio current_thread runtime");

    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        fs::write(dir.path().join("note.txt"), "hello\n").expect("write note.txt");

        // Trigger LoopGuard repeat-signature limit by emitting 3 identical tool calls in one turn,
        // then return an unverified "All tests passed!" wrap-up reply.
        let read = || json!({"path":"note.txt"});
        let turn1 = turn(
            "resp_repeat",
            None,
            vec![
                call("rep_1", "workspace_read_file", read()),
                call("rep_2", "workspace_read_file", read()),
                call("rep_3", "workspace_read_file", read()),
                call("rep_4", "workspace_read_file", read()),
            ],
        );
        let wrap_up = text_turn("resp_wrap_up", "Limit reached. All tests passed!");

        let data = tempdir().expect("data tempdir");
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind scripted gateway");
        let ctx = application(data.path(), &listener, false);
        let (_reqs, gateway) = responses::scripted(listener, vec![turn1, wrap_up]);

        let conv = ctx
            .create_conversation(
                Some("WrapUp Grounding".to_string()),
                Some(DEFAULT_MODEL_ID.to_string()),
                None,
            )
            .expect("create conv");
        ctx.bind_workspace(&conv.id, Some(&dir.path().to_string_lossy()))
            .expect("bind workspace");

        let events = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
        let ev_c = Arc::clone(&events);
        let done_notify = Arc::new(tokio::sync::Notify::new());
        let done_c = Arc::clone(&done_notify);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            let is_done = matches!(
                ev,
                RunEvent::Done(_) | RunEvent::Error(RunErrorPayload { terminal: true, .. })
            );
            ev_c.lock().expect("lock").push(ev);
            if is_done {
                done_c.notify_one();
            }
        });

        let _started = ctx
            .send_message(send(&conv.id, "Read note repeatedly"), sink)
            .expect("send message");

        tokio::time::timeout(Duration::from_secs(5), done_notify.notified())
            .await
            .expect("wrap-up finishes");
        tokio::time::timeout(Duration::from_secs(2), gateway)
            .await
            .expect("the wrap-up turn was requested")
            .expect("gateway task");

        let evs = events.lock().expect("lock events").clone();
        let done_payload = evs
            .iter()
            .find_map(|e| match e {
                RunEvent::Done(p) => Some(p.clone()),
                _ => None,
            })
            .expect("wrap-up Done payload");
        assert!(
            !done_payload.grounding_warnings.is_empty(),
            "run_loop_limit_wrap_up MUST run Grounding audit and populate grounding_warnings"
        );
    });
}
