//! Goal Phase 2A integration tests:
//! - User Skills imported and exported through the command surface + Tags
//! - Background Tokio scheduler loop waking real `RunEngine` against a loopback Responses gateway
//! - Persisted `schedule_runs`, `run_trace`, Skill `usage_count`, pause/resume, manual trigger, and Once auto-disable

use std::sync::Arc;
use std::time::Duration;

#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;
use app::Command;
use chrono::{Duration as ChronoDuration, Utc};
use kernel::{
    Conversation, GlobalConfig, RunEvent, ScheduleJob, ScheduleTrigger, Skill, SkillCategory,
};
use store::ScheduleRunRecord;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[test]
fn phase2a_skills_multitags_and_background_scheduler_wake_real_harness_runner() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
        let ctx = support::context(
            dir.path(),
            listener.local_addr().expect("address"),
            "temporary-test-value",
        );
        let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});
        let replies = [
            ("resp_automatic", "Scheduled audit summary OK."),
            ("resp_manual", "Manual audit finished."),
            ("resp_once", "Once-only research finished."),
        ]
        .into_iter()
        .map(|(id, text)| {
            responses::streamed(
                id,
                "",
                &[text],
                Some(serde_json::json!({"input_tokens":20,"output_tokens":8})),
            )
        })
        .collect();
        let (requests, gateway) = responses::scripted(listener, replies);

        // Configure local loopback gateway
        let mut cfg: GlobalConfig = serde_json::from_value(
            ctx.dispatch(Command::GetConfig, Arc::clone(&sink))
                .await
                .expect("get config"),
        )
        .expect("parse config");
        cfg.max_self_heal_retries = 0;
        ctx.dispatch(Command::SaveConfig { config: cfg }, Arc::clone(&sink))
            .await
            .expect("save config");

        // 1. Import two user Skills (the app ships none) and export them back.
        let user_skill = |id: &str, title: &str, category: SkillCategory, role: &str| Skill {
            id: id.to_string(),
            title: title.to_string(),
            subtitle: String::new(),
            icon: String::new(),
            system_prompt: format!("{title}: report concrete findings."),
            enabled_tools: vec![],
            default_model: kernel::DEFAULT_MODEL_ID.to_string(),
            category,
            tags: vec![],
            version: "1.0.0".to_string(),
            recommended_role: Some(role.to_string()),
            allowed_tools: vec![],
            checklist: vec![],
            usage_count: 0,
            updated_at: String::new(),
        };
        ctx.dispatch(
            Command::ImportSkills {
                skills: vec![
                    user_skill(
                        "user-ops-audit",
                        "Ops Audit",
                        SkillCategory::Operations,
                        "operations_specialist",
                    ),
                    user_skill(
                        "user-literature-review",
                        "Literature Review",
                        SkillCategory::Research,
                        "research_scientist",
                    ),
                ],
            },
            Arc::clone(&sink),
        )
        .await
        .expect("import skills");
        let presets: Vec<Skill> = serde_json::from_value(
            ctx.dispatch(Command::ExportSkills, Arc::clone(&sink))
                .await
                .expect("export skills"),
        )
        .expect("parse presets");
        assert_eq!(presets.len(), 2);
        assert!(presets
            .iter()
            .any(|p| p.category == SkillCategory::Research && p.id == "user-literature-review"));
        assert!(presets
            .iter()
            .any(|p| p.category == SkillCategory::Operations && p.id == "user-ops-audit"));

        // 2. Create a due Interval job bound to `user-ops-audit` Skill + `operations_specialist` role
        let past_due = (Utc::now() - ChronoDuration::seconds(5)).to_rfc3339();
        let job: ScheduleJob = serde_json::from_value(
            ctx.dispatch(
                Command::SaveScheduleJob {
                    job: ScheduleJob {
                        id: String::new(),
                        name: "Ops Health Pulse".to_string(),
                        prompt: "Audit error hotspots and summarize health.".to_string(),
                        skill_id: Some("user-ops-audit".to_string()),
                        role_id: Some("operations_specialist".to_string()),
                        conversation_id: None,
                        model: Some(kernel::DEFAULT_MODEL_ID.into()),
                        timeout_secs: None,
                        trigger: ScheduleTrigger::Interval { secs: 3600 },
                        enabled: true,
                        tags: vec!["ops".to_string(), "nightly".to_string()],
                        next_run_at: Some(past_due),
                        last_run_at: None,
                        last_status: None,
                        run_count: 0,
                        updated_at: String::new(),
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("save schedule job"),
        )
        .expect("parse job");

        // 3. Start real background Tokio scheduler loop & wait for automatic firing
        let scheduler = ctx.start_scheduler(Duration::from_millis(40));
        let mut runs: Vec<ScheduleRunRecord> = Vec::new();
        for _ in 0..60 {
            runs = serde_json::from_value(
                ctx.dispatch(
                    Command::ListScheduleRuns {
                        job_id: Some(job.id.clone()),
                        limit: Some(10),
                    },
                    Arc::clone(&sink),
                )
                .await
                .expect("list runs"),
            )
            .expect("parse runs");
            if !runs.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        scheduler.shutdown().await;

        assert_eq!(
            runs.len(),
            1,
            "background loop must fire due job exactly once"
        );
        assert_eq!(runs[0].status, "completed");
        assert!(runs[0].summary.contains("Scheduled audit summary OK."));
        let run_id = runs[0].run_id.as_deref().expect("real RunEngine run_id");

        // Verify run_trace contains schedule_job_finished linked to the real run_id
        let traces = ctx
            .store
            .list_run_trace(Some(run_id), None, 50)
            .expect("list traces");
        assert!(
            traces.iter().any(|t| t.event == "schedule_job_finished"),
            "run_trace must record schedule_job_finished"
        );

        // Verify Skill usage_count incremented & scheduled conversation created with tags
        let updated_skill = ctx
            .store
            .get_skill("user-ops-audit")
            .expect("get preset")
            .expect("preset exists");
        assert_eq!(updated_skill.usage_count, 1);

        let convs: Vec<Conversation> = serde_json::from_value(
            ctx.dispatch(
                Command::ListConversations {
                    query: Some("scheduled".to_string()),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("list scheduled conversations"),
        )
        .expect("parse conversations");
        assert!(
            !convs.is_empty(),
            "scheduled tag search must find auto-created conversation"
        );
        assert!(convs[0].tags.contains(&"scheduled".to_string()));
        assert!(convs[0].tags.contains(&"ops".to_string()));

        // 4. Pause & resume job + manual RunScheduleJobNow
        let paused: ScheduleJob = serde_json::from_value(
            ctx.dispatch(
                Command::ToggleScheduleJob {
                    job_id: job.id.clone(),
                    enabled: false,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("pause job"),
        )
        .expect("parse paused");
        assert!(!paused.enabled);
        assert!(paused.next_run_at.is_none());

        let resumed: ScheduleJob = serde_json::from_value(
            ctx.dispatch(
                Command::ToggleScheduleJob {
                    job_id: job.id.clone(),
                    enabled: true,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("resume job"),
        )
        .expect("parse resumed");
        assert!(resumed.enabled);
        assert!(resumed.next_run_at.is_some());

        let manual_run: ScheduleRunRecord = serde_json::from_value(
            ctx.dispatch(
                Command::RunScheduleJobNow {
                    job_id: job.id.clone(),
                    input: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("manual run now"),
        )
        .expect("parse manual run");
        assert_eq!(manual_run.status, "completed");
        assert!(manual_run.summary.contains("Manual audit finished."));

        // 5. Once trigger auto-disables after execution
        let future_ts = (Utc::now() + ChronoDuration::seconds(120)).to_rfc3339();
        let once_job: ScheduleJob = serde_json::from_value(
            ctx.dispatch(
                Command::SaveScheduleJob {
                    job: ScheduleJob {
                        id: String::new(),
                        name: "One-Shot Research".to_string(),
                        prompt: "Run once".to_string(),
                        skill_id: Some("user-literature-review".to_string()),
                        role_id: Some("research_scientist".to_string()),
                        conversation_id: None,
                        model: Some(kernel::DEFAULT_MODEL_ID.into()),
                        timeout_secs: None,
                        trigger: ScheduleTrigger::Once { run_at: future_ts },
                        enabled: true,
                        tags: vec!["once".to_string()],
                        next_run_at: None,
                        last_run_at: None,
                        last_status: None,
                        run_count: 0,
                        updated_at: String::new(),
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("save once job"),
        )
        .expect("parse once job");
        assert!(once_job.next_run_at.is_some());

        let once_rec: ScheduleRunRecord = serde_json::from_value(
            ctx.dispatch(
                Command::RunScheduleJobNow {
                    job_id: once_job.id.clone(),
                    input: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("run once job"),
        )
        .expect("parse once rec");
        assert_eq!(once_rec.status, "completed");
        assert!(once_rec.summary.contains("Once-only research finished."));
        let after_once = ctx
            .store
            .get_schedule_job(&once_job.id)
            .expect("get once job after run");
        assert!(
            !after_once.enabled,
            "Once trigger must auto-disable after firing"
        );
        assert!(after_once.next_run_at.is_none());

        gateway
            .await
            .expect("serve automatic, manual and once-only jobs");
        assert_eq!(requests.lock().expect("captured requests").len(), 3);
    });
}

#[test]
fn scheduled_job_timeout_stops_execution_marks_timed_out_and_emits_single_terminal_event() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
        let ctx = support::context(dir.path(), listener.local_addr().expect("address"), "temporary-test-value");
        let gateway = tokio::spawn(async move {
            let (mut socket, request) = responses::accept(&listener).await;
            assert_eq!(request.body["model"], kernel::DEFAULT_MODEL_ID);
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n")
                .await.expect("open SSE stream");
            let mut byte = [0; 1];
            assert_eq!(socket.read(&mut byte).await.expect("client disconnect"), 0);
        });

        let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});
        let mut cfg: GlobalConfig = serde_json::from_value(
            ctx.dispatch(Command::GetConfig, Arc::clone(&sink))
                .await
                .expect("get config"),
        )
        .expect("parse config");
        cfg.max_self_heal_retries = 0;
        ctx.dispatch(Command::SaveConfig { config: cfg }, Arc::clone(&sink))
            .await
            .expect("save config");

        let mut events_rx = ctx.subscribe_events_from(None).rx;

        let job = ctx
            .store
            .save_schedule_job(&ScheduleJob {
                id: String::new(),
                name: "Timeout Truth Job".to_string(),
                prompt: "hang until timeout".to_string(),
                skill_id: None,
                role_id: None,
                conversation_id: None,
                model: Some(kernel::DEFAULT_MODEL_ID.into()),
                timeout_secs: Some(1),
                trigger: ScheduleTrigger::Interval { secs: 60 },
                enabled: true,
                tags: Vec::new(),
                next_run_at: Some("2026-01-01T00:00:00Z".to_string()),
                last_run_at: None,
                last_status: None,
                run_count: 0,
                updated_at: String::new(),
            })
            .expect("save schedule job");

        let started = std::time::Instant::now();
        let rec: ScheduleRunRecord = serde_json::from_value(
            ctx.dispatch(
                Command::RunScheduleJobNow {
                    job_id: job.id.clone(),
                    input: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("schedule timeout returns record"),
        )
        .expect("parse timeout record");
        let elapsed = started.elapsed();

        assert!(
            elapsed >= Duration::from_millis(900) && elapsed < Duration::from_secs(3),
            "1s configured timeout must fire and stop within <= 2s after timeout, took {:?}",
            elapsed
        );
        assert_eq!(rec.status, "timed_out", "scheduled run status must be timed_out");
        assert_eq!(rec.error_code.as_deref(), Some("SCH-011"));

        let saved_job = ctx.store.get_schedule_job(&job.id).expect("reload job");
        assert_eq!(saved_job.last_status.as_deref(), Some("timed_out"));

        let run_id = rec.run_id.as_deref().expect("run_id recorded");
        assert!(
            !ctx.runner.cancel_run(run_id),
            "underlying run must already be terminated and removed from active_runs"
        );

        // Drain broadcast events and count terminal run events for this run_id
        let mut terminal_events = 0usize;
        while let Ok(seq_ev) = events_rx.try_recv() {
            match seq_ev.event {
                RunEvent::Done(d) if d.run_id == run_id => terminal_events += 1,
                RunEvent::Error(e) if e.run_id == run_id && e.terminal => terminal_events += 1,
                RunEvent::Phase(p)
                    if p.run_id == run_id
                        && matches!(
                            p.phase,
                            kernel::RunPhase::Completed
                                | kernel::RunPhase::Cancelled
                                | kernel::RunPhase::Failed
                                | kernel::RunPhase::Interrupted
                        ) =>
                {
                    terminal_events += 1;
                }
                _ => {}
            }
        }
        assert_eq!(
            terminal_events, 1,
            "timed-out scheduled job must emit exactly one terminal event"
        );

        tokio::time::timeout(Duration::from_secs(2), gateway).await
            .expect("scheduler timeout closes upstream connection").expect("Responses peer");
    });
}

/// Runs one scheduled job now against the loopback gateway with `retries` per-turn self-heal retries.
async fn run_job_now(ctx: &app::AppContext, retries: u32) -> ScheduleRunRecord {
    let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});
    let mut cfg: GlobalConfig = serde_json::from_value(
        ctx.dispatch(Command::GetConfig, Arc::clone(&sink))
            .await
            .expect("get config"),
    )
    .expect("parse config");
    cfg.max_self_heal_retries = retries;
    ctx.dispatch(Command::SaveConfig { config: cfg }, Arc::clone(&sink))
        .await
        .expect("save config");
    let job = ctx
        .store
        .save_schedule_job(&ScheduleJob {
            id: String::new(),
            name: "Retry Classification Job".to_string(),
            prompt: "Summarize the nightly report.".to_string(),
            skill_id: None,
            role_id: None,
            conversation_id: None,
            model: Some(kernel::DEFAULT_MODEL_ID.into()),
            timeout_secs: Some(30),
            trigger: ScheduleTrigger::Interval { secs: 3600 },
            enabled: true,
            tags: Vec::new(),
            next_run_at: None,
            last_run_at: None,
            last_status: None,
            run_count: 0,
            updated_at: String::new(),
        })
        .expect("save schedule job");
    serde_json::from_value(
        ctx.dispatch(
            Command::RunScheduleJobNow {
                job_id: job.id,
                input: None,
            },
            sink,
        )
        .await
        .expect("scheduled run record"),
    )
    .expect("parse run record")
}

/// Answer the next Responses request with an empty-bodied HTTP failure carrying real headers.
async fn reject(listener: &TcpListener, status_and_headers: &str) {
    let (mut socket, _request) = responses::accept(listener).await;
    socket
        .write_all(
            format!(
                "HTTP/1.1 {status_and_headers}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        )
        .await
        .expect("real gateway rejection");
}

#[test]
fn scheduled_job_honours_a_real_retry_after_header_then_completes() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
        let ctx = support::context(
            dir.path(),
            listener.local_addr().expect("address"),
            "temporary-test-value",
        );
        let gateway = tokio::spawn(async move {
            reject(&listener, "429 Too Many Requests\r\nRetry-After: 2").await;
            let ok = responses::streamed("resp_after_wait", "", &["Report summarized."], None);
            responses::serve(&listener, "200 OK", "text/event-stream", &ok).await;
        });
        let started = std::time::Instant::now();
        let rec = run_job_now(&ctx, 1).await;
        let elapsed = started.elapsed();
        gateway.await.expect("429 then success");
        assert_eq!(rec.status, "completed", "{rec:?}");
        assert!(rec.summary.contains("Report summarized."), "{rec:?}");
        assert!(
            elapsed >= Duration::from_secs(2),
            "the server's 2s Retry-After must be waited out, took {elapsed:?}"
        );
        let trace = ctx
            .store
            .list_run_trace(rec.run_id.as_deref(), None, 100)
            .expect("retry trace");
        assert!(
            trace
                .iter()
                .any(|e| e.event == "attempt_retry" && e.summary.contains("2000ms")),
            "{trace:?}"
        );
    });
}

#[test]
fn scheduled_job_retries_a_transient_failure_but_not_a_rejected_credential() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
        let ctx = support::context(
            dir.path(),
            listener.local_addr().expect("address"),
            "temporary-test-value",
        );
        let gateway = tokio::spawn(async move {
            reject(&listener, "503 Service Unavailable").await;
            let ok = responses::streamed("resp_second_run", "", &["Second run finished."], None);
            responses::serve(&listener, "200 OK", "text/event-stream", &ok).await;
            listener
        });
        let rec = run_job_now(&ctx, 0).await;
        let listener = gateway.await.expect("503 then success");
        assert_eq!(
            rec.status, "completed",
            "a transient failure earns one whole-run retry: {rec:?}"
        );
        assert!(rec.summary.contains("Second run finished."), "{rec:?}");

        let gateway = tokio::spawn(async move {
            reject(&listener, "401 Unauthorized").await;
            assert!(
                tokio::time::timeout(Duration::from_millis(800), listener.accept())
                    .await
                    .is_err(),
                "a rejected credential must not be retried"
            );
        });
        let rec = run_job_now(&ctx, 0).await;
        gateway.await.expect("single 401");
        assert_eq!(rec.status, "failed", "{rec:?}");
        assert_eq!(rec.error_code.as_deref(), Some("NET-001"));
    });
}

/// SCHED-FAIL-01: a scheduled run whose conversation cannot be read or created fails visibly.
/// It gets a failed record in the job's history instead of returning before any record is written.
#[test]
fn a_scheduled_run_that_cannot_read_its_conversation_records_a_failed_run() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
        let ctx = support::context(
            dir.path(),
            listener.local_addr().expect("address"),
            "temporary-test-value",
        );
        let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});
        let conversation = ctx
            .store
            .create_conversation(Some("Nightly".into()), None, None)
            .expect("conversation");
        let job = ctx
            .store
            .save_schedule_job(&ScheduleJob {
                id: String::new(),
                name: "Nightly".into(),
                prompt: "Summarize.".into(),
                skill_id: None,
                role_id: None,
                conversation_id: Some(conversation.id),
                model: None,
                timeout_secs: Some(5),
                trigger: ScheduleTrigger::Interval { secs: 3600 },
                enabled: true,
                tags: Vec::new(),
                next_run_at: None,
                last_run_at: None,
                last_status: None,
                run_count: 0,
                updated_at: String::new(),
            })
            .expect("save job");

        // The conversation store fails: the job's conversation can be neither read nor created.
        let db =
            rusqlite::Connection::open(dir.path().join("app.db")).expect("open the real database");
        db.execute_batch("ALTER TABLE conversations RENAME TO conversations_unavailable;")
            .expect("make conversations unreadable");
        let err = ctx
            .dispatch(
                Command::RunScheduleJobNow {
                    job_id: job.id.clone(),
                    input: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect_err("the run cannot start");
        db.execute_batch("ALTER TABLE conversations_unavailable RENAME TO conversations;")
            .expect("restore conversations");

        let runs = ctx
            .store
            .list_schedule_runs(Some(&job.id), 10)
            .expect("runs");
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert_eq!(
            (runs[0].status.as_str(), runs[0].run_id.as_deref()),
            ("failed", None),
            "{runs:?}"
        );
        assert_eq!(runs[0].error_code.as_deref(), Some(err.code()), "{runs:?}");
        assert!(runs[0].finished_at.is_some(), "{runs:?}");
        let saved = ctx.store.get_schedule_job(&job.id).expect("job");
        assert_eq!(
            (saved.last_status.as_deref(), saved.run_count),
            (Some("failed"), 1)
        );
        assert!(
            saved.next_run_at.is_some(),
            "the job moves on to its next trigger"
        );
    });
}

/// SCHED-ERR-02: only a missing conversation means "create a new one". A conversation row the
/// store cannot read is a store error: the run fails visibly and no replacement conversation is made.
#[test]
fn a_scheduled_run_whose_conversation_read_fails_does_not_create_a_new_conversation() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
        let ctx = support::context(
            dir.path(),
            listener.local_addr().expect("address"),
            "temporary-test-value",
        );
        let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});
        let conversation = ctx
            .store
            .create_conversation(Some("Nightly".into()), None, None)
            .expect("conversation");
        let job = ctx
            .store
            .save_schedule_job(&ScheduleJob {
                id: String::new(),
                name: "Nightly".into(),
                prompt: "Summarize.".into(),
                skill_id: None,
                role_id: None,
                conversation_id: Some(conversation.id.clone()),
                model: None,
                timeout_secs: Some(5),
                trigger: ScheduleTrigger::Interval { secs: 3600 },
                enabled: true,
                tags: Vec::new(),
                next_run_at: None,
                last_run_at: None,
                last_status: None,
                run_count: 0,
                updated_at: String::new(),
            })
            .expect("save job");

        // The row exists but its title column holds a blob, so reading it fails with a type error.
        let db =
            rusqlite::Connection::open(dir.path().join("app.db")).expect("open the real database");
        db.execute(
            "UPDATE conversations SET title = X'00FF' WHERE id = ?1",
            [&conversation.id],
        )
        .expect("corrupt the title");
        let read = ctx
            .store
            .get_conversation(&conversation.id)
            .expect_err("the corrupted row cannot be read");
        assert_ne!(
            read.code(),
            "STO-404",
            "the read must fail with a store error, not NotFound: {read}"
        );

        let err = ctx
            .dispatch(
                Command::RunScheduleJobNow {
                    job_id: job.id.clone(),
                    input: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect_err("the run must fail instead of starting in a new conversation");
        assert_eq!(err.code(), read.code(), "{err}");
        let count: i64 = db
            .query_row("SELECT COUNT(*) FROM conversations", [], |r| r.get(0))
            .expect("count");
        assert_eq!(count, 1, "no replacement conversation may be created");

        let runs = ctx
            .store
            .list_schedule_runs(Some(&job.id), 10)
            .expect("runs");
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert_eq!(
            (runs[0].status.as_str(), runs[0].run_id.as_deref()),
            ("failed", None),
            "{runs:?}"
        );
        assert_eq!(runs[0].error_code.as_deref(), Some(err.code()), "{runs:?}");
        let saved = ctx.store.get_schedule_job(&job.id).expect("job");
        assert_eq!(
            saved.conversation_id.as_deref(),
            Some(conversation.id.as_str())
        );
        assert_eq!(
            (saved.last_status.as_deref(), saved.run_count),
            (Some("failed"), 1)
        );
        assert!(
            saved.next_run_at.is_some(),
            "the job moves on to its next trigger"
        );
    });
}

