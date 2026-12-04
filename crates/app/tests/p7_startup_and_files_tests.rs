//! 职责：验证阶段 7 单事务冷启动崩溃恢复、非阻塞异步孤儿工作树清理及工作区目录展开局部/TTL 缓存提速。
//! 边界与依赖：作为 `crates/app` 集成测试运行，驱动真实 `AppContext`、`SqliteStore`、`proptest` 与本地临时 Git 仓库。
//! 核心不变量/约束：冷启动不阻塞于 `git`；`list_startup_cleanup_failures` 无竞态收敛；写文件立即失效脏状态缓存。

use std::fs;
use std::path::Path;
use std::process::Command as GitCmd;
use std::sync::Arc;
use std::time::Instant;

use app::{AppContext, Command, SecretBackendMode};
use drivers::workspace_git::structured_diff;
use kernel::{
    Conversation, FanoutBranchSummary, FanoutSessionView, MessageRole, RunPhase,
    WorkspaceFileEntry, WorkspaceHost,
};
use proptest::prelude::*;
use proptest::test_runner::{Config as ProptestRunConfig, TestRunner};
use tempfile::tempdir;
use uuid::Uuid;

fn git(dir: &Path, args: &[&str]) {
    let out = GitCmd::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=P7 Test",
            "-c",
            "user.email=p7@noexp.local",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .output()
        .expect("git command");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn single_tx_startup_recovery_and_background_worktree_cleanup_converge_without_race() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");

    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q"]);
        fs::write(repo.join("README.md"), "init\n").unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "init"]);

        let data_dir = dir.path().join("appdata");
        fs::create_dir_all(data_dir.join("worktrees")).unwrap();
        let cleanable = data_dir.join("worktrees").join("cleanable-wt");
        let locked = data_dir.join("worktrees").join("locked-wt");
        git(
            &repo,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "noexp/cleanable-wt",
                "--",
                &cleanable.to_string_lossy(),
            ],
        );
        git(
            &repo,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "noexp/locked-wt",
                "--",
                &locked.to_string_lossy(),
            ],
        );
        git(&repo, &["worktree", "lock", "--", &locked.to_string_lossy()]);

        let db_path = data_dir.join("noexp.db");
        {
            let seed = store::SqliteStore::open_with_secret_mode(&db_path, SecretBackendMode::File)
                .unwrap();
            let conv = seed
                .create_conversation(Some("Crash Recovery".into()), None, None)
                .unwrap();
            let msg = seed
                .add_message_branch(
                    &conv.id,
                    None,
                    MessageRole::Assistant,
                    Some(kernel::DEFAULT_MODEL_ID.into()),
                    "partial".into(),
                    None,
                    vec![],
                    None,
                )
                .unwrap();
            seed.upsert_run_state(
                "run-crashed-1",
                None,
                &conv.id,
                &msg.id,
                kernel::DEFAULT_MODEL_ID,
                RunPhase::Streaming,
            )
            .unwrap();
            seed.save_fanout_session(&FanoutSessionView {
                session_id: "fanout-crashed-1".into(),
                conversation_id: conv.id.clone(),
                workspace_root: repo.to_string_lossy().into_owned(),
                prompt: "fanout".into(),
                base_checkpoint_id: "cp-0".into(),
                base_sha: "abc".into(),
                status: "running".into(),
                merged_branch_id: None,
                pre_merge_checkpoint_id: None,
                merge_outcome: None,
                branches: vec![FanoutBranchSummary {
                    branch_id: "b-1".into(),
                    model_id: kernel::DEFAULT_MODEL_ID.into(),
                    branch_name: "noexp/fanout/1".into(),
                    worktree_path: "/tmp/wt".into(),
                    status: "running".into(),
                    reply: String::new(),
                    error: None,
                    verification_status: "running".into(),
                    diff: String::new(),
                    changed_files: vec![],
                    prompt_tokens: None,
                    completion_tokens: None,
                    total_tokens: None,
                    duration_ms: 0,
                }],
                created_at: "2026-12-04T00:00:00Z".into(),
                updated_at: "2026-12-04T00:00:00Z".into(),
            })
            .unwrap();
            let q = seed
                .enqueue_message(&conv.id, "queued msg", &[])
                .unwrap();
            let _claimed = seed
                .claim_queued_message(&conv.id, "missing-run-id", Some(&q.id))
                .unwrap();
        }

        let open_started = Instant::now();
        let ctx = AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File)
            .expect("open context");
        let open_ms = open_started.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(ctx.store.count_in_progress_runs().unwrap(), 0);
        let fanout = ctx
            .store
            .get_fanout_session(Some("fanout-crashed-1"), None)
            .unwrap()
            .unwrap();
        assert_eq!(fanout.status, "interrupted");

        ctx.spawn_startup_cleanup();
        let failures = ctx.list_startup_cleanup_failures();
        assert!(
            !cleanable.exists(),
            "unlocked orphan worktree must be cleaned in background"
        );
        assert!(
            failures.iter().any(|f| f.path.contains("locked-wt")),
            "locked orphan worktree failure must be reported: {failures:?}"
        );
        eprintln!(
            "[VERIFY-THIS][P7-STARTUP] AppContext::open with 2 orphan worktrees + 3 crash states completed in {open_ms:.2}ms (git cleanup offloaded asynchronously)"
        );
    });
}

