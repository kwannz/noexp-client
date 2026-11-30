//! Section 6.10 persistent user-editable guardrail rules & default-rule exceptions.
//!
//! - User rules only support `UserRuleAction::Ask | UserRuleAction::Deny` (compiler-guaranteed).
//! - Exceptions targeting `RuleLayer::Fixed` rules are rejected at runtime (`GRD-010`).
//! - Persisted rules and exceptions are loaded live into `GuardPolicy` for browser, SSH, and
//!   plugin tool guardrails without restarting.
//! - Every rule mutation and factory reset is recorded in `run_trace` (Section 7.4 L675).

use chrono::Utc;
use uuid::Uuid;

use kernel::{
    AppError, AppResult, AskKind, ErrorClass, GuardRuleException, GuardRuleSummary,
    GuardRulesSnapshot, RiskCategory, RuleLayer, RunTraceEvent, Store, UserGuardRule,
    UserRuleAction,
};

use crate::guard::rules::{GuardPolicy, RiskFinding, UserRule, DEFAULT_RULE_IDS, FIXED_RULE_IDS};

pub const GUARD_RULES_TRACE_RUN_ID: &str = "guard-rules";
pub const GUARD_RULES_TRACE_CONV_ID: &str = "system";

pub fn rule_summary_for_id(id: &str, layer: RuleLayer) -> GuardRuleSummary {
    let category = if id.contains("payment") {
        RiskCategory::Payment
    } else if id.contains("captcha") {
        RiskCategory::CaptchaOr2fa
    } else if id.contains("delete") {
        RiskCategory::DeleteData
    } else if id.contains("ssh") {
        RiskCategory::HighRiskSsh
    } else if id.contains("send_comm") {
        RiskCategory::SendCommunication
    } else {
        RiskCategory::ExternalSubmit
    };
    GuardRuleSummary {
        id: id.to_string(),
        layer,
        category,
        description: id.replace('_', " "),
        editable: layer != RuleLayer::Fixed,
    }
}

/// Loads all persisted `user_guard_rules` and `guard_rule_exceptions` from `store` into a live
/// `GuardPolicy`, filtered by target (`"browser"`, `"ssh"`, `"plugin"`, or `"all"`).
pub fn load_guard_policy_for_target(store: &dyn Store, target: &str) -> GuardPolicy {
    let mut policy = GuardPolicy::default();

    match store.list_guard_rule_exceptions() {
        Ok(exceptions) => {
            for ex in exceptions {
                if let Err(err) = policy.add_exception(&ex.rule_id, &ex.scope) {
                    tracing::warn!(
                        module = "GRD",
                        code = %err.code(),
                        rule_id = %ex.rule_id,
                        scope = %ex.scope,
                        error = %err,
                        "Skipping invalid persisted guardrail exception"
                    );
                }
            }
        }
        Err(err) => {
            tracing::warn!(
                module = "GRD",
                code = "GRD-011",
                error = %err,
                "Failed to load guard_rule_exceptions from store; using default policy"
            );
        }
    }

    let wanted = target.trim().to_ascii_lowercase();
    match store.list_user_guard_rules() {
        Ok(rules) => {
            for rule in rules {
                if !rule.enabled || rule.pattern.trim().is_empty() {
                    continue;
                }
                let rule_target = rule.target.trim().to_ascii_lowercase();
                if rule_target.is_empty()
                    || rule_target == "all"
                    || rule_target == "*"
                    || rule_target == wanted
                {
                    policy.user_rules.push(UserRule {
                        id: rule.id,
                        pattern: rule.pattern,
                        scope_host: None,
                        action: rule.action,
                        description: if rule.name.trim().is_empty() {
                            "Custom user guardrail rule".to_string()
                        } else {
                            rule.name
                        },
                    });
                }
            }
        }
        Err(err) => {
            tracing::warn!(
                module = "GRD",
                code = "GRD-012",
                error = %err,
                "Failed to load user_guard_rules from store; using default policy"
            );
        }
    }

    policy
}

