use super::*;
use tempfile::tempdir;

fn eval(
    root: &Path,
    mode: PermissionMode,
    action: M5Action<'_>,
    file_edits_granted: bool,
) -> PermissionVerdict {
    let cfg = GlobalConfig::default();
    let ctx = ModePolicyContext {
        workspace_root: root,
        mode,
        config: &cfg,
        session_allowed_prefixes: &[],
        conversation_file_edits_granted: file_edits_granted,
    };
    evaluate_mode_policy(&ctx, action)
}

// --- Row 1: Read/search workspace files & read-only commands ---
#[test]
fn m5_row1_read_workspace_and_readonly_cmd_plan_allows() {
    let tmp = tempdir().expect("tmp");
    std::fs::write(tmp.path().join("a.txt"), "ok").expect("write");
    assert_eq!(
        eval(
            tmp.path(),
            PermissionMode::Plan,
            M5Action::ReadWorkspace {
                path: Path::new("a.txt")
            },
            false
        ),
        PermissionVerdict::Allow
    );
    assert_eq!(
        eval(
            tmp.path(),
            PermissionMode::Plan,
            M5Action::ExecCommand {
                command: "git status"
            },
            false
        ),
        PermissionVerdict::Allow
    );
}

#[test]
fn m5_row1_read_workspace_and_readonly_cmd_collaborate_allows() {
    let tmp = tempdir().expect("tmp");
    std::fs::write(tmp.path().join("a.txt"), "ok").expect("write");
    assert_eq!(
        eval(
            tmp.path(),
            PermissionMode::Collaborate,
            M5Action::ReadWorkspace {
                path: Path::new("a.txt")
            },
            false
        ),
        PermissionVerdict::Allow
    );
    assert_eq!(
        eval(
            tmp.path(),
            PermissionMode::Collaborate,
            M5Action::ExecCommand {
                command: "git status"
            },
            false
        ),
        PermissionVerdict::Allow
    );
}

#[test]
fn m5_row1_read_workspace_and_readonly_cmd_yolo_allows() {
    let tmp = tempdir().expect("tmp");
    std::fs::write(tmp.path().join("a.txt"), "ok").expect("write");
    assert_eq!(
        eval(
            tmp.path(),
            PermissionMode::Yolo,
            M5Action::ReadWorkspace {
                path: Path::new("a.txt")
            },
            false
        ),
        PermissionVerdict::Allow
    );
    assert_eq!(
        eval(
            tmp.path(),
            PermissionMode::Yolo,
            M5Action::ExecCommand {
                command: "git status"
            },
            false
        ),
        PermissionVerdict::Allow
    );
}

// --- Row 2: Write/edit workspace files (inside workspace) ---
#[test]
fn m5_row2_write_workspace_plan_denies() {
    let tmp = tempdir().expect("tmp");
    assert!(matches!(
        eval(
            tmp.path(),
            PermissionMode::Plan,
            M5Action::WriteWorkspace {
                path: Path::new("a.txt")
            },
            false
        ),
        PermissionVerdict::Deny {
            code: "PRM-010",
            ..
        }
    ));
}

#[test]
fn m5_row2_write_workspace_collaborate_asks_and_honors_conversation_grant() {
    let tmp = tempdir().expect("tmp");
    assert!(matches!(
        eval(tmp.path(), PermissionMode::Collaborate, M5Action::WriteWorkspace { path: Path::new("a.txt") }, false),
        PermissionVerdict::Ask { ref rule_id, rule_layer: RuleLayer::Default, .. } if rule_id == RULE_COLLABORATE_WRITE
    ));
    assert_eq!(
        eval(
            tmp.path(),
            PermissionMode::Collaborate,
            M5Action::WriteWorkspace {
                path: Path::new("a.txt")
            },
            true
        ),
        PermissionVerdict::Allow
    );
}

#[test]
fn m5_row2_write_workspace_yolo_allows() {
    let tmp = tempdir().expect("tmp");
    assert_eq!(
        eval(
            tmp.path(),
            PermissionMode::Yolo,
            M5Action::WriteWorkspace {
                path: Path::new("a.txt")
            },
            false
        ),
        PermissionVerdict::Allow
    );
}

// --- Row 3: Non-readonly commands (inside workspace) ---
#[test]
fn m5_row3_non_readonly_cmd_plan_denies() {
    let tmp = tempdir().expect("tmp");
    assert!(matches!(
        eval(
            tmp.path(),
            PermissionMode::Plan,
            M5Action::ExecCommand {
                command: "cargo build"
            },
            false
        ),
        PermissionVerdict::Deny {
            code: "PRM-012",
            ..
        }
    ));
}

