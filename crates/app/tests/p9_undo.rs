//! 职责：通过真实应用、SQLite、JSONL 与 Git 验证回合撤销和重做。
//! 边界与依赖：只在临时目录内创建测试数据，不访问用户钥匙串或工作区。
//! 核心不变量：文件与可见消息同时回退，重开后保留重做能力。

use app::{AppContext, SecretBackendMode};
use kernel::{MessageRole, PermissionMode};
use serde_json::json;
use std::sync::Arc;

#[test]
fn undo_redo_restores_files_and_visible_history_across_restart() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("workspace");
        std::fs::create_dir(&root).unwrap();
        let cwd = root.to_str().unwrap();
        assert!(std::process::Command::new("git")
            .args(["init", "--quiet", cwd])
            .status()
            .unwrap()
            .success());
        std::fs::write(root.join("a.txt"), "before\n").unwrap();
        let db = temp.path().join("app.db");
        let ctx = AppContext::open_with_secret_mode(&db, SecretBackendMode::File).unwrap();
        let c = ctx
            .create_conversation(Some("undo".into()), None, None)
            .unwrap();
        ctx.store
            .update_conversation_permission(&c.id, PermissionMode::Yolo)
            .unwrap();
        ctx.bind_workspace(&c.id, Some(cwd)).unwrap();
        let cp = drivers::workspace_git::create_turn_checkpoint(&c.id, cwd, 1, "Turn 1")
            .await
            .unwrap();
        ctx.store.save_git_checkpoint(&cp).unwrap();
        let user = ctx
            .store
            .add_message_branch(
                &c.id,
                None,
                MessageRole::User,
                None,
                "change".into(),
                None,
                vec![],
                None,
            )
            .unwrap();
        ctx.store
            .bind_turn_checkpoint(&c.id, &user.id, &cp.id)
            .unwrap();
        ctx.store
            .add_message_branch(
                &c.id,
                Some(user.id),
                MessageRole::Assistant,
                None,
                "changed".into(),
                None,
                vec![],
                None,
            )
            .unwrap();
        std::fs::write(root.join("a.txt"), "after\n").unwrap();
        ctx.store
            .export_legacy_conversation_to_jsonl_v3(&c.id, &temp.path().join("pi/sessions"), true)
            .unwrap();
        let result = ctx
            .dispatch_desktop(
                json!({"cmd":"undo_turn","args":{"conversationId":c.id}}),
                Arc::new(|_| {}),
            )
            .await;
        assert!(result.is_ok(), "undo command failed: {result:?}");
        assert_eq!(
            std::fs::read_to_string(root.join("a.txt")).unwrap(),
            "before\n"
        );
        assert!(ctx
            .store
            .get_tree_view(&c.id)
            .unwrap()
            .active_path
            .is_empty());
        drop(ctx);
        let ctx = AppContext::open_with_secret_mode(&db, SecretBackendMode::File).unwrap();
        ctx.dispatch_desktop(
            json!({"cmd":"redo_turn","args":{"conversationId":c.id}}),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("a.txt")).unwrap(),
            "after\n"
        );
        assert_eq!(ctx.store.get_tree_view(&c.id).unwrap().active_path.len(), 2);
    });
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

