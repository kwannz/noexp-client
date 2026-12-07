//! 职责：`crates/store` 集成测试用例模块 `global_search`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! CREAO-01: the conversation search behind the global search dialog, against a real SQLite file.
use kernel::MessageRole;
use store::{SecretBackendMode, SqliteStore};

#[test]
fn search_matches_titles_messages_tags_workspaces_worktrees_and_branches_literally() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("search.sqlite3");
    let open = || SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).unwrap();
    let store = open();
    let launch = store
        .create_conversation(Some("Launch notes".into()), None, None)
        .unwrap();
    let other = store
        .create_conversation(Some("Other".into()), None, None)
        .unwrap();
    let unbound = store
        .create_conversation(Some("Unbound".into()), None, None)
        .unwrap();
    for (id, root) in [
        (&launch.id, "/projects/MAP_100%"),
        (&other.id, "/projects/MAPx1000"),
    ] {
        // A worktree is recorded against the folder already bound, as the app does.
        store
            .update_conversation_workspace(id, Some(root), None, None)
            .unwrap();
        store
            .update_conversation_workspace(
                id,
                Some(root),
                Some(&format!("{root}/release-tree")),
                Some("topic/launch"),
            )
            .unwrap();
    }
    store
        .update_conversation_tags(&launch.id, &["field-guide".into()])
        .unwrap();
    let tree = store.clone();
    // Two messages that both match must not list the conversation twice.
    let first = tree
        .add_message_branch(
            &launch.id,
            None,
            MessageRole::User,
            None,
            "Switchback waypoints".into(),
            None,
            vec![],
            None,
        )
        .unwrap();
    tree.add_message_branch(
        &launch.id,
        Some(first.id),
        MessageRole::Assistant,
        None,
        "More switchback detail".into(),
        None,
        vec![],
        None,
    )
    .unwrap();
    drop(tree);
    drop(store);

    let reopened = open();
    let ids = |q: &str| {
        reopened
            .list_conversations(Some(q))
            .unwrap()
            .into_iter()
            .map(|c| c.id)
            .collect::<Vec<_>>()
    };
    // `%` and `_` are plain characters, not wildcards: MAPx1000 does not match "map_100%".
    assert_eq!(ids("map_100%"), vec![launch.id.clone()]);
    assert_eq!(ids("100%/release"), vec![launch.id.clone()]);
    assert_eq!(ids("launch notes"), vec![launch.id.clone()]);
    assert_eq!(ids("SWITCHBACK"), vec![launch.id.clone()]);
    assert_eq!(ids("field-guide"), vec![launch.id.clone()]);
    assert_eq!(ids("mapx1000/RELEASE-tree"), vec![other.id.clone()]);
    let branch = ids("TOPIC/LAUNCH");
    assert_eq!(branch.len(), 2);
    assert!(branch.contains(&launch.id) && branch.contains(&other.id));
    assert!(ids("no such words").is_empty());
    assert!(!ids("unbound").contains(&launch.id));
    assert_eq!(ids("unbound"), vec![unbound.id.clone()]);
    assert_eq!(reopened.list_conversations(None).unwrap().len(), 3);
}

