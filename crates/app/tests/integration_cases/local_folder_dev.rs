//! 职责：`crates/app` 集成测试用例模块 `local_folder_dev`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

use std::fs;
use std::path::{Path, PathBuf};

use app::Command;
use app::{AppContext, SecretBackendMode};
use kernel::{AppResult, Conversation};
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};

struct Folder {
    profile: TempDir,
    root: PathBuf,
    ctx: AppContext,
    id: String,
}

impl Folder {
    async fn new() -> Self {
        let profile = tempdir().expect("temporary profile");
        let root = profile.path().join("project");
        fs::create_dir(&root).expect("real unversioned project");
        let ctx = AppContext::open_with_secret_mode(
            profile.path().join("workspace.db"),
            SecretBackendMode::File,
        )
        .expect("open real SQLite");
        let value = ctx
            .dispatch(
                Command::CreateConversation {
                    title: None,
                    active_model: None,
                    skill_id: None,
                    workspace_root: None,
                },
                ctx.broadcast_sink(),
            )
            .await
            .expect("create conversation");
        let conv: Conversation = serde_json::from_value(value).expect("conversation");
        let fixture = Self {
            profile,
            root,
            ctx,
            id: conv.id,
        };
        fixture
            .bind(&fixture.root)
            .await
            .expect("bind non-Git folder");
        fixture
            .call("set_conversation_permission", json!({"mode":"collaborate"}))
            .await
            .expect("set editable mode");
        fixture
    }
    async fn call(&self, name: &str, mut args: Value) -> AppResult<Value> {
        args["conversationId"] = json!(&self.id);
        self.call_global(name, args).await
    }
    /// Sends a command that takes no top-level `conversationId` (unknown fields are rejected).
    async fn call_global(&self, name: &str, args: Value) -> AppResult<Value> {
        self.ctx
            .dispatch_raw(
                json!({"cmd": name, "args": args}),
                self.ctx.broadcast_sink(),
                true,
            )
            .await
    }
    async fn bind(&self, path: &Path) -> AppResult<Value> {
        self.call("bind_workspace", json!({"workspaceRoot":path}))
            .await
    }
    async fn read(&self, path: &str) -> AppResult<Value> {
        self.call("read_workspace_file", json!({"relPath":path}))
            .await
    }
    async fn mutate(
        &self,
        op: &str,
        path: &str,
        dest: Option<&str>,
        recursive: bool,
    ) -> AppResult<Value> {
        self.call(
            "mutate_workspace_entry",
            json!({"op":op,"relPath":path,"targetRelPath":dest,"confirmRecursive":recursive}),
        )
        .await
    }
    async fn save(&self, path: &str, text: &str, revision: Option<&str>) -> AppResult<Value> {
        self.call(
            "write_workspace_file",
            json!({"relPath":path,"content":text,"expectedRevision":revision}),
        )
        .await
    }
}

fn run(f: impl std::future::Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(f)
}

#[test]
fn edits_an_unversioned_folder_and_initializes_git_without_committing() {
    run(async {
        let fixture = Folder::new().await;
        assert_eq!(
            fixture
                .call("get_workspace_status", json!({}))
                .await
                .expect("inspect unversioned")["isGitRepo"],
            false
        );
        fixture
            .mutate("create_dir", "src", None, false)
            .await
            .expect("mkdir");
        fixture
            .mutate("create_file", "src/a.txt", None, false)
            .await
            .expect("create");
        let first = fixture.read("src/a.txt").await.expect("read");
        let next = fixture
            .save("src/a.txt", "real content\n", first["revision"].as_str())
            .await
            .expect("save");
        assert_eq!(next["revision"], kernel::sha256_hex(b"real content\n"));
        assert_eq!(
            fs::read(fixture.root.join("src/a.txt")).unwrap(),
            b"real content\n"
        );
        fixture
            .mutate("rename", "src/a.txt", Some("src/b.txt"), false)
            .await
            .expect("rename");
        let list = fixture
            .call("list_workspace_entries", json!({"relDir":"src"}))
            .await
            .expect("list");
        assert_eq!(list[0]["relPath"], "src/b.txt");
        assert_eq!(
            fixture
                .mutate("delete", "src", None, false)
                .await
                .expect_err("confirmation required")
                .code(),
            "WKS-030"
        );
        assert!(fixture.root.join("src/b.txt").is_file());
        fixture
            .mutate("delete", "src", None, true)
            .await
            .expect("delete nonempty");
        assert!(!fixture.root.join("src").exists());
        fs::write(fixture.root.join("marker.txt"), "terminal-folder-marker").unwrap();
        #[cfg(unix)]
        let command = "cat marker.txt";
        #[cfg(windows)]
        let command = "dir marker.txt";
        fixture
            .call("set_conversation_permission", json!({"mode":"plan"}))
            .await
            .expect("read-only terminal");
        let terminal = fixture
            .call_global(
                "execute_terminal_command",
                json!({"req":{"conversationId":fixture.id,"command":command,"timeoutSecs":10}}),
            )
            .await
            .expect("real terminal");
        assert_eq!(terminal["exitCode"], 0);
        let output = terminal["stdout"].as_str().expect("terminal output");
        #[cfg(unix)]
        assert!(output.contains("terminal-folder-marker"));
        #[cfg(windows)]
        assert!(output.contains("marker.txt"));
        fixture
            .call("set_conversation_permission", json!({"mode":"collaborate"}))
            .await
            .expect("edit mode");
        let status = fixture
            .call("init_workspace_git", json!({}))
            .await
            .expect("real git init");
        assert_eq!(status["isGitRepo"], true);
        assert!(fixture.root.join(".git/HEAD").is_file());
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(&fixture.root)
                .output()
                .expect("inspect actual Git")
        };
        assert!(!git(&["rev-parse", "--verify", "HEAD"]).status.success());
        assert!(String::from_utf8(git(&["status", "--porcelain"]).stdout)
            .unwrap()
            .contains("?? marker.txt"));
    })
}

