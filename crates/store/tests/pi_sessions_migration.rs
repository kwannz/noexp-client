//! 职责：端到端与属性测试验证 Tier 1 `pi` JSONL v3 投影游标、崩溃残行恢复、全量重建与 SQLite 历史对话幂等导出。
//! 边界与依赖：作为 `crates/store` 集成测试运行在隔离临时目录（`SecretBackendMode::File`），不触碰真实钥匙串或用户目录。
//! 核心不变量/约束：导出与全量重建严格保持多分支拓扑、激活分支、`run_items`、附件与排除标记一致，且绝不篡改 Tier 2 业务元数据。

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use kernel::{
    Attachment, CompactionLevel, CompactionSegment, GroupBot, MemoryBackendKind, MessageNode,
    MessageRole, PalaceConfig, PermissionMode, ReasoningEffort, RunItem, ScheduleJob,
    ScheduleTrigger, SessionProjectionCursor, Store, TokenUsage, TranscriptEvent, WorkflowPlanStep,
    WorkflowStage, WorkflowState,
};
use proptest::prelude::*;
use serde_json::{json, Value};
use store::{LegacyExportStatus, PiSessionLink, SecretBackendMode, SqliteStore, TreeEngine};

fn open_isolated_store() -> (tempfile::TempDir, SqliteStore) {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("noexp-test.sqlite3");
    let store = SqliteStore::open_with_secret_mode(&db_path, SecretBackendMode::File)
        .expect("open isolated sqlite store");
    (dir, store)
}

fn sample_image_attachment(id: &str) -> Attachment {
    let png_bytes: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    Attachment {
        id: id.to_string(),
        kind: "image".to_string(),
        name: "diagram.png".to_string(),
        mime_type: "image/png".to_string(),
        data_url_or_path: format!("data:image/png;base64,{}", STANDARD.encode(png_bytes)),
        size_bytes: png_bytes.len() as u64,
    }
}

fn sample_text_attachment(id: &str, name: &str, text: &str) -> Attachment {
    Attachment {
        id: id.to_string(),
        kind: "file".to_string(),
        name: name.to_string(),
        mime_type: "text/plain".to_string(),
        data_url_or_path: format!(
            "data:text/plain;base64,{}",
            STANDARD.encode(text.as_bytes())
        ),
        size_bytes: text.len() as u64,
    }
}

