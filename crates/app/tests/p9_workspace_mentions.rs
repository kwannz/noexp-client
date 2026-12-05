//! 职责：验证工作区提及通过真实命令读取受保护的文件树与上下文。
//! 边界与依赖：使用临时 SQLite 与真实目录，不替换被测应用。
//! 核心不变量：敏感路径不可读，匹配规则随文件进入上下文，缺失和空状态明确。
mod support;

use app::Command;
use kernel::{EventSink, RunEvent};
use serde_json::{json, Value};
use std::sync::Arc;

#[test]
fn workspace_mentions_load_files_folders_and_matching_rules() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("repo");
            std::fs::create_dir_all(root.join("src/nested")).unwrap();
            std::fs::create_dir_all(root.join(".noexp/rules")).unwrap();
            for (name, text) in [
                ("AGENTS.md", "ROOT_GUIDANCE"),
                ("src/AGENTS.md", "SRC_GUIDANCE"),
                ("src/nested/test.rs", "fn important() {}"),
                ("other.txt", "plain"),
                (".env", "secret"),
                (
                    ".noexp/rules/rust.md",
                    "---\nglobs: [\"src/**/*.rs\"]\n---\nRUST_GUIDANCE",
                ),
            ] {
                std::fs::write(root.join(name), text).unwrap();
            }
            let ctx = support::open(&dir.path().join("data"), "127.0.0.1:1".parse().unwrap());
            let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
            let conv = ctx
                .create_conversation(Some("Mentions".into()), None, None)
                .unwrap();
            let command = |cmd: &str, args: Value| {
                serde_json::from_value::<Command>(json!({"cmd":cmd,"args":args})).unwrap()
            };
            ctx.dispatch(
                command(
                    "bind_workspace",
                    json!({"conversationId":conv.id,"workspaceRoot":root}),
                ),
                sink.clone(),
            )
            .await
            .unwrap();
            let list = ctx
                .dispatch(
                    command("list_workspace_mentions", json!({"conversationId":conv.id})),
                    sink.clone(),
                )
                .await
                .unwrap();
            assert!(list["targets"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == &json!({"kind":"file","path":"src/nested/test.rs"})));
            assert!(!list.to_string().contains(".env"));
            assert_eq!(list["truncated"], false);
            let read = |target: Value| {
                command(
                    "read_workspace_mention",
                    json!({"conversationId":conv.id,"target":target}),
                )
            };
            let text = ctx
                .dispatch(
                    read(json!({"kind":"file","path":"src/nested/test.rs"})),
                    sink.clone(),
                )
                .await
                .unwrap();
            for expected in [
                "fn important",
                "ROOT_GUIDANCE",
                "SRC_GUIDANCE",
                "RUST_GUIDANCE",
            ] {
                assert!(
                    text["content"].as_str().unwrap().contains(expected),
                    "{expected}: {text}"
                );
            }
            let plain = ctx
                .dispatch(
                    read(json!({"kind":"file","path":"other.txt"})),
                    sink.clone(),
                )
                .await
                .unwrap();
            assert!(!plain["content"].as_str().unwrap().contains("RUST_GUIDANCE"));
            let folder = ctx
                .dispatch(read(json!({"kind":"folder","path":"src"})), sink.clone())
                .await
                .unwrap();
            assert!(folder["content"]
                .as_str()
                .unwrap()
                .contains("src/nested/test.rs"));
            for path in [".env", "../outside", "missing.rs"] {
                assert!(ctx
                    .dispatch(read(json!({"kind":"file","path":path})), sink.clone())
                    .await
                    .is_err());
            }
            std::fs::write(
                root.join(".noexp/rules/rust.md"),
                "---\nglobs: [invalid\n---\nRULE",
            )
            .unwrap();
            let malformed = ctx
                .dispatch(
                    read(json!({"kind":"file","path":"src/nested/test.rs"})),
                    sink.clone(),
                )
                .await
                .unwrap_err();
            assert!(malformed.to_string().contains("Invalid rule glob list"));
            std::fs::write(root.join(".noexp/rules/rust.md"), "Valid rule").unwrap();
            std::fs::remove_file(root.join("src/AGENTS.md")).unwrap();
            std::fs::create_dir(root.join("src/AGENTS.md")).unwrap();
            assert!(
                ctx.dispatch(
                    read(json!({"kind":"file","path":"src/nested/test.rs"})),
                    sink.clone()
                )
                .await
                .is_err(),
                "an unreadable real instruction must remain an error"
            );
            ctx.pi.shutdown().await;
        });
}

#[test]
fn mention_scan_budget_counts_filtered_directory_entries() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("repo");
            std::fs::create_dir(&root).unwrap();
            for index in 0..10_001 {
                std::fs::write(root.join(format!(".env.{index}")), "secret").unwrap();
            }
            let ctx = support::open(&dir.path().join("data"), "127.0.0.1:1".parse().unwrap());
            let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
            let conv = ctx
                .create_conversation(Some("Budget".into()), None, None)
                .unwrap();
            ctx.dispatch(
                serde_json::from_value(json!({"cmd":"bind_workspace","args":{"conversationId":conv.id,"workspaceRoot":root}})).unwrap(),
                sink.clone(),
            ).await.unwrap();
            let listed = ctx
                .dispatch(
                    serde_json::from_value(
                        json!({"cmd":"list_workspace_mentions","args":{"conversationId":conv.id}}),
                    )
                    .unwrap(),
                    sink,
                )
                .await
                .unwrap();
            assert_eq!(listed["targets"], json!([]));
            assert_eq!(
                listed["truncated"], true,
                "filtered entries must still exhaust the scan budget"
            );
            ctx.pi.shutdown().await;
        });
}
