//! 职责：阶段 8 黑盒 `pi` 崩溃恢复游标续扫与 `SessionIndexProjection::rebuild_all()` 双层隔离契约测试。
//! 边界与依赖：作为 `crates/app` 集成测试运行，组合 `AppContext` 公共命令、`SqliteStore` 投影接口与真实环回网关（不依赖 `core` 内部模块）。
//! 核心不变量/约束：JSONL 崩溃残尾下增量游标仅推进至最后完整行且恢复后续扫无损；`rebuild_all()` 100% 保留第二层业务元数据并无损重建第一层消息树与 `trigram` FTS5 全文索引。

#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use app::Command;
use kernel::{
    Conversation, CustomRoleConfig, GlobalConfig, GroupBot, MemoryBackendKind, MessageRole,
    PalaceConfig, PermissionMode, ReasoningEffort, ScheduleJob, ScheduleTrigger, Skill,
    SkillCategory, SshHostConfig, TodoItem, TodoPriority, TokenUsage, UserGuardRule,
    UserRuleAction, WorkTaskItem, WorkTaskStatus, WorkflowPlanStep, WorkflowStage, WorkflowState,
    DEFAULT_MODEL_ID,
};
use proptest::prelude::*;
use serde_json::{json, Value};
use store::{
    build_assistant_jsonl_entry, conversation_session_jsonl_path, SecretBackendMode, SqliteStore,
};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn build_user_jsonl_line(entry_id: &str, parent_id: Option<&str>, text: &str, ts: &str) -> String {
    let rec = json!({
        "type": "message",
        "id": entry_id,
        "parentId": parent_id,
        "timestamp": ts,
        "message": {
            "role": "user",
            "content": [{ "type": "text", "text": text }],
            "timestamp": 1_733_300_000_000_i64
        }
    });
    format!("{rec}\n")
}

fn build_assistant_jsonl_line(
    entry_id: &str,
    parent_id: Option<String>,
    text: &str,
    reasoning: Option<&str>,
    ts: &str,
) -> String {
    let usage = TokenUsage {
        prompt_tokens: Some(42),
        completion_tokens: Some(18),
        total_tokens: Some(60),
        cost_usd: Some(0.001),
        cached_tokens: Some(10),
        reasoning_tokens: Some(5),
    };
    let rec = build_assistant_jsonl_entry(
        entry_id,
        parent_id,
        text,
        reasoning,
        DEFAULT_MODEL_ID,
        Some(&usage),
        "stop",
        ts,
        1_733_300_005_000_i64,
    );
    format!("{rec}\n")
}

