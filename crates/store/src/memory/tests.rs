// 职责：通过真实 SQLite 与密钥文件验证记忆宫殿的隔离、检索和并发行为。
// 边界与依赖：仅使用临时目录及正式存储入口，不访问用户数据或系统钥匙串。
// 核心不变量：检索结果准确，取消释放资源，不同宫殿并行操作互不串数据。
use kernel::{MemorySource, MemoryStore};
use tempfile::tempdir;

use crate::memory::{EmbeddedSqliteMemoryStore, PalaceSecretStore};

#[path = "../../tests/support/memory_entry.rs"]
mod memory_entry;
use memory_entry::make_entry;

#[tokio::test]
async fn caller_palace_ids_use_distinct_random_files_across_restarts() {
    let dir = tempdir().unwrap();
    let store = EmbeddedSqliteMemoryStore::open(dir.path()).unwrap();
    store
        .save(&make_entry(
            "x y",
            "general",
            "amber orchard",
            MemorySource::ExplicitUser,
            None,
        ))
        .await
        .unwrap();
    assert!(
        store.list("x_y", None, None, 10).await.unwrap().is_empty(),
        "F3: other palace read the first palace's fact"
    );
    store
        .save(&make_entry(
            "x_y",
            "general",
            "violet harbour",
            MemorySource::ExplicitUser,
            None,
        ))
        .await
        .unwrap();
    let a = store.palace_db_path("x y").unwrap();
    let b = store.palace_db_path("x_y").unwrap();
    assert_ne!(a, b);
    for file in [&a, &b] {
        let id = uuid::Uuid::parse_str(file.file_stem().unwrap().to_str().unwrap()).unwrap();
        assert_eq!(id.get_version_num(), 4);
        assert_eq!(file.parent(), Some(dir.path()));
    }
    drop(store);
    let reopened = EmbeddedSqliteMemoryStore::open(dir.path()).unwrap();
    assert_eq!(reopened.palace_db_path("x y").unwrap(), a);
    assert_eq!(reopened.palace_db_path("x_y").unwrap(), b);
    assert_eq!(
        reopened.list("x y", None, None, 10).await.unwrap()[0].content,
        "amber orchard"
    );
    assert!(reopened
        .search("x_y", "amber", None, 10)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn dual_palace_physical_isolation_prevents_cross_palace_leakage() {
    let dir = tempdir().expect("tempdir");
    let store = EmbeddedSqliteMemoryStore::open(dir.path()).expect("open embedded memory");

    let saved_a = store
        .save(&make_entry(
            "palace-work",
            "backend",
            "Work project uses Rust workspace with 8 crates and PostgreSQL",
            MemorySource::ExplicitUser,
            Some("conv-1"),
        ))
        .await
        .expect("save to palace-work");

    let saved_b = store
        .save(&make_entry(
            "palace-personal",
            "recipes",
            "Personal pasta recipe needs basil and olive oil",
            MemorySource::ExplicitUser,
            Some("conv-2"),
        ))
        .await
        .expect("save to palace-personal");

    // Verify separate physical .db files exist on disk
    assert!(store.palace_db_path("palace-work").unwrap().exists());
    assert!(store.palace_db_path("palace-personal").unwrap().exists());
    assert_ne!(
        store.palace_db_path("palace-work").unwrap(),
        store.palace_db_path("palace-personal").unwrap()
    );

    // Searching Palace A cannot find Palace B's memories
    let work_hits_for_pasta = store
        .search("palace-work", "pasta basil", None, 5)
        .await
        .expect("search palace-work");
    assert!(work_hits_for_pasta.is_empty());

    // Searching Palace B cannot find Palace A's memories
    let personal_hits_for_rust = store
        .search("palace-personal", "Rust PostgreSQL", None, 5)
        .await
        .expect("search palace-personal");
    assert!(personal_hits_for_rust.is_empty());

    // Each palace finds its own entry cleanly
    let work_hits = store
        .search("palace-work", "Rust workspace", Some("backend"), 5)
        .await
        .expect("search own palace");
    assert_eq!(work_hits.len(), 1);
    assert_eq!(work_hits[0].entry.id, saved_a.id);

    let personal_list = store
        .list("palace-personal", None, None, 10)
        .await
        .expect("list personal");
    assert_eq!(personal_list.len(), 1);
    assert_eq!(personal_list[0].id, saved_b.id);
}

#[tokio::test]
async fn keyword_search_export_import_and_rebuild_work_end_to_end() {
    let dir = tempdir().expect("tempdir");
    let store = EmbeddedSqliteMemoryStore::open(dir.path()).expect("open embedded memory");

    let e1 = store
        .save(&make_entry(
            "palace-main",
            "prefs",
            "用户偏好使用简体中文回复并且要求代码简洁",
            MemorySource::ExplicitUser,
            Some("c1"),
        ))
        .await
        .expect("save CJK entry");
    let e2 = store
        .save(&make_entry(
            "palace-main",
            "arch",
            "Deploy service on Tokyo cluster with TLS 1.3",
            MemorySource::ExplicitModel,
            Some("c1"),
        ))
        .await
        .expect("save English entry");

    // Keyword search works for both CJK and English
    let cjk_hits = store
        .search("palace-main", "简体中文", None, 5)
        .await
        .expect("CJK keyword search");
    assert_eq!(cjk_hits.len(), 1);
    assert_eq!(cjk_hits[0].entry.id, e1.id);

    let english_hits = store
        .search("palace-main", "Tokyo", None, 5)
        .await
        .expect("English keyword search");
    assert_eq!(english_hits.len(), 1);
    assert_eq!(english_hits[0].entry.id, e2.id);

    // Export from palace-main and import into palace-backup
    let exported = store.export_entries("palace-main").await.expect("export");
    assert_eq!(exported.len(), 2);

    let imported_count = store
        .import_entries("palace-backup", &exported)
        .await
        .expect("import");
    assert_eq!(imported_count, 2);

    let rebuilt = store
        .rebuild_index("palace-backup")
        .await
        .expect("rebuild index");
    assert_eq!(rebuilt, 2);

    let backup_hits = store
        .search("palace-backup", "Tokyo cluster", None, 5)
        .await
        .expect("search backup");
    assert_eq!(backup_hits.len(), 1);
}

#[tokio::test]
async fn delete_auto_for_conversation_cascades_only_auto_distill_and_preserves_explicit() {
    let dir = tempdir().expect("tempdir");
    let store = EmbeddedSqliteMemoryStore::open(dir.path()).expect("open embedded memory");

    let auto_entry = store
        .save(&make_entry(
            "palace-a",
            "general",
            "Auto distilled note from conv-del",
            MemorySource::AutoDistill,
            Some("conv-del"),
        ))
        .await
        .expect("save auto");
    let explicit_user = store
        .save(&make_entry(
            "palace-a",
            "general",
            "User explicitly asked to remember this forever",
            MemorySource::ExplicitUser,
            Some("conv-del"),
        ))
        .await
        .expect("save explicit user");
    let explicit_model = store
        .save(&make_entry(
            "palace-a",
            "general",
            "Model remembered fact in pure turn",
            MemorySource::ExplicitModel,
            Some("conv-del"),
        ))
        .await
        .expect("save explicit model");
    let other_conv_auto = store
        .save(&make_entry(
            "palace-a",
            "general",
            "Auto distilled from another conversation",
            MemorySource::AutoDistill,
            Some("conv-keep"),
        ))
        .await
        .expect("save other conv auto");

    let deleted_count = store
        .delete_auto_for_conversation("conv-del")
        .await
        .expect("cascade delete auto");
    assert_eq!(deleted_count, 1);

    let remaining = store
        .list("palace-a", None, None, 20)
        .await
        .expect("list remaining");
    let remaining_ids: Vec<&str> = remaining.iter().map(|e| e.id.as_str()).collect();
    assert!(!remaining_ids.contains(&auto_entry.id.as_str()));
    assert!(remaining_ids.contains(&explicit_user.id.as_str()));
    assert!(remaining_ids.contains(&explicit_model.id.as_str()));
    assert!(remaining_ids.contains(&other_conv_auto.id.as_str()));
}

#[test]
fn palace_secret_store_keeps_one_restricted_file_per_palace() {
    let dir = tempdir().expect("tempdir");
    let secrets = PalaceSecretStore::new(dir.path());
    assert!(secrets.get_api_key("palace-qdrant").unwrap().is_none());
    secrets
        .set_api_key("palace-qdrant", "qdr-secret-key-999")
        .expect("set secret");
    let loaded = secrets
        .get_api_key("palace-qdrant")
        .expect("get secret")
        .expect("secret present");
    assert_eq!(loaded.expose(), "qdr-secret-key-999");
    assert_eq!(format!("{loaded:?}"), "[REDACTED]");

    let files: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    let secret_path = dir.path().join(".noexp_palace_palace-qdrant.secret");
    let lock_path = dir.path().join(".noexp_palace_palace-qdrant.secret.lock");
    assert_eq!(files.len(), 2, "one secret and its stable lock: {files:?}");
    assert_eq!(
        std::fs::read_to_string(&secret_path).unwrap(),
        "qdr-secret-key-999"
    );
    assert!(std::fs::read(&lock_path).unwrap().is_empty());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [&secret_path, &lock_path] {
            let mode = std::fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
    let reopened = PalaceSecretStore::new(dir.path());
    assert_eq!(
        reopened
            .get_api_key("palace-qdrant")
            .unwrap()
            .unwrap()
            .expose(),
        "qdr-secret-key-999"
    );
    assert!(reopened.get_api_key("palace-other").unwrap().is_none());

    secrets
        .delete_api_key("palace-qdrant")
        .expect("delete secret");
    assert!(secrets.get_api_key("palace-qdrant").unwrap().is_none());
    assert!(reopened.get_api_key("palace-qdrant").unwrap().is_none());
    assert!(!secret_path.exists());
    assert!(std::fs::read(lock_path).unwrap().is_empty());
}

fn memory_columns(path: &std::path::Path) -> Vec<String> {
    let conn = rusqlite::Connection::open(path).unwrap();
    let mut stmt = conn
        .prepare("SELECT name FROM pragma_table_info('memories')")
        .unwrap();
    let names = stmt.query_map([], |row| row.get::<_, String>(0)).unwrap();
    names.map(Result::unwrap).collect()
}

#[tokio::test]
async fn new_palaces_store_no_embeddings_and_old_palace_files_still_recall_by_keyword() {
    let dir = tempdir().unwrap();
    let store = EmbeddedSqliteMemoryStore::open(dir.path()).unwrap();
    let saved = store
        .save(&make_entry(
            "fresh",
            "ops",
            "Rotate the staging certificate on Mondays",
            MemorySource::ExplicitUser,
            None,
        ))
        .await
        .unwrap();
    let columns = memory_columns(&store.palace_db_path("fresh").unwrap());
    assert!(columns.contains(&"content".to_string()));
    assert!(
        !columns.contains(&"embedding".to_string()),
        "EMBED-DEL-01: new palace still has {columns:?}"
    );
    let hits = store.search("fresh", "certificate", None, 5).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].entry.id, saved.id);

    // A palace file written before EMBED-DEL-01 keeps its unused embedding column (and any blob in it).
    let old_path = store.palace_db_path("old").unwrap();
    {
        let old = rusqlite::Connection::open(&old_path).unwrap();
        old.execute_batch("CREATE TABLE memories (
            id TEXT PRIMARY KEY, palace_id TEXT NOT NULL, room TEXT NOT NULL,
            content TEXT NOT NULL, source TEXT NOT NULL, conversation_id TEXT,
            message_id TEXT, created_at TEXT NOT NULL, embedding BLOB);
            CREATE VIRTUAL TABLE memories_fts USING fts5(id UNINDEXED, room, content, tokenize = 'unicode61');
            INSERT INTO memories VALUES ('kept', 'old', 'ops', 'Backups run nightly at 02:00', 'explicit_user', NULL, NULL, '2026-11-01', x'0000803f');
            INSERT INTO memories_fts (id, room, content) VALUES ('kept', 'ops', 'Backups run nightly at 02:00');").unwrap();
    }
    store
        .save(&make_entry(
            "old",
            "ops",
            "Backups are copied to the cold region",
            MemorySource::ExplicitUser,
            None,
        ))
        .await
        .unwrap();
    let ids: Vec<String> = store
        .search("old", "Backups", None, 5)
        .await
        .unwrap()
        .into_iter()
        .map(|h| h.entry.id)
        .collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&"kept".to_string()));
    assert!(memory_columns(&old_path).contains(&"embedding".to_string()));
}