/// Evaluates persisted user rules (and fixed safety checks) against a plugin tool invocation
/// (`plugin.<plugin_id>.<tool_name>`, Section 6.9 #5 / 6.10).
pub fn assess_plugin_tool_with_store(
    store: &dyn Store,
    plugin_id: &str,
    tool_name: &str,
    args_json: &str,
) -> Option<RiskFinding> {
    let policy = load_guard_policy_for_target(store, "plugin");
    let haystack = format!("plugin.{plugin_id}.{tool_name} {args_json}").to_ascii_lowercase();
    for rule in &policy.user_rules {
        let needle = rule.pattern.trim().to_ascii_lowercase();
        if needle.is_empty() {
            continue;
        }
        if haystack.contains(&needle) {
            let denied = rule.action == UserRuleAction::Deny;
            return Some(RiskFinding {
                category: RiskCategory::ExternalSubmit,
                kind: AskKind::GuardAction,
                matched_rule: rule.id.clone(),
                rule_layer: RuleLayer::Custom,
                denied_by_policy: denied,
                summary: if denied {
                    format!(
                        "Blocked plugin tool 'plugin.{plugin_id}.{tool_name}' by user rule '{}'",
                        rule.description
                    )
                } else {
                    format!(
                        "User rule '{}' requires confirmation before running 'plugin.{plugin_id}.{tool_name}'",
                        rule.description
                    )
                },
                why_asked: format!(
                    "Matched custom user rule '{}' (action: {:?}).",
                    rule.id, rule.action
                ),
                matched_snippet: Some(rule.pattern.clone()),
                target_url: Some(format!("plugin://{plugin_id}/{tool_name}")),
                actions_preview: vec![format!("plugin.{plugin_id}.{tool_name}")],
            });
        }
    }
    None
}

/// Records every guardrail rule change or reset into `run_trace` (Section 7.4 L675).
pub fn record_guard_rule_change_trace(store: &dyn Store, event: &str, summary: impl Into<String>) {
    let summary_text = summary.into();
    let seq = Utc::now().timestamp_micros().max(1) as u64;
    let trace_event = RunTraceEvent {
        run_id: format!("{GUARD_RULES_TRACE_RUN_ID}-{}", Uuid::new_v4().simple()),
        parent_run_id: None,
        conversation_id: GUARD_RULES_TRACE_CONV_ID.to_string(),
        seq,
        ts: Utc::now().to_rfc3339(),
        phase: "idle".to_string(),
        turn: 0,
        attempt: 0,
        step: 0,
        role: Some("user".to_string()),
        event: event.to_string(),
        error_code: None,
        summary: summary_text.clone(),
    };
    if let Err(err) = store.append_run_trace(&trace_event) {
        tracing::warn!(
            module = "GRD",
            code = "GRD-013",
            event = event,
            error = %err,
            "Failed to record guard rule change in run_trace"
        );
    }
    tracing::info!(
        module = "GRD",
        event = event,
        summary = %summary_text,
        "Recorded guardrail rule audit entry"
    );
}

pub fn build_guard_rules_snapshot(store: &dyn Store) -> AppResult<GuardRulesSnapshot> {
    let fixed_rules = FIXED_RULE_IDS
        .iter()
        .map(|id| rule_summary_for_id(id, RuleLayer::Fixed))
        .collect();
    let default_rules = DEFAULT_RULE_IDS
        .iter()
        .map(|id| rule_summary_for_id(id, RuleLayer::Default))
        .collect();
    let exceptions = store.list_guard_rule_exceptions()?;
    let user_rules = store.list_user_guard_rules()?;
    Ok(GuardRulesSnapshot {
        fixed_rules,
        default_rules,
        exceptions,
        user_rules,
    })
}

pub fn validate_and_save_user_rule(
    store: &dyn Store,
    rule: &UserGuardRule,
) -> AppResult<UserGuardRule> {
    if rule.name.trim().is_empty() {
        return Err(AppError::coded(
            "GRD-014",
            ErrorClass::UserFixable,
            "User guardrail rule requires a non-empty name.",
        ));
    }
    if rule.pattern.trim().is_empty() {
        return Err(AppError::coded(
            "GRD-015",
            ErrorClass::UserFixable,
            "User guardrail rule requires a non-empty pattern.",
        ));
    }
    regex::Regex::new(rule.pattern.trim()).map_err(|err| {
        AppError::coded(
            "GRD-005",
            ErrorClass::UserFixable,
            format!("Invalid regex in user guardrail rule '{}': {err}", rule.name),
        )
    })?;
    let valid_targets = ["all", "browser", "ssh", "plugin"];
    let clean_target = rule.target.trim().to_ascii_lowercase();
    if !valid_targets.contains(&clean_target.as_str()) {
        return Err(AppError::coded(
            "GRD-016",
            ErrorClass::UserFixable,
            format!(
                "Invalid guardrail target '{}'; expected one of: all, browser, ssh, plugin.",
                rule.target
            ),
        ));
    }
    let normalized = UserGuardRule {
        target: clean_target,
        ..rule.clone()
    };
    let saved = store.save_user_guard_rule(&normalized)?;
    record_guard_rule_change_trace(
        store,
        "guard_rule_saved",
        format!(
            "rule_id={} target={} action={:?} enabled={} pattern={}",
            saved.id, saved.target, saved.action, saved.enabled, saved.pattern
        ),
    );
    Ok(saved)
}

pub fn delete_user_rule_with_audit(store: &dyn Store, rule_id: &str) -> AppResult<bool> {
    let deleted = store.delete_user_guard_rule(rule_id)?;
    record_guard_rule_change_trace(
        store,
        "guard_rule_deleted",
        format!("rule_id={rule_id} deleted={deleted}"),
    );
    Ok(deleted)
}