#[test]
fn prop_post_crash_jsonl_cursor_resume_matches_clean_full_projection() {
    let dir = tempdir().expect("tempdir");
    let crash_db = dir.path().join("crash.sqlite3");
    let ref_db = dir.path().join("reference.sqlite3");
    let crash_store =
        SqliteStore::open_with_secret_mode(&crash_db, SecretBackendMode::File).unwrap();
    let ref_store = SqliteStore::open_with_secret_mode(&ref_db, SecretBackendMode::File).unwrap();
    let sessions_crash = dir.path().join("sessions-crash");
    let sessions_ref = dir.path().join("sessions-ref");
    fs::create_dir_all(&sessions_crash).unwrap();
    fs::create_dir_all(&sessions_ref).unwrap();

    let seq = AtomicUsize::new(0);
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig::default());

    runner
        .run(
            &(
                prop::collection::vec(
                    (
                        "[a-zA-Z0-9]{4,12}",
                        "[a-zA-Z0-9]{4,14}",
                        prop::sample::select(vec!["架构索引", "崩溃恢复", "游标对齐", "trigram_fts"]),
                    ),
                    2..=6,
                ),
                0_usize..10,
                any::<bool>(),
            ),
            |(turns, split_raw, overwrite_truncated_tail)| {
                let case_id = seq.fetch_add(1, Ordering::SeqCst) + 1;
                let split_turn = (split_raw % turns.len()).max(1);

                let conv_c = crash_store
                    .create_conversation(Some(format!("CrashConv-{case_id}")), None, None)
                    .unwrap();
                let conv_r = ref_store
                    .create_conversation(Some(format!("CrashConv-{case_id}")), None, None)
                    .unwrap();

                let sid = format!("sid-crash-{case_id}");
                let path_c = conversation_session_jsonl_path(&sessions_crash, &conv_c.id);
                let path_r = conversation_session_jsonl_path(&sessions_ref, &conv_r.id);
                fs::create_dir_all(path_c.parent().unwrap()).unwrap();
                fs::create_dir_all(path_r.parent().unwrap()).unwrap();
                crash_store
                    .set_pi_session(&conv_c.id, &path_c.to_string_lossy(), &sid)
                    .unwrap();
                ref_store
                    .set_pi_session(&conv_r.id, &path_r.to_string_lossy(), &sid)
                    .unwrap();

                let header = format!(
                    "{}\n",
                    json!({
                        "type": "session",
                        "version": 3,
                        "id": sid,
                        "timestamp": "2026-12-05T00:00:00Z",
                        "cwd": ""
                    })
                );

                let mut lines = vec![header];
                let mut prev: Option<String> = None;
                for (idx, (u_tok, a_tok, cjk)) in turns.iter().enumerate() {
                    let uid = format!("u-{case_id}-{idx}");
                    let aid = format!("a-{case_id}-{idx}");
                    let ts_u = format!("2026-12-05T00:01:{:02}Z", idx * 2);
                    let ts_a = format!("2026-12-05T00:01:{:02}Z", idx * 2 + 1);
                    lines.push(build_user_jsonl_line(
                        &uid,
                        prev.as_deref(),
                        &format!("prompt {u_tok} {cjk}"),
                        &ts_u,
                    ));
                    lines.push(build_assistant_jsonl_line(
                        &aid,
                        Some(uid.clone()),
                        &format!("answer {a_tok} case{case_id}turn{idx}"),
                        Some("step-by-step reasoning"),
                        &ts_a,
                    ));
                    prev = Some(aid);
                }

                // Prefix lines: header + first `split_turn` turns (`1 + split_turn * 2` lines).
                let prefix_count = 1 + split_turn * 2;
                let prefix_bytes: String = lines[..prefix_count].concat();
                let partial_crash_tail =
                    r#"{"type":"message","id":"mid-crash-torn","message":{"role":"assistant","content":"#;

                fs::write(&path_c, format!("{prefix_bytes}{partial_crash_tail}")).unwrap();

                // 1. Project right after crash: must index ONLY complete lines and flag `had_partial_tail`.
                let rep1 = crash_store
                    .project_pi_session_incremental(&conv_c.id, &sid, &path_c)
                    .unwrap();
                assert!(rep1.had_partial_tail);
                assert_eq!(rep1.indexed_byte_offset, prefix_bytes.len() as u64);

                let mid_tree = crash_store.get_tree_view(&conv_c.id).unwrap();
                assert_eq!(mid_tree.active_path.len(), split_turn * 2);

                // 2. Post-crash resume: either rewrite cleanly from `indexed_byte_offset` and append
                //    remaining turns (fast delta seek), OR truncate/misalign to trigger atomic fallback rebuild.
                let full_bytes: String = lines.concat();
                if overwrite_truncated_tail {
                    fs::write(&path_c, &full_bytes).unwrap();
                } else {
                    let f = OpenOptions::new().write(true).open(&path_c).unwrap();
                    f.set_len(rep1.indexed_byte_offset).unwrap();
                    drop(f);
                    let mut fa = OpenOptions::new().append(true).open(&path_c).unwrap();
                    fa.write_all(lines[prefix_count..].concat().as_bytes())
                        .unwrap();
                }

                let rep2 = crash_store
                    .project_pi_session_incremental(&conv_c.id, &sid, &path_c)
                    .unwrap();
                assert!(!rep2.had_partial_tail);
                assert_eq!(rep2.indexed_byte_offset, full_bytes.len() as u64);
                assert_eq!(rep2.previous_offset, prefix_bytes.len() as u64);

                // 3. Compare against clean single-shot reference projection + FTS5 search parity!
                fs::write(&path_r, &full_bytes).unwrap();
                let ref_rep = ref_store
                    .project_pi_session_incremental(&conv_r.id, &sid, &path_r)
                    .unwrap();
                assert_eq!(ref_rep.indexed_byte_offset, full_bytes.len() as u64);

                let tree_c = crash_store.get_tree_view(&conv_c.id).unwrap();
                let tree_r = ref_store.get_tree_view(&conv_r.id).unwrap();
                let contents_c: Vec<(&MessageRole, &str)> = tree_c
                    .active_path
                    .iter()
                    .map(|m| (&m.role, m.content.as_str()))
                    .collect();
                let contents_r: Vec<(&MessageRole, &str)> = tree_r
                    .active_path
                    .iter()
                    .map(|m| (&m.role, m.content.as_str()))
                    .collect();
                assert_eq!(contents_c, contents_r);

                let last_turn_needle = format!("case{case_id}turn{}", turns.len() - 1);
                let hits = crash_store
                    .list_conversations(Some(&last_turn_needle))
                    .unwrap();
                assert_eq!(hits.len(), 1);
                assert_eq!(hits[0].id, conv_c.id);
                Ok(())
            },
        )
        .expect("prop_post_crash_jsonl_cursor_resume_matches_clean_full_projection");
}