#[test]
fn crash_child() {
    let Some(root) = std::env::var_os("P9_UNDO_CRASH_ROOT") else {
        return;
    };
    let redo = std::env::var("P9_UNDO_CRASH_DIRECTION").ok().as_deref() == Some("redo");
    let stop: u8 = std::env::var("P9_UNDO_CRASH_STAGE")
        .unwrap()
        .parse()
        .unwrap();
    runtime().block_on(async {
        let data = std::path::PathBuf::from(root);
        let workspace = data.join("workspace");
        std::fs::create_dir(&workspace).unwrap();
        assert!(std::process::Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&workspace)
            .status()
            .unwrap()
            .success());
        let cwd = workspace.to_str().unwrap();
        std::fs::write(workspace.join("a.txt"), "before\n").unwrap();
        let ctx = AppContext::open_with_secret_mode(data.join("app.db"), SecretBackendMode::File)
            .unwrap();
        let c = ctx
            .create_conversation(Some("crash".into()), None, None)
            .unwrap();
        ctx.store
            .update_conversation_permission(&c.id, PermissionMode::Yolo)
            .unwrap();
        ctx.bind_workspace(&c.id, Some(cwd)).unwrap();
        let before = drivers::workspace_git::create_turn_checkpoint(&c.id, cwd, 1, "Turn 1")
            .await
            .unwrap();
        ctx.store.save_git_checkpoint(&before).unwrap();
        let user = ctx
            .store
            .add_message_branch(
                &c.id,
                None,
                MessageRole::User,
                None,
                "change".into(),
                None,
                vec![],
                None,
            )
            .unwrap();
        ctx.store
            .bind_turn_checkpoint(&c.id, &user.id, &before.id)
            .unwrap();
        let _assistant = ctx
            .store
            .add_message_branch(
                &c.id,
                Some(user.id),
                MessageRole::Assistant,
                None,
                "changed".into(),
                None,
                vec![],
                None,
            )
            .unwrap();
        std::fs::write(workspace.join("a.txt"), "after\n").unwrap();
        let after =
            drivers::workspace_git::create_turn_checkpoint(&c.id, cwd, 0, "pre-rollback:history")
                .await
                .unwrap();
        ctx.store.save_git_checkpoint(&after).unwrap();
        let export = ctx
            .store
            .export_legacy_conversation_to_jsonl_v3(&c.id, &data.join("pi/sessions"), true)
            .unwrap();
        let entry = ctx
            .store
            .get_projection_cursor(&export.session_id)
            .unwrap()
            .unwrap()
            .last_entry_id
            .unwrap();
        let mut record = store::UndoRecord {
            intent: kernel::UndoIntent {
                intent_id: "crash-intent".into(),
                conversation_id: c.id.clone(),
                target_pi_entry_id: None,
                target_git_ref: drivers::workspace_git::checkpoint::checkpoint_ref(
                    &c.id, 1, &before.id,
                ),
                stage: kernel::UndoStage::Pending,
            },
            source_pi_entry_id: Some(entry),
            source_git_ref: drivers::workspace_git::checkpoint::checkpoint_ref(&c.id, 0, &after.id),
            session_id: export.session_id,
            session_file: export.jsonl_path.to_string_lossy().into_owned(),
            workspace_path: cwd.into(),
            reverses_intent_id: None,
        };
        if redo {
            record.intent.intent_id = "original-undo".into();
            ctx.store.begin_undo_intent(&record).unwrap();
            drivers::workspace_git::rollback_checkpoint(cwd, &record.intent.target_git_ref)
                .await
                .unwrap();
            ctx.store
                .mark_undo_git_done(&record.intent.intent_id)
                .unwrap();
            ctx.store.write_undo_history_marker(&record).unwrap();
            ctx.store
                .project_pi_session_incremental(
                    &c.id,
                    &record.session_id,
                    std::path::Path::new(&record.session_file),
                )
                .unwrap();
            ctx.store.finish_undo_intent(&record).unwrap();
            record.reverses_intent_id = Some("original-undo".into());
            record.intent.intent_id = "crash-intent".into();
            std::mem::swap(
                &mut record.intent.target_pi_entry_id,
                &mut record.source_pi_entry_id,
            );
            std::mem::swap(
                &mut record.intent.target_git_ref,
                &mut record.source_git_ref,
            );
        }
        std::fs::write(data.join("conversation-id"), &c.id).unwrap();
        ctx.store.begin_undo_intent(&record).unwrap();
        if stop == 0 {
            std::process::exit(87);
        }
        drivers::workspace_git::rollback_checkpoint(cwd, &record.intent.target_git_ref)
            .await
            .unwrap();
        if stop == 1 {
            std::process::exit(87);
        }
        ctx.store
            .mark_undo_git_done(&record.intent.intent_id)
            .unwrap();
        if stop == 2 {
            std::process::exit(87);
        }
        ctx.store.write_undo_history_marker(&record).unwrap();
        if stop == 3 {
            std::process::exit(87);
        }
        ctx.store
            .project_pi_session_incremental(
                &c.id,
                &record.session_id,
                std::path::Path::new(&record.session_file),
            )
            .unwrap();
        if stop == 4 {
            std::process::exit(87);
        }
        ctx.store.finish_undo_intent(&record).unwrap();
        std::process::exit(87);
    });
}