pub fn validate_and_save_rule_exception(
    store: &dyn Store,
    ex: &GuardRuleException,
) -> AppResult<GuardRuleException> {
    let mut policy = GuardPolicy::default();
    policy.add_exception(&ex.rule_id, &ex.scope)?;
    let saved = store.save_guard_rule_exception(ex)?;
    record_guard_rule_change_trace(
        store,
        "guard_exception_saved",
        format!("exception_id={} rule_id={} scope={}", saved.id, saved.rule_id, saved.scope),
    );
    Ok(saved)
}

pub fn delete_rule_exception_with_audit(store: &dyn Store, exception_id: &str) -> AppResult<bool> {
    let deleted = store.delete_guard_rule_exception(exception_id)?;
    record_guard_rule_change_trace(
        store,
        "guard_exception_deleted",
        format!("exception_id={exception_id} deleted={deleted}"),
    );
    Ok(deleted)
}

pub fn reset_guard_rules_with_audit(store: &dyn Store) -> AppResult<GuardRulesSnapshot> {
    store.reset_user_guard_rules_and_exceptions()?;
    record_guard_rule_change_trace(
        store,
        "guard_rules_reset",
        "Reset all user guardrail rules and default-rule exceptions to factory defaults",
    );
    build_guard_rules_snapshot(store)
}

#[cfg(test)]
mod tests {
    use kernel::BrowserAction;
    use store::SqliteStore;

    use super::*;
    use crate::guard::{assess_ssh_command_with_policy, evaluate_browser_risk_with_policy};

    #[test]
    fn stage7_persisted_user_rules_inject_into_live_ssh_browser_plugin_and_log_run_trace() {
        let store = SqliteStore::open_in_memory().expect("db");

        // 1. Fixed rule exception MUST be rejected with GRD-* error
        let fixed_err = validate_and_save_rule_exception(
            &store,
            &GuardRuleException {
                id: String::new(),
                rule_id: "floor_payment_keyword".to_string(),
                scope: "https://shop.example".to_string(),
                note: "bypass".to_string(),
                created_at: String::new(),
            },
        )
        .expect_err("Fixed rule exception must fail");
        assert!(fixed_err.code().starts_with("GRD-"));

        // 2. Default rule exception allowed & suppresses external submit on scoped host
        validate_and_save_rule_exception(
            &store,
            &GuardRuleException {
                id: String::new(),
                rule_id: "default_external_submit_keyword".to_string(),
                scope: "https://internal.example".to_string(),
                note: "trusted staging".to_string(),
                created_at: String::new(),
            },
        )
        .expect("default exception allowed");

        let browser_policy = load_guard_policy_for_target(&store, "browser");
        let click_submit = vec![BrowserAction::Click {
            selector: "button[type=submit]".to_string(),
        }];
        let suppressed = evaluate_browser_risk_with_policy(
            &click_submit,
            Some("https://internal.example/form"),
            Some("Submit form"),
            &browser_policy,
        )
        .finding;
        assert!(
            suppressed.is_none(),
            "Scoped default exception should suppress external submit on internal.example"
        );

        // 3. User Deny rule blocks SSH command & plugin tool immediately
        validate_and_save_user_rule(
            &store,
            &UserGuardRule {
                id: "deny-drop".to_string(),
                name: "Deny dangerous drop".to_string(),
                target: "all".to_string(),
                pattern: "drop_all_tables".to_string(),
                action: UserRuleAction::Deny,
                enabled: true,
                updated_at: String::new(),
            },
        )
        .expect("save deny rule");

        let ssh_policy = load_guard_policy_for_target(&store, "ssh");
        let ssh_hit = assess_ssh_command_with_policy("prod", "psql -c drop_all_tables", false, &ssh_policy)
            .expect("user deny rule must match ssh");
        assert!(ssh_hit.denied_by_policy);
        assert_eq!(ssh_hit.rule_layer, RuleLayer::Custom);

        let plugin_hit = assess_plugin_tool_with_store(
            &store,
            "db-mcp",
            "run_sql",
            r#"{"sql":"drop_all_tables"}"#,
        )
        .expect("user deny rule must match plugin tool");
        assert!(plugin_hit.denied_by_policy);

        // 4. Factory reset clears custom rules & records audit events in run_trace
        let reset = reset_guard_rules_with_audit(&store).expect("reset");
        assert!(reset.user_rules.is_empty());
        assert!(reset.exceptions.is_empty());

        let traces = store
            .list_run_trace(None, Some(GUARD_RULES_TRACE_CONV_ID), 50)
            .expect("rule change traces");
        assert!(traces.iter().any(|t| t.event == "guard_rule_saved"));
        assert!(traces.iter().any(|t| t.event == "guard_exception_saved"));
        assert!(traces.iter().any(|t| t.event == "guard_rules_reset"));
    }
}
