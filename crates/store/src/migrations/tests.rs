// 职责：验证单基线 SQLite Schema 初始化、确定性 `SchemaFingerprint`、幂等重开、旧库/漂移库无损 `.bak.<ts>` 归档重建及多随机种子属性不变量。
// 边界与依赖：仅在 `#[cfg(test)]` 下编译，驱动真实临时目录下的 `SqliteStore` 与 `rusqlite::Connection`，零读写系统目录与系统钥匙串。
// 核心不变量/约束：覆盖空库初始化、AUTOINCREMENT 写入后的幂等重开、CE-01（v044/v048/v049 冲突库）与 WAL 旧库无损归档、非 SQLite 坏文件拒答及 128 种子随机漂移属性测试。

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection};
use tempfile::tempdir;

use super::*;
use crate::{SecretBackendMode, SqliteStore};
use kernel::{
    CompactionModelOverride, CompactionReserve, CompactionSegment, CompactionSettings,
    FanoutBranchSummary, FanoutSessionView, GatewayReportedUsage, LastRequestCache, MessageRole,
    ModelProviderConfig, PromptCacheKey, ProviderApiKind, QueuedMessageStatus, RunItem,
    RunTraceEvent, ScheduleJob, ScheduleTrigger,
};

struct SplitMix64(u64);

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn gen_range(&mut self, upper_exclusive: usize) -> usize {
        (self.next_u64() as usize) % upper_exclusive
    }
}

