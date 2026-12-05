//! Card 4.3 (M18 R2 / U11 / U16) TDD tests:
//! - Parameterized `create_worktree_in` puts sub-run worktrees at `<data_dir>/worktrees/<run_id>`
//!   on branch `noexp/<run_id>` starting from parent `create_checkpoint` snapshot.
//! - Manual `create_worktree` continues using `<repo>/.worktrees/<branch>`.
//! - `merge_worktree_branch` returns explicit `WorktreeMergeOutcome::Merged` or
//!   `WorktreeMergeOutcome::Conflict { files }` without auto-resolving or corrupting parent.
//! - `remove_worktree` and startup `cleanup_orphaned_worktrees` leave zero worktrees/branches.
//! - macOS R1 sandbox (U11) denies `<data_dir>` first and allows only the run's own worktree.

use std::fs;
use std::path::Path;
use std::process::Command;

use drivers::{cleanup_orphaned_worktrees_sync, LocalWorkspaceHost};
#[cfg(target_os = "macos")]
use kernel::{SandboxAvailability, TerminalExecRequest, TerminalSandboxPolicy};
use kernel::{WorkspaceHost, WorktreeCleanupStep, WorktreeMergeOutcome};
use tempfile::tempdir;

fn init_git_repo(dir: &Path) {
    let run = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "test@noexp.local")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "test@noexp.local")
            .output()
            .expect("git cmd");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["init"]);
    fs::write(dir.join("shared.txt"), "line1\noriginal\nline3\n").expect("write shared");
    run(&["add", "-A"]);
    run(&["commit", "-m", "initial"]);
}