#[test]
fn branching_legacy_export_produces_valid_pi_jsonl_v3_and_skips_idempotent_rerun() {
    let (temp, store) = open_isolated_store();
    let session_dir = temp.path().join("pi-sessions");
    let workspace_dir = temp.path().join("workspace");
    fs::create_dir_all(&workspace_dir).expect("workspace dir");
    let tree = TreeEngine::new(store.clone());

    let parent = store
        .create_conversation(Some("Architecture Review".into()), None, None)
        .expect("parent conv");
    store
        .update_conversation_workspace(&parent.id, workspace_dir.to_str(), None, None)
        .expect("bind workspace");

    let sys_node = tree
        .add_message_branch(
            &parent.id,
            None,
            MessageRole::System,
            None,
            "Pin strict invariants.".into(),
            None,
            vec![],
            None,
        )
        .expect("system root");

    let u1 = tree
        .add_message_branch(
            &parent.id,
            Some(sys_node.id.clone()),
            MessageRole::User,
            None,
            "Inspect diagram & spec".into(),
            None,
            vec![
                sample_image_attachment("att-img-1"),
                sample_text_attachment("att-txt-1", "spec.md", "line-1\nline-2"),
            ],
            None,
        )
        .expect("user u1");

    // Branch A (older, will be switched back to ACTIVE after Branch B is added).
    let a1 = tree
        .add_message_branch(
            &parent.id,
            Some(u1.id.clone()),
            MessageRole::Assistant,
            Some("claude-opus-4-6".into()),
            "Branch A final answer".into(),
            Some("Analyzed spec and PNG header".into()),
            vec![],
            Some(TokenUsage {
                prompt_tokens: Some(120),
                completion_tokens: Some(45),
                total_tokens: Some(165),
                cost_usd: Some(0.0125),
                cached_tokens: Some(40),
                reasoning_tokens: Some(18),
            }),
        )
        .expect("assistant a1");
    store
        .update_message_reasoning_duration(&a1.id, Some(1_350))
        .expect("reasoning duration");
    store
        .append_run_item(
            &a1.id,
            "run-legacy-1",
            1,
            &RunItem::FunctionCall {
                call_id: "call-read-1".into(),
                name: "read".into(),
                arguments: r#"{"path":"spec.md"}"#.into(),
            },
        )
        .expect("append call");
    store
        .append_run_item(
            &a1.id,
            "run-legacy-1",
            1,
            &RunItem::FunctionCallOutput {
                call_id: "call-read-1".into(),
                output: "line-1\nline-2".into(),
            },
        )
        .expect("append output");

    let tool_note = tree
        .add_message_branch(
            &parent.id,
            Some(a1.id.clone()),
            MessageRole::Tool,
            None,
            "pinned audit note".into(),
            None,
            vec![],
            None,
        )
        .expect("tool note");

    // Branch B (created LATER, muted from context, NOT the active branch!).
    let b1 = tree
        .add_message_branch(
            &parent.id,
            Some(u1.id.clone()),
            MessageRole::Assistant,
            Some("gpt-5.4".into()),
            "Discarded speculative branch B".into(),
            None,
            vec![],
            None,
        )
        .expect("assistant b1");
    store
        .set_message_muted_and_budget(&parent.id, &b1.id, true)
        .expect("mute b1");

    // Switch active branch back to Branch A (`u1 -> a1 -> tool_note`).
    store
        .switch_branch(&parent.id, &u1.id, &a1.id)
        .expect("switch back to branch A");

    store
        .save_compaction_segment(&CompactionSegment {
            id: "comp-1".into(),
            conversation_id: parent.id.clone(),
            level: CompactionLevel::Summary,
            start_message_id: sys_node.id.clone(),
            end_message_id: u1.id.clone(),
            message_count: 2,
            original_tokens: 210,
            compacted_tokens: 30,
            saved_tokens: 180,
            summary_text: "Compacted system + user spec intro".into(),
            restored: false,
            created_at: "2026-12-03T10:05:00Z".into(),
        })
        .expect("save compaction");

    // Fork a side-chat child from `a1`.
    let side_chat = tree
        .fork_conversation(&parent.id, Some(&a1.id), &Vec::new)
        .expect("fork side chat");

    let outcomes = store
        .export_all_legacy_conversations_to_jsonl_v3(&session_dir, false)
        .expect("batch export");
    assert_eq!(outcomes.len(), 2);
    assert_eq!(outcomes[0].conversation_id, parent.id);
    assert_eq!(outcomes[1].conversation_id, side_chat.id);
    assert!(outcomes
        .iter()
        .all(|o| o.status == LegacyExportStatus::Exported));

    // Ensure zero leftover temporary `.tmp` files in session_dir.
    for dir_entry in fs::read_dir(&session_dir).expect("read session_dir") {
        let name = dir_entry
            .expect("entry")
            .file_name()
            .to_string_lossy()
            .into_owned();
        assert!(
            !name.ends_with(".tmp"),
            "unexpected leftover temp file: {name}"
        );
    }

    let parent_raw = fs::read(&outcomes[0].jsonl_path).expect("read parent jsonl");
    assert!(
        !parent_raw.contains(&b'\r'),
        "JSONL v3 must use strict LF without CR"
    );
    assert_eq!(parent_raw.last().copied(), Some(b'\n'));

    let parent_lines: Vec<Value> = std::str::from_utf8(&parent_raw)
        .expect("utf8")
        .split_terminator('\n')
        .map(|l| serde_json::from_str(l).expect("valid json line"))
        .collect();
    assert_eq!(parent_lines[0]["type"], json!("session"));
    assert_eq!(parent_lines[0]["version"], json!(3));
    assert_eq!(parent_lines[0]["id"], json!(parent.id));
    assert_eq!(
        parent_lines[0]["cwd"],
        json!(workspace_dir.to_string_lossy())
    );
    assert!(parent_lines[0].get("parentId").is_none());

    assert!(parent_lines.iter().any(|l| l["type"] == "context_edit"
        && l["targetId"] == json!(b1.id)
        && l["replacement"].is_null()));
    assert!(parent_lines.iter().any(|l| l["type"] == "compaction"
        && l["id"] == "comp-1"
        && l["firstKeptEntryId"] == json!(a1.id)));
    assert!(parent_lines.iter().any(|l| l["type"] == "message"
        && l["message"]["role"] == "toolResult"
        && l["message"]["toolCallId"] == "call-read-1"));
    assert_eq!(
        parent_lines.last().expect("leaf")["type"],
        json!("session_info")
    );
    assert_eq!(
        parent_lines.last().expect("leaf")["parentId"],
        json!("comp-1")
    );

    // Side-chat JSONL header carries `parentSession` pointing to parent's exported JSONL file + `noexp.side_chat`.
    let child_raw = fs::read(&outcomes[1].jsonl_path).expect("read child jsonl");
    let child_lines: Vec<Value> = std::str::from_utf8(&child_raw)
        .expect("utf8")
        .split_terminator('\n')
        .map(|l| serde_json::from_str(l).expect("valid json line"))
        .collect();
    assert_eq!(
        child_lines[0]["parentSession"],
        json!(outcomes[0].jsonl_path.to_string_lossy())
    );
    assert_eq!(
        child_lines.last().expect("sc")["customType"],
        json!("noexp.side_chat")
    );

    let link = store
        .pi_session(&parent.id)
        .expect("pi_session")
        .expect("linked");
    assert_eq!(
        link,
        PiSessionLink {
            file: outcomes[0].jsonl_path.to_string_lossy().into_owned(),
            session_id: parent.id.clone(),
        }
    );
    let cur = store
        .get_conversation_projection_cursor(&parent.id)
        .expect("conv cursor")
        .expect("cursor exists");
    assert_eq!(cur.indexed_byte_offset, parent_raw.len() as u64);
    assert!(!store
        .list_pi_entries(&parent.id)
        .expect("entries")
        .is_empty());

    // Idempotent re-export (`force = false`) skips rewriting and preserves bytes.
    let rerun = store
        .export_legacy_conversation_to_jsonl_v3(&parent.id, &session_dir, false)
        .expect("idempotent rerun");
    assert_eq!(rerun.status, LegacyExportStatus::SkippedAlreadyExported);
    assert_eq!(
        fs::read(&outcomes[0].jsonl_path).expect("bytes"),
        parent_raw
    );

    // Forced re-export (`force = true`) atomically rewrites and stays consistent.
    let forced = store
        .export_legacy_conversation_to_jsonl_v3(&parent.id, &session_dir, true)
        .expect("forced rerun");
    assert_eq!(forced.status, LegacyExportStatus::Exported);
    assert_eq!(tool_note.role, MessageRole::Tool);
}