// Compare serialized JSON values of all Layer-2 records byte-for-byte.
fn capture_layer2_snapshot(store: &SqliteStore, conv_id: &str) -> Value {
    let conv: Conversation = store.get_conversation(conv_id).unwrap();
    let draft = store.get_tree_view(conv_id).unwrap().draft;
    let mounts: Vec<String> = store
        .list_conversation_palaces(conv_id)
        .unwrap()
        .into_iter()
        .map(|m| m.palace_id)
        .collect();
    json!({
        "config": store.get_config().unwrap(),
        "skills": store.list_skills().unwrap(),
        "rules": store.list_user_guard_rules().unwrap(),
        "roles": store.list_custom_roles().unwrap(),
        "palaces": store.list_palaces().unwrap(),
        "mounts": mounts,
        "schedules": store.list_schedule_jobs().unwrap(),
        "workflow": store.get_workflow_state(conv_id).unwrap(),
        "tasks": store.list_work_tasks(None, None, None).unwrap(),
        "todos": store.list_todos(true, None).unwrap(),
        "draft": draft,
        "ssh_hosts": store.list_ssh_profiles().unwrap(),
        "bots": store.list_group_bots(conv_id).unwrap(),
        "conv_tags": conv.tags,
        "conv_mode": conv.permission_mode,
        "conv_workspace": conv.workspace_root,
    })
}