#[test]
fn abrupt_exit_at_each_durable_boundary_recovers_once_and_keeps_redo() {
    runtime().block_on(async {
        for (stage, redo) in (0..=5).flat_map(|stage| [(stage, false), (stage, true)]) {
            let data = tempfile::tempdir().unwrap();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "crash_child", "--nocapture"])
                .env("P9_UNDO_CRASH_ROOT", data.path())
                .env("P9_UNDO_CRASH_STAGE", stage.to_string())
                .env(
                    "P9_UNDO_CRASH_DIRECTION",
                    if redo { "redo" } else { "undo" },
                )
                .env("NOEXP_TEST_MODE", "1")
                .env("NOEXP_SECRET_BACKEND", "file")
                .output()
                .unwrap();
            assert_eq!(
                result.status.code(),
                Some(87),
                "child failed: {}",
                String::from_utf8_lossy(&result.stderr)
            );
            let conv = std::fs::read_to_string(data.path().join("conversation-id")).unwrap();
            for _ in 0..2 {
                let ctx = AppContext::open_with_secret_mode(
                    data.path().join("app.db"),
                    SecretBackendMode::File,
                )
                .unwrap();
                assert!(ctx.store.pending_undo_intents().unwrap().is_empty());
                assert_eq!(
                    ctx.store.get_tree_view(&conv).unwrap().active_path.len(),
                    if redo { 2 } else { 0 },
                    "stage {stage}"
                );
                assert_eq!(
                    std::fs::read_to_string(data.path().join("workspace/a.txt")).unwrap(),
                    if redo { "after\n" } else { "before\n" }
                );
                let session = ctx.store.pi_session(&conv).unwrap().unwrap();
                let markers = std::fs::read_to_string(&session.file)
                    .unwrap()
                    .lines()
                    .filter(|line| {
                        serde_json::from_str::<serde_json::Value>(line).unwrap()["id"]
                            == "noexp-history-crash-intent"
                    })
                    .count();
                assert_eq!(markers, 1);
            }
            let ctx = AppContext::open_with_secret_mode(
                data.path().join("app.db"),
                SecretBackendMode::File,
            )
            .unwrap();
            if redo {
                ctx.undo_turn(&conv).await.unwrap();
            } else {
                ctx.redo_turn(&conv).await.unwrap();
            }
            assert_eq!(
                ctx.store.get_tree_view(&conv).unwrap().active_path.len(),
                if redo { 0 } else { 2 }
            );
            assert_eq!(
                std::fs::read_to_string(data.path().join("workspace/a.txt")).unwrap(),
                if redo { "before\n" } else { "after\n" }
            );
        }
    });
}

#[test]
fn a_new_turn_after_undo_does_not_resurrect_hidden_descendants() {
    runtime().block_on(async {
        let data = tempfile::tempdir().unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "crash_child"])
            .env("P9_UNDO_CRASH_ROOT", data.path())
            .env("P9_UNDO_CRASH_STAGE", "5")
            .env("NOEXP_TEST_MODE", "1")
            .env("NOEXP_SECRET_BACKEND", "file")
            .output()
            .unwrap();
        assert_eq!(child.status.code(), Some(87));
        let conv = std::fs::read_to_string(data.path().join("conversation-id")).unwrap();
        let ctx =
            AppContext::open_with_secret_mode(data.path().join("app.db"), SecretBackendMode::File)
                .unwrap();
        let new = ctx
            .store
            .add_message_branch(
                &conv,
                None,
                MessageRole::User,
                None,
                "new branch".into(),
                None,
                vec![],
                None,
            )
            .unwrap();
        assert_eq!(
            ctx.store
                .get_active_path(&conv)
                .unwrap()
                .iter()
                .map(|n| n.id.as_str())
                .collect::<Vec<_>>(),
            [new.id.as_str()]
        );
        let exported = ctx
            .store
            .export_legacy_conversation_to_jsonl_v3(&conv, &data.path().join("pi/sessions"), true)
            .unwrap();
        ctx.store
            .rebuild_pi_session_from_jsonl(&conv, &exported.jsonl_path)
            .unwrap();
        assert_eq!(
            ctx.store
                .get_active_path(&conv)
                .unwrap()
                .iter()
                .map(|n| n.content.as_str())
                .collect::<Vec<_>>(),
            ["new branch"]
        );
        assert!(ctx.redo_turn(&conv).await.is_err());
    });
}