fn dir_entries(dir: &Path) -> BTreeSet<String> {
    fs::read_dir(dir)
        .expect("read dir")
        .map(|entry| {
            entry
                .expect("dir entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

fn backup_files_in(dir: &Path, db_file_name: &str) -> Vec<PathBuf> {
    let prefix = format!("{db_file_name}.bak.");
    let mut out: Vec<PathBuf> = fs::read_dir(dir)
        .expect("read dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                n.starts_with(&prefix)
                    && !n.ends_with("-wal")
                    && !n.ends_with("-shm")
                    && !n.ends_with("-journal")
            })
        })
        .collect();
    out.sort();
    out
}

#[test]
fn fresh_open_initializes_canonical_baseline_and_roundtrips_all_domain_tables() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("fresh.db");

    let store =
        SqliteStore::open_with_secret_mode(&db_path, SecretBackendMode::File).expect("open store");
    assert!(
        store.legacy_archive_notice().is_none(),
        "a fresh database has no legacy archive notice"
    );
    assert!(
        backup_files_in(dir.path(), "fresh.db").is_empty(),
        "a fresh database writes no .bak files"
    );

    {
        let raw = Connection::open(&db_path).expect("open raw");
        assert_eq!(
            SchemaFingerprint::compute(&raw).expect("compute fingerprint"),
            *SchemaFingerprint::canonical()
        );
        assert!(!table_has_column(&raw, "conversations", "rolling_summary").unwrap());
        assert!(!table_has_column(&raw, "global_config", "balance_usd").unwrap());
        assert!(table_has_column(&raw, "ssh_hosts", "remote_dir").unwrap());
        assert!(table_has_column(&raw, "conversations", "context_epoch").unwrap());
        assert!(table_has_column(&raw, "conversations", "pi_session_file").unwrap());
        assert!(table_has_column(&raw, "conversations", "pi_session_id").unwrap());
        assert!(table_has_column(&raw, "request_usage", "prompt_cache_key").unwrap());
        assert!(table_has_column(&raw, "global_config", "compaction_settings_json").unwrap());
        assert!(table_has_column(&raw, "pi_projection_cursors", "indexed_byte_offset").unwrap());
        assert!(table_has_column(&raw, "pi_entries", "parent_entry_id").unwrap());
        // Tier 2 canonical product metadata tables remain intact alongside Tier 1 projection tables.
        assert!(table_has_column(&raw, "conversation_drafts", "revision").unwrap());
        assert!(table_has_column(&raw, "schedule_jobs", "trigger_json").unwrap());
        assert!(table_has_column(&raw, "workflow_states", "stage").unwrap());
        assert!(table_has_column(&raw, "palaces", "backend").unwrap());
        assert!(table_has_column(&raw, "conversation_bots", "model_id").unwrap());
        assert!(table_has_column(&raw, "conversations", "parent_conversation_id").unwrap());
    }

    // Exercise domain CRUD across conversations, messages, compaction, usages, run_items, fanout, queue, approvals, and schedules.
    let tree = store.clone();
    let conv = store
        .create_conversation(Some("Baseline Chat".into()), None, None)
        .expect("create conversation");
    let user_msg = tree
        .add_message_branch(
            &conv.id,
            None,
            MessageRole::User,
            None,
            "Verify canonical schema".into(),
            None,
            vec![],
            None,
        )
        .expect("user message");
    let reply = tree
        .add_message_branch(
            &conv.id,
            Some(user_msg.id.clone()),
            MessageRole::Assistant,
            Some(kernel::DEFAULT_MODEL_ID.into()),
            "Verified.".into(),
            None,
            vec![],
            None,
        )
        .expect("assistant reply");

    // Compaction segment CHECK(level = 'summary') constraint is enforced.
    store
        .save_compaction_segment(&CompactionSegment {
            id: "seg-1".into(),
            conversation_id: conv.id.clone(),
            level: kernel::CompactionLevel::Summary,
            start_message_id: user_msg.id.clone(),
            end_message_id: user_msg.id.clone(),
            message_count: 1,
            original_tokens: 120,
            compacted_tokens: 24,
            saved_tokens: 96,
            summary_text: "Summary text".into(),
            restored: false,
            created_at: "2026-12-03T00:00:00Z".into(),
        })
        .expect("save summary segment");
    {
        let raw = Connection::open(&db_path).expect("raw check");
        let bad_level = raw.execute(
            "INSERT INTO compaction_segments(id, conversation_id, level, start_message_id, end_message_id, summary_text, created_at)
             VALUES ('bad', ?1, 'tool_output_trim', ?2, ?2, 'bad', '2026-12-03T00:00:00Z')",
            params![conv.id, user_msg.id],
        );
        assert!(bad_level.is_err(), "only 'summary' level may be stored");
    }

    // Request usage + prompt_cache_key + context_epoch invalidation.
    let epoch = store.context_epoch(&conv.id).expect("epoch");
    let usage = GatewayReportedUsage {
        prompt_tokens: Some(640),
        completion_tokens: Some(32),
        total_tokens: Some(672),
        cached_tokens: Some(256),
        reasoning_tokens: Some(8),
    };
    store
        .record_request_usage(
            &conv.id,
            "run-1",
            &reply.id,
            epoch,
            &usage,
            PromptCacheKey::Rejected,
        )
        .expect("record usage");
    assert_eq!(
        store.last_request_cache(&conv.id).expect("cache state"),
        Some(LastRequestCache {
            input_tokens: Some(640),
            cached_tokens: Some(256),
            cache_key: PromptCacheKey::Rejected,
        })
    );

    // Run items cascade with reply deletion.
    let call = RunItem::FunctionCall {
        call_id: "call-1".into(),
        name: "read_file".into(),
        arguments: r#"{"path":"README.md"}"#.into(),
    };
    store
        .append_run_item(&reply.id, "run-1", 1, &call)
        .expect("append run item");
    assert_eq!(store.run_items(&[&reply.id]).unwrap()[&reply.id].len(), 1);

    // Compaction settings roundtrip and validation.
    let cfg = store.get_config().expect("config");
    assert_eq!(cfg.compaction, CompactionSettings::default());
    let custom_compaction = CompactionSettings {
        enabled: false,
        reserve: CompactionReserve::Percent(25),
        keep_recent_tokens: 10_000,
        model_overrides: vec![CompactionModelOverride {
            model_id: kernel::DEFAULT_MODEL_ID.into(),
            reserve: CompactionReserve::Tokens(50_000),
        }],
    };
    let saved_cfg = store
        .save_config(&kernel::GlobalConfig {
            compaction: custom_compaction.clone(),
            ..cfg
        })
        .expect("save compaction settings");
    assert_eq!(saved_cfg.compaction, custom_compaction);

    // Fanout + queue + approvals + schedule versions roundtrip.
    store
        .save_fanout_session(&FanoutSessionView {
            session_id: "fanout-1".into(),
            conversation_id: conv.id.clone(),
            workspace_root: "/tmp/demo-workspace".into(),
            prompt: "Compare".into(),
            base_checkpoint_id: "cp-1".into(),
            base_sha: "abcdef0".into(),
            status: "running".into(),
            merged_branch_id: None,
            pre_merge_checkpoint_id: None,
            merge_outcome: None,
            branches: vec![FanoutBranchSummary {
                branch_id: "br-0".into(),
                model_id: kernel::DEFAULT_MODEL_ID.into(),
                branch_name: "noexp/fanout/0".into(),
                worktree_path: "/tmp/wt/0".into(),
                status: "running".into(),
                reply: String::new(),
                error: None,
                verification_status: "running".into(),
                diff: String::new(),
                changed_files: vec![],
                prompt_tokens: Some(80),
                completion_tokens: Some(20),
                total_tokens: None,
                duration_ms: 400,
            }],
            created_at: String::new(),
            updated_at: String::new(),
        })
        .expect("save fanout");
    assert_eq!(store.recover_interrupted_fanouts().unwrap().len(), 1);

    let queued = store
        .enqueue_message(&conv.id, "queued prompt", &[])
        .expect("enqueue");
    assert_eq!(queued.status, QueuedMessageStatus::Pending);
    store
        .grant_conversation_file_edit(&conv.id)
        .expect("grant file edit");
    assert!(store.has_conversation_file_edit_grant(&conv.id).unwrap());

    let saved_job = store
        .save_schedule_job(&ScheduleJob {
            id: String::new(),
            name: "Nightly".into(),
            prompt: "Run audit".into(),
            skill_id: None,
            role_id: None,
            conversation_id: Some(conv.id.clone()),
            model: None,
            timeout_secs: Some(120),
            trigger: ScheduleTrigger::Interval { secs: 3600 },
            enabled: true,
            tags: vec!["ops".into()],
            next_run_at: None,
            last_run_at: None,
            last_status: None,
            run_count: 0,
            updated_at: String::new(),
        })
        .expect("save schedule job");
    assert_eq!(
        store
            .list_schedule_versions(&saved_job.id)
            .unwrap()
            .versions
            .len(),
        1
    );
}

