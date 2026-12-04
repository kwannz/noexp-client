//! 职责：`crates/app` 集成测试用例模块 `card55_r3_r4_r10`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! Card 5.5 integration tests: R3 Per-Turn Temp-Index Checkpoints & U13 Ref Hierarchy,
//! R4 Structured Diff, and R10 One-Click Commit + R16 `pre_commit` Hooks.

use std::fs;
use std::path::Path;
use std::process::Command as StdCommand;
use std::sync::Arc;

use tempfile::tempdir;

use app::AppContext;
use app::Command;
use kernel::{sha256_hex, Conversation, EventSink, GitCheckpoint, StructuredDiff};

fn run_git_sync(dir: &Path, args: &[&str]) -> String {
    let out = StdCommand::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_AUTHOR_NAME", "noexp-test")
        .env("GIT_AUTHOR_EMAIL", "test@noexp.local")
        .env("GIT_COMMITTER_NAME", "noexp-test")
        .env("GIT_COMMITTER_EMAIL", "test@noexp.local")
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {:?} failed: stdout={} stderr={}",
        args,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn init_real_git_repo(dir: &Path) {
    run_git_sync(dir, &["init"]);
    run_git_sync(dir, &["config", "user.name", "noexp-test"]);
    run_git_sync(dir, &["config", "user.email", "test@noexp.local"]);
    fs::write(dir.join(".gitignore"), "ignored.log\n").expect("write .gitignore");
    fs::write(dir.join("app.txt"), "initial line\n").expect("write app.txt");
    run_git_sync(dir, &["add", "-A"]);
    run_git_sync(dir, &["commit", "-m", "initial commit"]);
}

fn index_sha256(dir: &Path) -> String {
    let idx = dir.join(".git").join("index");
    let bytes = fs::read(&idx).expect("read .git/index");
    sha256_hex(&bytes)
}

#[test]
fn card55_r3_checkpoint_and_rollback_preserve_head_and_user_index() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let dir = tempdir().expect("repo dir");
        init_real_git_repo(dir.path());
        let repo_str = dir.path().to_string_lossy().to_string();

        // Create a real staged change in user's `.git/index`, an untracked file, and an ignored file.
        fs::write(dir.path().join("staged.txt"), "staged v1\n").expect("write staged.txt");
        run_git_sync(dir.path(), &["add", "staged.txt"]);
        fs::write(dir.path().join("untracked_keep.txt"), "keep me\n").expect("write untracked");
        fs::write(dir.path().join("ignored.log"), "secret ignored\n").expect("write ignored");

        let head_before = run_git_sync(dir.path(), &["rev-parse", "HEAD"]);
        let idx_before = index_sha256(dir.path());

        let ctx = AppContext::open_in_memory().expect("open_in_memory");
        let sink: Arc<dyn EventSink> = ctx.broadcast_sink();

        let conv: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::CreateConversation {
                    title: Some("R3 test".to_string()),
                    active_model: None,
                    skill_id: None,
                    workspace_root: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("create conv"),
        )
        .expect("conv");

        ctx.dispatch(
            Command::BindWorkspace {
                conversation_id: conv.id.clone(),
                workspace_root: Some(repo_str.clone()),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("bind workspace");

        // Create checkpoint
        let cp: GitCheckpoint = serde_json::from_value(
            ctx.dispatch(
                Command::CreateCheckpoint {
                    conversation_id: conv.id.clone(),
                    label: "Turn 1".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("create checkpoint"),
        )
        .expect("parse cp");

        // Assert U13 ref hierarchy: refs/noexp/checkpoints/<conv>/<turn>/<id>
        let refs_out = run_git_sync(
            dir.path(),
            &[
                "for-each-ref",
                "--format=%(refname)",
                "refs/noexp/checkpoints/",
            ],
        );
        assert!(
            refs_out.contains(&format!("refs/noexp/checkpoints/{}/", conv.id)),
            "expected U13 ref under refs/noexp/checkpoints/<conv>/, got: {refs_out}"
        );

        // HEAD and user .git/index must be untouched after checkpoint
        assert_eq!(
            run_git_sync(dir.path(), &["rev-parse", "HEAD"]),
            head_before
        );
        assert_eq!(index_sha256(dir.path()), idx_before);

        // Mutate working tree + add a post-checkpoint file
        fs::write(dir.path().join("app.txt"), "mutated line\n").expect("mutate app.txt");
        fs::write(dir.path().join("untracked_keep.txt"), "mutated untracked\n")
            .expect("mutate untracked");
        fs::write(
            dir.path().join("added_later.txt"),
            "remove me on rollback\n",
        )
        .expect("write added_later");

        // Rollback to checkpoint
        let _rb: String = serde_json::from_value(
            ctx.dispatch(
                Command::RollbackCheckpoint {
                    conversation_id: conv.id.clone(),
                    checkpoint_id: cp.id.clone(),
                    truncate_conversation: Some(false),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("rollback"),
        )
        .expect("parse rollback");

        // Working tree restored byte-for-byte, added file removed, ignored file untouched
        assert_eq!(
            fs::read_to_string(dir.path().join("app.txt")).expect("read app"),
            "initial line\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("untracked_keep.txt")).expect("read untracked"),
            "keep me\n"
        );
        assert!(
            !dir.path().join("added_later.txt").exists(),
            "post-checkpoint file must be removed"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("ignored.log")).expect("read ignored"),
            "secret ignored\n"
        );

        // HEAD and user .git/index MUST STILL BE IDENTICAL (staged.txt preserved!)
        assert_eq!(
            run_git_sync(dir.path(), &["rev-parse", "HEAD"]),
            head_before
        );
        assert_eq!(
            index_sha256(dir.path()),
            idx_before,
            "rollback must NOT mutate user .git/index"
        );

        // Safety checkpoint must have been created before rollback
        let cps = ctx
            .store
            .list_git_checkpoints(&conv.id)
            .expect("list checkpoints");
        assert!(
            cps.iter().any(|c| c.label.contains("pre-rollback")),
            "expected pre-rollback safety checkpoint in {:?}",
            cps
        );

        // Deleting conversation removes all refs/noexp/checkpoints/<conv>/*
        ctx.dispatch(
            Command::DeleteConversation {
                conversation_id: conv.id.clone(),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("delete conv");
        let refs_after_del = run_git_sync(
            dir.path(),
            &[
                "for-each-ref",
                "--format=%(refname)",
                "refs/noexp/checkpoints/",
            ],
        );
        assert!(
            refs_after_del.is_empty(),
            "checkpoint refs must be deleted with conversation: {refs_after_del}"
        );
    });
}

#[test]
fn card55_r3_single_file_revert_and_conversation_truncation() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let dir = tempdir().expect("repo dir");
        init_real_git_repo(dir.path());
        let repo_str = dir.path().to_string_lossy().to_string();

        let ctx = AppContext::open_in_memory().expect("open_in_memory");
        let sink: Arc<dyn EventSink> = ctx.broadcast_sink();

        let conv: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::CreateConversation {
                    title: Some("R3 Revert & Truncate".to_string()),
                    active_model: None,
                    skill_id: None,
                    workspace_root: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("create conv"),
        )
        .expect("conv");

        ctx.dispatch(
            Command::BindWorkspace {
                conversation_id: conv.id.clone(),
                workspace_root: Some(repo_str.clone()),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("bind");

        // 1. A checkpoint of the committed state under refs/noexp/checkpoints/<conv>/<turn>/<id>.
        let base_cp: GitCheckpoint = serde_json::from_value(
            ctx.dispatch(
                Command::CreateCheckpoint {
                    conversation_id: conv.id.clone(),
                    label: "Turn 1".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("create checkpoint"),
        )
        .expect("parse cp");
        let base_id = base_cp.id.clone();

        // 2. Single-file revert restores only the target file without touching other changes or index.
        fs::write(dir.path().join("app.txt"), "changed app\n").expect("mutate app");
        fs::write(dir.path().join("other.txt"), "keep other\n").expect("write other");
        let idx_before = index_sha256(dir.path());
        let _rev: String = serde_json::from_value(
            ctx.dispatch(
                Command::RevertCheckpointFile {
                    conversation_id: conv.id.clone(),
                    checkpoint_id: base_id.clone(),
                    file_path: "app.txt".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("revert single file"),
        )
        .expect("parse revert");
        assert_eq!(
            fs::read_to_string(dir.path().join("app.txt")).expect("read app"),
            "initial line\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("other.txt")).expect("read other"),
            "keep other\n"
        );
        assert_eq!(index_sha256(dir.path()), idx_before);

        // 3. Rollback with truncate_conversation=true removes Turn 2+ messages while keeping Turn 1.
        let u1 = ctx
            .store
            .add_message_branch(
                &conv.id,
                None,
                kernel::MessageRole::User,
                None,
                "turn 1".to_string(),
                None,
                Vec::new(),
                None,
            )
            .expect("u1");
        let a1 = ctx
            .store
            .add_message_branch(
                &conv.id,
                Some(u1.id.clone()),
                kernel::MessageRole::Assistant,
                None,
                "resp 1".to_string(),
                None,
                Vec::new(),
                None,
            )
            .expect("a1");
        let u2 = ctx
            .store
            .add_message_branch(
                &conv.id,
                Some(a1.id.clone()),
                kernel::MessageRole::User,
                None,
                "turn 2".to_string(),
                None,
                Vec::new(),
                None,
            )
            .expect("u2");
        let _a2 = ctx
            .store
            .add_message_branch(
                &conv.id,
                Some(u2.id.clone()),
                kernel::MessageRole::Assistant,
                None,
                "resp 2".to_string(),
                None,
                Vec::new(),
                None,
            )
            .expect("a2");

        let cp2: GitCheckpoint = serde_json::from_value(
            ctx.dispatch(
                Command::CreateCheckpoint {
                    conversation_id: conv.id.clone(),
                    label: "Turn 2".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("cp2"),
        )
        .expect("parse cp2");

        fs::write(dir.path().join("app.txt"), "turn 2 edit\n").expect("edit in turn 2");
        let _rb_trunc: String = serde_json::from_value(
            ctx.dispatch(
                Command::RollbackCheckpoint {
                    conversation_id: conv.id.clone(),
                    checkpoint_id: cp2.id.clone(),
                    truncate_conversation: Some(true),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("rollback with truncation"),
        )
        .expect("parse rb_trunc");

        let path_after = ctx.store.get_active_path(&conv.id).expect("active path");
        assert_eq!(
            path_after.len(),
            2,
            "Turn 2 messages must be truncated, leaving Turn 1"
        );
        assert_eq!(path_after[0].content, "turn 1");
        assert_eq!(path_after[1].content, "resp 1");
        assert_eq!(
            fs::read_to_string(dir.path().join("app.txt")).expect("read app"),
            "initial line\n"
        );
    });
}

#[test]
fn card55_r3_safety_checkpoint_failure_aborts_rollback() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let dir = tempdir().expect("repo dir");
        init_real_git_repo(dir.path());
        let repo_str = dir.path().to_string_lossy().to_string();

        let ctx = AppContext::open_in_memory().expect("open");
        let sink: Arc<dyn EventSink> = ctx.broadcast_sink();

        let conv: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::CreateConversation {
                    title: Some("Safety abort".to_string()),
                    active_model: None,
                    skill_id: None,
                    workspace_root: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("create conv"),
        )
        .expect("conv");
        ctx.dispatch(
            Command::BindWorkspace {
                conversation_id: conv.id.clone(),
                workspace_root: Some(repo_str.clone()),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("bind");

        let cp: GitCheckpoint = serde_json::from_value(
            ctx.dispatch(
                Command::CreateCheckpoint {
                    conversation_id: conv.id.clone(),
                    label: "Turn 1".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("cp"),
        )
        .expect("parse cp");

        fs::write(dir.path().join("app.txt"), "unsaved work\n").expect("write unsaved");
        // Corrupt HEAD (git no longer recognizes the repository) so the safety checkpoint fails genuinely.
        let head_file = dir.path().join(".git").join("HEAD");
        let orig_head = fs::read_to_string(&head_file).expect("read HEAD");
        fs::write(&head_file, "not a ref\n").expect("corrupt HEAD");

        let err = ctx
            .dispatch(
                Command::RollbackCheckpoint {
                    conversation_id: conv.id.clone(),
                    checkpoint_id: cp.id.clone(),
                    truncate_conversation: Some(false),
                },
                Arc::clone(&sink),
            )
            .await
            .expect_err("rollback MUST abort when safety checkpoint fails");
        assert_eq!(
            err.code(),
            "GIT-014",
            "expected GIT-014 abort error, got: {err}"
        );
        // Working tree must remain untouched when rollback aborted!
        assert_eq!(
            fs::read_to_string(dir.path().join("app.txt")).expect("read app"),
            "unsaved work\n"
        );

        fs::write(&head_file, orig_head).expect("restore HEAD");
    });
}

#[test]
fn card55_r4_structured_diff_scopes_untracked_staged_empty_and_non_git() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let dir = tempdir().expect("repo dir");
        init_real_git_repo(dir.path());
        let repo_str = dir.path().to_string_lossy().to_string();

        let ctx = AppContext::open_in_memory().expect("open");
        let sink: Arc<dyn EventSink> = ctx.broadcast_sink();

        let conv: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::CreateConversation {
                    title: Some("R4 Diff".to_string()),
                    active_model: None,
                    skill_id: None,
                    workspace_root: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("create conv"),
        )
        .expect("conv");
        ctx.dispatch(
            Command::BindWorkspace {
                conversation_id: conv.id.clone(),
                workspace_root: Some(repo_str.clone()),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("bind");

        // Turn 1 checkpoint -> edit app.txt + stage a file
        let cp1: GitCheckpoint = serde_json::from_value(
            ctx.dispatch(
                Command::CreateCheckpoint {
                    conversation_id: conv.id.clone(),
                    label: "Turn 1".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("cp1"),
        )
        .expect("parse cp1");
        fs::write(dir.path().join("app.txt"), "initial line\nturn 1 added\n").expect("edit app");
        fs::write(dir.path().join("staged_file.txt"), "staged content\n").expect("write staged");
        run_git_sync(dir.path(), &["add", "staged_file.txt"]);

        // Turn 2 checkpoint -> add untracked file
        let _cp2: GitCheckpoint = serde_json::from_value(
            ctx.dispatch(
                Command::CreateCheckpoint {
                    conversation_id: conv.id.clone(),
                    label: "Turn 2".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("cp2"),
        )
        .expect("parse cp2");
        fs::write(
            dir.path().join("untracked_t2.txt"),
            "hello turn 2\nline 2\n",
        )
        .expect("write untracked");
        let idx_before = index_sha256(dir.path());

        // Scope "this_turn" (latest cp2..working tree) -> ONLY untracked_t2.txt
        let this_turn: StructuredDiff = serde_json::from_value(
            ctx.dispatch(
                Command::GetStructuredDiff {
                    conversation_id: conv.id.clone(),
                    scope: Some("this_turn".to_string()),
                    checkpoint_id: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("this_turn structured diff"),
        )
        .expect("parse this_turn");
        assert!(this_turn.is_git_repo);
        assert_eq!(this_turn.scope, "this_turn");
        assert_eq!(this_turn.files.len(), 1);
        assert_eq!(this_turn.files[0].path, "untracked_t2.txt");
        assert_eq!(this_turn.files[0].status, "added");
        assert_eq!(this_turn.files[0].additions, 2);
        assert!(!this_turn.files[0].hunks.is_empty());

        // Scope "this_turn" anchored to cp1 -> cp1..cp2 (app.txt + staged_file.txt, NOT untracked_t2.txt)
        let turn1_diff: StructuredDiff = serde_json::from_value(
            ctx.dispatch(
                Command::GetStructuredDiff {
                    conversation_id: conv.id.clone(),
                    scope: Some("this_turn".to_string()),
                    checkpoint_id: Some(cp1.id.clone()),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("cp1 structured diff"),
        )
        .expect("parse cp1 diff");
        let t1_paths: Vec<&str> = turn1_diff.files.iter().map(|f| f.path.as_str()).collect();
        assert!(
            t1_paths.contains(&"app.txt"),
            "expected app.txt in turn 1 diff: {t1_paths:?}"
        );
        assert!(
            t1_paths.contains(&"staged_file.txt"),
            "expected staged_file.txt in turn 1 diff: {t1_paths:?}"
        );
        assert!(!t1_paths.contains(&"untracked_t2.txt"));

        // Scope "conversation" (cp1..working tree) -> all 3 files, base_ref == cp1.snapshot_ref
        // Even if a leading `pre-rollback:` checkpoint existed earlier, conversation scope skips it!
        ctx.store
            .save_git_checkpoint(&GitCheckpoint {
                id: "cp-safety-earliest".to_string(),
                conversation_id: conv.id.clone(),
                label: "pre-rollback:leading".to_string(),
                snapshot_ref: _cp2.snapshot_ref.clone(),
                files_changed: 0,
                created_at: "2000-01-01T00:00:00Z".to_string(),
            })
            .expect("seed leading pre-rollback cp");
        let conv_diff: StructuredDiff = serde_json::from_value(
            ctx.dispatch(
                Command::GetStructuredDiff {
                    conversation_id: conv.id.clone(),
                    scope: Some("conversation".to_string()),
                    checkpoint_id: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("conversation diff"),
        )
        .expect("parse conversation diff");
        let conv_paths: Vec<&str> = conv_diff.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            conv_paths.len(),
            3,
            "expected 3 files in conversation diff: {conv_paths:?}"
        );
        // Structured diff must NEVER touch user .git/index!
        assert_eq!(index_sha256(dir.path()), idx_before);

        // Non-git directory -> is_git_repo=false with truthful notice
        let non_git = tempdir().expect("non-git");
        let ng_conv: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::CreateConversation {
                    title: Some("NG".to_string()),
                    active_model: None,
                    skill_id: None,
                    workspace_root: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("ng conv"),
        )
        .expect("parse");
        ctx.dispatch(
            Command::BindWorkspace {
                conversation_id: ng_conv.id.clone(),
                workspace_root: Some(non_git.path().to_string_lossy().to_string()),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("bind ng");
        let ng_diff: StructuredDiff = serde_json::from_value(
            ctx.dispatch(
                Command::GetStructuredDiff {
                    conversation_id: ng_conv.id.clone(),
                    scope: None,
                    checkpoint_id: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("ng diff"),
        )
        .expect("parse ng diff");
        assert!(!ng_diff.is_git_repo);
        assert!(ng_diff.notice.is_some());

        // Empty (unborn) git repo with untracked file -> truthful notice + file shown
        let empty_repo = tempdir().expect("empty repo");
        run_git_sync(empty_repo.path(), &["init"]);
        fs::write(empty_repo.path().join("first.txt"), "brand new\n").expect("write first");
        let er_conv: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::CreateConversation {
                    title: Some("ER".to_string()),
                    active_model: None,
                    skill_id: None,
                    workspace_root: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("er conv"),
        )
        .expect("parse");
        ctx.dispatch(
            Command::BindWorkspace {
                conversation_id: er_conv.id.clone(),
                workspace_root: Some(empty_repo.path().to_string_lossy().to_string()),
            },
            Arc::clone(&sink),
        )
        .await
        .expect("bind er");
        let er_diff: StructuredDiff = serde_json::from_value(
            ctx.dispatch(
                Command::GetStructuredDiff {
                    conversation_id: er_conv.id.clone(),
                    scope: None,
                    checkpoint_id: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("er diff"),
        )
        .expect("parse er diff");
        assert!(er_diff.is_git_repo);
        assert!(er_diff.notice.is_some());
        assert_eq!(er_diff.files.len(), 1);
        assert_eq!(er_diff.files[0].path, "first.txt");
    });
}

#[test]
fn card55_r3_non_git_errors_and_empty_repo_checkpoints_without_a_parent() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let non_git = tempdir().expect("non git dir");
        let empty_repo = tempdir().expect("empty repo dir");
        run_git_sync(empty_repo.path(), &["init"]);

        let ctx = AppContext::open_in_memory().expect("open");
        let sink: Arc<dyn EventSink> = ctx.broadcast_sink();

        for (label, path) in [
            ("non-git", non_git.path()),
            ("empty-repo", empty_repo.path()),
        ] {
            let conv: Conversation = serde_json::from_value(
                ctx.dispatch(
                    Command::CreateConversation {
                        title: Some(label.to_string()),
                        active_model: None,
                        skill_id: None,
                        workspace_root: None,
                    },
                    Arc::clone(&sink),
                )
                .await
                .expect("create conv"),
            )
            .expect("conv");
            ctx.dispatch(
                Command::BindWorkspace {
                    conversation_id: conv.id.clone(),
                    workspace_root: Some(path.to_string_lossy().to_string()),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("bind");
            let result = ctx
                .dispatch(
                    Command::CreateCheckpoint {
                        conversation_id: conv.id.clone(),
                        label: "Turn 1".to_string(),
                    },
                    Arc::clone(&sink),
                )
                .await;
            if label == "non-git" {
                let err = result.expect_err("non-git must return honest error on CreateCheckpoint");
                assert!(
                    !err.to_string().is_empty(),
                    "error message must be descriptive for {label}"
                );
                continue;
            }
            // WS-01: a repository without commits (right after "Initialize Git") gets a parentless
            // snapshot commit and keeps HEAD unborn.
            let cp: GitCheckpoint =
                serde_json::from_value(result.expect("empty repo checkpoint")).expect("parse cp");
            let parents = run_git_sync(
                path,
                &["rev-list", "--parents", "-n", "1", &cp.snapshot_ref],
            );
            assert_eq!(
                parents, cp.snapshot_ref,
                "the snapshot of an empty repository has no parent"
            );
            let head = StdCommand::new("git")
                .args(["rev-parse", "--verify", "-q", "HEAD"])
                .current_dir(path)
                .output()
                .expect("git rev-parse");
            assert!(!head.status.success(), "HEAD stays unborn");
        }
    });
}
