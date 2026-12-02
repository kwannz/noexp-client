// CREAO-16: every scheduled job keeps its latest 20 configurations as numbered versions in the
// real SQLite file. Edits add a version; switching, runs and unchanged saves do not. Restoring an
// old version writes it as a new one and keeps the switch, bound conversation and run receipts.
// Jobs that exist before the upgrade start with their configuration at upgrade.

#[path = "support/historical_db.rs"]
mod historical_db;

use kernel::{ScheduleJob, ScheduleTrigger};
use rusqlite::{params, Connection};
use store::{SecretBackendMode, SqliteStore};

const NEXT: &str = "2099-01-01T00:00:00+00:00";

fn job(prompt: &str) -> ScheduleJob {
    ScheduleJob {
        id: String::new(),
        name: "Release notes".into(),
        prompt: prompt.into(),
        skill_id: None,
        role_id: None,
        conversation_id: None,
        model: None,
        timeout_secs: None,
        trigger: ScheduleTrigger::Interval { secs: 600 },
        enabled: false,
        tags: vec!["release".into()],
        next_run_at: None,
        last_run_at: None,
        last_status: None,
        run_count: 0,
        updated_at: String::new(),
    }
}

fn open(dir: &tempfile::TempDir) -> SqliteStore {
    SqliteStore::open_with_secret_mode(&dir.path().join("jobs.db"), SecretBackendMode::File)
        .expect("open store")
}

fn prompts(store: &SqliteStore, id: &str) -> Vec<(u32, String)> {
    store
        .list_schedule_versions(id)
        .expect("history")
        .versions
        .into_iter()
        .map(|v| (v.revision, v.definition.prompt))
        .collect()
}

#[test]
fn existing_jobs_start_their_history_with_their_configuration_at_upgrade() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jobs.db");
    let conn = historical_db::open_at(&path, 43);
    conn.execute(
        "INSERT INTO schedule_jobs (id, name, prompt, model, trigger_json, enabled, tags_json,
                                    last_status, run_count, updated_at, timeout_secs)
         VALUES ('existing', 'Existing task', 'Real earlier prompt', NULL, ?1, 1, '[\"ops\"]',
                 'completed', 7, '2026-11-01T00:00:00Z', 90)",
        [r#"{"kind":"interval","secs":3600}"#],
    )
    .unwrap();
    drop(conn);
    let store = SqliteStore::open_with_secret_mode(&path, SecretBackendMode::File).unwrap();
    let history = store.list_schedule_versions("existing").unwrap();
    assert_eq!(history.limit, 20);
    assert_eq!(history.versions.len(), 1);
    let baseline = &history.versions[0];
    assert_eq!(baseline.revision, 1);
    assert_eq!(baseline.saved_at, "2026-11-01T00:00:00Z");
    assert_eq!(baseline.definition.prompt, "Real earlier prompt");
    assert_eq!(baseline.definition.tags, ["ops"]);
    assert_eq!(baseline.definition.timeout_secs, Some(90));
    assert_eq!(
        baseline.definition.trigger,
        ScheduleTrigger::Interval { secs: 3600 }
    );
    let job = store.get_schedule_job("existing").unwrap();
    assert_eq!(job.run_count, 7);
    assert!(job.enabled);
}

#[test]
fn edits_add_versions_but_switching_runs_and_unchanged_saves_do_not() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let first = store.save_schedule_job(&job("First draft")).unwrap();
    assert_eq!(prompts(&store, &first.id), [(1, "First draft".to_string())]);

    let mut edited = first.clone();
    edited.prompt = "Second draft".into();
    let edited = store.save_schedule_job(&edited).unwrap();
    store.save_schedule_job(&edited).unwrap();
    let mut switched = edited.clone();
    switched.enabled = true;
    switched.next_run_at = Some(NEXT.into());
    let switched = store.save_schedule_job(&switched).unwrap();
    store
        .finish_schedule_job(&switched, None, "completed", NEXT, Some(NEXT))
        .unwrap();
    assert_eq!(
        prompts(&store, &first.id),
        [
            (2, "Second draft".to_string()),
            (1, "First draft".to_string())
        ]
    );
    let history = store.list_schedule_versions(&first.id).unwrap();
    assert_eq!(history.versions[0].saved_at, edited.updated_at);
}

#[test]
fn history_keeps_the_latest_twenty_and_refuses_an_unreadable_version() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let mut current = store.save_schedule_job(&job("draft 0")).unwrap();
    for n in 1..25 {
        current.prompt = format!("draft {n}");
        current = store.save_schedule_job(&current).unwrap();
    }
    let kept = prompts(&store, &current.id);
    assert_eq!(kept.len(), 20);
    assert_eq!(kept[0], (25, "draft 24".to_string()));
    assert_eq!(kept[19], (6, "draft 5".to_string()));

    Connection::open(dir.path().join("jobs.db"))
        .unwrap()
        .execute(
            "UPDATE schedule_versions SET definition = 'not json' WHERE job_id = ?1 AND revision = 10",
            params![current.id],
        )
        .unwrap();
    let err = store.list_schedule_versions(&current.id).unwrap_err();
    assert!(err.to_string().contains("Version 10"), "{err}");
}