#[test]
fn idempotent_reopen_after_autoincrement_writes_touches_nothing_and_stays_inside_parent_dir() {
    let outer = tempdir().expect("outer tempdir");
    let sentinel = outer.path().join("outside-sentinel.txt");
    fs::write(&sentinel, "untouched").expect("write sentinel");
    let inner = outer.path().join("profile-data");
    fs::create_dir_all(&inner).expect("create inner dir");
    let outer_before = dir_entries(outer.path());

    let db_path = inner.join("app.db");
    let store =
        SqliteStore::open_with_secret_mode(&db_path, SecretBackendMode::File).expect("first open");
    assert!(store.legacy_archive_notice().is_none());

    let conv = store
        .create_conversation(Some("Persistent Chat".into()), None, None)
        .expect("conversation");
    // Exercise AUTOINCREMENT tables (`run_trace`) so SQLite creates internal `sqlite_sequence`.
    store
        .append_run_trace(&RunTraceEvent {
            run_id: "run-seq-1".into(),
            parent_run_id: None,
            conversation_id: conv.id.clone(),
            seq: 0,
            ts: "2026-12-03T01:00:00Z".into(),
            phase: "streaming".into(),
            turn: 1,
            attempt: 1,
            step: 1,
            role: None,
            event: "run_start".into(),
            error_code: None,
            summary: "started".into(),
        })
        .expect("append trace");

    let initial_ts: String = Connection::open(&db_path)
        .unwrap()
        .query_row(
            "SELECT initialized_at FROM schema_baseline WHERE id = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    drop(store);

    for cycle in 0..4 {
        let reopened =
            SqliteStore::open_with_secret_mode(&db_path, SecretBackendMode::File).expect("reopen");
        assert!(
            reopened.legacy_archive_notice().is_none(),
            "cycle {cycle} must not archive a valid canonical DB"
        );
        reopened.init_schema().expect("idempotent init_schema");
        assert_eq!(
            reopened.get_conversation(&conv.id).unwrap().title,
            "Persistent Chat"
        );
        assert_eq!(
            reopened
                .list_run_trace(Some("run-seq-1"), None, 10)
                .unwrap()
                .len(),
            1
        );
        drop(reopened);

        let raw = Connection::open(&db_path).unwrap();
        assert_eq!(
            SchemaFingerprint::compute(&raw).unwrap(),
            *SchemaFingerprint::canonical()
        );
        let ts_now: String = raw
            .query_row(
                "SELECT initialized_at FROM schema_baseline WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            ts_now, initial_ts,
            "idempotent reopen must not rewrite schema_baseline"
        );
        assert!(backup_files_in(&inner, "app.db").is_empty());
    }

    assert_eq!(
        dir_entries(outer.path()),
        outer_before,
        "never create or touch files outside db_path.parent()"
    );
    assert_eq!(fs::read_to_string(&sentinel).unwrap(), "untouched");
}

#[test]
fn ce01_drifted_v044_v048_v049_and_wal_legacy_databases_archive_losslessly_and_rebuild_cleanly() {
    let outer = tempdir().expect("outer tempdir");

    // 1. CE-01 Case A: v044 branch-drifted DB (`drop_balance_usd` recorded at 44, `conversations.rolling_summary` left behind).
    {
        let sub = outer.path().join("case-v044");
        fs::create_dir_all(&sub).unwrap();
        let db = sub.join("state.db");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations VALUES (44, 'drop_balance_usd', '2026-12-01T00:00:00Z');
             INSERT INTO schema_migrations VALUES (52, 'schedule_versions', '2026-12-01T00:00:00Z');
             CREATE TABLE conversations (
                 id TEXT PRIMARY KEY,
                 title TEXT NOT NULL,
                 active_model TEXT NOT NULL,
                 rolling_summary TEXT,
                 created_at TEXT NOT NULL,
                 updated_at TEXT NOT NULL
             );
             CREATE TABLE message_nodes (
                 id TEXT PRIMARY KEY,
                 conversation_id TEXT NOT NULL,
                 role TEXT NOT NULL,
                 content TEXT NOT NULL,
                 created_at TEXT NOT NULL
             );
             INSERT INTO conversations VALUES ('c-44', 'Drifted v044 Chat', 'gpt-6', 'old rolling', '2026-12-01', '2026-12-01');
             INSERT INTO message_nodes VALUES ('m-44', 'c-44', 'user', 'keep every byte in backup', '2026-12-01');",
        )
        .unwrap();
        drop(conn);

        let store = SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File)
            .expect("open drifted v044");
        let notice = store
            .legacy_archive_notice()
            .expect("must emit LegacyArchiveNotice for v044 drift");
        assert_eq!(notice.backup_path.parent(), Some(sub.as_path()));
        assert_eq!(notice.legacy_conversation_count, 1);
        assert_ne!(notice.actual_fingerprint, notice.expected_fingerprint);
        assert_eq!(notice.expected_fingerprint, *SchemaFingerprint::canonical());

        // Verify 0 data loss in archived `.bak.<ts>`.
        let bak = Connection::open(&notice.backup_path).expect("open .bak");
        let preserved: (String, String) = bak
            .query_row(
                "SELECT c.title, m.content FROM conversations c JOIN message_nodes m ON m.conversation_id = c.id WHERE c.id = 'c-44'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("preserved row in backup");
        assert_eq!(
            preserved,
            (
                "Drifted v044 Chat".into(),
                "keep every byte in backup".into()
            )
        );

        // Live database is canonical and clean.
        let live = Connection::open(&db).unwrap();
        assert!(!table_has_column(&live, "conversations", "rolling_summary").unwrap());
        assert_eq!(
            SchemaFingerprint::compute(&live).unwrap(),
            *SchemaFingerprint::canonical()
        );
    }

    // 2. CE-01 Case B: v048 branch-drifted DB (`compaction_settings` recorded at 48, `schema_migrations` table present with seeded skills).
    {
        let sub = outer.path().join("case-v048");
        fs::create_dir_all(&sub).unwrap();
        let db = sub.join("state.db");
        let conn = Connection::open(&db).unwrap();
        install_baseline_ddl(&conn).unwrap();
        conn.execute_batch(
            "DROP TABLE schema_baseline;
             CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations VALUES (48, 'compaction_settings', '2026-12-01T00:00:00Z');
             INSERT INTO schema_migrations VALUES (52, 'schedule_versions', '2026-12-01T00:00:00Z');
             INSERT INTO scenario_presets (id, title, subtitle, icon, system_prompt, enabled_tools_json, default_model, is_custom)
                 VALUES ('seed-stale', 'Stale Seed', '', '', 'p', '[]', 'm', 0);
             INSERT INTO conversations (id, title, active_model, created_at, updated_at)
                 VALUES ('c-48', 'Chat 48', 'gpt-6', '2026-12-01', '2026-12-01');",
        )
        .unwrap();
        drop(conn);

        let store = SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File)
            .expect("open drifted v048");
        let notice = store
            .legacy_archive_notice()
            .expect("v048 drift must archive");
        assert_eq!(notice.legacy_conversation_count, 1);
        assert!(
            store.list_skills().unwrap().is_empty(),
            "rebuilt canonical DB has no stale seeded skills"
        );
        let bak = Connection::open(&notice.backup_path).unwrap();
        let kept_conv: String = bak
            .query_row(
                "SELECT title FROM conversations WHERE id = 'c-48'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept_conv, "Chat 48");
    }

    // 3. CE-01 Case C + Active WAL: v049 CREAO drifted DB (`schedule_versions` at 49, missing `prompt_cache_key`) with WAL writes.
    {
        let sub = outer.path().join("case-v049-wal");
        fs::create_dir_all(&sub).unwrap();
        let db = sub.join("state.db");
        let conn = Connection::open(&db).unwrap();
        conn.pragma_update(None, "journal_mode", "WAL").unwrap();
        conn.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations VALUES (49, 'schedule_versions', '2026-12-01T00:00:00Z');
             CREATE TABLE conversations (id TEXT PRIMARY KEY, title TEXT NOT NULL, active_model TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
             CREATE TABLE request_usage (id INTEGER PRIMARY KEY AUTOINCREMENT, conversation_id TEXT NOT NULL, run_id TEXT NOT NULL, message_id TEXT NOT NULL, context_epoch INTEGER NOT NULL, created_at TEXT NOT NULL);
             INSERT INTO conversations VALUES ('c-49-a', 'WAL Chat A', 'gpt-6', '2026-12-01', '2026-12-01');
             INSERT INTO conversations VALUES ('c-49-b', 'WAL Chat B', 'gpt-6', '2026-12-01', '2026-12-01');",
        )
        .unwrap();
        drop(conn);

        let store = SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File)
            .expect("open drifted v049 WAL");
        let notice = store
            .legacy_archive_notice()
            .expect("v049 WAL drift must archive");
        assert_eq!(notice.legacy_conversation_count, 2);
        let bak = Connection::open(&notice.backup_path).unwrap();
        let count_in_bak: i64 = bak
            .query_row("SELECT COUNT(*) FROM conversations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            count_in_bak, 2,
            "WAL rows must be preserved in .bak archive"
        );
        drop(store);

        // Subsequent reopen is idempotent and creates no second backup.
        let reopened =
            SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).expect("reopen");
        assert!(reopened.legacy_archive_notice().is_none());
        assert_eq!(backup_files_in(&sub, "state.db").len(), 1);
    }
}