#[test]
fn prop_rebuild_all_preserves_layer2_metadata_and_losslessly_rebuilds_layer1_fts5() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("rebuild.sqlite3");
    let store = SqliteStore::open_with_secret_mode(&db_path, SecretBackendMode::File).unwrap();
    let sessions_dir = dir.path().join("pi-sessions");
    let ws_dir = dir.path().join("bound-ws");
    fs::create_dir_all(&sessions_dir).unwrap();
    fs::create_dir_all(&ws_dir).unwrap();

    // Seed comprehensive Layer-2 metadata once, then run randomized JSONL & FTS5 corruption/rebuild cycles!
    store
        .save_config(&GlobalConfig {
            global_user_rules: "Never touch production DB without backup.".into(),
            command_allow_prefixes: vec!["cargo check".into()],
            default_permission_mode: PermissionMode::Yolo,
            ..GlobalConfig::default()
        })
        .unwrap();
    store
        .record_model_directory(&[DEFAULT_MODEL_ID.to_string()])
        .unwrap();

    let conv = store
        .create_conversation(
            Some("Rebuild Anchor 索引锚点".into()),
            Some(DEFAULT_MODEL_ID.into()),
            None,
        )
        .unwrap();
    store
        .update_conversation_workspace(&conv.id, ws_dir.to_str(), None, None)
        .unwrap();
    store
        .update_conversation_tags(
            &conv.id,
            &[String::from("p8-tag-alpha"), String::from("fts5")],
        )
        .unwrap();
    store
        .update_conversation_permission(&conv.id, PermissionMode::Plan)
        .unwrap();
    store
        .save_conversation_draft(&conv.id, "unsent layer-2 draft text", 0)
        .unwrap();

    let palace = store
        .save_palace(&PalaceConfig {
            id: "pal-layer2".into(),
            name: "Layer2 Palace".into(),
            backend: MemoryBackendKind::EmbeddedSqlite,
            external_url: None,
            external_api_key: None,
            has_external_api_key: false,
            chunk_size: 512,
            chunk_overlap: 64,
            updated_at: "2026-12-05T00:00:00Z".into(),
        })
        .unwrap();
    store
        .set_conversation_palaces(&conv.id, std::slice::from_ref(&palace.id))
        .unwrap();

    let bot_palace = store
        .save_palace(&PalaceConfig {
            id: "pal-bot-1".into(),
            name: "Bot Palace".into(),
            backend: MemoryBackendKind::EmbeddedSqlite,
            external_url: None,
            external_api_key: None,
            has_external_api_key: false,
            chunk_size: 512,
            chunk_overlap: 64,
            updated_at: "2026-12-05T00:00:00Z".into(),
        })
        .unwrap();
    store
        .save_group_bots(
            &conv.id,
            &[GroupBot {
                id: "bot-1".into(),
                name: "ReviewerBot".into(),
                model_id: DEFAULT_MODEL_ID.into(),
                role: Some("Check invariants.".into()),
                reasoning_effort: ReasoningEffort::High,
                palace_id: Some(bot_palace.id),
            }],
        )
        .unwrap();

    store
        .save_skill(&Skill {
            id: "skill-l2".into(),
            title: "Audit Skill".into(),
            subtitle: "Layer 2".into(),
            icon: "shield".into(),
            system_prompt: "Verify properties.".into(),
            enabled_tools: Vec::new(),
            default_model: String::new(),
            category: SkillCategory::Custom,
            tags: vec!["audit".into()],
            version: "1.0.0".into(),
            recommended_role: None,
            allowed_tools: Vec::new(),
            checklist: vec!["step 1".into()],
            usage_count: 3,
            updated_at: "2026-12-05T00:00:00Z".into(),
        })
        .unwrap();

    store
        .save_user_guard_rule(&UserGuardRule {
            id: "rule-l2".into(),
            name: "Protect K8s".into(),
            target: "bash".into(),
            pattern: "kubectl delete".into(),
            action: UserRuleAction::Ask,
            enabled: true,
            updated_at: "2026-12-05T00:00:00Z".into(),
        })
        .unwrap();

    store
        .save_custom_role(&CustomRoleConfig {
            id: "role-l2".into(),
            name: "VerifierRole".into(),
            description: "Read-only verifier".into(),
            system_prompt: "Audit".into(),
            allowed_tools: vec!["read".into()],
            max_tool_steps: 10,
            max_duration_secs: 60,
            updated_at: "2026-12-05T00:00:00Z".into(),
        })
        .unwrap();

    store
        .save_ssh_profile(&SshHostConfig {
            id: "ssh-l2".into(),
            alias: "staging-box".into(),
            label: "Staging".into(),
            read_only_mode: true,
            updated_at: "2026-12-05T00:00:00Z".into(),
            remote_dir: Some("/srv/app".into()),
        })
        .unwrap();

    store
        .save_schedule_job(&ScheduleJob {
            id: "sched-l2".into(),
            name: "Nightly Check".into(),
            prompt: "Run status".into(),
            skill_id: None,
            role_id: None,
            conversation_id: Some(conv.id.clone()),
            model: None,
            timeout_secs: Some(120),
            trigger: ScheduleTrigger::Interval { secs: 3600 },
            enabled: false,
            tags: vec!["nightly".into()],
            next_run_at: None,
            last_run_at: None,
            last_status: None,
            run_count: 0,
            updated_at: "2026-12-05T00:00:00Z".into(),
        })
        .unwrap();

    store
        .save_workflow_state(&WorkflowState {
            conversation_id: conv.id.clone(),
            stage: WorkflowStage::AwaitingApproval,
            summary: "Prove FTS5 rebuild".into(),
            steps: vec![WorkflowPlanStep {
                id: "s1".into(),
                title: "Step 1".into(),
                done: false,
                verify_cmd: Some("cargo test".into()),
                detail: "Verify Layer 2".into(),
                files: Vec::new(),
                commands: Vec::new(),
                risk: "low".into(),
                evidence: None,
            }],
            verification: vec!["all green".into()],
            open_questions: Vec::new(),
            grounding_warnings: Vec::new(),
            read_files: Vec::new(),
            verified_commands: Vec::new(),
            updated_at: "2026-12-05T00:00:00Z".into(),
        })
        .unwrap();

    store
        .save_work_task(&WorkTaskItem {
            id: "task-l2".into(),
            parent_id: None,
            title: "Phase 8 Task".into(),
            description: "Keep intact".into(),
            status: WorkTaskStatus::InProgress,
            assigned_role: None,
            tags: vec!["p8".into()],
            acceptance_criteria: Vec::new(),
            evidence_refs: Vec::new(),
            linked_run_id: None,
            progress_pct: 50,
            created_at: "2026-12-05T00:00:00Z".into(),
            updated_at: "2026-12-05T00:00:00Z".into(),
        })
        .unwrap();

    store
        .save_todo(&TodoItem {
            id: "todo-l2".into(),
            title: "Check FTS5".into(),
            done: false,
            priority: TodoPriority::High,
            tags: vec!["fts".into()],
            due_at: None,
            linked_task_id: Some("task-l2".into()),
            created_at: "2026-12-05T00:00:00Z".into(),
            updated_at: "2026-12-05T00:00:00Z".into(),
        })
        .unwrap();

    let sid = "sid-anchor-rebuild";
    let jsonl_path = conversation_session_jsonl_path(&sessions_dir, &conv.id);
    fs::create_dir_all(jsonl_path.parent().unwrap()).unwrap();
    store
        .set_pi_session(&conv.id, &jsonl_path.to_string_lossy(), sid)
        .unwrap();

    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig {
        cases: std::env::var("PROPTEST_CASES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(128),
        ..ProptestConfig::default()
    });
    let iter_seq = AtomicUsize::new(0);

    runner
        .run(
            &(
                "[a-zA-Z0-9]{5,14}",
                prop::sample::select(vec![
                    "形式化不变量验证",
                    "双层数据库投影",
                    "零原值密钥脱敏",
                    "游标增量续扫",
                ]),
                prop::sample::select(vec!["锁", "栈", "流", "核"]),
            ),
            |(ascii_tok, cjk_phrase, single_cjk)| {
                let n = iter_seq.fetch_add(1, Ordering::SeqCst) + 1;
                let unique_trigram = format!("trigram_{ascii_tok}_{n}");
                let header = format!(
                    "{}\n",
                    json!({
                        "type": "session",
                        "version": 3,
                        "id": sid,
                        "timestamp": "2026-12-05T00:00:00Z",
                        "cwd": ws_dir.to_string_lossy()
                    })
                );
                let u_line = build_user_jsonl_line(
                    &format!("u-rb-{n}"),
                    None,
                    &format!("请检查 {cjk_phrase} 与单字 {single_cjk} 以及 {unique_trigram}"),
                    "2026-12-05T01:00:00Z",
                );
                let a_line = build_assistant_jsonl_line(
                    &format!("a-rb-{n}"),
                    Some(format!("u-rb-{n}")),
                    &format!("已完成 {unique_trigram} 验证"),
                    Some("thinking-ok"),
                    "2026-12-05T01:00:02Z",
                );
                fs::write(&jsonl_path, format!("{header}{u_line}{a_line}")).unwrap();
                store
                    .rebuild_pi_session_from_jsonl(&conv.id, &jsonl_path)
                    .unwrap();

                let before_layer2 = capture_layer2_snapshot(&store, &conv.id);
                let before_tree = store.get_tree_view(&conv.id).unwrap();

                // Corrupt/wipe FTS5 index directly on disk, then run `SessionIndexProjection::rebuild_all()`.
                {
                    let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
                    raw_conn
                        .execute("DELETE FROM session_search_fts", [])
                        .unwrap();
                }
                let hits_while_wiped = store.list_conversations(Some(&unique_trigram)).unwrap();
                assert!(
                    hits_while_wiped.is_empty(),
                    ">=3 char trigram query uses session_search_fts and must miss when wiped"
                );

                store
                    .session_index_projection()
                    .rebuild_all()
                    .expect("rebuild_all succeeds");

                // 1. Layer-2 metadata is 100% untouched byte-for-byte!
                let after_layer2 = capture_layer2_snapshot(&store, &conv.id);
                assert_eq!(
                    after_layer2, before_layer2,
                    "rebuild_all() mutated Layer-2 metadata!"
                );

                // 2. Layer-1 message tree & FTS5 index (trigram >=3 chars, CJK phrase, <3 char CJK fallback, tag, title) are 100% restored!
                let after_tree = store.get_tree_view(&conv.id).unwrap();
                assert_eq!(after_tree.active_path.len(), before_tree.active_path.len());
                assert_eq!(
                    after_tree.active_path[0].content,
                    before_tree.active_path[0].content
                );
                assert_eq!(
                    after_tree.active_path[1].content,
                    before_tree.active_path[1].content
                );

                for query in [
                    unique_trigram.as_str(),
                    cjk_phrase,
                    single_cjk,
                    "p8-tag-alpha",
                    "索引锚点",
                ] {
                    let found = store.list_conversations(Some(query)).unwrap();
                    assert!(
                        found.iter().any(|c| c.id == conv.id),
                        "rebuild_all() failed to restore search hit for query `{query}`"
                    );
                }
                Ok(())
            },
        )
        .expect("prop_rebuild_all_preserves_layer2_metadata_and_losslessly_rebuilds_layer1_fts5");
}

