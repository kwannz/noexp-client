//! 职责：PE10-HUNKS-01 验证混合换行、无末尾换行及块行号漂移。
//! 边界与依赖：真实临时 Git 仓库，执行生产 structured_diff/review_hunk。
//! 核心不变量：逐块接受或拒绝的工作区与索引逐字节等于独立构造的期望文本。

use drivers::workspace_git::{hunks::review_hunk, structured_diff};
use kernel::HunkDecision;
use proptest::prelude::*;

fn git(root: &std::path::Path, args: &[&str]) -> Vec<u8> {
    let output = std::process::Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

async fn check(crlf: Vec<bool>, inserted: usize, final_newline: bool) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "--quiet"]);
    git(root, &["config", "core.autocrlf", "false"]);
    let lines: Vec<_> = (0..32)
        .map(|i| {
            format!(
                "中文行 {i}{}",
                if i == 31 && !final_newline {
                    ""
                } else if crlf[i % crlf.len()] {
                    "\r\n"
                } else {
                    "\n"
                }
            )
        })
        .collect();
    let before = lines.concat();
    std::fs::write(root.join("file.txt"), &before).unwrap();
    git(root, &["add", "file.txt"]);
    git(
        root,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@local",
            "commit",
            "-qm",
            "base",
        ],
    );
    let first_edit = format!(
        "{}{}{}",
        lines[..3].concat(),
        "插入👩‍💻\n".repeat(inserted),
        lines[3..].concat()
    );
    let second_edit = first_edit.replace(
        &lines[29],
        &format!("变更{}", if crlf[29 % crlf.len()] { "\r\n" } else { "\n" }),
    );
    std::fs::write(root.join("file.txt"), &second_edit).unwrap();
    let cwd = root.to_str().unwrap();
    let diff = structured_diff(cwd, None, None, "conversation")
        .await
        .unwrap();
    assert_eq!(diff.files[0].hunks.len(), 2);
    let stale_second = diff.files[0].hunks[1].clone();
    let base = diff.base_ref.as_deref().unwrap();
    review_hunk(
        cwd,
        "file.txt",
        base,
        None,
        &diff.files[0].hunks[0],
        HunkDecision::Accept,
    )
    .await
    .unwrap();
    assert_eq!(git(root, &["show", ":file.txt"]), first_edit.as_bytes());
    review_hunk(
        cwd,
        "file.txt",
        base,
        None,
        &diff.files[0].hunks[0],
        HunkDecision::Reject,
    )
    .await
    .unwrap();
    let second_only = before.replace(
        &lines[29],
        &format!("变更{}", if crlf[29 % crlf.len()] { "\r\n" } else { "\n" }),
    );
    assert_eq!(
        std::fs::read(root.join("file.txt")).unwrap(),
        second_only.as_bytes()
    );
    assert!(review_hunk(
        cwd,
        "file.txt",
        base,
        None,
        &stale_second,
        HunkDecision::Reject
    )
    .await
    .is_err());
    assert_eq!(
        std::fs::read(root.join("file.txt")).unwrap(),
        second_only.as_bytes()
    );
    let refreshed = structured_diff(cwd, None, None, "conversation")
        .await
        .unwrap();
    review_hunk(
        cwd,
        "file.txt",
        base,
        None,
        &refreshed.files[0].hunks[0],
        HunkDecision::Reject,
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read(root.join("file.txt")).unwrap(),
        before.as_bytes()
    );
    assert_eq!(git(root, &["show", ":file.txt"]), first_edit.as_bytes());
}

#[tokio::test]
async fn mixed_endings_and_missing_final_newline_survive_partial_review() {
    check(vec![false, true, true], 3, false).await;
}

#[test]
fn arbitrary_line_endings_and_offsets_preserve_git_bytes() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    proptest::test_runner::TestRunner::new(ProptestConfig {
        cases: 64,
        failure_persistence: None,
        ..Default::default()
    })
    .run(
        &(
            prop::collection::vec(any::<bool>(), 1..16),
            1usize..8,
            any::<bool>(),
        ),
        |(endings, added, newline)| {
            runtime.block_on(check(endings, added, newline));
            Ok(())
        },
    )
    .unwrap();
}