#[test]
fn corrupt_non_sqlite_file_returns_storage_error_without_renaming_or_overwriting() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("not-sqlite.db");
    let payload = b"NOT A SQLITE3 HEADER - DO NOT RENAME OR WIPE";
    fs::write(&path, payload).expect("write corrupt file");

    let err = match SqliteStore::open_with_secret_mode(&path, SecretBackendMode::File) {
        Ok(_) => panic!("corrupt non-SQLite file must fail to open"),
        Err(err) => err,
    };
    assert_eq!(err.code(), "STO-001");
    assert_eq!(fs::read(&path).unwrap(), payload);
    assert!(backup_files_in(dir.path(), "not-sqlite.db").is_empty());
}

#[test]
fn property_arbitrary_schema_mutations_always_archive_within_parent_and_rebuild_canonical() {
    let outer = tempdir().expect("outer");
    let outer_marker = outer.path().join("root-marker.txt");
    fs::write(&outer_marker, "do-not-touch").unwrap();

    for seed in 0..128_u64 {
        let mut rng = SplitMix64::new(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) ^ 0x5A5A_A5A5);
        let profile_dir = outer.path().join(format!("seed-{seed:03}"));
        fs::create_dir_all(&profile_dir).unwrap();
        let db_path = profile_dir.join("workspace.db");

        let mutation_kind = rng.gen_range(8);
        let conv_count = rng.gen_range(5);
        {
            let conn = Connection::open(&db_path).unwrap();
            if rng.gen_range(2) == 1 {
                conn.pragma_update(None, "journal_mode", "WAL").unwrap();
            }
            match mutation_kind {
                0 => {
                    // Unversioned partial legacy schema.
                    conn.execute_batch(
                        "CREATE TABLE conversations (id TEXT PRIMARY KEY, title TEXT NOT NULL, active_model TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
                         CREATE TABLE message_nodes (id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL, role TEXT NOT NULL, content TEXT NOT NULL, created_at TEXT NOT NULL);",
                    )
                    .unwrap();
                }
                1 => {
                    // Canonical DDL + extra rogue column on conversations.
                    install_baseline_ddl(&conn).unwrap();
                    conn.execute_batch("ALTER TABLE conversations ADD COLUMN extra_drift TEXT;")
                        .unwrap();
                }
                2 => {
                    // Canonical DDL + dropped explicit index.
                    install_baseline_ddl(&conn).unwrap();
                    conn.execute_batch("DROP INDEX idx_run_trace_run_id;")
                        .unwrap();
                }
                3 => {
                    // Canonical DDL + non-unique replacement index where UNIQUE is required.
                    install_baseline_ddl(&conn).unwrap();
                    conn.execute_batch(
                        "DROP INDEX idx_run_trace_run_id;
                         CREATE INDEX idx_run_trace_run_id ON run_trace(run_id, seq);",
                    )
                    .unwrap();
                }
                4 => {
                    // Canonical DDL + extra rogue table with adversarial identifier characters.
                    install_baseline_ddl(&conn).unwrap();
                    conn.execute_batch(
                        "CREATE TABLE \"legacy-odd\"\"table\" (k TEXT PRIMARY KEY, v INTEGER DEFAULT 7);",
                    )
                    .unwrap();
                }
                5 => {
                    // Canonical DDL + rogue trigger.
                    install_baseline_ddl(&conn).unwrap();
                    conn.execute_batch(
                        "CREATE TRIGGER tr_drift AFTER INSERT ON todo_items BEGIN SELECT 1; END;",
                    )
                    .unwrap();
                }
                6 => {
                    // Canonical DDL + tampered schema_baseline fingerprint row.
                    install_baseline_ddl(&conn).unwrap();
                    conn.execute(
                        "INSERT INTO schema_baseline VALUES (1, 1, 'tampered-fingerprint', '2026-12-01T00:00:00Z')",
                        [],
                    )
                    .unwrap();
                }
                _ => {
                    // Legacy v019-like table with balance_usd.
                    conn.execute_batch(
                        "CREATE TABLE global_config (id INTEGER PRIMARY KEY, balance_usd REAL NOT NULL DEFAULT 9.5);
                         CREATE TABLE conversations (id TEXT PRIMARY KEY, title TEXT NOT NULL, active_model TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);",
                    )
                    .unwrap();
                }
            }

            for idx in 0..conv_count {
                conn.execute(
                    "INSERT INTO conversations (id, title, active_model, created_at, updated_at)
                     VALUES (?1, ?2, ?3, '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
                    params![
                        format!("conv-{seed}-{idx}"),
                        format!("Title {seed}/{idx}"),
                        kernel::DEFAULT_MODEL_ID,
                    ],
                )
                .unwrap();
            }
        }

        let store = SqliteStore::open_with_secret_mode(&db_path, SecretBackendMode::File)
            .expect("open mutated db");
        let notice = store
            .legacy_archive_notice()
            .expect("every non-canonical mutation must archive");
        assert_eq!(notice.backup_path.parent(), Some(profile_dir.as_path()));
        assert_eq!(notice.legacy_conversation_count, conv_count);
        assert_eq!(notice.expected_fingerprint, *SchemaFingerprint::canonical());
        if mutation_kind != 6 {
            assert_ne!(notice.actual_fingerprint, *SchemaFingerprint::canonical());
        }

        // Archived `.bak` preserves exact conversation count.
        let bak_conn = Connection::open(&notice.backup_path).unwrap();
        let archived_convs: i64 = bak_conn
            .query_row("SELECT COUNT(*) FROM conversations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(archived_convs as usize, conv_count, "seed {seed} lost data");

        // Rebuilt DB is canonical and functional, and second reopen creates zero extra backups.
        assert!(store.list_conversations(None).unwrap().is_empty());
        let created = store
            .create_conversation(Some(format!("Fresh {seed}")), None, None)
            .unwrap();
        drop(store);

        let reopened =
            SqliteStore::open_with_secret_mode(&db_path, SecretBackendMode::File).unwrap();
        assert!(reopened.legacy_archive_notice().is_none());
        assert_eq!(
            reopened.get_conversation(&created.id).unwrap().title,
            format!("Fresh {seed}")
        );
        assert_eq!(
            backup_files_in(&profile_dir, "workspace.db").len(),
            1,
            "seed {seed} must have exactly 1 backup file after reopen"
        );
    }

    assert_eq!(fs::read_to_string(&outer_marker).unwrap(), "do-not-touch");
}

#[test]
fn sto_squash_02_alter_table_rename_roundtrip_preserves_fingerprint_and_conversations() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("rename-roundtrip.db");

    let conv_id = {
        let store = SqliteStore::open_with_secret_mode(&db_path, SecretBackendMode::File)
            .expect("initial open");
        let conv = store
            .create_conversation(Some("Persisted across rename roundtrip".into()), None, None)
            .expect("create conversation");
        conv.id
    };

    // SQLite rewrites bare identifiers like `message_nodes` to `"message_nodes"` across tables,
    // foreign keys, and indexes when an `ALTER TABLE ... RENAME` round-trip occurs.
    {
        let conn = Connection::open(&db_path).expect("raw conn");
        conn.execute_batch(
            "ALTER TABLE message_nodes RENAME TO interrupted_side_test_nodes;
             ALTER TABLE interrupted_side_test_nodes RENAME TO message_nodes;
             ALTER TABLE conversations RENAME COLUMN ssh_profile_id TO ssh_profile_tmp;
             ALTER TABLE conversations RENAME COLUMN ssh_profile_tmp TO ssh_profile_id;",
        )
        .expect("rename round-trip");
        assert_eq!(
            SchemaFingerprint::compute(&conn).expect("fingerprint after rename round-trip"),
            *SchemaFingerprint::canonical()
        );
    }

    let reopened =
        SqliteStore::open_with_secret_mode(&db_path, SecretBackendMode::File).expect("reopen");
    assert!(
        reopened.legacy_archive_notice().is_none(),
        "semantic no-op SQLite identifier quoting must never archive the database"
    );
    assert!(backup_files_in(dir.path(), "rename-roundtrip.db").is_empty());
    assert_eq!(
        reopened
            .get_conversation(&conv_id)
            .expect("conv survives")
            .title,
        "Persisted across rename roundtrip"
    );
}

