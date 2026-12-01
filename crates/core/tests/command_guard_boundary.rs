use std::path::Path;

use core::guard::{evaluate_workspace_action, PermissionVerdict, WorkspaceAction};
use kernel::{GlobalConfig, PermissionMode};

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
