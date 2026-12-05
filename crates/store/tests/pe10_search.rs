//! 职责：验证 PE10-SEARCH-01 大命中集搜索及同机查询基准。
//! 边界与依赖：真实临时 SQLite，批量 SQL 仅用于准备数据，查询执行公开产品入口。
//! 核心不变量：命中数不受 SQLite 绑定参数上限限制，正文及无关字段不参与结果解码。

use rusqlite::{params, Connection};
use std::time::Instant;
use store::{SecretBackendMode, SqliteStore};

fn fixture(count: usize) -> (tempfile::TempDir, SqliteStore) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("search.db");
    let store = SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).unwrap();
    let mut conn = Connection::open(db).unwrap();
    let tx = conn.transaction().unwrap();
    {
        let mut insert = tx.prepare("INSERT INTO conversations (id,title,active_model,created_at,updated_at) VALUES (?1,?2,?3,?4,?4)").unwrap();
        for i in 0..count {
            insert
                .execute(params![
                    format!("conv-{i:06}"),
                    format!("needle 中文 👩‍💻 {i}"),
                    kernel::DEFAULT_MODEL_ID,
                    format!("2026-12-06T{i:06}")
                ])
                .unwrap();
        }
    }
    tx.commit().unwrap();
    store.rebuild_session_search_fts().unwrap();
    (dir, store)
}

#[test]
fn large_match_set_is_not_expanded_into_sql_parameters() {
    let (_dir, store) = fixture(16_400);
    let result = store.list_conversations(Some("needle")).unwrap();
    assert_eq!(result.len(), 16_400);
    assert_eq!(result.first().unwrap().id, "conv-016399");
    assert_eq!(result.last().unwrap().id, "conv-000000");
}

#[test]
fn search_hotpath_timings() {
    let (_dir, store) = fixture(2_048);
    for (name, query) in [
        ("fts", Some("needle")),
        ("list", None),
        ("empty", Some("missing")),
    ] {
        let mut samples = Vec::new();
        for _ in 0..41 {
            let start = Instant::now();
            let result = store.list_conversations(query).unwrap();
            samples.push(start.elapsed().as_nanos());
            assert_eq!(result.len(), if name == "empty" { 0 } else { 2_048 });
        }
        samples.sort_unstable();
        eprintln!(
            "PE10_BENCH {name} p50_ns={} p95_ns={}",
            samples[20], samples[38]
        );
    }
}
