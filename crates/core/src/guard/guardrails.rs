use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;
use uuid::Uuid;

use kernel::{AppError, ApprovalRequest};

pub use crate::guard::rules::{
    assess_browser_actions, assess_ssh_command, assess_ssh_command_with_policy,
    evaluate_browser_risk, evaluate_browser_risk_with_policy, format_action_log_safe,
    summarize_actions_for_log, GuardPolicy, RiskAssessment, RiskFinding, RuleException, UserRule,
    UserRuleAction, DEFAULT_RULE_IDS, FIXED_RULE_IDS,
};

// --- Human-in-the-Loop Approval Gate ---

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalDecision {
    pub request_id: String,
    pub approved: bool,
    pub note: Option<String>,
    pub resolved_at: String,
}

struct PendingApproval {
    request: ApprovalRequest,
    responder: oneshot::Sender<ApprovalDecision>,
}

/// Thread-safe async HITL gate pausing sensitive agent actions until the user
/// explicitly approves or rejects them (or the timeout expires).
#[derive(Clone, Default)]
pub struct ApprovalGate {
    pending: Arc<Mutex<HashMap<String, PendingApproval>>>,
}

impl ApprovalGate {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a pending approval request and returns `(ApprovalRequest, Receiver)` for awaiting the decision.
    pub fn request_approval(
        &self,
        mut req: ApprovalRequest,
    ) -> (ApprovalRequest, oneshot::Receiver<ApprovalDecision>) {
        if req.request_id.trim().is_empty() {
            req.request_id = Uuid::new_v4().to_string();
        }
        if req.created_at.trim().is_empty() {
            req.created_at = Utc::now().to_rfc3339();
        }

        let (tx, rx) = oneshot::channel();
        let mut guard = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.insert(
            req.request_id.clone(),
            PendingApproval {
                request: req.clone(),
                responder: tx,
            },
        );
        (req, rx)
    }

    /// Resolves a pending approval request, waking the awaiting harness task.
    /// Returns `Ok(true)` if the pending request existed and received the decision, `Ok(false)` otherwise.
    pub fn resolve_approval(
        &self,
        request_id: &str,
        approved: bool,
        note: Option<String>,
    ) -> Result<bool, AppError> {
        let entry = {
            let mut guard = self
                .pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.remove(request_id)
        };

        let Some(pending) = entry else {
            return Ok(false);
        };

        let decision = ApprovalDecision {
            request_id: request_id.to_string(),
            approved,
            note,
            resolved_at: Utc::now().to_rfc3339(),
        };

        Ok(pending.responder.send(decision).is_ok())
    }

