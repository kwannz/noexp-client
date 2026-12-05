//! 职责：验证真实目录枚举在读取时遵守预算，并把敏感或链接条目计入遍历量。
//! 边界与依赖：直接调用能力式工作区目录，使用隔离临时目录与 proptest。
//! 核心不变量：返回结果不越权，遍历量不超过预算，旧无限制入口保持完整且有序。
use core::guard::workspace_files::WorkspaceDirectory;
use proptest::test_runner::TestRunner;

#[test]
fn directory_budget_bounds_all_visited_entries() {
    TestRunner::default()
        .run(
            &(0_usize..24, 0_usize..24, 0_usize..64),
            |(visible, hidden, limit)| {
                let temp = tempfile::tempdir().unwrap();
                let root = dunce::canonicalize(temp.path()).unwrap();
                for index in 0..visible {
                    std::fs::write(root.join(format!("source-{index:02}.rs")), "source").unwrap();
                }
                for index in 0..hidden {
                    std::fs::write(root.join(format!(".env.{index}")), "private").unwrap();
                }
                let bounded = WorkspaceDirectory::open(&root, false)
                    .unwrap()
                    .entries_limited(None, &[], limit)
                    .unwrap();
                assert_eq!(bounded.visited, (visible + hidden).min(limit));
                assert_eq!(bounded.truncated, visible + hidden >= limit);
                assert!(bounded.entries.len() <= bounded.visited);
                assert!(bounded
                    .entries
                    .iter()
                    .all(|entry| entry.name.starts_with("source-")));
                assert!(bounded
                    .entries
                    .windows(2)
                    .all(|pair| pair[0].name < pair[1].name));
                let full = WorkspaceDirectory::open(&root, false)
                    .unwrap()
                    .entries(None, &[])
                    .unwrap();
                assert_eq!(full.len(), visible);
                assert!(bounded
                    .entries
                    .iter()
                    .all(|entry| full.iter().any(|item| item.rel_path == entry.rel_path)));
                if !bounded.truncated {
                    assert_eq!(bounded.entries.len(), full.len());
                }
                Ok(())
            },
        )
        .unwrap();
}

#[cfg(unix)]
#[test]
fn symbolic_links_consume_budget_without_becoming_targets() {
    let temp = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(temp.path()).unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("private.txt"), "private").unwrap();
    for index in 0..8 {
        std::os::unix::fs::symlink(outside.path(), root.join(format!("link-{index}"))).unwrap();
    }
    let listing = WorkspaceDirectory::open(&root, false)
        .unwrap()
        .entries_limited(None, &[], 3)
        .unwrap();
    assert_eq!(listing.visited, 3);
    assert!(listing.truncated);
    assert!(listing.entries.is_empty());
}