#[test]
fn cursor_crud_transcript_events_and_cross_session_entry_collision_isolation() {
    let (temp, store) = open_isolated_store();
    let c1 = store
        .create_conversation(Some("Session One".into()), None, None)
        .expect("c1");
    let c2 = store
        .create_conversation(Some("Session Two".into()), None, None)
        .expect("c2");

    let p1 = temp.path().join("s1.jsonl").to_string_lossy().into_owned();
    let p2 = temp.path().join("s2.jsonl").to_string_lossy().into_owned();
    store
        .set_pi_session(&c1.id, &p1, "pi-sid-1")
        .expect("bind s1");
    store
        .set_pi_session(&c2.id, &p2, "pi-sid-2")
        .expect("bind s2");

    let saved_cur = store
        .upsert_projection_cursor(&SessionProjectionCursor {
            session_id: "pi-sid-1".into(),
            conversation_id: c1.id.clone(),
            jsonl_path: p1.clone(),
            indexed_byte_offset: 128,
            last_entry_id: Some("deadbeef".into()),
            updated_at: String::new(),
        })
        .expect("upsert cursor");
    assert!(!saved_cur.updated_at.is_empty());
    assert_eq!(
        store.get_projection_cursor("pi-sid-1").expect("get"),
        Some(saved_cur.clone())
    );
    assert_eq!(
        store
            .get_conversation_projection_cursor(&c1.id)
            .expect("by conv"),
        Some(saved_cur)
    );
    assert!(store.delete_projection_cursor("pi-sid-1").expect("delete"));
    assert_eq!(
        store
            .get_projection_cursor("pi-sid-1")
            .expect("after delete"),
        None
    );

    // Identical 8-hex-char `entry_id` ("a1b2c3d4") across two independent sessions must NEVER collide!
    store
        .upsert_transcript_event(
            &c1.id,
            "pi-sid-1",
            &TranscriptEvent::MessageEntry {
                entry_id: "a1b2c3d4".into(),
                parent_entry_id: None,
                role: MessageRole::User,
                model: None,
                content: "First session prompt".into(),
                reasoning: None,
                attachments: vec![],
                token_usage: None,
                created_at: "2026-12-03T11:00:00Z".into(),
            },
        )
        .expect("upsert c1 msg");

    let c2_cursor = SessionProjectionCursor {
        session_id: "pi-sid-2".into(),
        conversation_id: c2.id.clone(),
        jsonl_path: p2.clone(),
        indexed_byte_offset: 512,
        last_entry_id: Some("comp0001".into()),
        updated_at: "2026-12-03T11:01:00Z".into(),
    };
    let applied = store
        .apply_transcript_events_atomic(
            &c2.id,
            "pi-sid-2",
            &[
                TranscriptEvent::SessionHeader {
                    session_id: "pi-sid-2".into(),
                    version: 3,
                    cwd: Some("/tmp".into()),
                    timestamp: "2026-12-03T11:00:00Z".into(),
                },
                TranscriptEvent::MessageEntry {
                    entry_id: "a1b2c3d4".into(),
                    parent_entry_id: None,
                    role: MessageRole::User,
                    model: None,
                    content: "Second session prompt".into(),
                    reasoning: None,
                    attachments: vec![],
                    token_usage: None,
                    created_at: "2026-12-03T11:00:10Z".into(),
                },
                TranscriptEvent::BranchSummaryEntry {
                    entry_id: "br000001".into(),
                    parent_entry_id: Some("a1b2c3d4".into()),
                    from_entry_id: "a1b2c3d4".into(),
                    summary: "Branch recap".into(),
                    created_at: "2026-12-03T11:00:20Z".into(),
                },
                TranscriptEvent::CompactionEntry {
                    entry_id: "comp0001".into(),
                    parent_entry_id: Some("br000001".into()),
                    first_kept_entry_id: None,
                    summary: "Session 2 summary".into(),
                    tokens_before: 90,
                    created_at: "2026-12-03T11:00:30Z".into(),
                },
            ],
            Some(&c2_cursor),
        )
        .expect("atomic batch c2");
    assert_eq!(applied, 4);

    let path1 = store.get_active_path(&c1.id).expect("path1");
    let path2 = store.get_active_path(&c2.id).expect("path2");
    assert_eq!(path1.len(), 1);
    assert_eq!(path2.len(), 1);
    assert_eq!(path1[0].content, "First session prompt");
    assert_eq!(path2[0].content, "Second session prompt");
    assert_ne!(path1[0].id, path2[0].id);
    assert_eq!(
        store.list_compaction_segments(&c2.id).expect("comps").len(),
        1
    );
}

