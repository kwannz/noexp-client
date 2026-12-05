//! 职责：验证工作流计划保存对齐 `Plan` 模式、验证阶段经由 `AskGate` 授权、未绑定终端前缀隔离、后台事件转发过滤与定时任务超时取消。
//! 边界与依赖：位于 `crates/app/tests`，驱动真实 `AppContext`、SQLite 与回环网关。
//! 核心不变量/约束：桌面后台转发器丢弃高频 `Delta` 但投递关键状态事件；定时任务超时必须在 `<2s` 内取消底层 `PiRuntime` 运行且不残留活跃运行。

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
    AskDecision, AskKind, AskRequest, AskResolvedPayload, EventSink, GlobalConfig, PermissionMode,
    RiskCategory, RunDeltaPayload, RunDonePayload, RunErrorPayload, RunEvent, ScheduleJob,
    ScheduleTrigger, TerminalExecRequest, TokenBudget, TokenUsage, WorkflowPlanStep, WorkflowStage,
    WorkflowState, DEFAULT_MODEL_ID,
};
use serde_json::Value;
use tempfile::tempdir;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};

fn application(data: &Path, listener: &TcpListener) -> Arc<AppContext> {
    let ctx = support::context(
        data,
        listener.local_addr().expect("gateway address"),
        "temporary-test-value",
    );
    let mut cfg: GlobalConfig = ctx.store.get_config().expect("get config");
    cfg.default_permission_mode = PermissionMode::Yolo;
    ctx.store.save_config(&cfg).expect("save config");
    Arc::new(ctx)
}

async fn hold_open(listener: &TcpListener, stop: &AtomicBool) -> Value {
    let (socket, request) = responses::accept(listener).await;
    hold(socket, stop).await;
    request.body
}

async fn hold(mut socket: TcpStream, stop: &AtomicBool) {
    socket
        .write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n",
        )
        .await
        .expect("stream headers");
    let start = Instant::now();
    while !stop.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(10) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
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

        let conv = ctx
            .create_conversation(Some("Plan Align".to_string()), None, None)
            .expect("create conv");
        ctx.store
            .update_conversation_permission(&conv.id, PermissionMode::Yolo)
            .expect("set yolo");
        ctx.bind_workspace(&conv.id, Some(&dir.path().to_string_lossy()))
            .expect("bind workspace");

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

        let approved = ctx
            .approve_workflow_plan(&conv.id, None)
            .await
            .expect("approve plan");
        assert_eq!(approved.stage, WorkflowStage::Execute);
        let after_approve = ctx.store.get_conversation(&conv.id).expect("after approve");
        assert_eq!(after_approve.permission_mode, PermissionMode::Collaborate);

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

        ctx.delete_conversation(&conv.id)
            .await
            .expect("delete conv");
        assert!(
            ctx.approval_gate
                .session_allowed_prefixes(&conv.id)
                .is_empty(),
            "delete_conversation must clear session allowed prefixes"
        );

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

        let mut config = ctx.store.get_config().expect("read unbound terminal mode");
        config.default_permission_mode = PermissionMode::Collaborate;
        ctx.store.save_config(&config).expect("select Collaborate");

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
        let ctx = application(data.path(), &listener);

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
            Duration::from_millis(1800),
        )
        .await
        .expect("schedule timeout returns record");
        assert_eq!(rec.status, "timed_out");
        assert_eq!(rec.error_code.as_deref(), Some("SCH-011"));
        assert!(started.elapsed() < Duration::from_secs(5));

        let run_id = rec.run_id.expect("run_id recorded");
        let mut exited = false;
        for _ in 0..40 {
            if !ctx.cancel_run(&run_id) {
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
        let held = tokio::time::timeout(Duration::from_secs(5), server_handle)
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