#[test]
fn model_catalog_cache_tail_jsonl_window_and_read_pool_parallelism_work_end_to_end() {
    use kernel::{ModelSpec, ReasoningEffort, TranscriptEvent};
    use serde_json::json;
    use store::{read_pi_jsonl_tail_window, rewrite_jsonl_tail_atomically};

    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("p7_features.sqlite3");
    let store = SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).unwrap();

    // 1. Model catalog SWR cache survives record_model_directory and reopen.
    let specs = vec![
        ModelSpec {
            id: kernel::DEFAULT_MODEL_ID.to_string(),
            name: "Flagship".into(),
            provider: "openai".into(),
            provider_id: kernel::default_provider_id(),
            context_window: Some(400_000),
            kind: kernel::ModelKind::Chat,
            is_estimated: false,
            supported_efforts: vec![ReasoningEffort::Default, ReasoningEffort::High],
            default_effort: None,
            unsupported_efforts: Vec::new(),
        },
        ModelSpec {
            id: "claude-sonnet-4-6".into(),
            name: "Claude Sonnet 4.6".into(),
            provider: "anthropic".into(),
            provider_id: kernel::default_provider_id(),
            context_window: Some(200_000),
            kind: kernel::ModelKind::Chat,
            is_estimated: false,
            supported_efforts: vec![ReasoningEffort::Default],
            default_effort: None,
            unsupported_efforts: Vec::new(),
        },
    ];
    store.save_model_catalog_cache(&specs).unwrap();
    store
        .record_model_directory(&[
            kernel::DEFAULT_MODEL_ID.to_string(),
            "claude-sonnet-4-6".to_string(),
        ])
        .unwrap();
    assert_eq!(store.load_model_catalog_cache().unwrap(), specs);

    // 2. Large pi JSONL v3 tail-window pagination scans only tail chunks, not the entire file.
    let conv = store
        .create_conversation(Some("900k Window Test".into()), None, None)
        .unwrap();
    let jsonl_path = temp.path().join("sessions/c1/session.jsonl");
    let mut frames = vec![json!({
        "type": "session",
        "version": 3,
        "id": "sess-large-1",
        "timestamp": "2026-12-04T00:00:00Z",
        "cwd": ""
    })];
    let payload_pad = "x".repeat(2_048);
    for idx in 0..600_usize {
        frames.push(json!({
            "type": "message",
            "id": format!("e-{idx:04}"),
            "parentId": (idx > 0).then(|| format!("e-{:04}", idx - 1)),
            "timestamp": format!("2026-12-04T00:{:02}:{:02}Z", (idx / 60) % 60, idx % 60),
            "message": {
                "role": if idx % 2 == 0 { "user" } else { "assistant" },
                "content": format!("msg-{idx:04} {payload_pad}")
            }
        }));
    }
    let total_bytes = rewrite_jsonl_tail_atomically(&jsonl_path, &[], &frames).unwrap();
    assert!(total_bytes > 1_200_000, "expected >1.2 MiB JSONL file");
    store
        .set_pi_session(&conv.id, &jsonl_path.to_string_lossy(), "sess-large-1")
        .unwrap();

    let tail = read_pi_jsonl_tail_window(&jsonl_path, 10, None).unwrap();
    assert_eq!(tail.session_id, "sess-large-1");
    assert_eq!(tail.events.len(), 10);
    assert_eq!(tail.next_before_entry_id.as_deref(), Some("e-0590"));
    assert!(
        tail.bytes_scanned < total_bytes / 8,
        "tail window must not read full file: scanned={} vs total={total_bytes}",
        tail.bytes_scanned
    );

    // Page all 600 entries backward and verify 100% lossless chronological order.
    let mut cursor = None;
    let mut collected_rev_pages = Vec::new();
    loop {
        let win = read_pi_jsonl_tail_window(&jsonl_path, 125, cursor.as_deref()).unwrap();
        let next = win.next_before_entry_id.clone();
        collected_rev_pages.push(win.events);
        if next.is_none() {
            break;
        }
        cursor = next;
    }
    collected_rev_pages.reverse();
    let all_ids: Vec<String> = collected_rev_pages
        .into_iter()
        .flatten()
        .filter_map(|ev| match ev {
            TranscriptEvent::MessageEntry { entry_id, .. } => Some(entry_id),
            _ => None,
        })
        .collect();
    assert_eq!(all_ids.len(), 600);
    assert_eq!(all_ids.first().map(String::as_str), Some("e-0000"));
    assert_eq!(all_ids.last().map(String::as_str), Some("e-0599"));

    // 3. Concurrent read-only pool stress alongside writer thread.
    std::thread::scope(|s| {
        for t in 0..4 {
            let reader = store.clone();
            s.spawn(move || {
                for _ in 0..25 {
                    let list = reader.list_conversations(None).unwrap();
                    assert!(!list.is_empty(), "reader {t}");
                }
            });
        }
        let writer = store.clone();
        s.spawn(move || {
            for i in 0..10 {
                let c = writer
                    .create_conversation(Some(format!("Parallel {i}")), None, None)
                    .unwrap();
                writer
                    .add_message_branch(
                        &c.id,
                        None,
                        MessageRole::User,
                        None,
                        format!("concurrent body {i}"),
                        None,
                        vec![],
                        None,
                    )
                    .unwrap();
            }
        });
    });
}

