//! 职责：在独立测试进程中比较真实 SQLite 记忆检索的热查询性能。
//! 边界与依赖：复用正式内嵌存储与临时数据库，避免与同进程迁移压力测试争用 CPU。
//! 核心不变量：保留原始数据、20 次平均值、20 倍 SQL 与 15 倍异步门槛及并发行为断言。

use kernel::{MemoryEntry, MemorySource, MemoryStore};
use store::EmbeddedSqliteMemoryStore;
use tempfile::tempdir;

#[path = "support/memory_entry.rs"]
mod memory_entry;
use memory_entry::make_entry;

#[tokio::test]
async fn bench_p7_embedded_palace_10k_chinese_recall_short_fallback_and_parallel_palaces() {
    use std::time::Instant;

    let dir = tempdir().expect("tempdir");
    let store = EmbeddedSqliteMemoryStore::open(dir.path()).expect("open embedded");

    // 1. Seed 10,000 realistic Chinese memories via batched `import_entries` + 4 target needles.
    let mut batch = Vec::with_capacity(10_000);
    let filler = "分布式存储引擎在高并发读写场景下需要结合预写日志与内存映射页面缓存以降低尾延迟并提升吞吐量";
    for i in 0..10_000_usize {
        let content = if matches!(i, 420 | 3_141 | 6_789 | 9_500) {
            format!("阶段七记忆宫殿三元组索引优化方案编号{i}：{filler}")
        } else {
            format!("常规工程笔记记录第{i}条：{filler}，模块分区{}", i % 32)
        };
        batch.push(MemoryEntry {
            id: format!("cn-{i:05}"),
            palace_id: "palace-cn-10k".into(),
            room: "arch".into(),
            content,
            source: MemorySource::ExplicitUser,
            conversation_id: Some("conv-bench".into()),
            message_id: None,
            created_at: format!("2026-12-04T00:{:02}:{:02}Z", (i / 60) % 60, i % 60),
        });
    }
    let imported = store
        .import_entries("palace-cn-10k", &batch)
        .await
        .expect("import 10k");
    assert_eq!(imported, 10_000);

    // 2. Build exact legacy baseline SQLite DB (`unicode61` FTS5 + `LIKE` fallback without `idx_memories_created_at`)
    //    containing the identical 10,000 Chinese records on the same machine & filesystem.
    let legacy_db_path = dir.path().join("legacy_baseline.sqlite3");
    let legacy_conn = rusqlite::Connection::open(&legacy_db_path).expect("open legacy");
    legacy_conn
        .execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE memories (id TEXT PRIMARY KEY, palace_id TEXT NOT NULL, room TEXT NOT NULL, content TEXT NOT NULL, source TEXT NOT NULL, conversation_id TEXT, message_id TEXT, created_at TEXT NOT NULL);
             CREATE INDEX idx_memories_room ON memories(room);
             CREATE VIRTUAL TABLE memories_fts USING fts5(id UNINDEXED, room, content, tokenize = 'unicode61');",
        )
        .unwrap();
    {
        let tx = legacy_conn.unchecked_transaction().unwrap();
        for item in &batch {
            tx.execute(
                "INSERT INTO memories VALUES (?1, ?2, ?3, ?4, 'explicit_user', ?5, NULL, ?6)",
                rusqlite::params![
                    item.id,
                    item.palace_id,
                    item.room,
                    item.content,
                    item.conversation_id,
                    item.created_at
                ],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO memories_fts (id, room, content) VALUES (?1, ?2, ?3)",
                rusqlite::params![item.id, item.room, item.content],
            )
            .unwrap();
        }
        tx.commit().unwrap();
    }

    let query = "三元组索引优化";
    let legacy_search = |q: &str| -> Vec<String> {
        let fts_q = format!("\"{q}\"");
        let mut ids: Vec<String> = legacy_conn
            .prepare(
                "SELECT m.id FROM memories_fts JOIN memories m ON m.id = memories_fts.id
                 WHERE memories_fts MATCH ?1 AND m.room = 'arch' ORDER BY bm25(memories_fts) ASC LIMIT 10",
            )
            .unwrap()
            .query_map([&fts_q], |r| r.get::<_, String>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        if ids.len() < 10 {
            let pat = format!("%{q}%");
            let rem = (10 - ids.len()) as i64;
            let mut stmt = legacy_conn
                .prepare(
                    "SELECT id FROM memories WHERE room = 'arch' AND (content LIKE ?1 OR room LIKE ?1) ORDER BY created_at DESC LIMIT ?2",
                )
                .unwrap();
            for id in stmt
                .query_map(rusqlite::params![pat, rem], |r| r.get::<_, String>(0))
                .unwrap()
            {
                let id = id.unwrap();
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        ids
    };

    // Warmup both
    assert_eq!(legacy_search(query).len(), 4);
    assert_eq!(
        store
            .search("palace-cn-10k", query, Some("arch"), 10)
            .await
            .unwrap()
            .len(),
        4
    );

    let rounds = 20_usize;
    let b_start = Instant::now();
    let mut baseline_ids = Vec::new();
    for _ in 0..rounds {
        baseline_ids = legacy_search(query);
    }
    let baseline_ms = b_start.elapsed().as_secs_f64() * 1000.0 / (rounds as f64);

    // Measure synchronous SQLite trigram query on the palace read pool AND end-to-end async `store.search`.
    let palace_db = store.palace_db_path("palace-cn-10k").unwrap();
    let ro_conn = rusqlite::Connection::open_with_flags(
        &palace_db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    ro_conn
        .execute_batch(
            "PRAGMA query_only = ON; PRAGMA mmap_size = 67108864; PRAGMA cache_size = -8000;",
        )
        .unwrap();
    let sql_search = || {
        let mut stmt = ro_conn
            .prepare_cached(
                "SELECT m.id FROM memories_fts JOIN memories m ON m.rowid = memories_fts.rowid
                 WHERE memories_fts MATCH '\"三元组索引优化\"' AND m.room = 'arch' ORDER BY bm25(memories_fts) ASC LIMIT 10",
            )
            .unwrap();
        let cnt = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .count();
        assert_eq!(cnt, 4);
    };
    // This independent connection has not run the earlier store warmup.
    sql_search();
    let t_sql_start = Instant::now();
    for _ in 0..rounds {
        sql_search();
    }
    let treatment_sql_ms = t_sql_start.elapsed().as_secs_f64() * 1000.0 / (rounds as f64);

    let t_async_start = Instant::now();
    let mut hits = Vec::new();
    for _ in 0..rounds {
        hits = store
            .search("palace-cn-10k", query, Some("arch"), 10)
            .await
            .unwrap();
    }
    let treatment_async_ms = t_async_start.elapsed().as_secs_f64() * 1000.0 / (rounds as f64);
    let async_speedup = baseline_ms / treatment_async_ms.max(0.001);
    let sql_speedup = baseline_ms / treatment_sql_ms.max(0.0001);

    assert_eq!(baseline_ids.len(), 4);
    assert_eq!(hits.len(), 4);

    // 3. Verify <3-char CJK fallback ("三元", "宫") returns exact matches!
    let two_char = store
        .search("palace-cn-10k", "三元", Some("arch"), 10)
        .await
        .unwrap();
    assert_eq!(two_char.len(), 4);

    // 4. Verify in-place auto-upgrade of a pre-existing `unicode61` palace file to `trigram`!
    drop(legacy_conn);
    let upgrade_dir = tempdir().unwrap();
    let up_store = EmbeddedSqliteMemoryStore::open(upgrade_dir.path()).unwrap();
    let target_palace_file = up_store.palace_db_path("legacy-up").unwrap();
    drop(up_store);
    std::fs::copy(&legacy_db_path, &target_palace_file).unwrap();
    let reopened = EmbeddedSqliteMemoryStore::open(upgrade_dir.path()).unwrap();
    let upgraded_hits = reopened
        .search("legacy-up", query, Some("arch"), 10)
        .await
        .unwrap();
    assert_eq!(upgraded_hits.len(), 4);

    // 5. Verify parallel concurrency across independent palaces + concurrent readers!
    let entry_b = make_entry(
        "palace-parallel-b",
        "notes",
        "并行写入独立宫殿测试数据",
        MemorySource::ExplicitUser,
        None,
    );
    let entry_c = make_entry(
        "palace-parallel-c",
        "notes",
        "另一个独立宫殿并发写入",
        MemorySource::ExplicitUser,
        None,
    );
    let (r1, r2, r3, r4) = tokio::join!(
        store.search("palace-cn-10k", query, Some("arch"), 5),
        store.list("palace-cn-10k", Some("arch"), Some(query), 5),
        store.save(&entry_b),
        store.save(&entry_c),
    );
    assert_eq!(r1.unwrap().len(), 4);
    assert_eq!(r2.unwrap().len(), 4);
    assert!(r3.is_ok() && r4.is_ok());

    assert!(
        async_speedup >= 15.0 && sql_speedup >= 20.0,
        "expected >= 20x SQLite trigram speedup on 10k Chinese recall, got async={async_speedup:.1}x, sql={sql_speedup:.1}x"
    );
}
