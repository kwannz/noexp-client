use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use kernel::{MemoryEntry, MemorySource, MemoryStore};
use tempfile::tempdir;

use crate::memory::{
    decode_embedding_le, encode_embedding_le, EmbeddedSqliteMemoryStore, PalaceSecretStore,
};
use crate::secrets::KeyringProvider;

#[derive(Default)]
struct FakeKeyringProvider {
    entries: Mutex<HashMap<(String, String), String>>,
}

impl KeyringProvider for FakeKeyringProvider {
    fn get_password(&self, service: &str, account: &str) -> Result<Option<String>, String> {
        let guard = self.entries.lock().expect("lock fake keyring");
        Ok(guard
            .get(&(service.to_string(), account.to_string()))
            .cloned())
    }

    fn set_password(&self, service: &str, account: &str, secret: &str) -> Result<(), String> {
        let mut guard = self.entries.lock().expect("lock fake keyring");
        guard.insert(
            (service.to_string(), account.to_string()),
            secret.to_string(),
        );
        Ok(())
    }

    fn delete_password(&self, service: &str, account: &str) -> Result<(), String> {
        let mut guard = self.entries.lock().expect("lock fake keyring");
        guard.remove(&(service.to_string(), account.to_string()));
        Ok(())
    }
}

fn make_entry(
    palace_id: &str,
    room: &str,
    content: &str,
    source: MemorySource,
    conv_id: Option<&str>,
) -> MemoryEntry {
    MemoryEntry {
        id: String::new(),
        palace_id: palace_id.to_string(),
        room: room.to_string(),
        content: content.to_string(),
        source,
        conversation_id: conv_id.map(ToString::to_string),
        message_id: Some("msg-1".to_string()),
        created_at: String::new(),
    }
}

