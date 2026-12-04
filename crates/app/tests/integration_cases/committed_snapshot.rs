//! 职责：`crates/app` 集成测试用例模块 `committed_snapshot`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! The Files pane reads the last commit of the bound folder through the real dispatcher,
//! a real Git repository and the same relative-path guard as the working-tree editor.
use std::fs;
use std::path::Path;
use std::process::Command as Git;

use app::Command;
use app::{AppContext, SecretBackendMode};
use kernel::{AppResult, Conversation};
use serde_json::{json, Value};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Git::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Snapshot Test",
            "-c",
            "user.email=snapshot@localhost",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("utf8")
        .trim()
        .to_owned()
}

struct Chat {
    ctx: AppContext,
    id: String,
}

impl Chat {
    async fn call(&self, name: &str, mut args: Value) -> AppResult<Value> {
        args["conversationId"] = json!(&self.id);
        self.ctx
            .dispatch_raw(
                json!({"cmd": name, "args": args}),
                self.ctx.broadcast_sink(),
                true,
            )
            .await
    }
    async fn list(&self, dir: &str) -> AppResult<Vec<(String, String, bool)>> {
        let value = self
            .call(
                "list_workspace_entries",
                json!({"relDir": dir, "committed": true}),
            )
            .await?;
        Ok(value
            .as_array()
            .expect("entries")
            .iter()
            .map(|e| {
                (
                    e["name"].as_str().unwrap().into(),
                    e["relPath"].as_str().unwrap().into(),
                    e["isDir"].as_bool().unwrap(),
                )
            })
            .collect())
    }
    async fn read(&self, path: &str) -> AppResult<Value> {
        self.call(
            "read_workspace_file",
            json!({"relPath": path, "committed": true}),
        )
        .await
    }
}

#[test]
fn committed_snapshot_lists_and_reads_head_inside_the_bound_folder_only() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let profile = tempfile::tempdir().expect("profile");
            let repo = profile.path().join("repo");
            let sub = repo.join("src");
            fs::create_dir_all(sub.join("nested")).unwrap();
            fs::write(repo.join("outside.txt"), "outside\n").unwrap();
            fs::write(sub.join("hello file.txt"), "first\nsecond\n").unwrap();
            fs::write(sub.join("nested/deep.txt"), "deep\n").unwrap();
            fs::write(sub.join("image.bin"), [0xff, 0, 1]).unwrap();
            fs::write(sub.join(".env"), "TOKEN=committed-by-mistake\n").unwrap();
            git(&repo, &["init", "-q"]);
            git(&repo, &["add", "-A"]);
            git(&repo, &["commit", "-qm", "snapshot"]);
            let head = git(&repo, &["rev-parse", "HEAD"]);
            fs::write(sub.join("hello file.txt"), "uncommitted edit\n").unwrap();
            fs::write(sub.join("untracked.txt"), "not committed\n").unwrap();

            let ctx = AppContext::open_with_secret_mode(profile.path().join("app.db"), SecretBackendMode::File)
                .expect("open real SQLite");
            let conv: Conversation = serde_json::from_value(
                ctx.dispatch(Command::CreateConversation { title: None, active_model: None, skill_id: None, workspace_root: None }, ctx.broadcast_sink())
                    .await
                    .expect("create conversation"),
            )
            .expect("conversation");
            let chat = Chat { ctx, id: conv.id };
            assert!(chat.list("").await.is_err(), "An unbound conversation has no committed snapshot");
            chat.call("bind_workspace", json!({"workspaceRoot": sub})).await.expect("bind subfolder");

            let root = chat.list("").await.expect("list committed root");
            assert_eq!(
                root,
                vec![
                    ("nested".into(), "nested".into(), true),
                    ("hello file.txt".into(), "hello file.txt".into(), false),
                    ("image.bin".into(), "image.bin".into(), false),
                ],
                "The snapshot is HEAD below the bound folder: no untracked files and no protected names"
            );
            assert_eq!(chat.list("nested").await.expect("list nested"), vec![("deep.txt".into(), "nested/deep.txt".into(), false)]);

            let file = chat.read("hello file.txt").await.expect("read committed text");
            assert_eq!(file["content"], "first\nsecond\n");
            assert_eq!(file["revision"], head.as_str());
            assert_eq!(file["isBinary"], false);
            let working = chat.call("read_workspace_file", json!({"relPath": "hello file.txt"})).await.expect("read working tree");
            assert_eq!(working["content"], "uncommitted edit\n", "Without the flag the editor still reads the working tree");

            let binary = chat.read("image.bin").await.expect("read committed binary");
            assert_eq!((binary["isBinary"].as_bool(), binary["content"].as_str()), (Some(true), Some("")));
            for bad in ["../outside.txt", ".env", ".git/config", "untracked.txt", "nested"] {
                assert!(chat.read(bad).await.is_err(), "{bad} must not be readable from the committed snapshot");
            }
            assert!(chat.list("..").await.is_err());

            git(&repo, &["commit", "-qam", "update"]);
            let changed = chat.read("hello file.txt").await.expect("read after commit");
            assert_ne!(changed["revision"], file["revision"]);
            assert_eq!(changed["content"], "uncommitted edit\n");
        });
}