#[test]
fn arbitrary_undo_redo_sequences_keep_git_and_history_in_agreement() {
    use proptest::prelude::*;
    let mut runner = proptest::test_runner::TestRunner::new(proptest::test_runner::Config {
        cases: std::env::var("PROPTEST_CASES")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(24),
        failure_persistence: None,
        ..Default::default()
    });
    runner
        .run(
            &proptest::collection::vec(any::<bool>(), 1..10),
            |redo_ops| {
                runtime().block_on(async {
                    let data = tempfile::tempdir().unwrap();
                    let root = data.path().join("workspace");
                    std::fs::create_dir(&root).unwrap();
                    assert!(std::process::Command::new("git")
                        .args(["init", "--quiet"])
                        .current_dir(&root)
                        .status()
                        .unwrap()
                        .success());
                    let cwd = root.to_str().unwrap();
                    let db = data.path().join("app.db");
                    let ctx =
                        AppContext::open_with_secret_mode(&db, SecretBackendMode::File).unwrap();
                    let conv = ctx
                        .create_conversation(Some("property".into()), None, None)
                        .unwrap();
                    ctx.store
                        .update_conversation_permission(&conv.id, PermissionMode::Yolo)
                        .unwrap();
                    ctx.bind_workspace(&conv.id, Some(cwd)).unwrap();
                    let mut parent = None;
                    std::fs::write(root.join("state.txt"), "0").unwrap();
                    for turn in 1..=3 {
                        let cp = drivers::workspace_git::create_turn_checkpoint(
                            &conv.id,
                            cwd,
                            turn,
                            &format!("Turn {turn}"),
                        )
                        .await
                        .unwrap();
                        ctx.store.save_git_checkpoint(&cp).unwrap();
                        let user = ctx
                            .store
                            .add_message_branch(
                                &conv.id,
                                parent,
                                MessageRole::User,
                                None,
                                format!("turn {turn}"),
                                None,
                                vec![],
                                None,
                            )
                            .unwrap();
                        ctx.store
                            .bind_turn_checkpoint(&conv.id, &user.id, &cp.id)
                            .unwrap();
                        let reply = ctx
                            .store
                            .add_message_branch(
                                &conv.id,
                                Some(user.id),
                                MessageRole::Assistant,
                                None,
                                format!("reply {turn}"),
                                None,
                                vec![],
                                None,
                            )
                            .unwrap();
                        parent = Some(reply.id);
                        std::fs::write(root.join("state.txt"), turn.to_string()).unwrap();
                    }
                    ctx.store
                        .export_legacy_conversation_to_jsonl_v3(
                            &conv.id,
                            &data.path().join("pi/sessions"),
                            true,
                        )
                        .unwrap();
                    let mut position = 3usize;
                    for redo in redo_ops {
                        let expected_ok = if redo { position < 3 } else { position > 0 };
                        let result = if redo {
                            ctx.redo_turn(&conv.id).await
                        } else {
                            ctx.undo_turn(&conv.id).await
                        };
                        assert_eq!(result.is_ok(), expected_ok, "{result:?}");
                        if expected_ok {
                            position = if redo { position + 1 } else { position - 1 };
                        }
                        assert_eq!(
                            ctx.store.get_active_path(&conv.id).unwrap().len(),
                            position * 2
                        );
                        assert_eq!(
                            std::fs::read_to_string(root.join("state.txt")).unwrap(),
                            position.to_string()
                        );
                        assert!(ctx.store.pending_undo_intents().unwrap().is_empty());
                    }
                    Ok(())
                })
            },
        )
        .unwrap();
}

