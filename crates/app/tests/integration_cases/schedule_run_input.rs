//! 职责：`crates/app` 集成测试用例模块 `schedule_run_input`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! CREAO-10: a manual run can carry one-time input, and finishing a run records only its
//! outcome, so a job edited while it runs keeps the edit. Real SQLite file, real `RunEngine`,
//! loopback Responses gateway over a real socket.

use std::sync::Arc;

use crate::responses;
use crate::support;
use app::Command;
use kernel::{RunEvent, ScheduleJob, ScheduleTrigger};
use serde_json::{json, Value};
use store::ScheduleRunRecord;
use tempfile::tempdir;
use tokio::net::TcpListener;
use tokio::sync::Notify;

fn job(name: &str, prompt: &str, enabled: bool) -> ScheduleJob {
    ScheduleJob {
        id: String::new(),
        name: name.into(),
        prompt: prompt.into(),
        skill_id: None,
        role_id: None,
        conversation_id: None,
        model: Some(kernel::DEFAULT_MODEL_ID.into()),
        timeout_secs: Some(30),
        trigger: ScheduleTrigger::Interval { secs: 600 },
        enabled,
        tags: Vec::new(),
        next_run_at: None,
        last_run_at: None,
        last_status: None,
        run_count: 0,
        updated_at: String::new(),
    }
}

/// The text of the last user item the gateway received.
fn last_user_text(body: &Value) -> String {
    body["input"]
        .as_array()
        .expect("Responses input")
        .iter()
        .rev()
        .find(|item| item["role"] == "user")
        .expect("a user item")["content"]
        .to_string()
}

fn reply(id: &str) -> String {
    responses::streamed(
        id,
        "",
        &["done"],
        Some(json!({"input_tokens":5,"output_tokens":1})),
    )
}

#[test]
fn manual_run_sends_one_time_input_without_changing_the_saved_prompt() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let dir = tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ctx = support::context(
            dir.path(),
            listener.local_addr().unwrap(),
            "temporary-test-value",
        );
        let (requests, gateway) = responses::scripted(listener, vec![reply("r1"), reply("r2")]);
        let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});
        let saved = ctx
            .save_schedule_job(job("Release notes", "Review the release checklist", false))
            .unwrap();

        // The wire shape the frontend sends, with and without input.
        for args in [
            json!({"jobId": saved.id, "input": "  Cobalt-042 only  "}),
            json!({"jobId": saved.id}),
        ] {
            let command: Command =
                serde_json::from_value(json!({"cmd": "run_schedule_job_now", "args": args}))
                    .unwrap();
            let record: ScheduleRunRecord =
                serde_json::from_value(ctx.dispatch(command, Arc::clone(&sink)).await.unwrap())
                    .unwrap();
            assert_eq!(record.status, "completed", "{record:?}");
        }
        gateway.await.unwrap();

        let wire = requests.lock().unwrap();
        assert_eq!(wire.len(), 2);
        let first = last_user_text(&wire[0]);
        assert!(first.contains("Review the release checklist"), "{first}");
        assert!(first.contains("Cobalt-042 only"), "{first}");
        let second = last_user_text(&wire[1]);
        assert!(second.contains("Review the release checklist"), "{second}");
        assert!(
            !second.contains("Cobalt-042"),
            "input must not carry over: {second}"
        );
        let after = ctx.store.get_schedule_job(&saved.id).unwrap();
        assert_eq!(after.prompt, "Review the release checklist");
        assert_eq!(after.run_count, 2);
    });
}

#[test]
fn an_edit_saved_while_the_job_runs_survives_the_run_finishing() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let dir = tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ctx = support::context(
            dir.path(),
            listener.local_addr().unwrap(),
            "temporary-test-value",
        );
        let seen = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let (seen_gw, release_gw) = (Arc::clone(&seen), Arc::clone(&release));
        let gateway = responses::routed(listener, 1, move |_body, _index| {
            let (seen, release) = (Arc::clone(&seen_gw), Arc::clone(&release_gw));
            async move {
                seen.notify_one();
                release.notified().await;
                reply("r-held")
            }
        });
        let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});
        let original = ctx
            .save_schedule_job(job("Notes", "Original prompt", false))
            .unwrap();

        let run = ctx.dispatch(
            Command::RunScheduleJobNow {
                job_id: original.id.clone(),
                input: None,
            },
            Arc::clone(&sink),
        );
        let edit = async {
            seen.notified().await;
            let mut edited = ctx.store.get_schedule_job(&original.id).unwrap();
            edited.name = "Edited title".into();
            edited.prompt = "Template updated while running".into();
            edited.trigger = ScheduleTrigger::Interval { secs: 1200 };
            edited.enabled = true;
            let saved = ctx.save_schedule_job(edited).unwrap();
            release.notify_one();
            saved
        };
        let (record, edited) = tokio::join!(run, edit);
        let record: ScheduleRunRecord = serde_json::from_value(record.unwrap()).unwrap();
        assert_eq!(record.status, "completed", "{record:?}");
        gateway.await.unwrap();

        let after = ctx.store.get_schedule_job(&original.id).unwrap();
        assert_eq!(after.name, "Edited title");
        assert_eq!(after.prompt, "Template updated while running");
        assert_eq!(after.trigger, ScheduleTrigger::Interval { secs: 1200 });
        assert!(after.enabled);
        assert_eq!(after.next_run_at, edited.next_run_at);
        assert!(after.next_run_at.is_some());
        assert_eq!(after.run_count, 1);
        assert_eq!(after.last_status.as_deref(), Some("completed"));
        assert!(
            after.conversation_id.is_some(),
            "the run's conversation is recorded"
        );
    });
}