#[test]
fn restore_writes_the_old_configuration_as_a_new_version_and_keeps_the_live_job() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let conversation = store
        .create_conversation(Some("Bound chat".into()), None, None)
        .unwrap();
    let mut first = job("First draft");
    first.enabled = true;
    first.next_run_at = Some(NEXT.into());
    first.conversation_id = Some(conversation.id.clone());
    let first = store.save_schedule_job(&first).unwrap();
    store
        .finish_schedule_job(
            &first,
            None,
            "completed",
            "2026-12-01T00:00:00Z",
            Some(NEXT),
        )
        .unwrap();
    let mut edited = store.get_schedule_job(&first.id).unwrap();
    edited.prompt = "Second draft".into();
    edited.trigger = ScheduleTrigger::Cron {
        expr: "0 9 * * *".into(),
    };
    edited.tags = vec!["later".into()];
    store.save_schedule_job(&edited).unwrap();

    let mut asked = Vec::new();
    let restored = store
        .restore_schedule_version(&first.id, 1, 2, |trigger| {
            asked.push(trigger.clone());
            Ok(Some("2030-01-01T00:00:00+00:00".into()))
        })
        .unwrap();
    assert_eq!(asked, [ScheduleTrigger::Interval { secs: 600 }]);
    assert_eq!(restored.prompt, "First draft");
    assert_eq!(restored.trigger, ScheduleTrigger::Interval { secs: 600 });
    assert_eq!(restored.tags, ["release"]);
    assert!(restored.enabled);
    assert_eq!(
        restored.next_run_at.as_deref(),
        Some("2030-01-01T00:00:00+00:00")
    );
    assert_eq!(
        restored.conversation_id.as_deref(),
        Some(conversation.id.as_str())
    );
    assert_eq!(restored.run_count, 1);
    assert_eq!(restored.last_status.as_deref(), Some("completed"));
    assert_eq!(
        prompts(&store, &first.id),
        [
            (3, "First draft".to_string()),
            (2, "Second draft".to_string()),
            (1, "First draft".to_string())
        ]
    );

    // The history the caller saw is out of date: nothing is written.
    let stale = store
        .restore_schedule_version(&first.id, 2, 2, |_| Ok(None))
        .unwrap_err();
    assert_eq!(stale.code(), "SCH-013");
    let current = store
        .restore_schedule_version(&first.id, 3, 3, |_| Ok(None))
        .unwrap_err();
    assert_eq!(current.code(), "SCH-014");
    let missing = store
        .restore_schedule_version(&first.id, 99, 3, |_| Ok(None))
        .unwrap_err();
    assert_eq!(missing.code(), "STO-404");
    assert_eq!(prompts(&store, &first.id).len(), 3);
    assert_eq!(
        store.get_schedule_job(&first.id).unwrap().prompt,
        "First draft"
    );

    // A paused job stays paused with no next run, and the trigger is not asked about.
    let mut paused = store.get_schedule_job(&first.id).unwrap();
    paused.enabled = false;
    paused.next_run_at = None;
    store.save_schedule_job(&paused).unwrap();
    let back = store
        .restore_schedule_version(&first.id, 2, 3, |_| panic!("a paused job has no next run"))
        .unwrap();
    assert_eq!(back.prompt, "Second draft");
    assert!(!back.enabled);
    assert_eq!(back.next_run_at, None);
}

#[test]
fn restore_refuses_a_model_the_synced_directory_no_longer_offers() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    store
        .record_model_directory(&["gpt-kept".into(), "gpt-retired".into()])
        .unwrap();
    let mut first = job("With the retired model");
    first.model = Some("gpt-retired".into());
    let first = store.save_schedule_job(&first).unwrap();
    let mut edited = first.clone();
    edited.model = Some("gpt-kept".into());
    store.save_schedule_job(&edited).unwrap();
    store.record_model_directory(&["gpt-kept".into()]).unwrap();
    let err = store
        .restore_schedule_version(&first.id, 1, 2, |_| Ok(None))
        .unwrap_err();
    assert_eq!(err.code(), "MDL-002");
    assert_eq!(
        store.get_schedule_job(&first.id).unwrap().model.as_deref(),
        Some("gpt-kept")
    );
    assert_eq!(prompts(&store, &first.id).len(), 2);
}

#[test]
fn deleting_a_job_deletes_its_history() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(&dir);
    let saved = store.save_schedule_job(&job("Short-lived")).unwrap();
    assert!(store.delete_schedule_job(&saved.id).unwrap());
    let err = store.list_schedule_versions(&saved.id).unwrap_err();
    assert_eq!(err.code(), "STO-404");
    let left: i64 = Connection::open(dir.path().join("jobs.db"))
        .unwrap()
        .query_row("SELECT COUNT(*) FROM schedule_versions", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(left, 0);
}