#[test]
fn incremental_tail_handles_unicode_separators_tool_steps_and_partial_crash_tail() {
    let (temp, store) = open_isolated_store();
    let session_dir = temp.path().join("sessions");
    let conv = store
        .create_conversation(Some("Incremental Tail".into()), None, None)
        .expect("conv");
    let u0 = store
        .add_message_branch(
            &conv.id,
            None,
            MessageRole::User,
            None,
            "Initial hello".into(),
            None,
            vec![],
            None,
        )
        .expect("u0");

    let exported = store
        .export_legacy_conversation_to_jsonl_v3(&conv.id, &session_dir, false)
        .expect("export");
    let jsonl_path = exported.jsonl_path;
    let base_entries = store
        .list_pi_entries(&exported.session_id)
        .expect("entries");
    let leaf_id = base_entries.last().expect("leaf").entry_id.clone();

    // Append complete pi v1.7.0 frames (including U+2028/U+2029, model_change, thinking+toolUse, toolResult, final assistant, context_edit)
    // followed by an UNTERMINATED partial crash fragment (no trailing '\n').
    let unicode_text = "LineSep:\u{2028}ParaSep:\u{2029}End";
    let appended_frames = [
        json!({"type":"model_change","id":"mc-1","parentId":leaf_id,"timestamp":"2026-12-03T12:00:01Z","provider":"noexp","modelId":"claude-opus-4-6"}),
        json!({"type":"message","id":"u-uni","parentId":"mc-1","timestamp":"2026-12-03T12:00:02Z","message":{"role":"user","content":unicode_text,"timestamp":1796299202000_i64}}),
        json!({"type":"message","id":"a-tu","parentId":"u-uni","timestamp":"2026-12-03T12:00:03Z","message":{"role":"assistant","content":[{"type":"thinking","thinking":"Need bash check"},{"type":"toolCall","id":"tc-9","name":"bash","arguments":{"cmd":"pwd"}}],"api":"openai-responses","provider":"noexp","model":"claude-opus-4-6","usage":{"input":10,"output":5,"cacheRead":0,"cacheWrite":0,"totalTokens":15,"cost":{"input":0.0,"output":0.0,"cacheRead":0.0,"cacheWrite":0.0,"total":0.0}},"stopReason":"toolUse","timestamp":1796299203000_i64}}),
        json!({"type":"message","id":"tr-9","parentId":"a-tu","timestamp":"2026-12-03T12:00:04Z","message":{"role":"toolResult","toolCallId":"tc-9","toolName":"bash","content":[{"type":"text","text":"/workspace\n"}],"isError":false,"timestamp":1796299204000_i64}}),
        json!({"type":"message","id":"a-fin","parentId":"tr-9","timestamp":"2026-12-03T12:00:05Z","message":{"role":"assistant","content":[{"type":"text","text":"Workspace verified."}],"api":"openai-responses","provider":"noexp","model":"claude-opus-4-6","usage":{"input":20,"output":8,"cacheRead":5,"cacheWrite":0,"totalTokens":28,"cost":{"input":0.0,"output":0.0,"cacheRead":0.0,"cacheWrite":0.0,"total":0.002}},"stopReason":"stop","timestamp":1796299205000_i64}}),
        json!({"type":"context_edit","id":"ce-1","parentId":"a-fin","timestamp":"2026-12-03T12:00:06Z","targetId":u0.id,"replacement":"Initial hello (trimmed)"}),
    ];

    let mut complete_bytes = Vec::new();
    for frame in &appended_frames {
        complete_bytes.extend_from_slice(serde_json::to_string(frame).expect("json").as_bytes());
        complete_bytes.push(b'\n');
    }
    let partial_first_half = br#"{"type":"message","id":"u-crash","parentId":"ce-1","timestamp":"2026-12-03T12:00:07Z","message":{"role":"user","content":"Recovered after crash","#;

    let mut f = OpenOptions::new()
        .append(true)
        .open(&jsonl_path)
        .expect("append");
    f.write_all(&complete_bytes).expect("write complete");
    f.write_all(partial_first_half).expect("write partial");
    f.sync_all().expect("sync");
    drop(f);

    let expected_boundary = exported.byte_len + (complete_bytes.len() as u64);
    let r1 = store
        .project_pi_session_incremental(&conv.id, &exported.session_id, &jsonl_path)
        .expect("incremental with partial tail");
    assert!(r1.had_partial_tail);
    assert!(!r1.rebuilt_from_scratch);
    assert_eq!(r1.previous_offset, exported.byte_len);
    assert_eq!(r1.indexed_byte_offset, expected_boundary);
    assert_eq!(r1.projected_entries, appended_frames.len());

    // Re-running while crash tail is still incomplete must NOT advance cursor or duplicate rows.
    let r_noop = store
        .project_pi_session_incremental(&conv.id, &exported.session_id, &jsonl_path)
        .expect("noop on unchanged partial tail");
    assert!(r_noop.had_partial_tail);
    assert_eq!(r_noop.projected_entries, 0);
    assert_eq!(r_noop.indexed_byte_offset, expected_boundary);

    let active_mid = store.get_active_path(&conv.id).expect("active path");
    assert_eq!(active_mid.len(), 3);
    assert_eq!(active_mid[0].content, "Initial hello (trimmed)");
    assert_eq!(active_mid[1].content, unicode_text);
    assert_eq!(active_mid[2].content, "Workspace verified.");
    let items = store.run_items(&[&active_mid[2].id]).expect("run items");
    assert_eq!(items.get(&active_mid[2].id).map(Vec::len), Some(2));

    // Complete the partial line + LF and verify clean recovery.
    let mut f2 = OpenOptions::new()
        .append(true)
        .open(&jsonl_path)
        .expect("append tail");
    f2.write_all(b"\"timestamp\":1796299207000}}\n")
        .expect("finish line");
    f2.sync_all().expect("sync");
    drop(f2);

    let r2 = store
        .project_pi_session_incremental(&conv.id, &exported.session_id, &jsonl_path)
        .expect("recover completed tail");
    assert!(!r2.had_partial_tail);
    assert_eq!(r2.previous_offset, expected_boundary);
    assert_eq!(r2.projected_entries, 1);
    assert_eq!(
        r2.indexed_byte_offset,
        fs::metadata(&jsonl_path).expect("meta").len()
    );

    let active_after = store.get_active_path(&conv.id).expect("active path after");
    assert_eq!(active_after.len(), 4);
    assert_eq!(active_after[3].content, "Recovered after crash");
}

