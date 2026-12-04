use std::path::Path;

use core::guard::{evaluate_workspace_action, PermissionVerdict, WorkspaceAction};
use kernel::{GlobalConfig, PermissionMode};

#[test]
fn invalid_persisted_user_rules_deny_browser_ssh_and_plugin() {
    use core::guard::rules::evaluate_user_rules;
    use core::guard::user_rules::load_guard_policy_for_target;
    use core::guard::{assess_ssh_command_with_policy, evaluate_browser_risk_with_policy};
    use kernel::{BrowserAction, RiskCategory, UserGuardRule, UserRuleAction};

    let store = store::SqliteStore::open_in_memory().unwrap();
    store
        .save_user_guard_rule(&UserGuardRule {
            id: "invalid".into(),
            name: "invalid stored expression".into(),
            target: "all".into(),
            pattern: "[".into(),
            action: UserRuleAction::Deny,
            enabled: true,
            updated_at: String::new(),
        })
        .unwrap();
    let policy = load_guard_policy_for_target(&store, "ssh");
    for command in ["pwd", "rm -rf ./temporary"] {
        let finding = assess_ssh_command_with_policy("localhost", command, false, &policy);
        assert!(
            finding.is_some_and(|f| f.denied_by_policy),
            "I6: unreadable policy allowed {command}"
        );
    }
    let browser = evaluate_browser_risk_with_policy(
        &[BrowserAction::Navigate {
            url: "https://example.com".into(),
        }],
        None,
        None,
        &policy,
    );
    assert!(browser.denied_by_policy);
    let plugin = evaluate_user_rules(
        &policy,
        "mcp__test__read {}",
        None,
        None,
        &["MCP tool mcp__test__read".to_string()],
        RiskCategory::ExternalSubmit,
    );
    assert!(plugin.iter().any(|f| f.denied_by_policy));
}

#[test]
fn arbitrary_code_cannot_be_granted_a_session_prefix() {
    use core::guard::{is_safe_session_prefix, suggest_command_prefix};

    for prefix in [
        "node:*",
        "node -e:*",
        "python3 -c:*",
        "perl -e:*",
        "ruby -e:*",
        "osascript -e:*",
        "deno eval:*",
        "npx tool:*",
        "pnpm dlx:*",
        "npm exec:*",
        "pnpm run:*",
        "pnpm x:*",
        "env node:*",
        "xargs echo:*",
        "find .:*",
        "make build:*",
        "docker run:*",
        "ssh host:*",
        "curl url:*",
        "wget url:*",
        "cargo:*",
    ] {
        assert!(
            !is_safe_session_prefix(prefix),
            "I4: unsafe grant: {prefix}"
        );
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
            PermissionMode::Yolo,
            &GlobalConfig::default(),
            &[],
            WorkspaceAction::ExecCommand { command },
        );
        assert!(
            matches!(
                verdict,
                PermissionVerdict::Ask {
                    rule_layer: kernel::RuleLayer::Fixed,
                    suggested_prefix: None,
                    ..
                }
            ),
            "I2 / U8: destructive find must require Fixed Ask in YOLO: {command}: {verdict:?}"
        );
        let plan_verdict = evaluate_workspace_action(
            Path::new("."),
            PermissionMode::Plan,
            &GlobalConfig::default(),
            &[],
            WorkspaceAction::ExecCommand { command },
        );
        assert!(
            matches!(
                plan_verdict,
                PermissionVerdict::Deny {
                    code: "GRD-033",
                    ..
                }
            ),
            "I2 / U8: destructive find must be denied in Plan: {command}: {plan_verdict:?}"
        );
    }
}
