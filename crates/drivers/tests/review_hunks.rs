//! 职责：用真实 Git 工作区验证逐块接受、拒绝与失效选择。
//! 边界与依赖：只写临时仓库，直接执行生产差异和逐块操作代码。
//! 核心不变量：只改选中块，其他变更和用户索引均保持预期内容。

use drivers::workspace_git::{hunks::review_hunk, structured_diff};
use kernel::HunkDecision;

fn git(cwd: &std::path::Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .current_dir(cwd)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[tokio::test]
async fn accept_stages_one_hunk_and_reject_preserves_the_other_and_index() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    git(root, &["init", "--quiet"]);
    let before = (0..24).map(|i| format!("line {i}\n")).collect::<String>();
    std::fs::write(root.join("a.txt"), &before).unwrap();
    git(root, &["add", "a.txt"]);
    git(
        root,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@local",
            "commit",
            "--quiet",
            "-m",
            "base",
        ],
    );
    let after = before
        .replace("line 2\n", "first edit\n")
        .replace("line 20\n", "second edit\n");
    std::fs::write(root.join("a.txt"), &after).unwrap();
    let diff = structured_diff(root.to_str().unwrap(), None, None, "conversation")
        .await
        .unwrap();
    let hunks = &diff.files[0].hunks;
    assert_eq!(hunks.len(), 2);
    let base = diff.base_ref.as_deref().unwrap();
    review_hunk(
        root.to_str().unwrap(),
        "a.txt",
        base,
        None,
        &hunks[0],
        HunkDecision::Accept,
    )
    .await
    .unwrap();
    let staged = git(root, &["show", ":a.txt"]);
    assert_eq!(staged, before.replace("line 2\n", "first edit\n"));
    review_hunk(
        root.to_str().unwrap(),
        "a.txt",
        base,
        None,
        &hunks[1],
        HunkDecision::Reject,
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), staged);
    assert_eq!(git(root, &["show", ":a.txt"]), staged);
    assert!(review_hunk(
        root.to_str().unwrap(),
        "a.txt",
        base,
        None,
        &hunks[1],
        HunkDecision::Reject
    )
    .await
    .is_err());
}

#[tokio::test]
async fn new_file_hunk_and_no_newline_marker_are_applied_without_truncation() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    git(root, &["init", "--quiet"]);
    std::fs::write(root.join("new file.txt"), "no final newline").unwrap();
    let diff = structured_diff(root.to_str().unwrap(), None, None, "conversation")
        .await
        .unwrap();
    let hunk = &diff.files[0].hunks[0];
    review_hunk(
        root.to_str().unwrap(),
        "new file.txt",
        diff.base_ref.as_deref().unwrap(),
        None,
        hunk,
        HunkDecision::Accept,
    )
    .await
    .unwrap();
    assert_eq!(git(root, &["show", ":new file.txt"]), "no final newline");
    review_hunk(
        root.to_str().unwrap(),
        "new file.txt",
        diff.base_ref.as_deref().unwrap(),
        None,
        hunk,
        HunkDecision::Reject,
    )
    .await
    .unwrap();
    assert!(!root.join("new file.txt").exists());
    assert_eq!(git(root, &["show", ":new file.txt"]), "no final newline");
}

#[tokio::test]
async fn rejecting_content_of_a_renamed_file_keeps_its_path_and_staged_rename() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    git(root, &["init", "--quiet"]);
    let before = (0..24).map(|i| format!("line {i}\n")).collect::<String>();
    std::fs::write(root.join("old.txt"), &before).unwrap();
    git(root, &["add", "."]);
    git(
        root,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@local",
            "commit",
            "--quiet",
            "-m",
            "base",
        ],
    );
    git(root, &["mv", "old.txt", "new.txt"]);
    std::fs::write(
        root.join("new.txt"),
        before.replace("line 5\n", "changed\n"),
    )
    .unwrap();
    let diff = structured_diff(root.to_str().unwrap(), None, None, "conversation")
        .await
        .unwrap();
    let file = diff.files.iter().find(|f| f.path == "new.txt").unwrap();
    review_hunk(
        root.to_str().unwrap(),
        "new.txt",
        diff.base_ref.as_deref().unwrap(),
        None,
        &file.hunks[0],
        HunkDecision::Reject,
    )
    .await
    .unwrap();
    assert!(!root.join("old.txt").exists());
    assert_eq!(
        std::fs::read_to_string(root.join("new.txt")).unwrap(),
        before
    );
    assert_eq!(git(root, &["show", ":new.txt"]), before);
}
