//! LIFE-02: stopping the background scheduler while one of its jobs is running stops that job
//! instead of waiting out the job's timeout. The job's reply is real: a loopback Responses
//! gateway accepts the request and never answers, the way a slow model holds a scheduled run.

use std::sync::Arc;
use std::time::Duration;

#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;
use app::Command;
use chrono::{Duration as ChronoDuration, Utc};
use kernel::{RunEvent, ScheduleJob, ScheduleTrigger};
use store::ScheduleRunRecord;
use tokio::net::TcpListener;

#[test]
fn stopping_the_scheduler_stops_the_job_it_is_running() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let dir = tempfile::tempdir().expect("data dir");
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
            let ctx = support::context(
                dir.path(),
                listener.local_addr().expect("address"),
                "local-fixture-only",
            );
            let (held_tx, held_rx) = tokio::sync::oneshot::channel();
            let gateway = tokio::spawn(async move {
                let (socket, _request) = responses::read(&listener).await;
                let _ = held_tx.send(());
                // Never answers: the run waits on this reply until it is stopped.
                tokio::time::sleep(Duration::from_secs(3600)).await;
                drop(socket);
            });
            let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});
            let job: ScheduleJob = serde_json::from_value(
                ctx.dispatch(
                    Command::SaveScheduleJob {
                        job: ScheduleJob {
                            id: String::new(),
                            name: "Held job".to_string(),
                            prompt: "Summarize the day.".to_string(),
                            skill_id: None,
                            role_id: None,
                            conversation_id: None,
                            model: Some(kernel::DEFAULT_MODEL_ID.into()),
                            timeout_secs: None,
                            trigger: ScheduleTrigger::Interval { secs: 3600 },
                            enabled: true,
                            tags: vec![],
                            next_run_at: Some(
                                (Utc::now() - ChronoDuration::seconds(5)).to_rfc3339(),
                            ),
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

            let scheduler = ctx.start_scheduler(Duration::from_millis(40));
            tokio::time::timeout(Duration::from_secs(20), held_rx)
                .await
                .expect("the scheduled run reached the gateway")
                .expect("gateway task");

            tokio::time::timeout(Duration::from_secs(5), scheduler.shutdown())
                .await
                .expect("the scheduler stopped without waiting out the job's 300 s timeout");

            let runs: Vec<ScheduleRunRecord> = serde_json::from_value(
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
            assert_eq!(runs.len(), 1, "the stopped job leaves one record");
            assert_eq!(runs[0].status, "cancelled");
            assert_eq!(runs[0].error_code.as_deref(), Some("RUN-499"));
            let run_id = runs[0].run_id.as_deref().expect("the job's run");
            assert!(
                !ctx.runner.cancel_run(run_id),
                "the job's run is no longer registered as running"
            );
            gateway.abort();
        });
}
