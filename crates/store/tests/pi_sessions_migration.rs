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

fn add_plain_msg(
    store: &SqliteStore,
    cid: &str,
    pid: Option<String>,
    role: MessageRole,
    content: &str,
) -> MessageNode {
    store
        .add_message_branch(cid, pid, role, None, content.into(), None, vec![], None)
        .expect("add plain message")
}

fn make_cursor(sid: &str, cid: &str, path: &str, offset: u64) -> SessionProjectionCursor {
    SessionProjectionCursor {
        session_id: sid.into(),
        conversation_id: cid.into(),
        jsonl_path: path.into(),
        indexed_byte_offset: offset,
        last_entry_id: None,
        updated_at: "2026-12-03T12:10:00Z".into(),
    }
}

fn user_msg_event(eid: &str, content: &str, ts: &str) -> TranscriptEvent {
    TranscriptEvent::MessageEntry {
        entry_id: eid.into(),
        parent_entry_id: None,
        role: MessageRole::User,
        model: None,
        content: content.into(),
        reasoning: None,
        attachments: vec![],
        token_usage: None,
        created_at: ts.into(),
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

    let sys_node = add_plain_msg(
        &store,
        &parent.id,
        None,
        MessageRole::System,
        "Pin strict invariants.",
    );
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
    let call_item = RunItem::FunctionCall {
        call_id: "call-read-1".into(),
        name: "read".into(),
        arguments: r#"{"path":"spec.md"}"#.into(),
    };
    let out_item = RunItem::FunctionCallOutput {
        call_id: "call-read-1".into(),
        output: "line-1\nline-2".into(),
    };
    store
        .append_run_item(&a1.id, "run-legacy-1", 1, &call_item)
        .expect("append call");
    store
        .append_run_item(&a1.id, "run-legacy-1", 1, &out_item)
        .expect("append output");

    let tool_note = add_plain_msg(
        &store,
        &parent.id,
        Some(a1.id.clone()),
        MessageRole::Tool,
        "audit",
    );
    let b1 = add_plain_msg(
        &store,
        &parent.id,
        Some(u1.id.clone()),
        MessageRole::Assistant,
        "Branch B",
    );
    store
        .set_message_muted_and_budget(&parent.id, &b1.id, true)
        .expect("mute b1");
    store
        .switch_branch(&parent.id, &u1.id, &a1.id)
        .expect("switch back");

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
            summary_text: "Compacted intro".into(),
            restored: false,
            created_at: "2026-12-03T10:05:00Z".into(),
        })
        .expect("save compaction");

    let side_chat = tree
        .fork_conversation(&parent.id, Some(&a1.id), &Vec::new)
        .expect("fork");
    let outcomes = store
        .export_all_legacy_conversations_to_jsonl_v3(&session_dir, false)
        .expect("export");
    assert_eq!(outcomes.len(), 2);
    assert_eq!(
        (&outcomes[0].conversation_id, &outcomes[1].conversation_id),
        (&parent.id, &side_chat.id)
    );
    assert!(outcomes
        .iter()
        .all(|o| o.status == LegacyExportStatus::Exported));

    for e in fs::read_dir(&session_dir).expect("dir") {
        assert!(!e
            .expect("e")
            .file_name()
            .to_string_lossy()
            .ends_with(".tmp"));
    }

    let parse_lines = |p: &std::path::Path| -> (Vec<u8>, Vec<Value>) {
        let raw = fs::read(p).expect("raw");
        let v = std::str::from_utf8(&raw)
            .expect("u8")
            .split_terminator('\n')
            .map(|l| serde_json::from_str(l).expect("j"))
            .collect();
        (raw, v)
    };
    let (parent_raw, parent_lines) = parse_lines(&outcomes[0].jsonl_path);
    assert!(!parent_raw.contains(&b'\r') && parent_raw.last() == Some(&b'\n'));
    assert_eq!(
        (
            &parent_lines[0]["type"],
            &parent_lines[0]["version"],
            &parent_lines[0]["id"]
        ),
        (&json!("session"), &json!(3), &json!(parent.id))
    );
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
    let p_leaf = parent_lines.last().expect("leaf");
    assert_eq!(
        (&p_leaf["type"], &p_leaf["parentId"]),
        (&json!("session_info"), &json!("comp-1"))
    );

    let (_, child_lines) = parse_lines(&outcomes[1].jsonl_path);
    assert_eq!(
        child_lines[0]["parentSession"],
        json!(outcomes[0].jsonl_path.to_string_lossy())
    );
    assert_eq!(
        child_lines.last().expect("sc")["customType"],
        json!("noexp.side_chat")
    );

    let p0_str = outcomes[0].jsonl_path.to_string_lossy().into_owned();
    assert_eq!(
        store.pi_session(&parent.id).expect("ps"),
        Some(PiSessionLink {
            file: p0_str,
            session_id: parent.id.clone()
        })
    );
    assert_eq!(
        store
            .get_conversation_projection_cursor(&parent.id)
            .expect("cur")
            .expect("ok")
            .indexed_byte_offset,
        parent_raw.len() as u64
    );
    assert!(!store
        .list_pi_entries(&parent.id)
        .expect("entries")
        .is_empty());

    let rerun = store
        .export_legacy_conversation_to_jsonl_v3(&parent.id, &session_dir, false)
        .expect("rerun");
    assert_eq!(rerun.status, LegacyExportStatus::SkippedAlreadyExported);
    assert_eq!(
        fs::read(&outcomes[0].jsonl_path).expect("bytes"),
        parent_raw
    );

    let forced = store
        .export_legacy_conversation_to_jsonl_v3(&parent.id, &session_dir, true)
        .expect("forced");
    assert_eq!(
        (forced.status, tool_note.role),
        (LegacyExportStatus::Exported, MessageRole::Tool)
    );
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
            last_entry_id: Some("deadbeef".into()),
            updated_at: String::new(),
            ..make_cursor("pi-sid-1", &c1.id, &p1, 128)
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
            &user_msg_event("a1b2c3d4", "First session prompt", "2026-12-03T11:00:00Z"),
        )
        .expect("upsert c1 msg");

    let c2_cursor = SessionProjectionCursor {
        last_entry_id: Some("comp0001".into()),
        ..make_cursor("pi-sid-2", &c2.id, &p2, 512)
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
                user_msg_event("a1b2c3d4", "Second session prompt", "2026-12-03T11:00:10Z"),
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
    let u0 = add_plain_msg(&store, &conv.id, None, MessageRole::User, "Initial hello");

    let exported = store
        .export_legacy_conversation_to_jsonl_v3(&conv.id, &session_dir, false)
        .expect("export");
    let jsonl_path = exported.jsonl_path;
    let leaf_id = store
        .list_pi_entries(&exported.session_id)
        .expect("entries")
        .last()
        .expect("leaf")
        .entry_id
        .clone();
    let usage_zero = json!({"input":10,"output":5,"cacheRead":0,"cacheWrite":0,"totalTokens":15,"cost":{"input":0.0,"output":0.0,"cacheRead":0.0,"cacheWrite":0.0,"total":0.0}});

    // Batch 1 (Turn 1 tool call + result) projected in its own incremental call!
    let unicode_text = "LineSep:\u{2028}ParaSep:\u{2029}End";
    let turn1_frames = [
        json!({"type":"model_change","id":"mc-1","parentId":leaf_id,"timestamp":"2026-12-03T12:00:01Z","provider":"noexp","modelId":"claude-opus-4-6"}),
        json!({"type":"message","id":"u-uni","parentId":"mc-1","timestamp":"2026-12-03T12:00:02Z","message":{"role":"user","content":unicode_text,"timestamp":1796299202000_i64}}),
        json!({"type":"message","id":"a-tu-1","parentId":"u-uni","timestamp":"2026-12-03T12:00:03Z","message":{"role":"assistant","content":[{"type":"thinking","thinking":"Turn 1 check"},{"type":"toolCall","id":"tc-1","name":"bash","arguments":{"cmd":"pwd"}}],"api":"openai-responses","provider":"noexp","model":"claude-opus-4-6","usage":usage_zero,"stopReason":"toolUse","timestamp":1796299203000_i64}}),
        json!({"type":"message","id":"tr-1","parentId":"a-tu-1","timestamp":"2026-12-03T12:00:04Z","message":{"role":"toolResult","toolCallId":"tc-1","toolName":"bash","content":[{"type":"text","text":"/workspace\n"}],"isError":false,"timestamp":1796299204000_i64}}),
    ];
    let mut f = OpenOptions::new()
        .append(true)
        .open(&jsonl_path)
        .expect("open turn1");
    for frame in &turn1_frames {
        writeln!(f, "{}", serde_json::to_string(frame).expect("json")).expect("write turn1");
    }
    drop(f);
    let r_t1 = store
        .project_pi_session_incremental(&conv.id, &exported.session_id, &jsonl_path)
        .expect("project turn 1");
    assert_eq!(r_t1.projected_entries, turn1_frames.len());

    // Batch 2 (Turn 2 tool call + result + final assistant + context_edit) + UNTERMINATED partial crash fragment!
    let turn2_frames = [
        json!({"type":"message","id":"a-tu-2","parentId":"tr-1","timestamp":"2026-12-03T12:00:05Z","message":{"role":"assistant","content":[{"type":"toolCall","id":"tc-2","name":"read","arguments":{"path":"Cargo.toml"}}],"api":"openai-responses","provider":"noexp","model":"claude-opus-4-6","usage":usage_zero,"stopReason":"toolUse","timestamp":1796299205000_i64}}),
        json!({"type":"message","id":"tr-2","parentId":"a-tu-2","timestamp":"2026-12-03T12:00:06Z","message":{"role":"toolResult","toolCallId":"tc-2","toolName":"read","content":[{"type":"text","text":"[workspace]\n"}],"isError":false,"timestamp":1796299206000_i64}}),
        json!({"type":"message","id":"a-fin","parentId":"tr-2","timestamp":"2026-12-03T12:00:07Z","message":{"role":"assistant","content":[{"type":"text","text":"Workspace verified."}],"api":"openai-responses","provider":"noexp","model":"claude-opus-4-6","usage":usage_zero,"stopReason":"stop","timestamp":1796299207000_i64}}),
        json!({"type":"context_edit","id":"ce-1","parentId":"a-fin","timestamp":"2026-12-03T12:00:08Z","targetId":u0.id,"replacement":"Initial hello (trimmed)"}),
    ];
    let mut turn2_bytes = Vec::new();
    for frame in &turn2_frames {
        turn2_bytes.extend_from_slice(serde_json::to_string(frame).expect("json").as_bytes());
        turn2_bytes.push(b'\n');
    }
    let partial_first_half = br#"{"type":"message","id":"u-crash","parentId":"ce-1","timestamp":"2026-12-03T12:00:09Z","message":{"role":"user","content":"Recovered after crash","#;

    let mut f = OpenOptions::new()
        .append(true)
        .open(&jsonl_path)
        .expect("append turn2");
    f.write_all(&turn2_bytes).expect("write turn2");
    f.write_all(partial_first_half).expect("write partial");
    f.sync_all().expect("sync");
    drop(f);

    let expected_boundary = r_t1.indexed_byte_offset + (turn2_bytes.len() as u64);
    let r1 = store
        .project_pi_session_incremental(&conv.id, &exported.session_id, &jsonl_path)
        .expect("incremental partial");
    assert!(r1.had_partial_tail);
    assert!(!r1.rebuilt_from_scratch);
    assert_eq!(r1.previous_offset, r_t1.indexed_byte_offset);
    assert_eq!(r1.indexed_byte_offset, expected_boundary);
    assert_eq!(r1.projected_entries, turn2_frames.len());

    // Re-running while crash tail is still incomplete must NOT advance cursor or duplicate rows.
    let r_noop = store
        .project_pi_session_incremental(&conv.id, &exported.session_id, &jsonl_path)
        .expect("noop");
    assert!(r_noop.had_partial_tail);
    assert_eq!(r_noop.projected_entries, 0);
    assert_eq!(r_noop.indexed_byte_offset, expected_boundary);

    let active_mid = store.get_active_path(&conv.id).expect("active path");
    assert_eq!(active_mid.len(), 3);
    assert_eq!(active_mid[0].content, "Initial hello (trimmed)");
    assert_eq!(active_mid[1].content, unicode_text);
    assert_eq!(active_mid[2].content, "Workspace verified.");
    let inc_turns: Vec<u32> = store.run_items(&[&active_mid[2].id]).expect("items")
        [&active_mid[2].id]
        .iter()
        .map(|r| r.turn)
        .collect();
    assert_eq!(inc_turns, vec![1, 1, 2, 2]);

    // Complete the partial line + LF, project incrementally, AND verify full rebuild produces identical [1, 1, 2, 2] turns!
    let mut f2 = OpenOptions::new()
        .append(true)
        .open(&jsonl_path)
        .expect("append tail");
    f2.write_all(b"\"timestamp\":1796299209000}}\n")
        .expect("finish line");
    f2.sync_all().expect("sync");
    drop(f2);

    let r2 = store
        .project_pi_session_incremental(&conv.id, &exported.session_id, &jsonl_path)
        .expect("recover tail");
    assert!(!r2.had_partial_tail);
    assert_eq!(r2.projected_entries, 1);
    assert_eq!(
        store.get_active_path(&conv.id).expect("after")[3].content,
        "Recovered after crash"
    );

    store
        .rebuild_pi_session_from_jsonl(&conv.id, &jsonl_path)
        .expect("rebuild check");
    let reb_turns: Vec<u32> = store.run_items(&["a-fin"]).expect("reb items")["a-fin"]
        .iter()
        .map(|r| r.turn)
        .collect();
    assert_eq!(reb_turns, vec![1, 1, 2, 2]);
}

