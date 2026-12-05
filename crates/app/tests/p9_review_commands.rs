//! 职责：用真实应用命令验证工作区差异的逐块暂存与还原接线。
//! 边界与依赖：真实 SQLite、Git 和 WorkspaceHost；不替换命令分发或驱动。
//! 核心不变量：working-tree 显示标签不得当作 Git ref；操作只影响选中的块。
mod support;

use app::Command;
use kernel::{HunkDecision, StructuredDiff};

#[test]
fn registered_review_command_handles_working_tree_hunks() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("repo");
            std::fs::create_dir(&root).unwrap();
            let git = |args: &[&str]| {
                let out = std::process::Command::new("git")
                    .current_dir(&root)
                    .args(args)
                    .output()
                    .unwrap();
                assert!(
                    out.status.success(),
                    "{}",
                    String::from_utf8_lossy(&out.stderr)
                );
                String::from_utf8(out.stdout).unwrap()
            };
            git(&["init", "--quiet"]);
            let before = (0..30).map(|i| format!("line {i}\n")).collect::<String>();
            std::fs::write(root.join("notes.txt"), &before).unwrap();
            git(&["add", "notes.txt"]);
            git(&[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@local",
                "commit",
                "-qm",
                "base",
            ]);
            let ctx = support::open(&dir.path().join("data"), "127.0.0.1:1".parse().unwrap());
            let conv = ctx.create_conversation(None, None, None).unwrap();
            ctx.bind_workspace(&conv.id, root.to_str()).unwrap();
            let after = before
                .replace("line 2\n", "first change\n")
                .replace("line 25\n", "second change\n");
            std::fs::write(root.join("notes.txt"), &after).unwrap();
            let diff: StructuredDiff = serde_json::from_value(
                ctx.dispatch(
                    Command::GetStructuredDiff {
                        conversation_id: conv.id.clone(),
                        scope: Some("conversation".into()),
                        checkpoint_id: None,
                    },
                    ctx.broadcast_sink(),
                )
                .await
                .unwrap(),
            )
            .unwrap();
            assert_eq!(diff.files[0].hunks.len(), 2);
            for (index, decision) in [(0, HunkDecision::Accept), (1, HunkDecision::Reject)] {
                ctx.dispatch(
                    Command::ReviewHunk {
                        conversation_id: conv.id.clone(),
                        scope: "conversation".into(),
                        checkpoint_id: None,
                        file_path: "notes.txt".into(),
                        hunk: diff.files[0].hunks[index].clone(),
                        decision,
                    },
                    ctx.broadcast_sink(),
                )
                .await
                .unwrap();
            }
            let accepted = before.replace("line 2\n", "first change\n");
            assert_eq!(git(&["show", ":notes.txt"]), accepted);
            assert_eq!(
                std::fs::read_to_string(root.join("notes.txt")).unwrap(),
                accepted
            );
            ctx.pi.shutdown().await;
        });
}