#[test]
fn bench_p7_folder_expand_scoped_and_ttl_cache_vs_full_inspect_baseline() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");

    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let repo = dir.path().join("workspace");
        fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q"]);

        let folders: Vec<String> = (0..15).map(|i| format!("crates/mod_{i:02}/src")).collect();
        for (idx, rel) in folders.iter().enumerate() {
            let full = repo.join(rel);
            fs::create_dir_all(&full).unwrap();
            for f in 0..15 {
                fs::write(
                    full.join(format!("file_{f:02}.rs")),
                    format!("pub const V_{idx}_{f}: usize = {f};\n"),
                )
                .unwrap();
            }
        }
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "seed 225 files"]);
        fs::write(
            repo.join("crates/mod_00/src/file_00.rs"),
            "pub const EDITED: usize = 1;\n",
        )
        .unwrap();

        let repo_str = repo.to_string_lossy().into_owned();
        let ctx = AppContext::open_with_secret_mode(
            dir.path().join("profile/app.db"),
            SecretBackendMode::File,
        )
        .unwrap();
        let sink = ctx.broadcast_sink();
        let conv: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::CreateConversation {
                    title: Some("Files Bench".into()),
                    active_model: None,
                    skill_id: None,
                    workspace_root: Some(repo_str.clone()),
                },
                Arc::clone(&sink),
            )
            .await
            .unwrap(),
        )
        .unwrap();

        let host: Arc<dyn WorkspaceHost> = ctx.workspace_host.clone().unwrap();

        // Baseline: every folder expand ran full `host.inspect_workspace(&root, None)` + `entries`.
        let b_start = Instant::now();
        for rel in &folders {
            let changed = host
                .inspect_workspace(&repo_str, None)
                .await
                .unwrap()
                .changed_files;
            let directory =
                core::guard::workspace_files::WorkspaceDirectory::open(&repo, false).unwrap();
            let entries = directory.entries(Some(rel), &changed).unwrap();
            assert_eq!(entries.len(), 15);
        }
        let baseline_total_ms = b_start.elapsed().as_secs_f64() * 1000.0;

        // Cold scoped expand check BEFORE root listing populates full cache:
        let cold_scoped_start = Instant::now();
        let mod00_cold: Vec<WorkspaceFileEntry> = serde_json::from_value(
            ctx.dispatch(
                Command::ListWorkspaceEntries {
                    conversation_id: conv.id.clone(),
                    rel_dir: Some("crates/mod_00/src".into()),
                    committed: Some(false),
                },
                Arc::clone(&sink),
            )
            .await
            .unwrap(),
        )
        .unwrap();
        let cold_scoped_ms = cold_scoped_start.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(
            mod00_cold
                .iter()
                .find(|e| e.name == "file_00.rs")
                .unwrap()
                .git_status
                .as_deref(),
            Some("changed")
        );

        // Treatment: root listing primes short invalidating TTL cache, followed by 15 folder expands.
        let _root_entries: Vec<WorkspaceFileEntry> = serde_json::from_value(
            ctx.dispatch(
                Command::ListWorkspaceEntries {
                    conversation_id: conv.id.clone(),
                    rel_dir: None,
                    committed: Some(false),
                },
                Arc::clone(&sink),
            )
            .await
            .unwrap(),
        )
        .unwrap();
        let t_start = Instant::now();
        for (idx, rel) in folders.iter().enumerate() {
            let entries: Vec<WorkspaceFileEntry> = serde_json::from_value(
                ctx.dispatch(
                    Command::ListWorkspaceEntries {
                        conversation_id: conv.id.clone(),
                        rel_dir: Some(rel.clone()),
                        committed: Some(false),
                    },
                    Arc::clone(&sink),
                )
                .await
                .unwrap(),
            )
            .unwrap();
            assert_eq!(entries.len(), 15);
            if idx == 0 {
                let f0 = entries.iter().find(|e| e.name == "file_00.rs").unwrap();
                assert_eq!(f0.git_status.as_deref(), Some("changed"));
            }
        }
        let treatment_total_ms = t_start.elapsed().as_secs_f64() * 1000.0;
        let speedup = baseline_total_ms / treatment_total_ms.max(0.001);

        // Verify immediate invalidation on write_workspace_file!
        let clean_read = ctx
            .dispatch(
                Command::ReadWorkspaceFile {
                    conversation_id: conv.id.clone(),
                    rel_path: "crates/mod_05/src/file_01.rs".into(),
                    committed: Some(false),
                },
                Arc::clone(&sink),
            )
            .await
            .unwrap();
        ctx.dispatch(
            Command::WriteWorkspaceFile {
                conversation_id: conv.id.clone(),
                rel_path: "crates/mod_05/src/file_01.rs".into(),
                content: "pub const INVALIDATED_IMMEDIATELY: usize = 99;\n".into(),
                expected_revision: clean_read["revision"].as_str().map(str::to_owned),
            },
            Arc::clone(&sink),
        )
        .await
        .unwrap();
        let mod05_entries: Vec<WorkspaceFileEntry> = serde_json::from_value(
            ctx.dispatch(
                Command::ListWorkspaceEntries {
                    conversation_id: conv.id.clone(),
                    rel_dir: Some("crates/mod_05/src".into()),
                    committed: Some(false),
                },
                Arc::clone(&sink),
            )
            .await
            .unwrap(),
        )
        .unwrap();
        let edited_entry = mod05_entries
            .iter()
            .find(|e| e.name == "file_01.rs")
            .unwrap();
        assert_eq!(
            edited_entry.git_status.as_deref(),
            Some("changed"),
            "WriteWorkspaceFile must invalidate dirty cache immediately"
        );

        eprintln!(
            "[VERIFY-THIS][P7-FILES] 15-folder expand: baseline={baseline_total_ms:.2}ms ({:.2}ms/expand), cold_scoped={cold_scoped_ms:.2}ms, treatment_warm={treatment_total_ms:.2}ms ({:.3}ms/expand), speedup={speedup:.1}x",
            baseline_total_ms / 15.0,
            treatment_total_ms / 15.0,
        );
        assert!(
            treatment_total_ms < baseline_total_ms,
            "expected folder expand treatment ({treatment_total_ms:.2}ms) < baseline ({baseline_total_ms:.2}ms)"
        );
    });
}