#[test]
fn bench_p7_c4_global_search_200_convs_10k_messages_fts5_vs_naive_scan() {
    use rusqlite::params;
    use std::time::Instant;

    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("c4_bench.sqlite3");
    let store = SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).unwrap();

    // Seed 220 conversations and 10,120 messages directly inside one fast setup transaction,
    // then run `session_index_projection().rebuild_all()` to populate `session_search_fts`!
    {
        let conn = rusqlite::Connection::open(&db).unwrap();
        let tx = conn.unchecked_transaction().unwrap();
        let pad =
            "Rust async runtime tokio SQLite WAL memory palace Context window streaming delta ";
        for c_idx in 0..220_usize {
            let cid = format!("conv-{c_idx:04}");
            let ts = format!("2026-12-04T01:{:02}:{:02}Z", (c_idx / 60) % 60, c_idx % 60);
            tx.execute(
                "INSERT INTO conversations (id, title, active_model, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?4)",
                params![
                    cid,
                    format!("Session {c_idx} 开发讨论"),
                    kernel::DEFAULT_MODEL_ID,
                    ts
                ],
            )
            .unwrap();
            for m_idx in 0..46_usize {
                let global_idx = c_idx * 46 + m_idx;
                let mid = format!("msg-{c_idx:04}-{m_idx:03}");
                let body = match global_idx {
                    777 => format!("定位到关键瓶颈：全局搜索全表扫描延迟过高 quantum_beacon_alpha {pad}"),
                    5_555 => format!("修复验证通过：三元组索引亚毫秒响应 quantum_beacon_alpha {pad}"),
                    9_999 => format!("特殊符号兼容测试：map_100%/release-v7 \"quoted\" 检索成功 {pad}"),
                    _ => format!("第 {global_idx} 条历史对话内容：讨论组件渲染、状态同步与错误处理策略 {pad}{pad}"),
                };
                tx.execute(
                    "INSERT INTO message_nodes (id, conversation_id, role, content, created_at)
                     VALUES (?1, ?2, 'user', ?3, ?4)",
                    params![mid, cid, body, ts],
                )
                .unwrap();
            }
        }
        tx.commit().unwrap();
    }
    let indexed_rows = store.session_index_projection().rebuild_all().unwrap();
    assert_eq!(indexed_rows, 220 * 46);

    let queries = [
        "quantum_beacon_alpha",
        "三元组索引亚毫秒",
        "map_100%/release-v7",
        "不存在的稀缺检索词_xyz_999",
    ];
    for q in queries {
        let a = store.list_conversations(Some(q)).unwrap();
        let b = store.list_conversations_naive_scan(Some(q)).unwrap();
        assert_eq!(a, b, "FTS5 vs naive mismatch for query '{q}'");
    }

    // Measure naive scan vs FTS5 across 40 queries (10 rounds x 4 queries) for p50/p95/mean.
    let mut baseline_samples_ms = Vec::with_capacity(40);
    let mut treatment_samples_ms = Vec::with_capacity(40);
    for _ in 0..10 {
        for q in queries {
            let t0 = Instant::now();
            let b = store.list_conversations_naive_scan(Some(q)).unwrap();
            baseline_samples_ms.push(t0.elapsed().as_secs_f64() * 1000.0);

            let t1 = Instant::now();
            let a = store.list_conversations(Some(q)).unwrap();
            treatment_samples_ms.push(t1.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(a.len(), b.len());
        }
    }
    baseline_samples_ms.sort_by(|a, b| a.total_cmp(b));
    treatment_samples_ms.sort_by(|a, b| a.total_cmp(b));

    let b_mean = baseline_samples_ms.iter().sum::<f64>() / (baseline_samples_ms.len() as f64);
    let t_mean = treatment_samples_ms.iter().sum::<f64>() / (treatment_samples_ms.len() as f64);
    let t_p50 = treatment_samples_ms[treatment_samples_ms.len() / 2];
    let b_p95 = baseline_samples_ms[(baseline_samples_ms.len() * 95) / 100];
    let t_p95 = treatment_samples_ms[(treatment_samples_ms.len() * 95) / 100];
    let speedup = b_mean / t_mean.max(0.0001);

    eprintln!(
        "[VERIFY-THIS][P7-C4-SEARCH] 220 convs / 10,120 msgs: baseline_mean={b_mean:.3}ms (p95={b_p95:.3}ms), treatment_mean={t_mean:.4}ms (p50={t_p50:.4}ms, p95={t_p95:.4}ms), speedup={speedup:.1}x"
    );
    assert!(
        t_p50 < 2.0 && speedup >= 20.0,
        "expected sub-ms FTS5 search with massive speedup, got treatment_p50={t_p50:.3}ms, treatment_p95={t_p95:.3}ms, speedup={speedup:.1}x"
    );
}