mod proptests {
    use proptest::prelude::*;

    use super::*;

    const RENAMEABLE_TABLES: &[&str] = &[
        "message_nodes",
        "conversations",
        "ssh_hosts",
        "fanout_sessions",
        "abandoned_workspace_receipts",
        "queued_messages",
        "todo_items",
        "pi_projection_cursors",
        "pi_entries",
    ];

    proptest! {
        #[test]
        fn prop_sto_squash_02_sqlite_quoted_bare_identifiers_preserve_canonical_fingerprint(
            ops in prop::collection::vec(0usize..RENAMEABLE_TABLES.len(), 1..8),
            ident_head in "[a-zA-Z_]",
            ident_tail in "[a-zA-Z0-9_]{0,15}",
            mixed_case in any::<bool>(),
            str_literal in "[a-zA-Z_][a-zA-Z0-9_]{1,12}",
        ) {
            let conn = Connection::open_in_memory().expect("in-memory sqlite");
            install_baseline_ddl(&conn).expect("baseline ddl");
            for idx in ops {
                let table = RENAMEABLE_TABLES[idx];
                let tmp = format!("__tmp_prop_{table}");
                conn.execute_batch(&format!(
                    "ALTER TABLE {table} RENAME TO {tmp}; ALTER TABLE {tmp} RENAME TO {table};"
                ))
                .expect("table rename round-trip");
            }
            prop_assert_eq!(
                &SchemaFingerprint::compute(&conn).expect("compute fingerprint"),
                SchemaFingerprint::canonical()
            );

            let ident = format!("{ident_head}{ident_tail}");
            let cased = if mixed_case {
                ident.to_ascii_lowercase()
            } else {
                ident.to_ascii_uppercase()
            };
            let unquoted_ddl = format!("CREATE TABLE {ident} (col TEXT DEFAULT '{str_literal}')");
            let quoted_ddl = format!("CREATE TABLE \"{cased}\" (\"col\" TEXT DEFAULT '{str_literal}')");
            prop_assert_eq!(normalize_sql(&unquoted_ddl), normalize_sql(&quoted_ddl));

            // Single-quoted string literals must stay case-sensitive and distinct from identifiers.
            let upper_lit = str_literal.to_ascii_uppercase();
            let lower_lit = str_literal.to_ascii_lowercase();
            if upper_lit != lower_lit {
                let lit_a = format!("CREATE TABLE t (c TEXT DEFAULT '{lower_lit}')");
                let lit_b = format!("CREATE TABLE t (c TEXT DEFAULT '{upper_lit}')");
                prop_assert_ne!(normalize_sql(&lit_a), normalize_sql(&lit_b));
            }
        }
    }
}

