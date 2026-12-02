//! WS-01: a turn checkpoint in a freshly initialized repository (no commit yet) is a parentless
//! snapshot, but a repository whose HEAD cannot be read for any other reason must stay an error,
//! never be mistaken for "no commits yet". Real `git` in temporary directories.

use std::fs;
use std::path::Path;
use std::process::Command as StdCommand;

use drivers::resolve_git_binary;
use drivers::workspace_git::create_turn_checkpoint;
use tempfile::tempdir;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = StdCommand::new(resolve_git_binary())
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("run git in test");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn init_repo(dir: &Path) {
    git(dir, &["init"]);
    git(dir, &["config", "user.name", "noexp-test"]);
    git(dir, &["config", "user.email", "test@noexp.local"]);
    fs::write(dir.join("app.txt"), "v1\n").expect("write app.txt");
}

fn head_branch_ref_file(dir: &Path) -> std::path::PathBuf {
    let head_ref = git(dir, &["symbolic-ref", "HEAD"]);
    let git_dir = git(dir, &["rev-parse", "--absolute-git-dir"]);
    Path::new(&git_dir).join(head_ref)
}

#[tokio::test]
async fn unborn_repository_gets_a_parentless_checkpoint() {
    let dir = tempdir().expect("tempdir");
    init_repo(dir.path());
    let cwd = dir.path().to_string_lossy().to_string();

    let cp = create_turn_checkpoint("conv-unborn", &cwd, 1, "Turn 1")
        .await
        .expect("unborn repo must get a checkpoint");
    let parents = git(
        dir.path(),
        &["rev-list", "--parents", "-n1", &cp.snapshot_ref],
    );
    assert_eq!(
        parents.split_whitespace().count(),
        1,
        "snapshot must be parentless"
    );
}

#[tokio::test]
async fn corrupt_head_ref_is_an_error_not_an_unborn_repository() {
    let dir = tempdir().expect("tempdir");
    init_repo(dir.path());
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-m", "initial"]);
    fs::write(head_branch_ref_file(dir.path()), "not-a-sha\n").expect("corrupt branch ref");
    let cwd = dir.path().to_string_lossy().to_string();

    let result = create_turn_checkpoint("conv-corrupt", &cwd, 1, "Turn 1").await;
    let err = result.expect_err("corrupt HEAD must not be treated as an unborn repository");
    assert!(
        err.to_string().contains("HEAD"),
        "error must name HEAD: {err}"
    );
}

#[tokio::test]
async fn head_pointing_at_a_missing_commit_is_an_error() {
    let dir = tempdir().expect("tempdir");
    init_repo(dir.path());
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-m", "initial"]);
    fs::write(
        head_branch_ref_file(dir.path()),
        "1111111111111111111111111111111111111111\n",
    )
    .expect("point branch at a missing object");
    let cwd = dir.path().to_string_lossy().to_string();

    let err = create_turn_checkpoint("conv-missing", &cwd, 1, "Turn 1")
        .await
        .expect_err("HEAD at a missing commit must be an error");
    assert!(
        err.to_string().contains("HEAD"),
        "error must name HEAD: {err}"
    );
}
