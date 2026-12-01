//! Goal Phase 2A integration tests:
//! - 8 domain-curated Skills (Research / Development / Operations / General) + Import/Export + Tags
//! - Background Tokio scheduler loop waking real `RunEngine` against a scripted fake gateway
//! - Persisted `schedule_runs`, `run_trace`, Skill `usage_count`, pause/resume, manual trigger, and Once auto-disable

use std::sync::Arc;
use std::time::Duration;

use app::AppContext;
use chrono::{Duration as ChronoDuration, Utc};
use kernel::{
    Command, Conversation, GlobalConfig, RunEvent, Skill, ScheduleJob,
    ScheduleRunRecord, ScheduleTrigger, SkillCategory,
};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn spawn_scheduler_fake_gateway() -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind fake gateway");
    let addr = listener.local_addr().expect("gateway addr");
    let sse_body = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"Scheduled audit summary OK.\"}}]}\n\n",
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":20,\"completion_tokens\":8}}\n\n",
        "data: [DONE]\n\n"
    );
    let handle = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = vec![0u8; 8192];
            let Ok(n) = sock.read(&mut buf).await else {
                continue;
            };
            if n == 0 {
                continue;
            }
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse_body.len(),
                sse_body
            );
            if sock.write_all(resp.as_bytes()).await.is_err() {
                continue;
            }
        }
    });
    (format!("http://{addr}/v1"), handle)
}

#[test]
fn phase2a_skills_multitags_and_background_scheduler_wake_real_harness_runner() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let ctx = AppContext::open(dir.path().join("phase2a.db")).expect("open AppContext");
        let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});
        let (gw_url, gw_task) = spawn_scheduler_fake_gateway().await;

        // Configure local loopback gateway
        let mut cfg: GlobalConfig = serde_json::from_value(
            ctx.dispatch(Command::GetConfig, Arc::clone(&sink))
                .await
                .expect("get config"),
        )
        .expect("parse config");
        cfg.gateway_base_url = gw_url;
        cfg.max_self_heal_retries = 0;
        ctx.dispatch(Command::SaveConfig { config: cfg }, Arc::clone(&sink))
            .await
            .expect("save config");

        // 1. Verify all 8 curated domain Skills (Research / Development / Operations / General)
        let presets: Vec<Skill> = serde_json::from_value(
            ctx.dispatch(Command::ExportSkills, Arc::clone(&sink))
                .await
                .expect("export skills"),
        )
        .expect("parse presets");
        assert_eq!(presets.len(), 8);
        assert!(presets.iter().any(|p| p.category == SkillCategory::Research && p.id == "literature-hypothesis"));
        assert!(presets.iter().any(|p| p.category == SkillCategory::Development && p.id == "regression-hardening"));
        assert!(presets.iter().any(|p| p.category == SkillCategory::Operations && p.id == "ops-health-audit"));
        assert!(presets.iter().any(|p| p.category == SkillCategory::General && p.id == "daily-briefing"));

        // 2. Create a due Interval job bound to `ops-health-audit` Skill + `operations_specialist` role
        let past_due = (Utc::now() - ChronoDuration::seconds(5)).to_rfc3339();
        let job: ScheduleJob = serde_json::from_value(
            ctx.dispatch(
                Command::SaveScheduleJob {
                    job: ScheduleJob {
                        id: String::new(),
                        name: "Ops Health Pulse".to_string(),
                        prompt: "Audit error hotspots and summarize health.".to_string(),
                        skill_id: Some("ops-health-audit".to_string()),
                        role_id: Some("operations_specialist".to_string()),
                        conversation_id: None,
                        model: Some("gpt-4.1".to_string()),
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

        assert_eq!(runs.len(), 1, "background loop must fire due job exactly once");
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
            .get_skill("ops-health-audit")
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
        assert!(!convs.is_empty(), "scheduled tag search must find auto-created conversation");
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
                },
                Arc::clone(&sink),
            )
            .await
            .expect("manual run now"),
        )
        .expect("parse manual run");
        assert_eq!(manual_run.status, "completed");

        // 5. Once trigger auto-disables after execution
        let future_ts = (Utc::now() + ChronoDuration::seconds(120)).to_rfc3339();
        let once_job: ScheduleJob = serde_json::from_value(
            ctx.dispatch(
                Command::SaveScheduleJob {
                    job: ScheduleJob {
                        id: String::new(),
                        name: "One-Shot Research".to_string(),
                        prompt: "Run once".to_string(),
                        skill_id: Some("literature-hypothesis".to_string()),
                        role_id: Some("research_scientist".to_string()),
                        conversation_id: None,
                        model: Some("gpt-4.1".to_string()),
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
                },
                Arc::clone(&sink),
            )
            .await
            .expect("run once job"),
        )
        .expect("parse once rec");
        assert_eq!(once_rec.status, "completed");
        let after_once = ctx
            .store
            .get_schedule_job(&once_job.id)
            .expect("get once job after run");
        assert!(!after_once.enabled, "Once trigger must auto-disable after firing");
        assert!(after_once.next_run_at.is_none());

        gw_task.abort();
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
        let ctx = AppContext::open(dir.path().join("sched-timeout.db")).expect("open AppContext");

        // Hanging SSE gateway: accepts connection, sends headers, never finishes
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind hanging gateway");
        let addr = listener.local_addr().expect("addr");
        let gw_task = tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = vec![0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let headers =
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
                let _ = sock.write_all(headers.as_bytes()).await;
                let _ = sock.flush().await;
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        });

        let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});
        let mut cfg: GlobalConfig = serde_json::from_value(
            ctx.dispatch(Command::GetConfig, Arc::clone(&sink))
                .await
                .expect("get config"),
        )
        .expect("parse config");
        cfg.gateway_base_url = format!("http://{addr}/v1");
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
                model: Some("gpt-4.1".to_string()),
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

        gw_task.abort();
    });
}
