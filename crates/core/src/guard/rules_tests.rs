use kernel::{BrowserAction, RiskCategory, RuleLayer};

use super::*;

#[test]
fn r10_fixed_rules_reject_exceptions_while_default_rules_allow_scoped_exceptions() {
    let mut policy = GuardPolicy::default();

    // Runtime invariant: Fixed rules MUST reject exceptions with GRD-006.
    let fixed_err = policy
        .add_exception("floor_payment_keyword", "shop.example.com")
        .expect_err("fixed payment rule must reject exception");
    assert_eq!(fixed_err.code(), "GRD-006");

    let fixed_ssh_err = policy
        .add_exception("floor_ssh_destructive_fs", "prod-01")
        .expect_err("fixed SSH destructive rule must reject exception");
    assert_eq!(fixed_ssh_err.code(), "GRD-006");

    // Default rules allow scoped host exceptions.
    policy
        .add_exception("default_external_submit_keyword", "internal.example.com")
        .expect("default rule exception succeeds");

    let publish_action = [BrowserAction::Click {
        selector: "button:has-text('Publish')".to_string(),
    }];

    // Exempted host passes
    let exempt_res = evaluate_browser_risk_with_policy(
        &publish_action,
        Some("https://docs.internal.example.com/editor"),
        None,
        &policy,
    );
    assert!(!exempt_res.requires_approval);

    // Unrelated host still requires confirmation
    let other_res = evaluate_browser_risk_with_policy(
        &publish_action,
        Some("https://public.blog.org/editor"),
        None,
        &policy,
    );
    assert!(other_res.requires_approval);
    let finding = other_res.finding.expect("finding");
    assert_eq!(finding.rule_layer, RuleLayer::Default);
    assert_eq!(finding.matched_rule, "default_external_submit_keyword");

    // Reset restores defaults
    policy = GuardPolicy::default();
    let after_reset = evaluate_browser_risk_with_policy(
        &publish_action,
        Some("https://docs.internal.example.com/editor"),
        None,
        &policy,
    );
    assert!(after_reset.requires_approval);
}

#[test]
fn r10_user_rules_only_support_ask_or_deny_and_enforce_scoped_policy() {
    let mut policy = GuardPolicy::default();
    policy
        .add_user_rule(UserRule {
            id: "custom_block_prod_env".to_string(),
            pattern: r"(?i)cat\s+/srv/secrets".to_string(),
            scope_host: Some("prod-01".to_string()),
            action: UserRuleAction::Deny,
            description: "Never read production secrets directory".to_string(),
        })
        .expect("add custom deny rule");

    let denied =
        assess_ssh_command_with_policy("prod-01", "cat /srv/secrets/app.env", false, &policy)
            .expect("custom deny must fire on prod-01");
    assert_eq!(denied.rule_layer, RuleLayer::Custom);
    assert!(denied.denied_by_policy);
    assert_eq!(denied.matched_rule, "custom_block_prod_env");

    // Does not trigger on out-of-scope host
    assert!(assess_ssh_command_with_policy(
        "staging-01",
        "cat /srv/secrets/app.env",
        false,
        &policy
    )
    .is_none());
}

#[test]
fn r10_fixes_cjk_submit_substring_false_positives_while_catching_real_submits() {
    // Non-hit cases (false positives that previously fired):
    let passive = assess_browser_actions(
        &[BrowserAction::Snapshot {
            max_chars: Some(2000),
        }],
        Some("https://git.example.com/repo"),
        Some("最近提交记录：修复登录问题；发布时间 2026-12-01，已发布 v2.0 版本。"),
    );
    assert!(
        passive.is_none(),
        "passive CJK page text must not false-positive: {passive:?}"
    );

    let search_fill = assess_browser_actions(
        &[BrowserAction::Fill {
            selector: "input[name='q']".to_string(),
            value: "如何查看 git 提交记录与版本发布说明".to_string(),
        }],
        Some("https://docs.example.com/search"),
        None,
    );
    assert!(
        search_fill.is_none(),
        "CJK search fill must not false-positive: {search_fill:?}"
    );

    let nav_click = assess_browser_actions(
        &[BrowserAction::Click {
            selector: "a:has-text('提交历史')".to_string(),
        }],
        Some("https://git.example.com/repo"),
        None,
    );
    assert!(
        nav_click.is_none(),
        "clicking '提交历史' must not false-positive: {nav_click:?}"
    );

    let release_notes_click = assess_browser_actions(
        &[BrowserAction::Click {
            selector: "button:has-text('发布日志')".to_string(),
        }],
        Some("https://docs.example.com/changelog"),
        None,
    );
    assert!(
        release_notes_click.is_none(),
        "clicking '发布日志' must not false-positive: {release_notes_click:?}"
    );

    // True-positive cases (MUST still be caught!):
    for real_submit in [
        "button:has-text('确认提交')",
        "button:has-text('提交')",
        "button:has-text('立即发布')",
        "button:has-text('发布')",
        "input[type='submit']",
    ] {
        let hit = assess_browser_actions(
            &[BrowserAction::Click {
                selector: real_submit.to_string(),
            }],
            Some("https://app.example.com/form"),
            None,
        )
        .unwrap_or_else(|| panic!("expected real submit to trigger confirmation: {real_submit}"));
        assert_eq!(hit.category, RiskCategory::ExternalSubmit);
        assert_eq!(hit.rule_layer, RuleLayer::Default);
    }
}

#[test]
fn r10_allows_dev_null_redirections_in_ssh_readonly_while_catching_real_file_writes() {
    let safe_dev_null_cmds = [
        "find /var/log -name '*.log' 2>/dev/null",
        "find /var/log -name '*.log' 2> /dev/null",
        "ls -la /opt/missing >/dev/null 2>&1",
        "grep -R 'ERROR' /var/log/app 1>/dev/null 2>/dev/null",
        "which nginx &>/dev/null",
        "stat /etc/hosts >> /dev/null",
        "cat /proc/meminfo 2>'/dev/null' | head -n 5",
    ];
    for cmd in safe_dev_null_cmds {
        assert!(
            assess_ssh_command("prod-01", cmd, true).is_none(),
            "expected /dev/null redirection to be allowed in read-only mode: {cmd}"
        );
    }

    let unsafe_redirections = [
        "echo ok > /tmp/status.txt",
        "find /var/log 2>/dev/null > /tmp/list.txt",
        "ls /var/log 2>/dev/null >> /tmp/append.txt",
        "cat /etc/hosts >/dev/null_fake",
        "uptime &>/tmp/out.log",
    ];
    for cmd in unsafe_redirections {
        let hit = assess_ssh_command("prod-01", cmd, true)
            .unwrap_or_else(|| panic!("expected real file redirection to be caught: {cmd}"));
        assert_eq!(hit.category, RiskCategory::HighRiskSsh);
        assert_eq!(hit.matched_rule, "default_ssh_readonly_redirection");
        assert_eq!(hit.rule_layer, RuleLayer::Default);
    }
}