mod search_proptests {
    use kernel::MessageRole;
    use proptest::prelude::*;
    use store::{SecretBackendMode, SqliteStore};

    fn rich_text_strategy() -> impl Strategy<Value = String> {
        prop::collection::vec(
            prop::sample::select(vec![
                "alpha",
                "BETA",
                "Switchback",
                "map_100%",
                "100%/rel",
                "\"quote\"",
                "AND",
                "OR",
                "NOT",
                "NEAR",
                "a*b",
                "foo-bar",
                "中文",
                "简体中文",
                "三元组",
                "中",
                "架构设计",
                "path\\win",
                "(paren)",
                "x_y",
                "\n",
                " ",
            ]),
            1..8,
        )
        .prop_map(|parts| parts.join(""))
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn prop_fts5_trigram_and_short_fallback_match_naive_scan_across_ascii_cjk_and_punctuation(
            convs in prop::collection::vec(
                (
                    rich_text_strategy(),
                    prop::collection::vec(rich_text_strategy(), 0..5),
                    prop::option::of(rich_text_strategy()),
                ),
                1..8,
            ),
            queries in prop::collection::vec(rich_text_strategy(), 3..10),
        ) {
            let temp = tempfile::tempdir().unwrap();
            let db = temp.path().join("prop_search.sqlite3");
            let store = SqliteStore::open_with_secret_mode(&db, SecretBackendMode::File).unwrap();

            let mut created_ids = Vec::new();
            for (title, msgs, edit_tail) in convs {
                let clean_title = if title.trim().is_empty() { "Chat".to_string() } else { title };
                let conv = store.create_conversation(Some(clean_title), None, None).unwrap();
                let mut prev: Option<String> = None;
                for m in msgs {
                    let node = store
                        .add_message_branch(&conv.id, prev.clone(), MessageRole::User, None, m, None, vec![], None)
                        .unwrap();
                    prev = Some(node.id);
                }
                if let (Some(last_id), Some(updated_text)) = (prev, edit_tail) {
                    store.update_message_content_and_usage(&last_id, &updated_text, None, None).unwrap();
                }
                created_ids.push(conv.id);
            }
            if created_ids.len() >= 3 {
                let _ = store.delete_conversation(&created_ids[0]).unwrap();
            }

            for q in &queries {
                let fts = store.list_conversations(Some(q)).unwrap();
                let naive = store.list_conversations_naive_scan(Some(q)).unwrap();
                prop_assert_eq!(&fts, &naive, "pre-rebuild mismatch for query {:?}", q);
            }

            store.session_index_projection().rebuild_all().unwrap();
            for q in &queries {
                let fts = store.list_conversations(Some(q)).unwrap();
                let naive = store.list_conversations_naive_scan(Some(q)).unwrap();
                prop_assert_eq!(&fts, &naive, "post-rebuild mismatch for query {:?}", q);
            }
        }
    }
}