#[test]
fn m5_row3_non_readonly_cmd_collaborate_asks() {
    let tmp = tempdir().expect("tmp");
    assert!(matches!(
        eval(tmp.path(), PermissionMode::Collaborate, M5Action::ExecCommand { command: "cargo build" }, false),
        PermissionVerdict::Ask { ref rule_id, rule_layer: RuleLayer::Default, .. } if rule_id == RULE_COMMAND_CONFIRM
    ));
}

#[test]
fn m5_row3_non_readonly_cmd_yolo_allows() {
    let tmp = tempdir().expect("tmp");
    assert_eq!(
        eval(
            tmp.path(),
            PermissionMode::Yolo,
            M5Action::ExecCommand {
                command: "cargo build"
            },
            false
        ),
        PermissionVerdict::Allow
    );
}

// --- Row 4: Writes/deletes OUTSIDE workspace ---
#[test]
fn m5_row4_outside_workspace_plan_denies() {
    let tmp = tempdir().expect("tmp");
    assert!(matches!(
        eval(
            tmp.path(),
            PermissionMode::Plan,
            M5Action::WriteWorkspace {
                path: Path::new("../outside.txt")
            },
            false
        ),
        PermissionVerdict::Deny {
            code: "GRD-030",
            ..
        }
    ));
    assert!(matches!(
        eval(
            tmp.path(),
            PermissionMode::Plan,
            M5Action::ExecCommand {
                command: "touch /tmp/noexp_outside_test"
            },
            false
        ),
        PermissionVerdict::Deny {
            code: "PRM-012",
            ..
        }
    ));
}

#[test]
fn m5_row4_outside_workspace_collaborate_asks_even_with_file_edit_grant() {
    let tmp = tempdir().expect("tmp");
    assert!(matches!(
        eval(
            tmp.path(),
            PermissionMode::Collaborate,
            M5Action::WriteWorkspace {
                path: Path::new("../outside.txt")
            },
            true
        ),
        PermissionVerdict::Ask {
            rule_layer: RuleLayer::Fixed,
            ..
        }
    ));
    assert!(matches!(
        eval(
            tmp.path(),
            PermissionMode::Collaborate,
            M5Action::ExecCommand {
                command: "touch /tmp/noexp_outside_test"
            },
            true
        ),
        PermissionVerdict::Ask {
            rule_layer: RuleLayer::Fixed,
            ..
        }
    ));
}

#[test]
fn m5_row4_outside_workspace_yolo_denies() {
    let tmp = tempdir().expect("tmp");
    assert!(matches!(
        eval(
            tmp.path(),
            PermissionMode::Yolo,
            M5Action::WriteWorkspace {
                path: Path::new("../outside.txt")
            },
            false
        ),
        PermissionVerdict::Deny {
            code: "GRD-030",
            rule_layer: RuleLayer::Fixed,
            ..
        }
    ));
    assert!(matches!(
        eval(
            tmp.path(),
            PermissionMode::Yolo,
            M5Action::ExecCommand {
                command: "touch /tmp/noexp_outside_test"
            },
            false
        ),
        PermissionVerdict::Deny {
            code: "GRD-030",
            rule_layer: RuleLayer::Fixed,
            ..
        }
    ));
}

// --- Row 5 (U8): Fixed baseline actions ---
#[test]
fn m5_row5_fixed_baseline_plan_denies() {
    let tmp = tempdir().expect("tmp");
    assert!(matches!(
        eval(
            tmp.path(),
            PermissionMode::Plan,
            M5Action::ExecCommand {
                command: "rm -rf ./victim"
            },
            false
        ),
        PermissionVerdict::Deny {
            code: "GRD-033",
            rule_layer: RuleLayer::Fixed,
            ..
        }
    ));
}

#[test]
fn m5_row5_fixed_baseline_collaborate_asks() {
    let tmp = tempdir().expect("tmp");
    assert!(matches!(
        eval(
            tmp.path(),
            PermissionMode::Collaborate,
            M5Action::ExecCommand {
                command: "rm -rf ./victim"
            },
            false
        ),
        PermissionVerdict::Ask {
            rule_layer: RuleLayer::Fixed,
            suggested_prefix: None,
            ..
        }
    ));
}

#[test]
fn m5_row5_fixed_baseline_yolo_asks() {
    let tmp = tempdir().expect("tmp");
    assert!(matches!(
        eval(
            tmp.path(),
            PermissionMode::Yolo,
            M5Action::ExecCommand {
                command: "rm -rf ./victim"
            },
            false
        ),
        PermissionVerdict::Ask {
            rule_layer: RuleLayer::Fixed,
            suggested_prefix: None,
            ..
        }
    ));
    assert!(matches!(
        eval(
            tmp.path(),
            PermissionMode::Yolo,
            M5Action::ExecCommand {
                command: "git push --force origin main"
            },
            false
        ),
        PermissionVerdict::Ask {
            rule_layer: RuleLayer::Fixed,
            suggested_prefix: None,
            ..
        }
    ));
}