#[test]
fn truncated_or_misaligned_cursor_recovers_via_rebuild_and_corrupt_jsonl_fails_closed() {
    let (temp, store) = open_isolated_store();
    let session_dir = temp.path().join("sessions");
    let conv = store
        .create_conversation(Some("Recovery".into()), None, None)
        .expect("conv");
    store
        .add_message_branch(
            &conv.id,
            None,
            MessageRole::User,
            None,
            "Root msg".into(),
            None,
            vec![],
            None,
        )
        .expect("root");
    let exp = store
        .export_legacy_conversation_to_jsonl_v3(&conv.id, &session_dir, false)
        .expect("export");

    // 1. Cursor offset beyond EOF (truncated file) -> automatic atomic rebuild.
    store
        .upsert_projection_cursor(&SessionProjectionCursor {
            session_id: exp.session_id.clone(),
            conversation_id: conv.id.clone(),
            jsonl_path: exp.jsonl_path.to_string_lossy().into_owned(),
            indexed_byte_offset: exp.byte_len + 999,
            last_entry_id: None,
            updated_at: "2026-12-03T12:10:00Z".into(),
        })
        .expect("overshoot cursor");
    let r_trunc = store
        .project_pi_session_incremental(&conv.id, &exp.session_id, &exp.jsonl_path)
        .expect("recover overshoot");
    assert!(r_trunc.rebuilt_from_scratch);
    assert_eq!(r_trunc.previous_offset, exp.byte_len + 999);
    assert_eq!(r_trunc.indexed_byte_offset, exp.byte_len);

    // 2. Misaligned mid-line cursor offset -> automatic atomic rebuild.
    store
        .upsert_projection_cursor(&SessionProjectionCursor {
            session_id: exp.session_id.clone(),
            conversation_id: conv.id.clone(),
            jsonl_path: exp.jsonl_path.to_string_lossy().into_owned(),
            indexed_byte_offset: 7,
            last_entry_id: None,
            updated_at: "2026-12-03T12:11:00Z".into(),
        })
        .expect("mid-line cursor");
    let r_mid = store
        .project_pi_session_incremental(&conv.id, &exp.session_id, &exp.jsonl_path)
        .expect("recover misaligned");
    assert!(r_mid.rebuilt_from_scratch);
    assert_eq!(r_mid.previous_offset, 7);
    assert_eq!(r_mid.indexed_byte_offset, exp.byte_len);

    // 3. Complete malformed JSON line -> fail-closed `STO-050` without advancing cursor.
    let mut f = OpenOptions::new()
        .append(true)
        .open(&exp.jsonl_path)
        .expect("append");
    f.write_all(b"{corrupt_json_line\n").expect("corrupt line");
    drop(f);

    let err = store
        .project_pi_session_incremental(&conv.id, &exp.session_id, &exp.jsonl_path)
        .expect_err("corrupt complete line must fail closed");
    assert_eq!(err.code(), "STO-050");
    assert_eq!(
        store
            .get_projection_cursor(&exp.session_id)
            .expect("cur")
            .expect("exists")
            .indexed_byte_offset,
        exp.byte_len
    );
    assert_eq!(
        store.get_active_path(&conv.id).expect("intact")[0].content,
        "Root msg"
    );
}