#[test]
fn proptest_structured_diff_matches_tree_snapshot_across_untracked_staged_and_binary() {
    let mut runner = TestRunner::new(ProptestRunConfig {
        cases: 24,
        ..ProptestRunConfig::default()
    });
    let strategy = (
        prop::option::of("[a-zA-Z0-9 _-]{1,24}\n[a-zA-Z0-9 _-]{1,24}\n"),
        prop::option::of("[a-zA-Z0-9 _%-]{1,20}(\n[a-zA-Z0-9 _%-]{1,20}){0,2}(\n)?"),
        any::<bool>(),
        any::<bool>(),
    );
    runner
        .run(
            &strategy,
            |(edit_tracked, untracked_text, add_binary, add_empty)| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                rt.block_on(async {
                    let dir = tempdir().unwrap();
                    let p = dir.path();
                    git(p, &["init", "-q"]);
                    fs::write(p.join("base.txt"), "hello\nworld\n").unwrap();
                    git(p, &["add", "-A"]);
                    git(p, &["commit", "-q", "-m", "init"]);

                    if let Some(txt) = edit_tracked {
                        fs::write(p.join("base.txt"), txt).unwrap();
                    }
                    if let Some(ut) = untracked_text {
                        fs::write(p.join("untracked.txt"), ut).unwrap();
                    }
                    if add_binary {
                        fs::write(p.join("blob.bin"), [0_u8, 1, 2, 255]).unwrap();
                    }
                    if add_empty {
                        fs::write(p.join("empty.txt"), b"").unwrap();
                    }

                    let tmp_idx = std::env::temp_dir()
                        .join(format!("noexp-prop-idx-{}", Uuid::new_v4().simple()));
                    let head = GitCmd::new("git")
                        .current_dir(p)
                        .args(["rev-parse", "HEAD"])
                        .output()
                        .unwrap();
                    let head_sha = String::from_utf8_lossy(&head.stdout).trim().to_string();
                    assert!(GitCmd::new("git")
                        .current_dir(p)
                        .env("GIT_INDEX_FILE", &tmp_idx)
                        .args(["read-tree", &head_sha])
                        .status()
                        .unwrap()
                        .success());
                    assert!(GitCmd::new("git")
                        .current_dir(p)
                        .env("GIT_INDEX_FILE", &tmp_idx)
                        .args(["add", "-A"])
                        .status()
                        .unwrap()
                        .success());
                    let wt_out = GitCmd::new("git")
                        .current_dir(p)
                        .env("GIT_INDEX_FILE", &tmp_idx)
                        .args(["write-tree"])
                        .output()
                        .unwrap();
                    let _ = fs::remove_file(&tmp_idx);
                    let wt_oid = String::from_utf8_lossy(&wt_out.stdout).trim().to_string();

                    let cwd = p.to_string_lossy().into_owned();
                    let actual = structured_diff(&cwd, None, None, "this_turn")
                        .await
                        .unwrap();
                    let mut expected = structured_diff(&cwd, None, Some(&wt_oid), "this_turn")
                        .await
                        .unwrap();
                    expected.head_ref = Some("working-tree".into());
                    assert_eq!(actual, expected);
                });
                Ok(())
            },
        )
        .expect("proptest structured_diff parity");
}