#[test]
fn truncated_or_misaligned_cursor_recovers_via_rebuild_and_corrupt_jsonl_fails_closed() {
    let (temp, store) = open_isolated_store();
    let session_dir = temp.path().join("sessions");
    let conv = store
        .create_conversation(Some("Recovery".into()), None, None)
        .expect("conv");
    add_plain_msg(&store, &conv.id, None, MessageRole::User, "Root msg");
    let exp = store
        .export_legacy_conversation_to_jsonl_v3(&conv.id, &session_dir, false)
        .expect("export");

    let exp_path_str = exp.jsonl_path.to_string_lossy().into_owned();
    // 1. Cursor offset beyond EOF (truncated file) -> automatic atomic rebuild.
    store
        .upsert_projection_cursor(&make_cursor(
            &exp.session_id,
            &conv.id,
            &exp_path_str,
            exp.byte_len + 999,
        ))
        .expect("overshoot cursor");
    let r_trunc = store
        .project_pi_session_incremental(&conv.id, &exp.session_id, &exp.jsonl_path)
        .expect("recover overshoot");
    assert!(r_trunc.rebuilt_from_scratch);
    assert_eq!(r_trunc.previous_offset, exp.byte_len + 999);
    assert_eq!(r_trunc.indexed_byte_offset, exp.byte_len);

    // 2. Misaligned mid-line cursor offset -> automatic atomic rebuild.
    store
        .upsert_projection_cursor(&make_cursor(&exp.session_id, &conv.id, &exp_path_str, 7))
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
        .expect_err("corrupt line");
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

    // 4. Switching session file to a new `session_id` rebuilds cleanly AND removes the old session's cursor (zero orphans).
    let switched_path = session_dir.join("switched.jsonl");
    let switched_bytes = format!(
        "{}\n{}\n",
        json!({"type":"session","version":3,"id":"switched-sid","timestamp":"2026-12-03T12:20:00Z","cwd":""}),
        json!({"type":"message","id":"sw-u1","parentId":null,"timestamp":"2026-12-03T12:20:01Z","message":{"role":"user","content":"Switched session","timestamp":1796300401000_i64}}),
    );
    fs::write(&switched_path, switched_bytes).expect("write switched");
    let r_sw = store
        .project_pi_session_incremental(&conv.id, &exp.session_id, &switched_path)
        .expect("switch rebuild");
    assert!(r_sw.rebuilt_from_scratch);
    assert_eq!(r_sw.session_id, "switched-sid");
    assert_eq!(
        store
            .get_projection_cursor(&exp.session_id)
            .expect("old cursor purged"),
        None
    );
    assert_eq!(
        store
            .get_conversation_projection_cursor(&conv.id)
            .expect("active cursor")
            .expect("exists")
            .session_id,
        "switched-sid"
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
    let p_root = add_plain_msg(
        &store,
        &parent.id,
        None,
        MessageRole::User,
        "Parent context",
    );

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
            read_files: vec!["AGENTS.md".into()],
            ..WorkflowState::default()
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
    assert_eq!((view.nodes.len(), view.active_path.len()), (3, 2));
    assert_eq!(&view.active_path[1].id, &bot_msg.id);
    assert_eq!(view.active_path[1].bot_id.as_deref(), Some("bot-reviewer"));
    assert!(view.nodes[&alt_branch.id].muted_from_context);

    // Verify ALL Tier 2 product metadata is 100% untouched!
    let rc = &view.conversation;
    assert_eq!(view.draft, expected_draft);
    assert_eq!(&rc.parent_conversation_id, &conv.parent_conversation_id);
    assert_eq!(
        (&rc.fork_message_id, &rc.context_end_message_id),
        (&conv.fork_message_id, &conv.context_end_message_id)
    );
    assert_eq!(
        (rc.permission_mode, rc.reasoning_effort),
        (PermissionMode::Plan, ReasoningEffort::High)
    );
    assert_eq!(
        store.list_conversation_palaces(&conv.id).expect("m"),
        expected_mounts
    );
    assert_eq!(
        Store::list_group_bots(&store, &conv.id).expect("b"),
        vec![bot]
    );
    assert_eq!(store.get_schedule_job(&saved_job.id).expect("j"), saved_job);
    assert_eq!(
        store.get_workflow_state(&conv.id).expect("w"),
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
    tool_turns: u32,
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
        0_u32..=3,
    )
        .prop_map(
            |(parent_choice, role, text, muted, with_file, prefer_active, tool_turns)| {
                GeneratedNodeSpec {
                    parent_choice,
                    role,
                    text,
                    muted,
                    with_file: with_file && role != MessageRole::Assistant,
                    prefer_active,
                    tool_turns: if role == MessageRole::Assistant {
                        tool_turns
                    } else {
                        0
                    },
                }
            },
        )
}

fn snapshot_nodes(
    store: &SqliteStore,
    conv_id: &str,
) -> HashMap<
    String,
    (
        Option<String>,
        MessageRole,
        String,
        bool,
        usize,
        Vec<(u32, RunItem)>,
    ),
> {
    let nodes = store.get_conversation_nodes(conv_id).expect("nodes");
    let refs: Vec<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
    let mut items = store.run_items(&refs).expect("run_items");
    nodes
        .into_iter()
        .map(|n| {
            let ri: Vec<(u32, RunItem)> = items
                .remove(&n.id)
                .unwrap_or_else(Vec::new)
                .into_iter()
                .map(|r| (r.turn, r.item))
                .collect();
            (
                n.id,
                (
                    n.parent_id,
                    n.role,
                    n.content,
                    n.muted_from_context,
                    n.attachments.len(),
                    ri,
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
            for turn in 1..=spec.tool_turns {
                let cid = format!("c-{idx}-{turn}");
                let call = RunItem::FunctionCall { call_id: cid.clone(), name: "read".into(), arguments: r#"{"p":"a"}"#.into() };
                let out = RunItem::FunctionCallOutput { call_id: cid, output: format!("out-{turn}") };
                store.append_run_item(&created.id, "prop-run", turn, &call).expect("prop call");
                store.append_run_item(&created.id, "prop-run", turn, &out).expect("prop out");
            }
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

        // Replay exported JSONL byte stream in arbitrary chunks (including mid-line splits & multi-turn tools) in an isolated store.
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

        let orig_snap = snapshot_nodes(&store, &src.id);
        let inc_snap = snapshot_nodes(&inc_store, &inc_conv.id);
        let reb_snap = snapshot_nodes(&reb_store, &reb_conv.id);
        prop_assert_eq!(&inc_snap, &orig_snap);
        prop_assert_eq!(&reb_snap, &orig_snap);

        let orig_active: Vec<String> = store.get_active_path(&src.id).expect("orig path").into_iter().map(|n| n.id).collect();
        let inc_active: Vec<String> = inc_store.get_active_path(&inc_conv.id).expect("inc path").into_iter().map(|n| n.id).collect();
        let reb_active: Vec<String> = reb_store.get_active_path(&reb_conv.id).expect("reb path").into_iter().map(|n| n.id).collect();
        prop_assert_eq!(&inc_active, &orig_active);
        prop_assert_eq!(&reb_active, &orig_active);
    }
}