/// M13-CONTEXT-01: a context deadline around `search` must fire while another SQLite
/// connection holds the palace index lock, and cancelled lookups must not occupy blocking
/// workers or register storage IDs for palaces that were never saved.
#[test]
fn cancelled_searches_waiting_for_the_palace_index_do_not_block_or_claim_storage_ids() {
    use std::time::{Duration, Instant};
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(2)
        .build()
        .expect("runtime with two blocking workers");
    runtime.block_on(async {
        let dir = tempdir().unwrap();
        let store = EmbeddedSqliteMemoryStore::open(dir.path()).unwrap();
        let saved = store
            .save(&make_entry(
                "existing",
                "facts",
                "Known February invoice.",
                MemorySource::ExplicitUser,
                None,
            ))
            .await
            .unwrap();
        let index_path = dir.path().join(".palace-files.sqlite3");
        let index = rusqlite::Connection::open(&index_path).expect("second index connection");
        index
            .execute_batch("BEGIN EXCLUSIVE")
            .expect("hold the real index write lock");

        let mut active = Box::pin(store.search("existing", "February", None, 2));
        assert!(
            tokio::time::timeout(Duration::from_millis(35), &mut active)
                .await
                .is_err(),
            "the search blocked the async runtime instead of honouring its deadline"
        );
        for queued in ["queued-a", "queued-b", "queued-c"] {
            assert!(tokio::time::timeout(
                Duration::from_millis(20),
                store.search(queued, "February", None, 2)
            )
            .await
            .is_err());
        }
        let probe = index_path.clone();
        let independent = tokio::time::timeout(
            Duration::from_millis(200),
            tokio::task::spawn_blocking(move || {
                std::fs::metadata(probe).map(|m| m.len()).unwrap_or(0)
            }),
        )
        .await;
        index
            .execute_batch("COMMIT")
            .expect("release the index lock");
        let hits = active
            .await
            .expect("active search resumes after the lock is released");
        assert!(hits.iter().any(|hit| hit.entry.id == saved.id));
        assert!(
            independent
                .expect("cancelled searches exhausted the blocking workers")
                .expect("probe task")
                > 0
        );

        index
            .execute_batch("BEGIN EXCLUSIVE")
            .expect("lock before an in-flight read starts");
        assert!(tokio::time::timeout(
            Duration::from_millis(35),
            store.search("queued-in-flight", "February", None, 2)
        )
        .await
        .is_err());
        index
            .execute_batch("COMMIT")
            .expect("release the in-flight read");
        let control = store.search("existing", "February", None, 2).await.unwrap();
        assert!(control.iter().any(|hit| hit.entry.id == saved.id));
        let started = Instant::now();
        loop {
            let count: u32 = index
                .query_row(
                    "SELECT COUNT(*) FROM palace_files WHERE palace_id LIKE 'queued-%'",
                    [],
                    |row| row.get(0),
                )
                .expect("read the persisted palace mapping");
            assert_eq!(
                count, 0,
                "a cancelled search registered a storage ID for an unsaved palace"
            );
            if started.elapsed() >= Duration::from_millis(250) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
}

/// M13-CONTEXT-01: save, list, delete, rebuild_index and delete_auto_for_conversation must honour a
/// context deadline while another SQLite connection holds the palace index, the same as search,
/// instead of busy-waiting on the async thread; a cancelled one must not hold up later operations.
#[test]
fn every_palace_operation_honours_its_deadline_while_the_index_is_locked() {
    use std::time::{Duration, Instant};
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(2)
        .build()
        .expect("runtime with two blocking workers");
    runtime.block_on(async {
        let dir = tempdir().unwrap();
        let store = EmbeddedSqliteMemoryStore::open(dir.path()).unwrap();
        let kept = store
            .save(&make_entry(
                "existing",
                "facts",
                "Known March invoice.",
                MemorySource::AutoDistill,
                Some("conv-locked"),
            ))
            .await
            .unwrap();
        let index_path = dir.path().join(".palace-files.sqlite3");
        let index = rusqlite::Connection::open(&index_path).expect("second index connection");
        index
            .execute_batch("BEGIN EXCLUSIVE")
            .expect("hold the real index write lock");

        let deadline = Duration::from_millis(35);
        let mut timings = Vec::new();
        let started = Instant::now();
        let save = tokio::time::timeout(
            deadline,
            store.save(&make_entry(
                "existing",
                "facts",
                "Saved while locked.",
                MemorySource::ExplicitUser,
                None,
            )),
        )
        .await;
        timings.push(("save", started.elapsed(), save.is_err()));
        let started = Instant::now();
        let list = tokio::time::timeout(deadline, store.list("existing", None, None, 10)).await;
        timings.push(("list", started.elapsed(), list.is_err()));
        let started = Instant::now();
        let delete = tokio::time::timeout(deadline, store.delete("existing", &kept.id)).await;
        timings.push(("delete", started.elapsed(), delete.is_err()));
        let started = Instant::now();
        let rebuild = tokio::time::timeout(deadline, store.rebuild_index("existing")).await;
        timings.push(("rebuild_index", started.elapsed(), rebuild.is_err()));
        let started = Instant::now();
        let cascade =
            tokio::time::timeout(deadline, store.delete_auto_for_conversation("conv-locked")).await;
        timings.push((
            "delete_auto_for_conversation",
            started.elapsed(),
            cascade.is_err(),
        ));
        index
            .execute_batch("COMMIT")
            .expect("release the index lock");

        for (name, elapsed, timed_out) in timings {
            assert!(
                timed_out,
                "{name} finished on the async thread instead of honouring its deadline"
            );
            assert!(
                elapsed < Duration::from_millis(1000),
                "{name} blocked the async runtime for {elapsed:?}"
            );
        }
        let listed = store.list("existing", None, None, 10).await.unwrap();
        assert!(listed.iter().any(|entry| entry.id == kept.id));
    });
}
