use std::path::Path;

use core::guard::{evaluate_workspace_action, PermissionVerdict, WorkspaceAction};
use kernel::{GlobalConfig, PermissionMode};

#[test]
fn arbitrary_code_cannot_be_granted_a_session_prefix() {
    use core::guard::{is_safe_session_prefix, suggest_command_prefix};

    for prefix in [
        "node:*", "node -e:*", "python3 -c:*", "perl -e:*", "ruby -e:*",
        "osascript -e:*", "deno eval:*", "npx tool:*", "pnpm dlx:*",
        "npm exec:*", "pnpm run:*", "pnpm x:*", "env node:*", "xargs echo:*",
        "find .:*", "make build:*", "docker run:*", "ssh host:*", "curl url:*",
        "wget url:*", "cargo:*",
    ] {
        assert!(!is_safe_session_prefix(prefix), "I4: unsafe grant: {prefix}");
    }
    assert_eq!(suggest_command_prefix("node -e '1'"), None);
    for prefix in ["cargo test:*", "git status:*", "pnpm check:*"] {
        assert!(is_safe_session_prefix(prefix), "safe subcommand: {prefix}");
    }
}

#[test]
fn find_delete_cannot_bypass_the_fixed_command_floor() {
    for command in [
        "find ./victim_dir -delete",
        "/usr/bin/find ./victim_dir -depth -delete",
        "env find ./victim_dir -type f -delete",
        "sh -c 'find ./victim_dir -delete'",
    ] {
        let verdict = evaluate_workspace_action(
            Path::new("."),
            PermissionMode::Auto,
            &GlobalConfig::default(),
            &[],
            WorkspaceAction::ExecCommand { command },
        );
        assert!(
            matches!(verdict, PermissionVerdict::Deny { code: "GRD-033", .. }),
            "I2: destructive find was allowed: {command}: {verdict:?}"
        );
    }
}