#[tokio::test]
async fn r2_worktree_isolation_checkpoint_base_merge_conflict_and_orphan_cleanup() {
    let repo_dir = tempdir().expect("repo tempdir");
    let data_dir = tempdir().expect("data tempdir");
    init_git_repo(repo_dir.path());

    let host = LocalWorkspaceHost::with_data_dir(data_dir.path().to_path_buf());
    let repo_str = repo_dir.path().to_string_lossy().into_owned();
    let wt_parent = data_dir.path().join("worktrees");
    let wt_parent_str = wt_parent.to_string_lossy().into_owned();

    // 1. Parent uncommitted change is captured via Round-3 create_checkpoint (U16).
    fs::write(
        repo_dir.path().join("parent_draft.txt"),
        "uncommitted-from-parent\n",
    )
    .expect("write draft");
    let cp = host
        .create_checkpoint("conv-r2", &repo_str, "r2-base")
        .await
        .expect("checkpoint");
    // Reset parent working tree to clean HEAD for clean merge testing afterwards
    fs::remove_file(repo_dir.path().join("parent_draft.txt")).expect("clean draft");

    // 2. Sub-run A & B create isolated worktrees under <data_dir>/worktrees/<run_id> on noexp/<run_id>.
    let (wt_a, branch_a) = host
        .create_worktree_in(
            &repo_str,
            "noexp/run-a",
            Some(&wt_parent_str),
            Some(&cp.snapshot_ref),
        )
        .await
        .expect("create wt_a");
    let (wt_b, branch_b) = host
        .create_worktree_in(&repo_str, "noexp/run-b", Some(&wt_parent_str), None)
        .await
        .expect("create wt_b");

    assert!(
        wt_a.ends_with("/worktrees/run-a") || wt_a.ends_with("\\worktrees\\run-a"),
        "U11: sub-run worktree must live under <data_dir>/worktrees/<run_id>, got {wt_a}"
    );
    assert_eq!(branch_a, "noexp/run-a");
    assert_eq!(branch_b, "noexp/run-b");
    assert_eq!(
        fs::read_to_string(Path::new(&wt_a).join("parent_draft.txt")).expect("read draft in wt_a"),
        "uncommitted-from-parent\n"
    );

    // 3. Both sub-runs edit the SAME file simultaneously -> isolated, zero overwrite.
    fs::write(
        Path::new(&wt_a).join("shared.txt"),
        "line1\nfrom-run-a\nline3\n",
    )
    .expect("edit a");
    fs::write(
        Path::new(&wt_b).join("shared.txt"),
        "line1\nfrom-run-b\nline3\n",
    )
    .expect("edit b");
    assert!(fs::read_to_string(Path::new(&wt_a).join("shared.txt"))
        .expect("r a")
        .contains("from-run-a"));
    assert!(fs::read_to_string(Path::new(&wt_b).join("shared.txt"))
        .expect("r b")
        .contains("from-run-b"));

    // 4. First merge succeeds cleanly; second reports explicit Conflict { files: ["shared.txt"] }.
    let out_a = host
        .merge_worktree_branch(&repo_str, &branch_a)
        .await
        .expect("merge a");
    assert_eq!(out_a, WorktreeMergeOutcome::Merged);

    let out_b = host
        .merge_worktree_branch(&repo_str, &branch_b)
        .await
        .expect("merge b");
    match out_b {
        WorktreeMergeOutcome::Conflict { files } => {
            assert!(
                files.iter().any(|f| f == "shared.txt"),
                "conflict must report shared.txt verbatim, got: {files:?}"
            );
        }
        other => panic!("expected Conflict for shared.txt, got: {other:?}"),
    }
    // Parent repo must keep run-a's merged content intact (no conflict markers left behind).
    let parent_shared =
        fs::read_to_string(repo_dir.path().join("shared.txt")).expect("read parent");
    assert!(parent_shared.contains("from-run-a"));
    assert!(!parent_shared.contains("<<<<<<<"));

    // 5. Remove both worktrees & branches -> zero leftovers.
    host.remove_worktree(&repo_str, &wt_a, Some(&branch_a))
        .await
        .expect("remove a");
    host.remove_worktree(&repo_str, &wt_b, Some(&branch_b))
        .await
        .expect("remove b");
    assert!(!Path::new(&wt_a).exists());
    assert!(!Path::new(&wt_b).exists());

    // 6. Startup orphan cleanup (R5) removes lingering <data_dir>/worktrees/<orphan>.
    let (wt_orphan, branch_orphan) = host
        .create_worktree_in(&repo_str, "noexp/orphan-1", Some(&wt_parent_str), None)
        .await
        .expect("create orphan");
    assert!(Path::new(&wt_orphan).exists());
    let cleanup = cleanup_orphaned_worktrees_sync(data_dir.path());
    assert_eq!(cleanup.cleaned, 1);
    assert!(cleanup.failures.is_empty(), "{:?}", cleanup.failures);
    assert!(!Path::new(&wt_orphan).exists());
    let branches_out = Command::new("git")
        .args(["branch", "--list", &branch_orphan])
        .current_dir(repo_dir.path())
        .output()
        .expect("git branch");
    assert!(
        String::from_utf8_lossy(&branches_out.stdout)
            .trim()
            .is_empty(),
        "orphan branch must be removed"
    );

    // 7. Manual UI worktree still uses <repo>/.worktrees/<branch>.
    let (manual_wt, manual_br) = host
        .create_worktree(&repo_str, "feat/manual-ui")
        .await
        .expect("manual wt");
    assert!(manual_wt.contains(".worktrees"));
    host.remove_worktree(&repo_str, &manual_wt, Some(&manual_br))
        .await
        .expect("clean manual wt");
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn u11_macos_sandbox_allows_own_data_dir_worktree_and_denies_sibling_and_data_dir() {
    let repo_dir = tempdir().expect("repo");
    let data_dir = tempdir().expect("data");
    init_git_repo(repo_dir.path());

    let host = LocalWorkspaceHost::with_data_dir(data_dir.path().to_path_buf());
    if !matches!(host.sandbox_availability(), SandboxAvailability::Available) {
        return;
    }

    fs::write(data_dir.path().join("secret.txt"), "top-secret-db-token").expect("seed secret");
    let wt_parent = data_dir.path().join("worktrees");
    let wt_parent_str = wt_parent.to_string_lossy().into_owned();
    let repo_str = repo_dir.path().to_string_lossy().into_owned();

    let (wt_a, br_a) = host
        .create_worktree_in(&repo_str, "noexp/sb-a", Some(&wt_parent_str), None)
        .await
        .expect("wt_a");
    let (wt_b, br_b) = host
        .create_worktree_in(&repo_str, "noexp/sb-b", Some(&wt_parent_str), None)
        .await
        .expect("wt_b");
    fs::write(Path::new(&wt_b).join("sibling_only.txt"), "sibling-secret").expect("seed sibling");

    let policy = TerminalSandboxPolicy::for_workspace(
        Some(Path::new(&wt_a).to_path_buf()),
        Some(data_dir.path().to_path_buf()),
        false,
    );

    // Allowed: write inside own worktree
    let ok_res = host
        .exec_terminal_with_policy(
            &TerminalExecRequest {
                exec_id: None,
                conversation_id: None,
                cwd: Some(wt_a.clone()),
                command: "echo own-ok > own_file.txt && cat own_file.txt".to_string(),
                timeout_secs: Some(10),
            },
            &policy,
            None,
        )
        .await
        .expect("own worktree write");
    assert_eq!(ok_res.exit_code, 0, "stderr={}", ok_res.stderr);
    assert!(ok_res.stdout.contains("own-ok"));

    // Denied: read <data_dir>/secret.txt or sibling worktree
    let deny_res = host
        .exec_terminal_with_policy(
            &TerminalExecRequest {
                exec_id: None,
                conversation_id: None,
                cwd: Some(wt_a.clone()),
                command: format!(
                    "cat '{}' || cat '{}'",
                    data_dir.path().join("secret.txt").display(),
                    Path::new(&wt_b).join("sibling_only.txt").display()
                ),
                timeout_secs: Some(10),
            },
            &policy,
            None,
        )
        .await
        .expect("sandboxed deny exec");
    assert_ne!(
        deny_res.exit_code, 0,
        "must deny reading data_dir & sibling worktree"
    );
    assert!(!deny_res.stdout.contains("top-secret-db-token"));
    assert!(!deny_res.stdout.contains("sibling-secret"));

    let _ = host.remove_worktree(&repo_str, &wt_a, Some(&br_a)).await;
    let _ = host.remove_worktree(&repo_str, &wt_b, Some(&br_b)).await;
}

fn git_out(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git cmd");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// INFRA-07-WT: `git worktree remove --force` refuses a locked worktree. The fallback deletes the
/// directory, but `git worktree prune` keeps a locked worktree's registration, so the removal is
/// incomplete and must be reported instead of returning success.
#[tokio::test]
async fn remove_worktree_reports_a_locked_worktree_that_stays_registered() {
    let repo_dir = tempdir().expect("repo");
    let data_dir = tempdir().expect("data");
    init_git_repo(repo_dir.path());
    let host = LocalWorkspaceHost::with_data_dir(data_dir.path().to_path_buf());
    let repo_str = repo_dir.path().to_string_lossy().into_owned();
    let wt_parent = data_dir
        .path()
        .join("worktrees")
        .to_string_lossy()
        .into_owned();
    let (wt, _branch) = host
        .create_worktree_in(&repo_str, "noexp/locked-rm", Some(&wt_parent), None)
        .await
        .expect("create");
    git_out(repo_dir.path(), &["worktree", "lock", "--", &wt]);

    let err = host
        .remove_worktree(&repo_str, &wt, None)
        .await
        .expect_err("a worktree left registered must not be reported as removed");
    assert_eq!(err.code(), "GIT-026", "{err:?}");
    assert!(
        git_out(repo_dir.path(), &["worktree", "list", "--porcelain"]).contains("locked-rm"),
        "precondition: the locked worktree really is still registered"
    );
}

/// INFRA-07-WT: the startup orphan cleaner used to discard the results of `git worktree remove`,
/// `git worktree prune` and `git branch -D` and count the entry as cleaned.
#[test]
fn startup_orphan_cleanup_reports_steps_that_failed() {
    let repo_dir = tempdir().expect("repo");
    let data_dir = tempdir().expect("data");
    init_git_repo(repo_dir.path());
    let wt = data_dir.path().join("worktrees").join("locked-orphan");
    let wt_str = wt.to_string_lossy().into_owned();
    git_out(
        repo_dir.path(),
        &[
            "worktree",
            "add",
            "-b",
            "noexp/locked-orphan",
            "--",
            &wt_str,
        ],
    );
    git_out(repo_dir.path(), &["worktree", "lock", "--", &wt_str]);

    let cleanup = cleanup_orphaned_worktrees_sync(data_dir.path());
    assert_eq!(
        cleanup.cleaned, 0,
        "an orphan whose worktree and branch remain is not cleaned"
    );
    let steps: Vec<WorktreeCleanupStep> = cleanup.failures.iter().map(|f| f.step).collect();
    assert_eq!(
        steps,
        [
            WorktreeCleanupStep::WorktreeRemove,
            WorktreeCleanupStep::BranchDelete
        ],
        "{:?}",
        cleanup.failures
    );
    assert!(
        cleanup.failures.iter().all(|f| f.path == wt),
        "{:?}",
        cleanup.failures
    );
    let repo_real = repo_dir.path().canonicalize().expect("canonical repo");
    assert!(
        cleanup.failures.iter().all(|f| {
            f.repository.as_deref().and_then(|r| r.canonicalize().ok()) == Some(repo_real.clone())
                && f.branch.as_deref() == Some("noexp/locked-orphan")
        }),
        "each failure names the repository and the branch to delete: {:?}",
        cleanup.failures
    );
    assert!(
        cleanup.failures[0].detail.contains("locked"),
        "the git error is carried to the caller: {:?}",
        cleanup.failures[0]
    );
    // The reported leftovers are real: the branch and the worktree registration remain.
    let branches = git_out(
        repo_dir.path(),
        &["branch", "--list", "noexp/locked-orphan"],
    );
    assert!(!branches.trim().is_empty());
    assert!(
        git_out(repo_dir.path(), &["worktree", "list", "--porcelain"]).contains("locked-orphan")
    );

    // INFRA-07c: the directory used to be deleted anyway, so the next start found nothing and the
    // leftover registration and branch were never reported again. The directory now stays while
    // Git still lists the worktree, and every start reports the leftover until it is really gone.
    assert!(
        wt.is_dir(),
        "the directory of a still-registered worktree is kept"
    );
    assert!(
        cleanup
            .failures
            .iter()
            .all(|f| f.checked_again_at_next_start),
        "{:?}",
        cleanup.failures
    );
    let again = cleanup_orphaned_worktrees_sync(data_dir.path());
    let steps_again: Vec<WorktreeCleanupStep> = again.failures.iter().map(|f| f.step).collect();
    assert_eq!(steps_again, steps, "{:?}", again.failures);
    assert_eq!(again.cleaned, 0);

    // Once the user unlocks it, the next start removes the worktree, its branch and the directory.
    git_out(repo_dir.path(), &["worktree", "unlock", "--", &wt_str]);
    let fixed = cleanup_orphaned_worktrees_sync(data_dir.path());
    assert!(fixed.failures.is_empty(), "{:?}", fixed.failures);
    assert_eq!(fixed.cleaned, 1);
    assert!(!wt.exists());
    assert!(
        !git_out(repo_dir.path(), &["worktree", "list", "--porcelain"]).contains("locked-orphan")
    );
    assert!(git_out(
        repo_dir.path(),
        &["branch", "--list", "noexp/locked-orphan"]
    )
    .trim()
    .is_empty());
}

/// INFRA-07c: a leftover directory whose `.git` file names a repository that no longer lists it
/// (Git dropped the registration) is not a worktree: `git worktree remove` refuses it, but nothing
/// is left in Git, so the directory is deleted and the entry counts as cleaned.
#[test]
fn startup_orphan_cleanup_deletes_a_directory_git_no_longer_lists() {
    let repo_dir = tempdir().expect("repo");
    let data_dir = tempdir().expect("data");
    init_git_repo(repo_dir.path());
    let wt = data_dir.path().join("worktrees").join("stale-orphan");
    let wt_str = wt.to_string_lossy().into_owned();
    git_out(
        repo_dir.path(),
        &["worktree", "add", "--detach", "--", &wt_str],
    );
    let admin = repo_dir
        .path()
        .join(".git")
        .join("worktrees")
        .join("stale-orphan");
    fs::remove_dir_all(&admin).expect("drop the registration");
    git_out(repo_dir.path(), &["worktree", "prune"]);
    assert!(
        !git_out(repo_dir.path(), &["worktree", "list", "--porcelain"]).contains("stale-orphan"),
        "precondition: Git no longer lists the directory"
    );

    let cleanup = cleanup_orphaned_worktrees_sync(data_dir.path());
    assert!(cleanup.failures.is_empty(), "{:?}", cleanup.failures);
    assert_eq!(cleanup.cleaned, 1);
    assert!(!wt.exists());
}

/// INFRA-07c: when Git removed the worktree (and with it the directory) but the branch could not
/// be deleted, nothing under the data directory points to the leftover any more. The failure says
/// it will not be checked again, so the app can tell the user.
#[test]
fn startup_orphan_cleanup_marks_a_branch_left_after_the_worktree_was_removed() {
    let repo_dir = tempdir().expect("repo");
    let data_dir = tempdir().expect("data");
    init_git_repo(repo_dir.path());
    let wt = data_dir.path().join("worktrees").join("branch-left");
    let wt_str = wt.to_string_lossy().into_owned();
    git_out(
        repo_dir.path(),
        &["worktree", "add", "--detach", "--", &wt_str],
    );
    // The cleanup deletes `noexp/<dir>` for a detached worktree; checked out in the main working
    // tree, Git refuses to delete it.
    git_out(
        repo_dir.path(),
        &["checkout", "-q", "-b", "noexp/branch-left"],
    );

    let cleanup = cleanup_orphaned_worktrees_sync(data_dir.path());
    let steps: Vec<WorktreeCleanupStep> = cleanup.failures.iter().map(|f| f.step).collect();
    assert_eq!(
        steps,
        [WorktreeCleanupStep::BranchDelete],
        "{:?}",
        cleanup.failures
    );
    assert!(!wt.exists(), "Git removed the worktree directory");
    assert!(
        !cleanup.failures[0].checked_again_at_next_start,
        "{:?}",
        cleanup.failures
    );
    assert_eq!(
        cleanup.failures[0].branch.as_deref(),
        Some("noexp/branch-left")
    );
}

/// INFRA-07b: when the worktree directory is already gone, the "still registered" check used to
/// read the directory's `.git` file, found nothing and reported success while Git still had the
/// (locked) worktree registered. The check now asks `git worktree list --porcelain`.
#[tokio::test]
async fn remove_worktree_reports_a_registration_left_after_the_directory_was_already_gone() {
    let repo_dir = tempdir().expect("repo");
    let data_dir = tempdir().expect("data");
    init_git_repo(repo_dir.path());
    let host = LocalWorkspaceHost::with_data_dir(data_dir.path().to_path_buf());
    let repo_str = repo_dir.path().to_string_lossy().into_owned();
    let wt_parent = data_dir
        .path()
        .join("worktrees")
        .to_string_lossy()
        .into_owned();
    let (wt, _branch) = host
        .create_worktree_in(&repo_str, "noexp/gone-locked", Some(&wt_parent), None)
        .await
        .expect("create");
    git_out(repo_dir.path(), &["worktree", "lock", "--", &wt]);
    fs::remove_dir_all(&wt).expect("remove the worktree directory first");

    let err = host
        .remove_worktree(&repo_str, &wt, None)
        .await
        .expect_err("a worktree Git still lists must not be reported as removed");
    assert_eq!(err.code(), "GIT-026", "{err:?}");
    assert!(
        git_out(repo_dir.path(), &["worktree", "list", "--porcelain"]).contains("gone-locked"),
        "precondition: the locked worktree really is still registered"
    );
}

/// INFRA-07b: removing a worktree whose directory is already gone and that Git no longer keeps
/// after `prune` succeeds.
#[tokio::test]
async fn remove_worktree_succeeds_when_the_directory_was_gone_and_prune_drops_it() {
    let repo_dir = tempdir().expect("repo");
    let data_dir = tempdir().expect("data");
    init_git_repo(repo_dir.path());
    let host = LocalWorkspaceHost::with_data_dir(data_dir.path().to_path_buf());
    let repo_str = repo_dir.path().to_string_lossy().into_owned();
    let wt_parent = data_dir
        .path()
        .join("worktrees")
        .to_string_lossy()
        .into_owned();
    let (wt, branch) = host
        .create_worktree_in(&repo_str, "noexp/gone-unlocked", Some(&wt_parent), None)
        .await
        .expect("create");
    fs::remove_dir_all(&wt).expect("remove the worktree directory first");

    host.remove_worktree(&repo_str, &wt, Some(&branch))
        .await
        .expect("a worktree prune drops is removed");
    assert!(
        !git_out(repo_dir.path(), &["worktree", "list", "--porcelain"]).contains("gone-unlocked")
    );
    assert!(git_out(repo_dir.path(), &["branch", "--list", &branch])
        .trim()
        .is_empty());
}