/// SCHED-ERR-02 guard: a job whose conversation was really deleted (STO-404) still runs. It gets a
/// new conversation and completes normally; only non-NotFound store errors fail the run.
#[test]
fn a_scheduled_run_whose_conversation_was_deleted_runs_in_a_new_conversation() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
        let ctx = support::context(
            dir.path(),
            listener.local_addr().expect("address"),
            "temporary-test-value",
        );
        let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});
        let conversation = ctx
            .store
            .create_conversation(Some("Nightly".into()), None, None)
            .expect("conversation");
        let job = ctx
            .store
            .save_schedule_job(&ScheduleJob {
                id: String::new(),
                name: "Nightly".into(),
                prompt: "Summarize.".into(),
                skill_id: None,
                role_id: None,
                conversation_id: Some(conversation.id.clone()),
                model: None,
                timeout_secs: Some(30),
                trigger: ScheduleTrigger::Interval { secs: 3600 },
                enabled: true,
                tags: Vec::new(),
                next_run_at: None,
                last_run_at: None,
                last_status: None,
                run_count: 0,
                updated_at: String::new(),
            })
            .expect("save job");

        assert!(ctx
            .store
            .delete_conversation(&conversation.id)
            .expect("delete the conversation"));
        let read = ctx
            .store
            .get_conversation(&conversation.id)
            .expect_err("the conversation is gone");
        assert_eq!(read.code(), "STO-404", "{read}");

        let gateway = tokio::spawn(async move {
            let ok = responses::streamed("resp_new_conversation", "", &["Nightly summary."], None);
            responses::serve(&listener, "200 OK", "text/event-stream", &ok).await;
        });
        let rec: ScheduleRunRecord = serde_json::from_value(
            ctx.dispatch(
                Command::RunScheduleJobNow {
                    job_id: job.id.clone(),
                    input: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("the run starts in a new conversation"),
        )
        .expect("parse run record");
        gateway.await.expect("one Responses request");
        assert_eq!(rec.status, "completed", "{rec:?}");
        assert!(rec.summary.contains("Nightly summary."), "{rec:?}");

        let conversations: Vec<Conversation> =
            ctx.store.list_conversations(None).expect("conversations");
        assert_eq!(
            conversations.len(),
            1,
            "exactly one replacement conversation: {conversations:?}"
        );
        assert_ne!(conversations[0].id, conversation.id);
        assert_eq!(conversations[0].title, "[Scheduled] Nightly");
        let saved = ctx.store.get_schedule_job(&job.id).expect("job");
        assert_eq!(
            (saved.last_status.as_deref(), saved.run_count),
            (Some("completed"), 1)
        );
    });
}