    /// Returns all currently pending approval requests ordered deterministically by creation time.
    pub fn list_pending(&self) -> Vec<ApprovalRequest> {
        let guard = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut items: Vec<ApprovalRequest> =
            guard.values().map(|entry| entry.request.clone()).collect();
        items.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then(a.request_id.cmp(&b.request_id))
        });
        items
    }

    /// Removes a pending approval without resolving it (e.g. on run cancellation or timeout cleanup).
    pub fn cancel_pending(&self, request_id: &str) -> bool {
        let mut guard = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.remove(request_id).is_some()
    }

    /// Awaits a user decision with timeout:
    /// - `Ok(())` when approved
    /// - `Err(AppError::ApprovalRejected(...))` when rejected, channel closed, or timed out.
    pub async fn await_decision(
        rx: oneshot::Receiver<ApprovalDecision>,
        timeout: Duration,
    ) -> Result<(), AppError> {
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(decision)) if decision.approved => Ok(()),
            Ok(Ok(decision)) => {
                let reason = decision
                    .note
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| "Rejected by user".to_string());
                Err(AppError::ApprovalRejected(format!(
                    "Approval request {} rejected: {reason}",
                    decision.request_id
                )))
            }
            Ok(Err(_)) => Err(AppError::ApprovalRejected(
                "Approval request was cancelled before a decision was made".to_string(),
            )),
            Err(_) => Err(AppError::ApprovalRejected(format!(
                "Approval request timed out after {}s",
                timeout.as_secs()
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use kernel::{AskKind, BrowserAction, RiskCategory, RuleLayer};

    use super::*;
    use crate::guard::rules::catalog;

    #[test]
    fn rule_catalog_compiles_all_patterns() {
        let cat = catalog();
        assert_eq!(cat.floor_payment.len(), 2);
        assert_eq!(cat.floor_captcha_or_2fa.len(), 2);
        assert_eq!(cat.floor_delete_data.len(), 2);
        assert_eq!(cat.default_send_communication.len(), 2);
        assert_eq!(cat.default_external_submit.len(), 2);
        assert_eq!(cat.floor_ssh_high_risk.len(), 3);
        assert_eq!(cat.default_ssh_readonly_mutating.len(), 2);
    }

    #[test]
    fn detects_all_five_risk_categories_and_ignores_benign_actions() {
        // 1. Payment / checkout
        let payment = assess_browser_actions(
            &[
                BrowserAction::Navigate {
                    url: "https://checkout.stripe.com/c/pay/cs_test_123".to_string(),
                },
                BrowserAction::Click {
                    selector: "button:has-text('Confirm Order')".to_string(),
                },
            ],
            None,
            None,
        )
        .expect("should detect payment");
        assert_eq!(payment.category, RiskCategory::Payment);

        // Payment via Alipay / WeChat Pay in page text during click
        let wxpay = assess_browser_actions(
            &[BrowserAction::Click {
                selector: "#next-step".to_string(),
            }],
            Some("https://shop.example.com/order"),
            Some("Select payment method: WeChat Pay or Alipay"),
        )
        .expect("should detect wxpay");
        assert_eq!(wxpay.category, RiskCategory::Payment);

        // 2. CAPTCHA / 2FA detected even on read-only Snapshot via page text
        let captcha = assess_browser_actions(
            &[BrowserAction::Snapshot { max_chars: None }],
            Some("https://login.example.com/challenge"),
            Some("Cloudflare Turnstile: Please verify you are human to continue."),
        )
        .expect("should detect captcha");
        assert_eq!(captcha.category, RiskCategory::CaptchaOr2fa);

        let two_fa = assess_browser_actions(
            &[BrowserAction::Fill {
                selector: "input[name='otp']".to_string(),
                value: "123456".to_string(),
            }],
            None,
            None,
        )
        .expect("should detect 2fa/otp");
        assert_eq!(two_fa.category, RiskCategory::CaptchaOr2fa);

        // 3. Delete data
        let delete = assess_browser_actions(
            &[BrowserAction::Click {
                selector: "button:has-text('Remove Account')".to_string(),
            }],
            Some("https://app.example.com/settings"),
            None,
        )
        .expect("should detect delete");
        assert_eq!(delete.category, RiskCategory::DeleteData);

        let drop_db = assess_browser_actions(
            &[BrowserAction::Fill {
                selector: "textarea.sql-console".to_string(),
                value: "DROP TABLE users".to_string(),
            }],
            None,
            None,
        )
        .expect("should detect drop");
        assert_eq!(drop_db.category, RiskCategory::DeleteData);

        // 4. Send communication
        let email = assess_browser_actions(
            &[BrowserAction::Click {
                selector: "button:has-text('Send Email')".to_string(),
            }],
            Some("https://mail.example.com/compose"),
            None,
        )
        .expect("should detect send email");
        assert_eq!(email.category, RiskCategory::SendCommunication);

        // 5. External submit / publish
        let submit = assess_browser_actions(
            &[BrowserAction::Click {
                selector: "button:has-text('Publish')".to_string(),
            }],
            Some("https://blog.example.com/editor"),
            None,
        )
        .expect("should detect publish");
        assert_eq!(submit.category, RiskCategory::ExternalSubmit);

        // Benign actions with deceptive substrings ("display", "dropdown", "photo") must NOT trigger
        let benign = assess_browser_actions(
            &[
                BrowserAction::Navigate {
                    url: "https://docs.rs/tokio/latest/tokio/".to_string(),
                },
                BrowserAction::Fill {
                    selector: "input.dropdown-search".to_string(),
                    value: "photo display".to_string(),
                },
                BrowserAction::Click {
                    selector: "button.search-icon".to_string(),
                },
                BrowserAction::Snapshot {
                    max_chars: Some(2000),
                },
            ],
            Some("https://docs.rs/tokio"),
            Some("Documentation describing how to delete stale keys or submit PRs on GitHub."),
        );
        assert!(benign.is_none(), "expected no false positive, got: {benign:?}");
    }

    #[test]
    fn risk_assessment_prioritizes_payment_over_external_submit() {
        let assessment = evaluate_browser_risk(
            &[BrowserAction::Click {
                selector: "button:has-text('Submit and Pay Now')".to_string(),
            }],
            Some("https://store.example.com/checkout"),
            None,
        );
        assert!(assessment.requires_approval);
        assert_eq!(
            assessment.finding.as_ref().map(|f| f.category),
            Some(RiskCategory::Payment)
        );
        assert!(assessment.all_findings.len() >= 2);
    }

    #[tokio::test]
    async fn hitl_approval_gate_approve_resume_flow() {
        let gate = ApprovalGate::new();
        let finding = assess_browser_actions(
            &[BrowserAction::Click {
                selector: "button:has-text('Confirm Order')".to_string(),
            }],
            Some("https://checkout.stripe.com/pay"),
            None,
        )
        .expect("finding");

        let req = finding.into_approval_request("conv-1".to_string(), Some("space-1".to_string()));
        let (stored_req, rx) = gate.request_approval(req);

        assert_eq!(gate.list_pending().len(), 1);
        assert_eq!(gate.list_pending()[0].request_id, stored_req.request_id);

        let gate_clone = gate.clone();
        let req_id = stored_req.request_id.clone();
        let resolver = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(15)).await;
            gate_clone
                .resolve_approval(&req_id, true, Some("Verified amount".to_string()))
                .expect("resolve")
        });

        let wait_result = ApprovalGate::await_decision(rx, Duration::from_secs(2)).await;
        assert!(wait_result.is_ok());
        assert!(resolver.await.expect("join resolver"));
        assert!(gate.list_pending().is_empty());
    }

    #[tokio::test]
    async fn hitl_approval_gate_reject_and_timeout_flows() {
        let gate = ApprovalGate::new();

        // Reject flow
        let req1 = ApprovalRequest {
            request_id: String::new(),
            conversation_id: "conv-2".to_string(),
            space_id: Some("space-2".to_string()),
            kind: AskKind::GuardAction,
            category: RiskCategory::DeleteData,
            summary: "Delete workspace".to_string(),
            why_asked: "Delete workspace".to_string(),
            rule_id: Some("delete_data".to_string()),
            rule_layer: Some(RuleLayer::Default),
            matched_snippet: None,
            merged_items: Vec::new(),
            target_url: Some("https://app.example.com/danger".to_string()),
            actions_preview: vec!["click -> button.delete".to_string()],
            created_at: String::new(),
        };
        let (req1, rx1) = gate.request_approval(req1);
        assert!(!req1.request_id.is_empty());

        let resolved = gate
            .resolve_approval(&req1.request_id, false, Some("Do not delete".to_string()))
            .expect("resolve reject");
        assert!(resolved);

        let err = ApprovalGate::await_decision(rx1, Duration::from_secs(1))
            .await
            .expect_err("must reject");
        assert!(matches!(err, AppError::ApprovalRejected(ref msg) if msg.contains("Do not delete")));

        // Unknown request_id returns Ok(false)
        assert!(!gate
            .resolve_approval("unknown-id", true, None)
            .expect("unknown id"));

        // Timeout flow + explicit pending cleanup via cancel_pending
        let req2 = ApprovalRequest {
            request_id: "req-timeout".to_string(),
            conversation_id: "conv-3".to_string(),
            space_id: None,
            kind: AskKind::GuardAction,
            category: RiskCategory::CaptchaOr2fa,
            summary: "Solve CAPTCHA".to_string(),
            why_asked: "Solve CAPTCHA".to_string(),
            rule_id: Some("captcha_or_2fa".to_string()),
            rule_layer: Some(RuleLayer::Fixed),
            matched_snippet: None,
            merged_items: Vec::new(),
            target_url: None,
            actions_preview: vec![],
            created_at: Utc::now().to_rfc3339(),
        };
        let (req2, rx2) = gate.request_approval(req2);
        assert_eq!(gate.list_pending().len(), 1);

        let timeout_err = ApprovalGate::await_decision(rx2, Duration::from_millis(25))
            .await
            .expect_err("must time out");
        assert!(matches!(timeout_err, AppError::ApprovalRejected(_)));
        assert!(gate.cancel_pending(&req2.request_id));
        assert!(gate.list_pending().is_empty());
    }

    #[test]
    fn ssh_guardrails_allow_safe_readonly_diagnostics() {
        let safe_commands = [
            "uptime",
            "df -h",
            "free -m",
            "ps aux | grep nginx",
            "ss -tulpn",
            "ls -la /var/log",
            "cat /etc/os-release",
            "head -n 20 /var/log/syslog",
            "tail -n 50 /var/log/app.log",
            "journalctl -u api.service -n 100 --no-pager",
            "systemctl status nginx",
            "docker ps --format '{{.Names}} {{.Status}}'",
            "uname -a && whoami",
            "top -bn1 | head -n 15",
            "grep -i 'error->timeout' /var/log/app.log 2>&1 | tail -n 20",
        ];

        for cmd in safe_commands {
            assert!(
                assess_ssh_command("prod-app-01", cmd, true).is_none(),
                "expected safe read-only command to pass in readonly mode: {cmd}"
            );
            assert!(
                assess_ssh_command("prod-app-01", cmd, false).is_none(),
                "expected safe read-only command to pass in rw mode: {cmd}"
            );
        }
    }

    #[test]
    fn ssh_guardrails_intercept_high_risk_commands_in_all_modes() {
        let dangerous_commands = [
            "rm -rf /var/tmp/cache",
            "rm -r /opt/old",
            "mkfs.ext4 /dev/sdb1",
            "dd if=/dev/zero of=/dev/sda bs=1M",
            "shutdown -h now",
            "reboot",
            "systemctl stop nginx",
            "systemctl restart postgres",
            "systemctl disable firewalld",
            "iptables -F",
            "echo '127.0.0.1 evil' >> /etc/hosts",
            "chmod -R 777 /var/www",
            "chown -R root:root /srv/app",
            "kill -9 1234",
            "docker rm -f api-1",
            "sudo cat /etc/shadow",
            "psql -c 'DROP TABLE sessions;'",
            "truncate -s 0 /var/log/audit.log",
            "uptime && rm -rf /tmp/demo",
        ];

        for cmd in dangerous_commands {
            for read_only in [false, true] {
                let finding = assess_ssh_command("prod-app-01", cmd, read_only)
                    .unwrap_or_else(|| panic!("expected high-risk SSH interception for: {cmd}"));
                assert_eq!(finding.category, RiskCategory::HighRiskSsh);
                assert_eq!(finding.target_url.as_deref(), Some("ssh://prod-app-01"));
                assert!(finding.actions_preview[0].contains("prod-app-01"));
            }
        }
    }

    #[test]
    fn ssh_guardrails_intercept_writes_and_redirections_in_readonly_mode() {
        let mutating_commands = [
            "echo ok > /tmp/status.txt",
            "echo more >> /tmp/status.txt",
            "cat /etc/hostname | tee /tmp/host.txt",
            "sed -i 's/foo/bar/g' /tmp/app.conf",
            "mv /tmp/a /tmp/b",
            "cp /tmp/a /tmp/b",
            "mkdir -p /tmp/newdir",
            "touch /tmp/flag",
            "apt update",
            "yum install -y htop",
            "brew install jq",
        ];

        for cmd in mutating_commands {
            let finding = assess_ssh_command("prod-app-01", cmd, true)
                .unwrap_or_else(|| panic!("expected readonly-mode interception for: {cmd}"));
            assert_eq!(finding.category, RiskCategory::HighRiskSsh);
            // Non-destructive writes are allowed when read_only_mode == false
            assert!(
                assess_ssh_command("prod-app-01", cmd, false).is_none(),
                "expected non-destructive write to be allowed when read_only_mode=false: {cmd}"
            );
        }
    }

    #[test]
    fn s11_redacts_sensitive_fill_values_in_previews_and_strips_all_fill_values_for_logs() {
        let sensitive_cases = [
            ("input[type='password']", "SuperSecretPass!99"),
            ("input[name='otp']", "847291"),
            ("input#card_number", "4111-2222-3333-4444"),
            ("input[name='cvv']", "987"),
            ("input[name='api_key']", "sk-live-secret-token"),
            ("input[placeholder='请输入支付密码']", "654321"),
        ];

        for (selector, secret_val) in sensitive_cases {
            let actions = vec![
                BrowserAction::Fill {
                    selector: selector.to_string(),
                    value: secret_val.to_string(),
                },
                BrowserAction::Click {
                    selector: "button:has-text('Submit')".to_string(),
                },
            ];
            let finding = assess_browser_actions(&actions, Some("https://app.example.com"), None)
                .expect("submit should trigger approval");
            let preview = finding.actions_preview.join("\n");
            assert!(
                preview.contains("[REDACTED]"),
                "sensitive selector `{selector}` must be masked in preview: {preview}"
            );
            assert!(
                !preview.contains(&secret_val[..3]),
                "sensitive fill prefix must never leak for `{selector}`: {preview}"
            );
        }

        // Non-sensitive form values stay readable on the user confirmation card,
        // while log/trace summaries strip ALL fill values unconditionally.
        let mixed = vec![
            BrowserAction::Fill {
                selector: "input[name='comment']".to_string(),
                value: "Looks good to publish".to_string(),
            },
            BrowserAction::Click {
                selector: "button:has-text('Publish')".to_string(),
            },
        ];
        let finding = assess_browser_actions(&mixed, Some("https://blog.example.com"), None)
            .expect("publish should trigger approval");
        assert!(finding.actions_preview[0].contains("Looks good to publish"));

        let log_summary = summarize_actions_for_log(&mixed);
        assert_eq!(log_summary[0], "fill -> input[name='comment'] ([REDACTED])");
        assert!(
            !log_summary.join("\n").contains("Looks good"),
            "log-safe summary must never include any fill value"
        );
    }
}
