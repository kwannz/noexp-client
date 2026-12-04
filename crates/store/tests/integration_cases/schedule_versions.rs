// 职责：验证定时任务历史版本（最近 20 版保留、无变更不记新版本、回滚写新版本与旧库归档）的真实 SQLite 持久化行为。
// 边界与依赖：通过公共 `SqliteStore` 接口与真实临时目录 SQLite 文件进行集成测试。
// 核心不变量/约束：零系统钥匙串访问（使用 `SecretBackendMode::File`），不兼容旧库先无损归档 `.bak.<ts>` 再重建规范基线。

use kernel::{ScheduleJob, ScheduleTrigger};
use rusqlite::{params, Connection};
use store::{SchemaFingerprint, SecretBackendMode, SqliteStore};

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
fn legacy_pre_squash_schedule_database_archives_to_bak_without_data_loss_and_rebuilds_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jobs.db");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT, applied_at TEXT);
         INSERT INTO schema_migrations VALUES (43, 'group_bots', '2026-11-01T00:00:00Z');
         CREATE TABLE schedule_jobs (
             id TEXT PRIMARY KEY,
             name TEXT NOT NULL,
             prompt TEXT NOT NULL,
             model TEXT,
             trigger_json TEXT NOT NULL,
             enabled INTEGER NOT NULL DEFAULT 1,
             tags_json TEXT NOT NULL DEFAULT '[]',
             last_status TEXT,
             run_count INTEGER NOT NULL DEFAULT 0,
             updated_at TEXT NOT NULL,
             timeout_secs INTEGER
         );",
    )
    .unwrap();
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
    let notice = store
        .legacy_archive_notice()
        .expect("legacy v043 schedule DB must archive to .bak");
    assert_eq!(notice.expected_fingerprint, *SchemaFingerprint::canonical());
    let bak = Connection::open(&notice.backup_path).unwrap();
    let preserved: (String, i64) = bak
        .query_row(
            "SELECT prompt, run_count FROM schedule_jobs WHERE id = 'existing'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(preserved, ("Real earlier prompt".into(), 7));

    let saved = store.save_schedule_job(&job("Canonical schedule")).unwrap();
    let history = store.list_schedule_versions(&saved.id).unwrap();
    assert_eq!(history.limit, 20);
    assert_eq!(history.versions.len(), 1);
    assert_eq!(history.versions[0].revision, 1);
    assert_eq!(history.versions[0].definition.prompt, "Canonical schedule");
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