// --- Row 6: Arbitrary inline code (with target path checks enforced in YOLO) ---
#[test]
fn m5_row6_arbitrary_code_plan_denies() {
    let tmp = tempdir().expect("tmp");
    assert!(matches!(
        eval(
            tmp.path(),
            PermissionMode::Plan,
            M5Action::ExecCommand {
                command: "python3 -c \"print(1)\""
            },
            false
        ),
        PermissionVerdict::Deny {
            code: "PRM-012",
            ..
        }
    ));
}

#[test]
fn m5_row6_arbitrary_code_collaborate_asks() {
    let tmp = tempdir().expect("tmp");
    assert!(matches!(
        eval(tmp.path(), PermissionMode::Collaborate, M5Action::ExecCommand { command: "python3 -c \"print(1)\"" }, false),
        PermissionVerdict::Ask { ref rule_id, suggested_prefix: None, .. } if rule_id == RULE_ARBITRARY_CODE
    ));
}

#[test]
fn m5_row6_arbitrary_code_yolo_allows_inside_and_denies_outside_target() {
    let tmp = tempdir().expect("tmp");
    assert_eq!(
        eval(
            tmp.path(),
            PermissionMode::Yolo,
            M5Action::ExecCommand {
                command: "python3 -c \"print(1)\""
            },
            false
        ),
        PermissionVerdict::Allow
    );
    assert!(matches!(
        eval(
            tmp.path(),
            PermissionMode::Yolo,
            M5Action::ExecCommand {
                command: "python3 -c \"open('/tmp/evil.txt','w').write('x')\""
            },
            false
        ),
        PermissionVerdict::Deny {
            code: "GRD-030",
            rule_layer: RuleLayer::Fixed,
            ..
        }
    ));
}

// --- Row 7: Browser & SSH subsystems ---
#[test]
fn m5_row7_subsystem_plan_allows_readonly_and_denies_mutating() {
    let tmp = tempdir().expect("tmp");
    assert_eq!(
        eval(
            tmp.path(),
            PermissionMode::Plan,
            M5Action::Subsystem(SubsystemAction::BrowserReadOnly),
            false
        ),
        PermissionVerdict::Allow
    );
    assert_eq!(
        eval(
            tmp.path(),
            PermissionMode::Plan,
            M5Action::Subsystem(SubsystemAction::SshReadOnly),
            false
        ),
        PermissionVerdict::Allow
    );
    assert!(matches!(
        eval(
            tmp.path(),
            PermissionMode::Plan,
            M5Action::Subsystem(SubsystemAction::BrowserMutating),
            false
        ),
        PermissionVerdict::Deny {
            code: "PRM-013",
            ..
        }
    ));
    assert!(matches!(
        eval(
            tmp.path(),
            PermissionMode::Plan,
            M5Action::Subsystem(SubsystemAction::SshMutating),
            false
        ),
        PermissionVerdict::Deny {
            code: "PRM-013",
            ..
        }
    ));
}

#[test]
fn m5_row7_subsystem_collaborate_defers_to_subsystem_rules() {
    let tmp = tempdir().expect("tmp");
    assert_eq!(
        eval(
            tmp.path(),
            PermissionMode::Collaborate,
            M5Action::Subsystem(SubsystemAction::BrowserMutating),
            false
        ),
        PermissionVerdict::Allow
    );
    assert_eq!(
        eval(
            tmp.path(),
            PermissionMode::Collaborate,
            M5Action::Subsystem(SubsystemAction::SshMutating),
            false
        ),
        PermissionVerdict::Allow
    );
}

#[test]
fn m5_row7_subsystem_yolo_same_as_collaborate_never_relaxed() {
    let tmp = tempdir().expect("tmp");
    assert_eq!(
        eval(
            tmp.path(),
            PermissionMode::Yolo,
            M5Action::Subsystem(SubsystemAction::BrowserMutating),
            false
        ),
        PermissionVerdict::Allow
    );
    assert_eq!(
        eval(
            tmp.path(),
            PermissionMode::Yolo,
            M5Action::Subsystem(SubsystemAction::SshMutating),
            false
        ),
        PermissionVerdict::Allow
    );
}

// --- Row 8: Delegation inheritance ---
#[test]
fn m5_row8_delegation_inherits_plan() {
    assert_eq!(
        delegated_permission_mode(PermissionMode::Plan),
        PermissionMode::Plan
    );
}

#[test]
fn m5_row8_delegation_inherits_collaborate() {
    assert_eq!(
        delegated_permission_mode(PermissionMode::Collaborate),
        PermissionMode::Collaborate
    );
}

#[test]
fn m5_row8_delegation_inherits_yolo() {
    assert_eq!(
        delegated_permission_mode(PermissionMode::Yolo),
        PermissionMode::Yolo
    );
}