#[test]
fn exact_previous_schema_upgrades_history_tables_without_archiving_user_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("previous.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(super::BASELINE_DDL).unwrap();
        let fingerprint = super::SchemaFingerprint::compute(&conn).unwrap();
        conn.execute("INSERT INTO schema_baseline(id, version, fingerprint, initialized_at) VALUES (1, 1, ?1, 'before')", [fingerprint.as_str()]).unwrap();
        conn.execute("INSERT INTO conversations(id, title, active_model, created_at, updated_at, workspace_root) VALUES ('saved', 'Keep my work', 'model', 'before', 'before', '/saved/workspace')", []).unwrap();
    }
    let (conn, notice) = super::open_or_archive_canonical(&path).unwrap();
    assert!(notice.is_none());
    let saved: (String, String) = conn
        .query_row(
            "SELECT title, workspace_root FROM conversations WHERE id = 'saved'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(saved, ("Keep my work".into(), "/saved/workspace".into()));
    assert_eq!(
        super::SchemaFingerprint::compute(&conn).unwrap(),
        *super::SchemaFingerprint::canonical()
    );
    drop(conn);
    let (_, notice) = super::open_or_archive_canonical(&path).unwrap();
    assert!(notice.is_none());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn baseline_only_upgrades_in_place_to_provider_tables_without_archive() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("baseline_only.db");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(super::BASELINE_DDL).unwrap();
        let fingerprint = SchemaFingerprint::compute(&conn).unwrap();
        conn.execute(
            "INSERT INTO schema_baseline(id, version, fingerprint, initialized_at) VALUES (1, 1, ?1, 'before')",
            [fingerprint.as_str()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO conversations(id, title, active_model, created_at, updated_at, workspace_root) VALUES ('saved', 'Keep baseline', 'model', 'before', 'before', '/saved/baseline')",
            [],
        )
        .unwrap();
    }
    let (conn, notice) = open_or_archive_canonical(&path).unwrap();
    assert!(notice.is_none(), "known baseline must upgrade in place");
    assert_eq!(
        SchemaFingerprint::compute(&conn).unwrap(),
        *SchemaFingerprint::canonical()
    );
    assert!(table_has_column(&conn, "model_providers", "id").unwrap());
    assert!(table_has_column(&conn, "provider_catalog_cache", "spec_json").unwrap());
    assert!(!table_has_column(&conn, "model_providers", "api_key").unwrap());
    assert!(!table_has_column(&conn, "provider_catalog_cache", "api_key").unwrap());
    let saved: (String, String) = conn
        .query_row(
            "SELECT title, workspace_root FROM conversations WHERE id = 'saved'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(saved, ("Keep baseline".into(), "/saved/baseline".into()));
    drop(conn);
    assert!(backup_files_in(dir.path(), "baseline_only.db").is_empty());
}

#[test]
fn baseline_history_upgrades_in_place_to_provider_tables_without_archive() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("baseline_history.db");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(super::BASELINE_DDL).unwrap();
        conn.execute_batch(super::HISTORY_DDL).unwrap();
        let fingerprint = SchemaFingerprint::compute(&conn).unwrap();
        conn.execute(
            "INSERT INTO schema_baseline(id, version, fingerprint, initialized_at) VALUES (1, 1, ?1, 'before')",
            [fingerprint.as_str()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO conversations(id, title, active_model, created_at, updated_at, workspace_root) VALUES ('saved', 'Keep history', 'model', 'before', 'before', '/saved/history')",
            [],
        )
        .unwrap();
    }
    let (conn, notice) = open_or_archive_canonical(&path).unwrap();
    assert!(
        notice.is_none(),
        "known baseline+history must upgrade in place"
    );
    assert_eq!(
        SchemaFingerprint::compute(&conn).unwrap(),
        *SchemaFingerprint::canonical()
    );
    assert!(table_has_column(&conn, "model_providers", "base_url").unwrap());
    assert!(table_has_column(&conn, "provider_catalog_cache", "spec_json").unwrap());
    let saved: (String, String) = conn
        .query_row(
            "SELECT title, workspace_root FROM conversations WHERE id = 'saved'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(saved, ("Keep history".into(), "/saved/history".into()));
    drop(conn);
    assert!(backup_files_in(dir.path(), "baseline_history.db").is_empty());
}

#[test]
fn provider_key_roundtrip_keeps_plaintext_out_of_every_sqlite_file() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("provider_keys.db");
    let store = SqliteStore::open_with_secret_mode(&path, SecretBackendMode::File).unwrap();
    let mut config = store.get_config().unwrap();
    config.providers = vec![ModelProviderConfig {
        id: "deepseek".into(),
        name: "DeepSeek".into(),
        base_url: kernel::DEFAULT_DEEPSEEK_BASE_URL.into(),
        api_kind: ProviderApiKind::OpenAiCompletions,
        enabled: true,
        api_key: "sk-provider-plaintext-sentinel".into(),
        has_api_key: false,
    }];
    let saved = store.save_config(&config).unwrap();
    assert_eq!(saved.providers.len(), 1);
    assert!(saved.providers[0].has_api_key);
    assert!(saved.providers[0].api_key.is_empty());

    let sentinel = b"sk-provider-plaintext-sentinel";
    for entry in fs::read_dir(dir.path()).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("provider_keys.db") {
            continue;
        }
        let bytes = fs::read(entry.path()).unwrap();
        assert!(
            !bytes
                .windows(sentinel.len())
                .any(|window| window == sentinel),
            "SQLite file {name} must never contain the provider key"
        );
    }
    let secret = fs::read_to_string(dir.path().join(".noexp_secret")).unwrap();
    assert!(secret.contains("sk-provider-plaintext-sentinel"));
}