#[test]
fn full_rebuild_restores_branching_tree_without_mutating_tier2_metadata() {
    let (temp, store) = open_isolated_store();
    let session_dir = temp.path().join("sessions");
    let tree = TreeEngine::new(store.clone());

    let parent = store
        .create_conversation(Some("Parent Source".into()), None, None)
        .expect("parent");
    let p_root = tree
        .add_message_branch(
            &parent.id,
            None,
            MessageRole::User,
            None,
            "Parent context".into(),
            None,
            vec![],
            None,
        )
        .expect("parent root");

    // Create side-chat conversation so it has Tier 2 parent/fork/context_end metadata too!
    let conv = tree
        .fork_conversation(&parent.id, Some(&p_root.id), &Vec::new)
        .expect("forked conv");
    store
        .update_conversation_permission(&conv.id, PermissionMode::Plan)
        .expect("perm");
    store
        .update_conversation_reasoning_effort(&conv.id, ReasoningEffort::High)
        .expect("effort");

    // Populate Tier 2 metadata: Draft (revision 2), Palace + Mount, GroupBots + Bot Reply, ScheduleJob + Version, WorkflowState.
    store
        .save_conversation_draft(&conv.id, "draft v1", 0)
        .expect("draft 1");
    let expected_draft = store
        .save_conversation_draft(&conv.id, "draft v2 keep me", 1)
        .expect("draft 2");
    assert_eq!(expected_draft.revision, 2);

    let palace = store
        .save_palace(&PalaceConfig {
            id: "palace-tier2".into(),
            name: "Architecture Memory".into(),
            backend: MemoryBackendKind::EmbeddedSqlite,
            external_url: None,
            external_api_key: None,
            has_external_api_key: false,
            chunk_size: 512,
            chunk_overlap: 64,
            updated_at: String::new(),
        })
        .expect("save palace");
    let expected_mounts = store
        .set_conversation_palaces(&conv.id, std::slice::from_ref(&palace.id))
        .expect("mount palace");

    let bot = GroupBot {
        id: "bot-reviewer".into(),
        name: "Reviewer".into(),
        model_id: "claude-opus-4-6".into(),
        role: Some("Critique".into()),
        reasoning_effort: ReasoningEffort::High,
        palace_id: Some(palace.id.clone()),
    };
    Store::save_group_bots(&store, &conv.id, std::slice::from_ref(&bot)).expect("save bots");

    let fork_root = store.get_active_path(&conv.id).expect("fork path")[0].clone();
    let bot_msg =
        Store::add_bot_reply(&store, &conv.id, &fork_root.id, &bot, "Bot branch A".into())
            .expect("bot reply");
    let alt_branch = tree
        .add_message_branch(
            &conv.id,
            Some(fork_root.id.clone()),
            MessageRole::Assistant,
            Some("gpt-5.4".into()),
            "Inactive branch B".into(),
            None,
            vec![],
            None,
        )
        .expect("alt branch");
    store
        .set_message_muted_and_budget(&conv.id, &alt_branch.id, true)
        .expect("mute alt");
    store
        .switch_branch(&conv.id, &fork_root.id, &bot_msg.id)
        .expect("activate bot_msg");

    let saved_job = store
        .save_schedule_job(&ScheduleJob {
            id: "job-tier2".into(),
            name: "Nightly Audit".into(),
            prompt: "Run audit".into(),
            skill_id: None,
            role_id: None,
            conversation_id: Some(conv.id.clone()),
            model: None,
            timeout_secs: Some(120),
            trigger: ScheduleTrigger::Interval { secs: 3600 },
            enabled: true,
            tags: vec!["audit".into()],
            next_run_at: None,
            last_run_at: None,
            last_status: None,
            run_count: 0,
            updated_at: String::new(),
        })
        .expect("save schedule");

    let saved_wf = store
        .save_workflow_state(&WorkflowState {
            conversation_id: conv.id.clone(),
            stage: WorkflowStage::AwaitingApproval,
            summary: "Two-tier migration plan".into(),
            steps: vec![WorkflowPlanStep {
                id: "s1".into(),
                title: "Verify Tier 2".into(),
                done: false,
                verify_cmd: Some("cargo test -p store".into()),
                detail: "Ensure zero Tier 2 mutation".into(),
                files: vec!["crates/store/src/pi_sessions.rs".into()],
                commands: vec![],
                risk: "low".into(),
                evidence: None,
            }],
            verification: vec!["22/22 checks".into()],
            open_questions: vec!["None".into()],
            grounding_warnings: vec![],
            read_files: vec!["AGENTS.md".into()],
            verified_commands: vec![],
            updated_at: String::new(),
        })
        .expect("save workflow");

    let exp = store
        .export_legacy_conversation_to_jsonl_v3(&conv.id, &session_dir, false)
        .expect("export conv");

    // Destructively delete Tier 1 leaf nodes in SQLite before running full rebuild from JSONL v3.
    assert!(store.delete_message_node(&alt_branch.id).expect("del alt"));
    assert!(store.delete_message_node(&bot_msg.id).expect("del bot"));
    assert_eq!(
        store.get_conversation_nodes(&conv.id).expect("wiped").len(),
        1
    );

    let rebuild = store
        .rebuild_pi_session_from_jsonl(&conv.id, &exp.jsonl_path)
        .expect("full rebuild");
    assert!(rebuild.rebuilt_from_scratch);
    assert_eq!(rebuild.indexed_byte_offset, exp.byte_len);

    // Verify Tier 1 tree topology, active branch, bot_id, and muted flag are 100% restored.
    let view = tree.get_tree_view(&conv.id).expect("rebuilt view");
    assert_eq!(view.nodes.len(), 3);
    assert_eq!(view.active_path.len(), 2);
    assert_eq!(view.active_path[1].id, bot_msg.id);
    assert_eq!(view.active_path[1].bot_id.as_deref(), Some("bot-reviewer"));
    assert!(
        view.nodes
            .get(&alt_branch.id)
            .expect("alt restored")
            .muted_from_context
    );

    // Verify ALL Tier 2 product metadata is 100% untouched!
    assert_eq!(view.draft, expected_draft);
    assert_eq!(
        view.conversation.parent_conversation_id,
        conv.parent_conversation_id
    );
    assert_eq!(view.conversation.fork_message_id, conv.fork_message_id);
    assert_eq!(
        view.conversation.context_end_message_id,
        conv.context_end_message_id
    );
    assert_eq!(view.conversation.permission_mode, PermissionMode::Plan);
    assert_eq!(view.conversation.reasoning_effort, ReasoningEffort::High);
    assert_eq!(
        store.list_conversation_palaces(&conv.id).expect("mounts"),
        expected_mounts
    );
    assert_eq!(
        Store::list_group_bots(&store, &conv.id).expect("bots"),
        vec![bot]
    );
    assert_eq!(
        store.get_schedule_job(&saved_job.id).expect("job"),
        saved_job
    );
    assert_eq!(
        store.get_workflow_state(&conv.id).expect("wf"),
        Some(saved_wf)
    );
}