#[test]
fn concurrent_and_external_saves_preserve_original_revisions() {
    run(async {
        let fixture = Folder::new().await;
        let new = fixture
            .save("edited.txt", "initial", None)
            .await
            .expect("create new");
        let rev = new["revision"].as_str().expect("actual original revision");
        let (one, two) = tokio::join!(
            fixture.save("edited.txt", "first", Some(rev)),
            fixture.save("edited.txt", "second", Some(rev))
        );
        let winner = match (one, two) {
            (Ok(v), Err(e)) | (Err(e), Ok(v)) => {
                assert_eq!(e.code(), "WKS-032");
                v
            }
            _ => panic!("exactly one save must win"),
        };
        let winner_text = winner["content"].as_str().expect("winner content");
        assert_eq!(
            fs::read_to_string(fixture.root.join("edited.txt")).unwrap(),
            winner_text
        );
        fs::write(fixture.root.join("edited.txt"), "external").unwrap();
        assert_eq!(
            fixture
                .save("edited.txt", "stale", winner["revision"].as_str())
                .await
                .expect_err("external edit")
                .code(),
            "WKS-032"
        );
        assert_eq!(
            fixture
                .save("edited.txt", "blind", None)
                .await
                .expect_err("create only")
                .code(),
            "WKS-032"
        );
        assert_eq!(
            fs::read_to_string(fixture.root.join("edited.txt")).unwrap(),
            "external"
        );
        fs::write(fixture.root.join("destination.txt"), "untouched").unwrap();
        assert!(fixture
            .mutate("rename", "edited.txt", Some("destination.txt"), false)
            .await
            .is_err());
        assert_eq!(
            fs::read_to_string(fixture.root.join("destination.txt")).unwrap(),
            "untouched"
        );
    })
}

#[test]
fn plan_binary_and_size_limits_are_enforced_by_the_real_dispatcher() {
    run(async {
        let fixture = Folder::new().await;
        let max = 5 * 1024 * 1024;
        let mut bytes = vec![b'x'; 9000];
        bytes.push(0);
        fs::write(fixture.root.join("binary"), &bytes).unwrap();
        fs::write(fixture.root.join("too-large"), vec![b'x'; max + 1]).unwrap();
        let max_text = "z".repeat(max);
        fixture
            .save("exactly-limit", &max_text, None)
            .await
            .expect("exact 5 MiB");
        assert_eq!(
            fixture
                .read("exactly-limit")
                .await
                .expect("read exact file")["sizeBytes"],
            max
        );
        for (path, flag) in [("binary", "isBinary"), ("too-large", "truncated")] {
            let read = fixture.read(path).await.expect("metadata only");
            assert_eq!(read[flag], true);
            assert_eq!(read["content"], "");
            assert!(read["revision"].is_null());
            assert!(fixture
                .save(path, "replacement", Some("stale"))
                .await
                .is_err());
        }
        assert_eq!(fs::read(fixture.root.join("binary")).unwrap(), bytes);
        assert_eq!(
            fs::metadata(fixture.root.join("too-large")).unwrap().len(),
            (max + 1) as u64
        );
        assert!(fixture
            .save("oversize", &"x".repeat(max + 1), None)
            .await
            .is_err());
        fixture
            .call("set_conversation_permission", json!({"mode":"plan"}))
            .await
            .expect("plan");
        for (op, path, dest) in [
            ("create_file", "new", None),
            ("create_dir", "new-dir", None),
            ("rename", "binary", Some("moved")),
            ("delete", "binary", None),
        ] {
            assert_eq!(
                fixture
                    .mutate(op, path, dest, true)
                    .await
                    .expect_err("Plan rejects mutation")
                    .code(),
                "PRM-010"
            );
        }
        assert_eq!(
            fixture
                .save("new", "text", None)
                .await
                .expect_err("Plan rejects write")
                .code(),
            "PRM-010"
        );
        assert_eq!(
            fixture
                .call("init_workspace_git", json!({}))
                .await
                .expect_err("Plan rejects Git init")
                .code(),
            "PRM-010"
        );
        assert!(!fixture.root.join(".git").exists());
        assert_eq!(
            fixture.read("binary").await.expect("Plan allows read")["isBinary"],
            true
        );
    })
}

