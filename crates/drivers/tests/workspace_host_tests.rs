//! 职责：通过真实终端与 Git 仓库验证本地工作区驱动。
//! 边界与依赖：使用临时目录、真实命令与 LocalWorkspaceHost，不替换被测驱动。
//! 核心不变量：取消和超时回收进程，存档与只读审阅不改 HEAD 或用户索引。

use std::fs;
use std::path::Path;
use std::process::Command as StdCommand;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use drivers::{resolve_git_binary, LocalWorkspaceHost};
use kernel::{
    AppError, SandboxAvailability, TerminalExecRequest, TerminalSandboxPolicy, WorkspaceHost,
};
use tempfile::tempdir;

fn run_git_sync(dir: &Path, args: &[&str]) -> String {
    let git = resolve_git_binary();
    let out = StdCommand::new(git)
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("run git in test");
    assert!(
        out.status.success(),
        "git {:?} failed: stdout={}, stderr={}",
        args,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn init_temp_git_repo() -> tempfile::TempDir {
    let dir = tempdir().expect("tempdir");
    run_git_sync(dir.path(), &["init"]);
    run_git_sync(dir.path(), &["config", "user.name", "noexp-test"]);
    run_git_sync(dir.path(), &["config", "user.email", "test@noexp.local"]);
    fs::write(dir.path().join("CLAUDE.md"), "# Project Instructions\n").expect("write CLAUDE.md");
    fs::write(dir.path().join("AGENTS.md"), "# Agent Rules\n").expect("write AGENTS.md");
    fs::write(dir.path().join("app.txt"), "v1-initial\n").expect("write app.txt");
    run_git_sync(dir.path(), &["add", "-A"]);
    run_git_sync(dir.path(), &["commit", "-m", "initial commit"]);
    dir
}

// These tests exercise real process I/O, cancellation and timeout of a command the user has
// already approved. Where the OS sandbox is unavailable (Linux, Windows) the platform requires a
// per-command approval before any spawn; this policy carries that approval. Refusal without it
// is covered by r1_sandbox.rs.
fn approved_policy(host: &LocalWorkspaceHost, cwd: &Path) -> TerminalSandboxPolicy {
    let mut policy = TerminalSandboxPolicy::for_workspace(Some(cwd.to_owned()), None, false);
    policy.allow_unsandboxed_once = matches!(
        host.sandbox_availability(),
        SandboxAvailability::Unavailable { .. }
    );
    policy
}

#[tokio::test]
async fn managed_terminal_streams_chunks_respects_cwd_and_detects_large_output() {
    let dir = tempdir().expect("tempdir");
    let host = LocalWorkspaceHost::new();
    let chunks: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let chunks_clone = Arc::clone(&chunks);

    let on_chunk: Arc<dyn Fn(&str, &str) + Send + Sync> = Arc::new(move |stream, text| {
        if let Ok(mut guard) = chunks_clone.lock() {
            guard.push((stream.to_string(), text.to_string()));
        }
    });

    let cmd = if cfg!(windows) {
        "echo hello-stdout && echo hello-stderr 1>&2"
    } else {
        "pwd && echo hello-stdout && echo hello-stderr >&2"
    };
    let req = TerminalExecRequest {
        exec_id: Some("exec_stream_01".to_string()),
        conversation_id: Some("conv_1".to_string()),
        cwd: Some(dir.path().to_string_lossy().into_owned()),
        command: cmd.to_string(),
        timeout_secs: Some(15),
    };

    let res = host
        .exec_terminal_with_policy(&req, &approved_policy(&host, dir.path()), Some(on_chunk))
        .await
        .expect("exec_terminal succeeded");
    assert_eq!(res.exec_id, "exec_stream_01");
    assert_eq!(res.exit_code, 0);
    assert!(res.stdout.contains("hello-stdout"), "stdout={}", res.stdout);
    assert!(res.stderr.contains("hello-stderr"), "stderr={}", res.stderr);
    assert!(res.stored_output_id.is_none());
    assert_eq!(host.terminal().active_count(), 0);

    let captured = chunks.lock().expect("chunks lock");
    assert!(
        captured
            .iter()
            .any(|(s, t)| s == "stdout" && t.contains("hello-stdout")),
        "missing stdout streaming chunk: {captured:?}"
    );
    assert!(
        captured
            .iter()
            .any(|(s, t)| s == "stderr" && t.contains("hello-stderr")),
        "missing stderr streaming chunk: {captured:?}"
    );

    // Bounded capture truncates with a footer
    let bounded_host = LocalWorkspaceHost::with_terminal_limits(Duration::from_secs(10), 2048);
    let big_cmd = if cfg!(windows) {
        "for /L %i in (1,1,600) do @echo 0123456789abcdef0123456789abcdef"
    } else {
        "i=0; while [ $i -lt 500 ]; do echo 0123456789abcdef0123456789abcdef0123456789; i=$((i+1)); done"
    };
    let big_res = bounded_host
        .exec_terminal_with_policy(
            &TerminalExecRequest {
                exec_id: Some("exec_big_01".to_string()),
                conversation_id: None,
                cwd: Some(dir.path().to_string_lossy().into_owned()),
                command: big_cmd.to_string(),
                timeout_secs: Some(10),
            },
            &approved_policy(&bounded_host, dir.path()),
            None,
        )
        .await
        .expect("bounded big output");
    assert!(
        big_res.stdout.contains("output truncated at 2048 bytes"),
        "expected truncation footer, got len={}",
        big_res.stdout.len()
    );

    // The default host keeps the same > 16 KiB output whole; core offloads it to a StoredOutput
    let full_big = host
        .exec_terminal_with_policy(
            &TerminalExecRequest {
                exec_id: None,
                conversation_id: None,
                cwd: Some(dir.path().to_string_lossy().into_owned()),
                command: big_cmd.to_string(),
                timeout_secs: Some(10),
            },
            &approved_policy(&host, dir.path()),
            None,
        )
        .await
        .expect("full big output");
    assert!(
        full_big.stdout.len() > 16 * 1024 && !full_big.stdout.contains("output truncated"),
        "default capture limit must keep the whole output, got len={}",
        full_big.stdout.len()
    );
}

#[tokio::test]
async fn cancelling_silent_sleep_30_returns_under_one_second() {
    let dir = tempdir().expect("tempdir");
    let host = Arc::new(LocalWorkspaceHost::new());
    let exec_id = "exec_cancel_sleep_30".to_string();

    let sleep_cmd = if cfg!(windows) {
        "ping -n 31 127.0.0.1 > nul"
    } else {
        "sleep 30"
    };
    let req = TerminalExecRequest {
        exec_id: Some(exec_id.clone()),
        conversation_id: Some("conv_cancel".to_string()),
        cwd: Some(dir.path().to_string_lossy().into_owned()),
        command: sleep_cmd.to_string(),
        timeout_secs: Some(60),
    };

    let host_run = Arc::clone(&host);
    let policy = approved_policy(&host, dir.path());
    let task = tokio::spawn(async move {
        host_run
            .exec_terminal_with_policy(&req, &policy, None)
            .await
    });

    // Wait briefly until the execution is registered in the active table
    for _ in 0..40 {
        if host.terminal().active_count() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert_eq!(host.terminal().active_count(), 1);

    let cancel_started = Instant::now();
    let cancelled = host
        .cancel_terminal(&exec_id)
        .await
        .expect("cancel_terminal call");
    assert!(
        cancelled,
        "cancel_terminal must return true for running exec_id"
    );

    let outcome = task.await.expect("join terminal task");
    let elapsed = cancel_started.elapsed();
    assert!(
        matches!(outcome, Err(AppError::Cancelled(_))),
        "expected AppError::Cancelled, got {outcome:?}"
    );
    assert!(
        elapsed < Duration::from_secs(1),
        "forced cancel of silent sleep 30 took {:?} (must be < 1s)",
        elapsed
    );
    assert_eq!(host.terminal().active_count(), 0);

    // Cancelling unknown exec_id returns false cleanly
    assert!(!host
        .cancel_terminal("nonexistent_exec_id")
        .await
        .expect("cancel unknown"));
}

#[tokio::test]
async fn managed_terminal_enforces_timeout() {
    let dir = tempdir().expect("tempdir");
    let host = LocalWorkspaceHost::new();
    let sleep_cmd = if cfg!(windows) {
        "ping -n 10 127.0.0.1 > nul"
    } else {
        "sleep 10"
    };

    let started = Instant::now();
    let res = host
        .exec_terminal_with_policy(
            &TerminalExecRequest {
                exec_id: Some("exec_timeout_01".to_string()),
                conversation_id: None,
                cwd: Some(dir.path().to_string_lossy().into_owned()),
                command: sleep_cmd.to_string(),
                timeout_secs: Some(1),
            },
            &approved_policy(&host, dir.path()),
            None,
        )
        .await;
    let err = res.expect_err("command must time out");
    assert_eq!(err.code(), "TRM-002");
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "timeout cleanup took too long: {:?}",
        started.elapsed()
    );
    assert_eq!(host.terminal().active_count(), 0);
}

#[tokio::test]
async fn workspace_git_inspect_worktree_diff_and_non_destructive_checkpoints() {
    let host = LocalWorkspaceHost::new();

    // 1. Non-git directory inspection
    let plain_dir = tempdir().expect("plain tempdir");
    fs::write(plain_dir.path().join("README.md"), "# Plain\n").expect("write README");
    let plain_status = host
        .inspect_workspace(&plain_dir.path().to_string_lossy(), None)
        .await
        .expect("inspect plain dir");
    assert!(!plain_status.is_git_repo);
    assert_eq!(plain_status.dirty_count, 0);
    assert!(plain_status
        .context_files
        .contains(&"README.md".to_string()));

    // 2. Real git repo inspection
    let repo = init_temp_git_repo();
    let repo_str = repo.path().to_string_lossy().into_owned();
    let clean_status = host
        .inspect_workspace(&repo_str, None)
        .await
        .expect("inspect git repo");
    assert!(clean_status.is_git_repo);
    assert!(clean_status.branch.is_some());
    assert_eq!(clean_status.dirty_count, 0);
    assert!(clean_status
        .context_files
        .contains(&"CLAUDE.md".to_string()));
    assert!(clean_status
        .context_files
        .contains(&"AGENTS.md".to_string()));

    // 3. Create isolated Git worktree & reject unsafe branch names
    assert!(host
        .create_worktree(&repo_str, "--evil-flag")
        .await
        .is_err());
    assert!(host
        .create_worktree(&repo_str, "feat/../escape")
        .await
        .is_err());

    let (wt_path, wt_branch) = host
        .create_worktree(&repo_str, "feat/isolated-wt")
        .await
        .expect("create_worktree");
    assert_eq!(wt_branch, "feat/isolated-wt");
    assert!(Path::new(&wt_path).is_dir());

    let wt_status = host
        .inspect_workspace(&repo_str, Some(&wt_path))
        .await
        .expect("inspect worktree");
    assert!(wt_status.is_git_repo);
    assert_eq!(wt_status.branch.as_deref(), Some("feat/isolated-wt"));
    assert_eq!(wt_status.worktree_path.as_deref(), Some(wt_path.as_str()));

    // 4. Modify tracked file + add untracked file inside the worktree -> verify inspect & diff
    let wt_dir = Path::new(&wt_path);
    fs::write(wt_dir.join("app.txt"), "v2-feature-edit\n").expect("edit app.txt");
    fs::write(wt_dir.join("notes.txt"), "draft-notes\n").expect("write notes.txt");

    let dirty_status = host
        .inspect_workspace(&repo_str, Some(&wt_path))
        .await
        .expect("inspect dirty worktree");
    assert_eq!(dirty_status.dirty_count, 2);
    assert!(dirty_status.changed_files.contains(&"app.txt".to_string()));
    assert!(dirty_status
        .changed_files
        .contains(&"notes.txt".to_string()));

    let diff = host.git_diff(&wt_path).await.expect("git_diff");
    assert!(diff.contains("-v1-initial"), "diff={diff}");
    assert!(diff.contains("+v2-feature-edit"), "diff={diff}");
    assert!(
        diff.contains("?? notes.txt"),
        "untracked missing in diff={diff}"
    );

    // 5. Non-destructive checkpoint: user working tree and `git stash list` remain untouched
    let stash_before = run_git_sync(wt_dir, &["stash", "list"]);
    let cp = host
        .create_checkpoint("conv_wt", &wt_path, "Before risky refactor")
        .await
        .expect("create_checkpoint");
    assert_eq!(cp.conversation_id, "conv_wt");
    assert_eq!(cp.label, "Before risky refactor");
    assert_eq!(cp.files_changed, 2);
    assert!(!cp.snapshot_ref.is_empty());
    let stash_after = run_git_sync(wt_dir, &["stash", "list"]);
    assert_eq!(
        stash_before, stash_after,
        "checkpoint must not pollute git stash list"
    );
    assert_eq!(
        fs::read_to_string(wt_dir.join("app.txt")).expect("read app.txt"),
        "v2-feature-edit\n"
    );

    // 6. Corrupt working tree (overwrite tracked, delete draft, create untracked junk AND
    //    commit a new post-checkpoint file) -> rollback must clean everything!
    fs::write(wt_dir.join("app.txt"), "v3-broken-refactor\n").expect("break app.txt");
    fs::remove_file(wt_dir.join("notes.txt")).expect("delete notes.txt");
    fs::write(wt_dir.join("junk.txt"), "should-be-removed\n").expect("create junk.txt");
    fs::write(
        wt_dir.join("committed_after.txt"),
        "post-checkpoint commit\n",
    )
    .expect("create committed_after.txt");
    run_git_sync(wt_dir, &["add", "committed_after.txt"]);
    run_git_sync(wt_dir, &["commit", "-m", "post-checkpoint commit"]);

    let rb_msg = host
        .rollback_checkpoint(&wt_path, &cp.snapshot_ref)
        .await
        .expect("rollback_checkpoint");
    assert!(rb_msg.contains("Rolled back workspace"));
    assert_eq!(
        fs::read_to_string(wt_dir.join("app.txt")).expect("restored app.txt"),
        "v2-feature-edit\n"
    );
    assert_eq!(
        fs::read_to_string(wt_dir.join("notes.txt")).expect("restored notes.txt"),
        "draft-notes\n"
    );
    assert!(
        !wt_dir.join("junk.txt").exists(),
        "extra untracked file created after checkpoint must be removed on rollback"
    );
    assert!(
        !wt_dir.join("committed_after.txt").exists(),
        "file committed after checkpoint must also be removed on rollback"
    );

    // 7. Reject unsafe/missing snapshot refs
    assert!(host.rollback_checkpoint(&wt_path, "--hard").await.is_err());
    assert!(matches!(
        host.rollback_checkpoint(&wt_path, "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef")
            .await,
        Err(AppError::NotFound(_))
    ));
}

#[tokio::test]
async fn commit_selection_and_single_file_revert_accept_windows_separators() {
    use drivers::workspace_git::{create_checkpoint, git_commit, revert_file_to_checkpoint};
    let repo = init_temp_git_repo();
    let dir = repo.path();
    let cwd = dir.to_string_lossy().into_owned();
    fs::create_dir_all(dir.join("src")).expect("src");
    fs::write(dir.join("src/a.txt"), "a1\n").expect("a.txt");
    fs::write(dir.join("src/b.txt"), "b1\n").expect("b.txt");

    git_commit(&cwd, "only a", &[r" src\a.txt ".to_string()])
        .await
        .expect("commit backslash path");
    assert_eq!(
        run_git_sync(dir, &["show", "--name-only", "--format=", "HEAD"]).trim(),
        "src/a.txt"
    );
    assert!(run_git_sync(dir, &["status", "--porcelain"]).contains("?? src/b.txt"));
    assert!(git_commit(&cwd, "escape", &[r"..\outside.txt".to_string()])
        .await
        .is_err());

    let cp = create_checkpoint("conv_win", &cwd, "before edit")
        .await
        .expect("checkpoint");
    fs::write(dir.join("src/a.txt"), "a2-broken\n").expect("break a.txt");
    revert_file_to_checkpoint(&cwd, &cp.snapshot_ref, r"src\a.txt")
        .await
        .expect("revert backslash path");
    assert_eq!(
        fs::read_to_string(dir.join("src/a.txt")).expect("read a.txt"),
        "a1\n"
    );
    assert!(
        revert_file_to_checkpoint(&cwd, &cp.snapshot_ref, r"..\src\a.txt")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn app_qa_review_read_keeps_index_bytes_after_same_content_replacement() {
    let repo = init_temp_git_repo();
    let file = repo.path().join("app.txt");
    let replacement = repo.path().join("replacement.txt");
    fs::write(&replacement, fs::read(&file).expect("original bytes")).expect("replacement");
    fs::rename(&replacement, &file).expect("replace inode without changing content");
    let index = repo.path().join(".git/index");
    let before = fs::read(&index).expect("index before review");
    let diff = LocalWorkspaceHost::new()
        .git_diff(&repo.path().to_string_lossy())
        .await
        .expect("read review diff");
    assert!(diff.is_empty());
    assert_eq!(fs::read(index).expect("index after review"), before);
}
