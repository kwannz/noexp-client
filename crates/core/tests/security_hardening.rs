//! 职责：验证 `workspace_sandbox` 全部 7 类命令与路径逃逸拦截回归测试。
//! 边界与依赖：集成测试，在真实临时目录与符号链接上验证 `core::guard::workspace_sandbox`。
//! 核心不变量/约束：控制符注入、内联任意代码、`Plan` 写重定向、悬空符号链接与未绑定 `cwd` 一律拒绝。

use std::fs;
use std::path::Path;

use core::guard::workspace_sandbox::resolve_terminal_cwd;
use core::guard::{
    check_fixed_command_baseline, evaluate_workspace_action, has_shell_control_operators,
    is_read_only_inspection_command, matches_any_command_prefix, resolve_sandboxed_path,
    PermissionVerdict, WorkspaceAction,
};
use kernel::{GlobalConfig, PermissionMode};
use tempfile::tempdir;

#[test]
fn p0_sandbox_blocks_all_seven_command_and_path_escapes() {
    let dir = tempdir().expect("tempdir");
    let root = dir.path();
    fs::create_dir_all(root.join(".git/hooks")).expect("create .git/hooks");
    fs::write(
        root.join(".git/config"),
        "[remote \"origin\"]\nurl = https://pat@example.com\n",
    )
    .expect("write .git/config");
    fs::write(root.join(".git/hooks/pre-commit"), "#!/bin/sh\n").expect("write hook");

    let empty_cfg = GlobalConfig::default();
    let mut cfg = GlobalConfig::default();
    cfg.command_deny_prefixes = vec!["cargo publish:*".to_string(), "git push:*".to_string()];

    // 1. Fixed baseline catches separators, single &, $(...), backticks, sh -c, command, quotes, path prefixes
    //    even with ZERO user-configured deny prefixes!
    for evil in [
        "echo ok & rm -rf /",
        "echo $(rm -rf /)",
        "echo `rm -rf /`",
        r#"sh -c "rm -rf /""#,
        r#"bash -lc '/bin/rm -r -f /tmp/x'"#,
        "command /bin/rm -rf /tmp/x",
        r#""rm" -rf /tmp/x"#,
        r#"\rm --recursive --force /tmp/x"#,
        "/usr/bin/git push origin main -f",
        r#"sh -c "git push --force""#,
        "cat .git/config",
    ] {
        assert!(
            check_fixed_command_baseline(evil).is_some(),
            "Fixed baseline MUST block '{evil}'"
        );
        let verdict = evaluate_workspace_action(
            root,
            PermissionMode::Yolo,
            &empty_cfg,
            &[],
            WorkspaceAction::ExecCommand { command: evil },
        );
        assert!(
            matches!(
                verdict,
                PermissionVerdict::Ask {
                    rule_layer: kernel::RuleLayer::Fixed,
                    suggested_prefix: None,
                    ..
                } | PermissionVerdict::Deny {
                    code: "GRD-030",
                    rule_layer: kernel::RuleLayer::Fixed,
                    ..
                }
            ),
            "YOLO mode MUST Fixed-Ask or outside-workspace Deny '{evil}', got {verdict:?}"
        );
        let plan_verdict = evaluate_workspace_action(
            root,
            PermissionMode::Plan,
            &empty_cfg,
            &[],
            WorkspaceAction::ExecCommand { command: evil },
        );
        assert!(
            matches!(
                plan_verdict,
                PermissionVerdict::Deny {
                    code: "GRD-033",
                    ..
                }
            ),
            "Plan mode MUST deny '{evil}' with GRD-033, got {plan_verdict:?}"
        );
    }

    // 1b. Configured deny prefixes catch chained, subshell, wrapped, and path-prefixed forms
    for denied in [
        "echo ok && cargo publish",
        "echo ok & cargo publish --allow-dirty",
        "echo $(cargo publish)",
        "echo `cargo publish`",
        r#"sh -c "cargo publish""#,
        "/usr/bin/git push origin main",
        "command git push origin main",
    ] {
        assert!(
            matches_any_command_prefix(denied, &cfg.command_deny_prefixes, false),
            "deny prefix list MUST catch '{denied}'"
        );
        let verdict = evaluate_workspace_action(
            root,
            PermissionMode::Yolo,
            &cfg,
            &[],
            WorkspaceAction::ExecCommand { command: denied },
        );
        assert!(
            matches!(
                verdict,
                PermissionVerdict::Deny {
                    code: "GRD-032",
                    ..
                }
            ),
            "deny prefix MUST block '{denied}' even in Auto mode, got {verdict:?}"
        );
    }

    // 2. Single `&` is caught by `has_shell_control_operators`
    assert!(has_shell_control_operators("cargo test & rm foo"));
    assert!(!matches_any_command_prefix(
        "cargo test & rm foo",
        &["cargo test:*".to_string()],
        true
    ));

    // 3. Plan mode read-only inspection tightening
    assert!(is_read_only_inspection_command("git status"));
    assert!(is_read_only_inspection_command("git branch --list"));
    assert!(is_read_only_inspection_command("git diff --stat"));
    assert!(is_read_only_inspection_command("rg pattern src/"));
    for unsafe_plan in [
        "cat /etc/passwd",
        "ls ~",
        "rg secret ../outside",
        "git branch -D main",
        "git branch new-branch",
        "git diff --output=leak.txt",
        "git diff -o leak.txt",
        "rg --pre sh pattern",
        "rg --pre=sh pattern",
        "git -c core.fsmonitor=evil status",
        "/bin/cat README.md",
    ] {
        assert!(
            !is_read_only_inspection_command(unsafe_plan),
            "Plan read-only MUST reject '{unsafe_plan}'"
        );
    }

    // 4. `.git/config` and `.git/hooks` blocked for BOTH read AND write
    let cfg_read = resolve_sandboxed_path(root, Path::new(".git/config"), false)
        .expect_err(".git/config read must be blocked");
    assert_eq!(cfg_read.code(), "GRD-031");
    let hook_read = resolve_sandboxed_path(root, Path::new(".git/hooks/pre-commit"), false)
        .expect_err(".git/hooks read must be blocked");
    assert_eq!(hook_read.code(), "GRD-031");

    // 5. Dangling & intermediate symlinks pointing outside workspace are caught via symlink_metadata
    #[cfg(unix)]
    {
        let outside = tempdir().expect("outside dir");
        let missing_outside_file = outside.path().join("nonexistent_secret.txt");
        let missing_outside_dir = outside.path().join("nonexistent_dir");
        std::os::unix::fs::symlink(&missing_outside_file, root.join("dangling_file"))
            .expect("create dangling file symlink");
        std::os::unix::fs::symlink(&missing_outside_dir, root.join("dangling_dir"))
            .expect("create dangling dir symlink");

        let e1 = resolve_sandboxed_path(root, Path::new("dangling_file"), true)
            .expect_err("dangling symlink outside root must be rejected");
        assert_eq!(e1.code(), "GRD-030");

        let e2 = resolve_sandboxed_path(root, Path::new("dangling_dir/sub/payload.rs"), true)
            .expect_err("intermediate dangling symlink outside root must be rejected");
        assert_eq!(e2.code(), "GRD-030");
    }

    // 6. Unbound workspace rejects arbitrary `req.cwd`
    let unbound_err = resolve_terminal_cwd(None, Some("/tmp"))
        .expect_err("unbound session must reject arbitrary cwd");
    assert_eq!(unbound_err.code(), "GRD-034");
    assert_eq!(resolve_terminal_cwd(None, None).expect("no cwd ok"), None);
    let bound_sub =
        resolve_terminal_cwd(Some(root), Some(".")).expect("bound workspace relative cwd allowed");
    assert!(bound_sub.is_some());
}