#[test]
fn protected_descendants_and_links_never_leave_the_bound_folder() {
    run(async {
        let fixture = Folder::new().await;
        let secrets = fixture.root.join("group/.ssh");
        fs::create_dir_all(&secrets).unwrap();
        fs::write(secrets.join("id_rsa"), "temporary fixture").unwrap();
        assert_eq!(
            fixture
                .bind(&secrets)
                .await
                .expect_err("protected bind")
                .code(),
            "GRD-031"
        );
        assert_eq!(
            fixture
                .call_global("browse_local_directories", json!({"path":secrets}))
                .await
                .expect_err("protected browse")
                .code(),
            "GRD-031"
        );
        assert!(fixture.read("../workspace.db").await.is_err());
        for op in ["rename", "delete"] {
            assert_eq!(
                fixture
                    .mutate(op, "group", Some("new-group"), true)
                    .await
                    .expect_err("protected descendant")
                    .code(),
                "GRD-031"
            );
        }
        assert!(secrets.join("id_rsa").is_file());
        let direct = fixture
            .call("list_workspace_entries", json!({"relDir":"group"}))
            .await
            .expect("masked listing");
        assert_eq!(direct.as_array().unwrap().len(), 0);
        #[cfg(unix)]
        {
            let outside = fixture.profile.path().join("outside");
            fs::create_dir(&outside).unwrap();
            fs::write(outside.join("keep"), "original").unwrap();
            std::os::unix::fs::symlink(&outside, fixture.root.join("alias")).unwrap();
            std::os::unix::fs::symlink(&secrets, fixture.profile.path().join("safe-name")).unwrap();
            assert!(fixture
                .bind(&fixture.profile.path().join("safe-name"))
                .await
                .is_err());
            assert!(fixture.read("alias/keep").await.is_err());
            assert!(fixture
                .save("alias/new", "should fail", None)
                .await
                .is_err());
            assert!(fixture.mutate("delete", "alias", None, true).await.is_err());
            assert_eq!(
                fs::read_to_string(outside.join("keep")).unwrap(),
                "original"
            );
            assert!(!outside.join("new").exists());
        }
    })
}

#[test]
fn recent_folders_survive_rebind_and_sqlite_reopen() {
    run(async {
        let fixture = Folder::new().await;
        let other = fixture.profile.path().join("another-project");
        fs::create_dir(&other).unwrap();
        fixture.bind(&other).await.expect("rebind");
        let path = fixture.profile.path().to_owned();
        let original = fs::canonicalize(&fixture.root).unwrap();
        let other = fs::canonicalize(other).unwrap();
        drop(fixture.ctx);
        let reopened =
            AppContext::open_with_secret_mode(path.join("workspace.db"), SecretBackendMode::File)
                .expect("reopen persisted SQLite");
        let result = reopened
            .dispatch_raw(
                json!({"cmd":"browse_local_directories","args":{"path":path}}),
                reopened.broadcast_sink(),
                true,
            )
            .await
            .expect("read recent folders");
        assert_eq!(result["recentFolders"], json!([other, original]));
        let dirs = result["directories"].as_array().expect("actual children");
        assert!(dirs
            .iter()
            .any(|entry| entry["name"] == "project" && entry["isGitRepo"] == false));
    })
}

#[cfg(unix)]
#[test]
fn a_directory_replaced_with_a_link_after_binding_requires_a_new_binding() {
    run(async {
        let fixture = Folder::new().await;
        let outside = fixture.profile.path().join("elsewhere");
        fs::create_dir(&outside).expect("unbound folder");
        fs::write(outside.join("document"), "untouched").expect("create unbound file");
        fs::rename(&fixture.root, fixture.profile.path().join("previous"))
            .expect("rename bound folder");
        std::os::unix::fs::symlink(&outside, &fixture.root).expect("replace bound path");
        assert!(fixture.read("document").await.is_err());
        assert!(fixture.save("unwanted", "new", None).await.is_err());
        assert!(fixture.call("init_workspace_git", json!({})).await.is_err());
        assert!(!outside.join("unwanted").exists());
        assert!(!outside.join(".git").exists());
        assert_eq!(
            fs::read_to_string(outside.join("document")).unwrap(),
            "untouched"
        );
    })
}