#[test]
fn empty_history_refuses_undo_and_redo_without_creating_checkpoints() {
    runtime().block_on(async {
        let data = tempfile::tempdir().unwrap();
        let workspace = data.path().join("workspace");
        std::fs::create_dir(&workspace).unwrap();
        assert!(std::process::Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&workspace)
            .status()
            .unwrap()
            .success());
        let ctx =
            AppContext::open_with_secret_mode(data.path().join("app.db"), SecretBackendMode::File)
                .unwrap();
        let conv = ctx
            .create_conversation(Some("empty".into()), None, None)
            .unwrap();
        ctx.store
            .update_conversation_permission(&conv.id, PermissionMode::Yolo)
            .unwrap();
        ctx.bind_workspace(&conv.id, workspace.to_str()).unwrap();
        ctx.store
            .export_legacy_conversation_to_jsonl_v3(
                &conv.id,
                &data.path().join("pi/sessions"),
                true,
            )
            .unwrap();
        assert!(ctx.undo_turn(&conv.id).await.is_err());
        assert!(ctx.redo_turn(&conv.id).await.is_err());
        assert!(ctx.store.list_git_checkpoints(&conv.id).unwrap().is_empty());
        assert!(ctx.store.pending_undo_intents().unwrap().is_empty());
    });
}

#[test]
fn redo_preserves_the_native_compaction_entry_at_the_history_tip() {
    runtime().block_on(async {
        let data = tempfile::tempdir().unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "crash_child"])
            .env("P9_UNDO_CRASH_ROOT", data.path())
            .env("P9_UNDO_CRASH_STAGE", "5")
            .env("NOEXP_TEST_MODE", "1")
            .env("NOEXP_SECRET_BACKEND", "file")
            .output()
            .unwrap();
        assert_eq!(child.status.code(), Some(87));
        let conv = std::fs::read_to_string(data.path().join("conversation-id")).unwrap();
        let ctx =
            AppContext::open_with_secret_mode(data.path().join("app.db"), SecretBackendMode::File)
                .unwrap();
        ctx.redo_turn(&conv).await.unwrap();
        let session = ctx.store.pi_session(&conv).unwrap().unwrap();
        let old_tip = ctx
            .store
            .get_projection_cursor(&session.session_id)
            .unwrap()
            .unwrap()
            .last_entry_id;
        let first = ctx.store.get_active_path(&conv).unwrap()[0].id.clone();
        let bytes = std::fs::read(&session.file).unwrap();
        store::rewrite_jsonl_tail_atomically(
            std::path::Path::new(&session.file),
            &bytes,
            &[json!({
                "type":"compaction", "id":"native-summary", "parentId":old_tip,
                "firstKeptEntryId":first, "summary":"Keep this native summary", "tokensBefore":100,
                "timestamp":"2026-12-05T00:00:00Z"
            })],
        )
        .unwrap();
        ctx.store
            .project_pi_session_incremental(
                &conv,
                &session.session_id,
                std::path::Path::new(&session.file),
            )
            .unwrap();
        ctx.undo_turn(&conv).await.unwrap();
        ctx.redo_turn(&conv).await.unwrap();
        let tip = ctx
            .store
            .get_projection_cursor(&session.session_id)
            .unwrap()
            .unwrap()
            .last_entry_id
            .unwrap();
        let entries = ctx.store.list_pi_entries(&session.session_id).unwrap();
        let restored = entries.iter().find(|entry| entry.entry_id == tip).unwrap();
        assert_eq!(restored.parent_entry_id.as_deref(), Some("native-summary"));
        assert_eq!(ctx.store.get_active_path(&conv).unwrap().len(), 2);
    });
}