#[derive(Debug, Clone)]
struct GeneratedNodeSpec {
    parent_choice: usize,
    role: MessageRole,
    text: String,
    muted: bool,
    with_file: bool,
    prefer_active: bool,
}

fn arb_node_spec() -> impl Strategy<Value = GeneratedNodeSpec> {
    let role = prop_oneof![
        Just(MessageRole::User),
        Just(MessageRole::Assistant),
        Just(MessageRole::System),
        Just(MessageRole::Tool),
    ];
    (
        0_usize..16,
        role,
        "[A-Za-z0-9 _:\\-]{1,24}",
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(
            |(parent_choice, role, text, muted, with_file, prefer_active)| GeneratedNodeSpec {
                parent_choice,
                role,
                text,
                muted,
                with_file: with_file && role != MessageRole::Assistant,
                prefer_active,
            },
        )
}

fn snapshot_nodes(
    nodes: &[MessageNode],
) -> HashMap<String, (Option<String>, MessageRole, String, bool, usize)> {
    nodes
        .iter()
        .map(|n| {
            (
                n.id.clone(),
                (
                    n.parent_id.clone(),
                    n.role,
                    n.content.clone(),
                    n.muted_from_context,
                    n.attachments.len(),
                ),
            )
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn proptest_branching_export_chunked_incremental_and_rebuild_equivalence(
        specs in prop::collection::vec(arb_node_spec(), 1..9),
        chunk_sizes in prop::collection::vec(1_usize..97, 1..16),
    ) {
        let (temp, store) = open_isolated_store();
        let session_dir = temp.path().join("prop-sessions");
        let src = store.create_conversation(Some("PropSrc".into()), None, None).expect("src");

        let mut ids: Vec<String> = Vec::with_capacity(specs.len());
        let mut chosen_child: HashMap<String, String> = HashMap::new();
        for (idx, spec) in specs.iter().enumerate() {
            let parent_id = (!ids.is_empty()).then(|| ids[spec.parent_choice % ids.len()].clone());
            let atts = if spec.with_file {
                vec![sample_text_attachment(&format!("f-{idx}"), "note.txt", &spec.text)]
            } else {
                vec![]
            };
            let model = (spec.role == MessageRole::Assistant).then(|| "claude-opus-4-6".to_string());
            let created = store
                .add_message_branch(&src.id, parent_id.clone(), spec.role, model, spec.text.clone(), None, atts, None)
                .expect("add node");
            if spec.muted {
                store.set_message_muted_and_budget(&src.id, &created.id, true).expect("mute");
            }
            if let Some(pid) = parent_id {
                if spec.prefer_active || !chosen_child.contains_key(&pid) {
                    chosen_child.insert(pid, created.id.clone());
                }
            }
            ids.push(created.id);
        }
        for (pid, cid) in &chosen_child {
            store.switch_branch(&src.id, pid, cid).expect("switch active child");
        }

        let exp = store.export_legacy_conversation_to_jsonl_v3(&src.id, &session_dir, false).expect("export");
        let full_bytes = fs::read(&exp.jsonl_path).expect("read exported bytes");
        prop_assert!(!full_bytes.contains(&b'\r'));

        // Replay exported JSONL byte stream in arbitrary chunks (including mid-line splits) in an isolated store.
        let inc_store = SqliteStore::open_with_secret_mode(&temp.path().join("inc.sqlite3"), SecretBackendMode::File).expect("inc store");
        let inc_conv = inc_store.create_conversation(Some("PropInc".into()), None, None).expect("inc");
        let stream_path = temp.path().join("streamed.jsonl");
        fs::write(&stream_path, []).expect("init empty stream");

        let (mut written, mut step) = (0_usize, 0_usize);
        while written < full_bytes.len() {
            let take = chunk_sizes[step % chunk_sizes.len()].min(full_bytes.len() - written);
            let mut f = OpenOptions::new().append(true).open(&stream_path).expect("open stream");
            f.write_all(&full_bytes[written..written + take]).expect("write chunk");
            drop(f);
            written += take;
            step += 1;

            let rep = inc_store.project_pi_session_incremental(&inc_conv.id, "", &stream_path).expect("incremental");
            prop_assert_eq!(rep.had_partial_tail, full_bytes[..written].last().copied() != Some(b'\n'));
        }

        let reb_store = SqliteStore::open_with_secret_mode(&temp.path().join("reb.sqlite3"), SecretBackendMode::File).expect("reb store");
        let reb_conv = reb_store.create_conversation(Some("PropReb".into()), None, None).expect("reb");
        reb_store.rebuild_pi_session_from_jsonl(&reb_conv.id, &exp.jsonl_path).expect("full rebuild");

        let orig_snap = snapshot_nodes(&store.get_conversation_nodes(&src.id).expect("orig nodes"));
        let inc_snap = snapshot_nodes(&inc_store.get_conversation_nodes(&inc_conv.id).expect("inc nodes"));
        let reb_snap = snapshot_nodes(&reb_store.get_conversation_nodes(&reb_conv.id).expect("reb nodes"));
        prop_assert_eq!(&inc_snap, &orig_snap);
        prop_assert_eq!(&reb_snap, &orig_snap);

        let orig_active: Vec<String> = store.get_active_path(&src.id).expect("orig path").into_iter().map(|n| n.id).collect();
        let inc_active: Vec<String> = inc_store.get_active_path(&inc_conv.id).expect("inc path").into_iter().map(|n| n.id).collect();
        let reb_active: Vec<String> = reb_store.get_active_path(&reb_conv.id).expect("reb path").into_iter().map(|n| n.id).collect();
        prop_assert_eq!(&inc_active, &orig_active);
        prop_assert_eq!(&reb_active, &orig_active);
    }
}