#[tokio::test]
async fn caller_palace_ids_use_distinct_random_files_across_restarts() {
    let dir = tempdir().unwrap();
    let store = EmbeddedSqliteMemoryStore::open(dir.path()).unwrap();
    store.save(&make_entry("x y", "general", "amber orchard", MemorySource::ExplicitUser, None), None).await.unwrap();
    assert!(store.list("x_y", None, None, 10).await.unwrap().is_empty(), "F3: other palace read the first palace's fact");
    store.save(&make_entry("x_y", "general", "violet harbour", MemorySource::ExplicitUser, None), None).await.unwrap();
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
    assert_eq!(reopened.list("x y", None, None, 10).await.unwrap()[0].content, "amber orchard");
    assert!(reopened.search("x_y", "amber", None, None, 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn legacy_colliding_palace_file_migrates_each_owners_rows_and_search_index() {
    let dir = tempdir().unwrap();
    let legacy_path = dir.path().join("x_y.db");
    let legacy = rusqlite::Connection::open(&legacy_path).unwrap();
    legacy.execute_batch("CREATE TABLE memories (
        id TEXT PRIMARY KEY, palace_id TEXT NOT NULL, room TEXT NOT NULL,
        content TEXT NOT NULL, source TEXT NOT NULL, conversation_id TEXT,
        message_id TEXT, created_at TEXT NOT NULL, embedding BLOB);
        INSERT INTO memories VALUES ('a', 'x y', 'general', 'amber orchard', 'explicit_user', NULL, NULL, '2026-12-01', NULL);
        INSERT INTO memories VALUES ('b', 'x_y', 'general', 'violet harbour', 'explicit_user', NULL, NULL, '2026-12-01', NULL);").unwrap();
    drop(legacy);
    let store = EmbeddedSqliteMemoryStore::open(dir.path()).unwrap();
    let a = store.list("x y", None, None, 10).await.unwrap();
    let b = store.list("x_y", None, None, 10).await.unwrap();
    assert_eq!(a.len(), 1, "F3: migration did not split the old shared file");
    assert_eq!(b.len(), 1);
    assert_eq!(a[0].id, "a");
    assert_eq!(b[0].id, "b");
    assert_eq!(store.search("x y", "amber", None, None, 10).await.unwrap().len(), 1);
    assert!(store.search("x_y", "amber", None, None, 10).await.unwrap().is_empty());
    assert!(!legacy_path.exists());
    drop(store);
    let reopened = EmbeddedSqliteMemoryStore::open(dir.path()).unwrap();
    assert_eq!(reopened.list("x_y", None, None, 10).await.unwrap(), b);
}

#[test]
fn failed_palace_migration_preserves_the_original_file() {
    let dir = tempdir().unwrap();
    let legacy = dir.path().join("broken.db");
    std::fs::write(&legacy, b"not a SQLite database").unwrap();
    assert!(EmbeddedSqliteMemoryStore::open(dir.path()).is_err());
    assert_eq!(std::fs::read(legacy).unwrap(), b"not a SQLite database");
}

#[tokio::test]
async fn dual_palace_physical_isolation_prevents_cross_palace_leakage() {
    let dir = tempdir().expect("tempdir");
    let store = EmbeddedSqliteMemoryStore::open(dir.path()).expect("open embedded memory");

    let saved_a = store
        .save(
            &make_entry(
                "palace-work",
                "backend",
                "Work project uses Rust workspace with 8 crates and PostgreSQL",
                MemorySource::ExplicitUser,
                Some("conv-1"),
            ),
            Some(&[1.0, 0.0, 0.0]),
        )
        .await
        .expect("save to palace-work");

    let saved_b = store
        .save(
            &make_entry(
                "palace-personal",
                "recipes",
                "Personal pasta recipe needs basil and olive oil",
                MemorySource::ExplicitUser,
                Some("conv-2"),
            ),
            Some(&[0.0, 1.0, 0.0]),
        )
        .await
        .expect("save to palace-personal");

    // Verify separate physical .db files exist on disk
    assert!(store.palace_db_path("palace-work").unwrap().exists());
    assert!(store.palace_db_path("palace-personal").unwrap().exists());
    assert_ne!(
        store.palace_db_path("palace-work").unwrap(),
        store.palace_db_path("palace-personal").unwrap()
    );

    // Searching Palace A cannot find Palace B's memories (keyword or vector)
    let work_hits_for_pasta = store
        .search("palace-work", "pasta basil", Some(&[0.0, 1.0, 0.0]), None, 5)
        .await
        .expect("search palace-work");
    assert!(work_hits_for_pasta.is_empty());

    // Searching Palace B cannot find Palace A's memories
    let personal_hits_for_rust = store
        .search(
            "palace-personal",
            "Rust PostgreSQL",
            Some(&[1.0, 0.0, 0.0]),
            None,
            5,
        )
        .await
        .expect("search palace-personal");
    assert!(personal_hits_for_rust.is_empty());

    // Each palace finds its own entry cleanly
    let work_hits = store
        .search("palace-work", "Rust workspace", Some(&[0.9, 0.1, 0.0]), Some("backend"), 5)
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
async fn keyword_only_hybrid_export_import_and_rebuild_work_end_to_end() {
    let dir = tempdir().expect("tempdir");
    let store = EmbeddedSqliteMemoryStore::open(dir.path()).expect("open embedded memory");

    let e1 = store
        .save(
            &make_entry(
                "palace-main",
                "prefs",
                "用户偏好使用简体中文回复并且要求代码简洁",
                MemorySource::ExplicitUser,
                Some("c1"),
            ),
            None, // keyword-only save (no embedding)
        )
        .await
        .expect("save CJK entry");
    let e2 = store
        .save(
            &make_entry(
                "palace-main",
                "arch",
                "Deploy service on Tokyo cluster with TLS 1.3",
                MemorySource::ExplicitModel,
                Some("c1"),
            ),
            Some(&[0.2, 0.8, 0.0]),
        )
        .await
        .expect("save English entry");

    // Keyword-only search (query_vec = None) works for both CJK and English
    let cjk_hits = store
        .search("palace-main", "简体中文", None, None, 5)
        .await
        .expect("CJK keyword search");
    assert_eq!(cjk_hits.len(), 1);
    assert_eq!(cjk_hits[0].entry.id, e1.id);

    // Hybrid search (keyword + vector) returns relevant entry
    let hybrid_hits = store
        .search("palace-main", "Tokyo", Some(&[0.2, 0.8, 0.0]), None, 5)
        .await
        .expect("hybrid search");
    assert!(!hybrid_hits.is_empty());
    assert_eq!(hybrid_hits[0].entry.id, e2.id);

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
        .search("palace-backup", "Tokyo cluster", None, None, 5)
        .await
        .expect("search backup");
    assert_eq!(backup_hits.len(), 1);
}

#[tokio::test]
async fn delete_auto_for_conversation_cascades_only_auto_distill_and_preserves_explicit() {
    let dir = tempdir().expect("tempdir");
    let store = EmbeddedSqliteMemoryStore::open(dir.path()).expect("open embedded memory");

    let auto_entry = store
        .save(
            &make_entry(
                "palace-a",
                "general",
                "Auto distilled note from conv-del",
                MemorySource::AutoDistill,
                Some("conv-del"),
            ),
            None,
        )
        .await
        .expect("save auto");
    let explicit_user = store
        .save(
            &make_entry(
                "palace-a",
                "general",
                "User explicitly asked to remember this forever",
                MemorySource::ExplicitUser,
                Some("conv-del"),
            ),
            None,
        )
        .await
        .expect("save explicit user");
    let explicit_model = store
        .save(
            &make_entry(
                "palace-a",
                "general",
                "Model remembered fact in pure turn",
                MemorySource::ExplicitModel,
                Some("conv-del"),
            ),
            None,
        )
        .await
        .expect("save explicit model");
    let other_conv_auto = store
        .save(
            &make_entry(
                "palace-a",
                "general",
                "Auto distilled from another conversation",
                MemorySource::AutoDistill,
                Some("conv-keep"),
            ),
            None,
        )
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
fn embedding_le_roundtrip_and_palace_secret_store_work_safely() {
    let original = vec![0.25_f32, -0.5, 1.0, 0.0];
    let bytes = encode_embedding_le(&original);
    assert_eq!(bytes.len(), 16);
    assert_eq!(decode_embedding_le(&bytes).unwrap(), original);
    assert!(decode_embedding_le(&[1, 2, 3]).is_err());

    let dir = tempdir().expect("tempdir");
    let provider = Arc::new(FakeKeyringProvider::default());
    let secrets = PalaceSecretStore::with_provider(dir.path(), provider);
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
    secrets
        .delete_api_key("palace-qdrant")
        .expect("delete secret");
    assert!(secrets.get_api_key("palace-qdrant").unwrap().is_none());
}