#[test]
fn black_box_app_context_reopens_and_searches_recovered_jsonl_session() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0_u8; 2048];
                let _ = sock.read(&mut buf).await;
                let body = responses::directory(&[DEFAULT_MODEL_ID]);
                let pkt = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(pkt.as_bytes()).await;
            }
        });

        let dir = tempdir().unwrap();
        let shared_store = Arc::new(
            SqliteStore::open_with_secret_mode(dir.path().join("app.db"), SecretBackendMode::File)
                .unwrap(),
        );
        let ctx = support::configure(
            support::open_with(
                dir.path(),
                addr,
                support::Ports {
                    store: Some(Arc::clone(&shared_store)),
                    browser: None,
                },
            ),
            "sk-p8-contract-key-1234",
        );

        let created_val = ctx
            .dispatch_desktop(
                json!({
                    "cmd": "create_conversation",
                    "args": { "title": "BlackBox Recovery", "activeModel": DEFAULT_MODEL_ID, "skillId": null }
                }),
                Arc::new(|_| {}),
            )
            .await
            .unwrap();
        let conv_id = created_val["id"].as_str().unwrap().to_string();

        // Seed an unindexed JSONL turn + partial crash tail, then project & rebuild via public store API
        // and query solely through black-box `AppContext::dispatch_desktop` commands!
        let jsonl_path = dir
            .path()
            .join("pi")
            .join("sessions")
            .join(&conv_id)
            .join("session.jsonl");
        fs::create_dir_all(jsonl_path.parent().unwrap()).unwrap();
        shared_store
            .set_pi_session(&conv_id, &jsonl_path.to_string_lossy(), &conv_id)
            .unwrap();
        let raw = format!(
            "{}{}{}{}",
            json!({"type":"session","version":3,"id":conv_id,"timestamp":"2026-12-05T00:00:00Z","cwd":""}),
            "\n",
            build_user_jsonl_line("u-bb-1", None, "blackbox_fts5_recovery_token", "2026-12-05T00:01:00Z"),
            build_assistant_jsonl_line("a-bb-1", Some("u-bb-1".into()), "recovered_assistant_reply", None, "2026-12-05T00:01:01Z"),
        );
        fs::write(&jsonl_path, format!("{raw}{{\"truncated\":true")).unwrap();

        let report = shared_store
            .project_pi_session_incremental(&conv_id, &conv_id, &jsonl_path)
            .unwrap();
        assert!(report.had_partial_tail);
        shared_store.session_index_projection().rebuild_all().unwrap();

        let search_res = ctx
            .dispatch_desktop(
                json!({
                    "cmd": "list_conversations",
                    "args": { "query": "blackbox_fts5_recovery_token" }
                }),
                Arc::new(|_| {}),
            )
            .await
            .unwrap();
        let arr = search_res.as_array().unwrap();
        assert_eq!(arr.len(), 1);
        assert_eq!(arr[0]["id"], conv_id);

        let tree_res = ctx
            .dispatch_desktop(
                json!({
                    "cmd": "get_conversation_tree",
                    "args": { "conversationId": conv_id }
                }),
                Arc::new(|_| {}),
            )
            .await
            .unwrap();
        let _ = Command::GetConfig;
        assert_eq!(tree_res["activePath"].as_array().unwrap().len(), 2);
    });
}
