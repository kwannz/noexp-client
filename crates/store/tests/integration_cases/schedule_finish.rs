//! 职责：`crates/store` 集成测试用例模块 `schedule_finish`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

// CREAO-10: finishing a run advances the next run (and switches a one-time job off) whenever the
// stored trigger decodes to the trigger the run loaded, even when the stored text is not the
// canonical serialization: other key order, extra whitespace, an unknown key, or a value that
// fails to parse and was read as the STO-021 fallback.

use kernel::{ScheduleJob, ScheduleTrigger};
use rusqlite::{params, Connection};
use store::{SecretBackendMode, SqliteStore};

const PAST: &str = "2020-01-01T00:00:00+00:00";
const NEXT: &str = "2099-01-01T00:00:00+00:00";

fn job(trigger: ScheduleTrigger) -> ScheduleJob {
    ScheduleJob {
        id: String::new(),
        name: "Nightly".into(),
        prompt: "Review".into(),
        skill_id: None,
        role_id: None,
        conversation_id: None,
        model: None,
        timeout_secs: None,
        trigger,
        enabled: true,
        tags: Vec::new(),
        next_run_at: Some(PAST.into()),
        last_run_at: None,
        last_status: None,
        run_count: 0,
        updated_at: String::new(),
    }
}

/// Saves a job, rewrites its stored trigger text as `raw`, and finishes a run on the job as loaded.
fn finish_with_stored_trigger(trigger: ScheduleTrigger, raw: &str) -> (ScheduleJob, String) {
    let dir = tempfile::tempdir().expect("temporary profile");
    let path = dir.path().join("schedules.db");
    let store = SqliteStore::open_with_secret_mode(&path, SecretBackendMode::File).expect("open");
    let saved = store.save_schedule_job(&job(trigger)).expect("save job");
    Connection::open(&path)
        .expect("raw connection")
        .execute(
            "UPDATE schedule_jobs SET trigger_json = ?1 WHERE id = ?2",
            params![raw, saved.id],
        )
        .expect("rewrite trigger text");
    let loaded = store.get_schedule_job(&saved.id).expect("load job");
    store
        .finish_schedule_job(&loaded, None, "completed", NEXT, Some(NEXT))
        .expect("finish run");
    let after = store.get_schedule_job(&saved.id).expect("reload job");
    let stored: String = Connection::open(&path)
        .expect("raw connection")
        .query_row(
            "SELECT trigger_json FROM schedule_jobs WHERE id = ?1",
            params![saved.id],
            |row| row.get(0),
        )
        .expect("read trigger text");
    (after, stored)
}

#[test]
fn a_reordered_interval_trigger_still_advances_the_next_run() {
    let (after, _) = finish_with_stored_trigger(
        ScheduleTrigger::Interval { secs: 600 },
        r#"{ "secs": 600, "kind": "interval" }"#,
    );
    assert_eq!(after.next_run_at.as_deref(), Some(NEXT));
    assert!(after.enabled);
    assert_eq!(after.run_count, 1);
}

#[test]
fn a_once_trigger_with_an_unknown_key_is_switched_off_after_its_run() {
    let (after, _) = finish_with_stored_trigger(
        ScheduleTrigger::Once {
            run_at: PAST.into(),
        },
        &format!(r#"{{"kind":"once","runAt":"{PAST}","note":"from an older build"}}"#),
    );
    assert!(!after.enabled, "a one-time job runs once");
    assert_eq!(after.next_run_at.as_deref(), Some(NEXT));
}

#[test]
fn an_unreadable_trigger_advances_and_is_rewritten_as_the_trigger_the_run_used() {
    let (after, stored) = finish_with_stored_trigger(
        ScheduleTrigger::Cron {
            expr: "0 9 * * *".into(),
        },
        "not json",
    );
    assert_eq!(after.trigger, ScheduleTrigger::Interval { secs: 3600 });
    assert_eq!(after.next_run_at.as_deref(), Some(NEXT));
    assert_eq!(stored, r#"{"kind":"interval","secs":3600}"#);
}

#[test]
fn a_trigger_changed_during_the_run_keeps_its_own_next_run() {
    let dir = tempfile::tempdir().expect("temporary profile");
    let path = dir.path().join("schedules.db");
    let store = SqliteStore::open_with_secret_mode(&path, SecretBackendMode::File).expect("open");
    let loaded = store
        .save_schedule_job(&job(ScheduleTrigger::Interval { secs: 600 }))
        .expect("save job");
    let mut edited = loaded.clone();
    edited.trigger = ScheduleTrigger::Interval { secs: 1200 };
    edited.next_run_at = Some("2030-01-01T00:00:00+00:00".into());
    store.save_schedule_job(&edited).expect("edit during run");
    store
        .finish_schedule_job(&loaded, None, "completed", NEXT, Some(NEXT))
        .expect("finish run");
    let after = store.get_schedule_job(&loaded.id).expect("reload job");
    assert_eq!(after.trigger, ScheduleTrigger::Interval { secs: 1200 });
    assert_eq!(
        after.next_run_at.as_deref(),
        Some("2030-01-01T00:00:00+00:00")
    );
    assert_eq!(after.run_count, 1);
}
