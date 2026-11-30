use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use chrono::Utc;
use regex::Regex;
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;
use uuid::Uuid;

use kernel::AppError;
use kernel::{ApprovalRequest, AskKind, BrowserAction, RiskCategory, RuleLayer};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RiskFinding {
    pub category: RiskCategory,
    pub summary: String,
    pub matched_rule: String,
    pub target_url: Option<String>,
    pub actions_preview: Vec<String>,
}

impl RiskFinding {
    pub fn into_approval_request(
        &self,
        conversation_id: String,
        space_id: Option<String>,
    ) -> ApprovalRequest {
        ApprovalRequest {
            request_id: Uuid::new_v4().to_string(),
            conversation_id,
            space_id,
            kind: AskKind::GuardAction,
            category: self.category,
            summary: self.summary.clone(),
            why_asked: self.summary.clone(),
            rule_id: Some(self.matched_rule.clone()),
            rule_layer: Some(RuleLayer::Default),
            matched_snippet: self.actions_preview.first().cloned(),
            merged_items: Vec::new(),
            target_url: self.target_url.clone(),
            actions_preview: self.actions_preview.clone(),
            created_at: Utc::now().to_rfc3339(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RiskAssessment {
    pub requires_approval: bool,
    pub finding: Option<RiskFinding>,
    pub all_findings: Vec<RiskFinding>,
}

struct CompiledRule {
    label: &'static str,
    regex: Regex,
}

struct RuleCatalog {
    payment: Vec<CompiledRule>,
    captcha_or_2fa: Vec<CompiledRule>,
    delete_data: Vec<CompiledRule>,
    send_communication: Vec<CompiledRule>,
    external_submit: Vec<CompiledRule>,
    ssh_high_risk: Vec<CompiledRule>,
    ssh_readonly_mutating: Vec<CompiledRule>,
    sensitive_fill_selector: Vec<CompiledRule>,
}

fn compile_rules(defs: &[(&'static str, &'static str)]) -> Vec<CompiledRule> {
    defs.iter()
        .filter_map(|(label, pattern)| {
            Regex::new(pattern)
                .ok()
                .map(|regex| CompiledRule { label, regex })
        })
        .collect()
}

fn catalog() -> &'static RuleCatalog {
    static CATALOG: OnceLock<RuleCatalog> = OnceLock::new();
    CATALOG.get_or_init(|| RuleCatalog {
        payment: compile_rules(&[
            ("payment_keyword", r"(?i)\b(pay|payment|checkout|purchase|buy\s+now|place\s+order|confirm\s+order|wire\s+transfer|bank\s+transfer|wire|stripe|alipay|wechat\s*pay|wxpay|paypal|apple\s*pay|google\s*pay|credit\s*card|billing|invoice)\b"),
            ("payment_cjk", r"(支付|付款|结账|确认订单|立即购买|下单|转账)"),
        ]),
        captcha_or_2fa: compile_rules(&[
            ("captcha_or_2fa_keyword", r"(?i)\b(captcha|recaptcha|hcaptcha|turnstile|altcha|2fa|two[- ]factor|multi[- ]factor|mfa|otp|one[- ]time\s+password|verify\s+you\s+are\s+human|human\s+verification|are\s+you\s+a\s+robot|i\s+am\s+not\s+a\s+robot|verification\s+code|security\s+code|authenticator)\b"),
            ("captcha_or_2fa_cjk", r"(验证码|人机验证|双重验证|二次验证|安全验证)"),
        ]),
        delete_data: compile_rules(&[
            ("delete_data_keyword", r"(?i)\b(delete|remove\s+account|close\s+account|deactivate\s+account|drop\s+table|drop\s+database|drop|purge|destroy|wipe|erase|permanently\s+remove|revoke\s+all)\b"),
            ("delete_data_cjk", r"(删除|注销账号|清空|彻底删除|销毁)"),
        ]),
        send_communication: compile_rules(&[
            ("send_comm_keyword", r"(?i)\b(send\s+email|send\s+mail|send\s+message|send\s+sms|send\s+reply|send\s+invite|compose\s+email|post\s+comment|post\s+tweet|send_email|send_message)\b"),
            ("send_comm_cjk", r"(发送邮件|发邮件|发送消息|群发|发表评论)"),
        ]),
        external_submit: compile_rules(&[
            ("external_submit_keyword", r"(?i)\b(submit|publish|transfer|confirm\s+submit|apply\s+now|form\.submit)\b"),
            ("external_submit_cjk", r"(提交|确认提交|发布)"),
        ]),
        ssh_high_risk: compile_rules(&[
            (
                "ssh_destructive_fs",
                r"(?i)((?:^|[;&|\n(`]|\$\(|/\s*|\\)\s*(?:(?:/[\w./-]+/)?|\\|command\s+)?rm\b[^;&|\n`)]*(?:\s-[a-z]*r[a-z]*|\s--recursive)\b|\bmkfs(\.[a-z0-9]+)?\b|\bdd\s+(?:[^;&|\n`)]*\s)?(if|of)=|\b(shred|wipefs|fdisk|parted)\b|(?:>>?|>\||>&|&>>?)\s*/etc/)",
            ),
            (
                "ssh_system_control",
                r"(?i)(\b(shutdown|reboot|poweroff|halt)\b|\bsystemctl\s+(stop|restart|disable|mask|reload)\b|\b(iptables|ip6tables|nft)\b|\bufw\s+(disable|delete|reset)\b|\b(chmod|chown)\b[^;&|\n`)]*(?:\s-[a-z]*r[a-z]*|\s--recursive)\b)",
            ),
            (
                "ssh_process_container_priv",
                r"(?i)(\bkill\s+(?:-[a-z0-9]+\s+)*(-9|-KILL|-SIGKILL|-s\s+(9|KILL|SIGKILL))\b|\bpkill\s+(?:-[a-z0-9]+\s+)*(-9|-KILL|-SIGKILL)\b|\bkillall\b|\bdocker\s+(rm|rmi|stop|kill|system\s+prune)\b|(?:^|[;&|\n(`]|\$\()\s*(?:(?:/[\w./-]+/)?|\\)?(sudo|su|doas|pkexec)\b|\b(drop\s+table|drop\s+database|truncate)\b|\b(curl|wget)\b[^;&|\n`]*\|\s*(?:(?:/[\w./-]+/)?)?(ba|z|da)?sh\b)",
            ),
        ]),
        ssh_readonly_mutating: compile_rules(&[
            (
                "ssh_readonly_write_cmd",
                r"(?i)(?:^|[;&|\n(`]|\$\()\s*(?:(?:/[\w./-]+/)?|\\|command\s+|env\s+(?:[A-Za-z_][A-Za-z0-9_]*=\S*\s+)*)(tee|mv|cp|mkdir|touch|rm|rmdir|chmod|chown|chgrp|ln|dd|install|apt|apt-get|yum|dnf|brew|pacman|apk|zypper|useradd|userdel|usermod|passwd|chpasswd|rsync|scp|xargs|eval)\b",
            ),
            (
                "ssh_readonly_inplace_edit",
                r"(?i)(\bsed\s+(?:-[a-z]+\s+)*-[a-z]*i|\bperl\s+(?:-[a-z]+\s+)*-[a-z]*[ie]|\bcrontab\s+-[er]\b|\b(pip|pip3|npm|pnpm|yarn)\s+(install|uninstall)\b|\bcurl\b[^|;&\n]*(?:\s(-o|--output|-O|-d|--data|--data-raw|--data-binary|--upload-file|-T)\b|\s-X\s*(POST|PUT|PATCH|DELETE)\b)|\bwget\b|\b(sh|bash|zsh|dash)\s+-[a-z]*c\b|\b(python|python3|ruby|node)\s+-[a-z]*[ce]\b|\bgit\s+(commit|push|reset|clean|checkout|rebase|merge)\b|\bdocker\s+(run|exec|build|pull|push|start|restart|create)\b|\bsystemctl\s+(start|enable|unmask)\b|\bservice\s+\S+\s+(start|stop|restart|reload)\b)",
            ),
        ]),
        sensitive_fill_selector: compile_rules(&[
            (
                "sensitive_fill_en",
                r"(?i)(password|passwd|passcode|\bpwd\b|\bpin\b|\botp\b|2fa|mfa|totp|\bcvv\b|\bcvc\b|\bcsc\b|card[_-]?num|credit[_-]?card|\biban\b|\bssn\b|secret|token|api[_-]?key|auth[_-]?code|verification[_-]?code|security[_-]?code|private[_-]?key)",
            ),
            (
                "sensitive_fill_cjk",
                r"(密码|口令|验证码|安全码|卡号|支付密码|动态码|密钥|令牌)",
            ),
        ]),
    })
}

fn is_sensitive_fill_selector(selector: &str) -> bool {
    find_first_match(&catalog().sensitive_fill_selector, selector).is_some()
}

fn find_first_match(rules: &[CompiledRule], text: &str) -> Option<&'static str> {
    if text.trim().is_empty() {
        return None;
    }
    rules
        .iter()
        .find(|rule| rule.regex.is_match(text))
        .map(|rule| rule.label)
}

/// Formats a browser action for the user-facing approval card preview.
/// S-11: Sensitive/credential fields are always masked to `[REDACTED]` so no value
/// prefix leaks into approval events or UI logs.
fn format_action_preview(action: &BrowserAction) -> String {
    match action {
        BrowserAction::Navigate { url } => format!("navigate -> {url}"),
        BrowserAction::Wait { selector, ms } => match (selector, ms) {
            (Some(sel), Some(delay)) => format!("wait -> {sel} ({delay}ms)"),
            (Some(sel), None) => format!("wait -> {sel}"),
            (None, Some(delay)) => format!("wait -> {delay}ms"),
            (None, None) => "wait -> load".to_string(),
        },
        BrowserAction::Fill { selector, value } => {
            if is_sensitive_fill_selector(selector) {
                format!("fill -> {selector} = \"[REDACTED]\"")
            } else {
                format!("fill -> {selector} = \"{value}\"")
            }
        }
        BrowserAction::Click { selector } => format!("click -> {selector}"),
        BrowserAction::Snapshot { max_chars } => match max_chars {
            Some(limit) => format!("snapshot (max {limit} chars)"),
            None => "snapshot".to_string(),
        },
    }
}

/// Formats a browser action for `tracing` logs and `run_trace` summaries (S-11 / Section 7.2).
/// Form fill values are NEVER emitted to logs or run trace, regardless of selector.
pub fn format_action_log_safe(action: &BrowserAction) -> String {
    match action {
        BrowserAction::Navigate { url } => format!("navigate -> {url}"),
        BrowserAction::Wait { selector, ms } => match (selector, ms) {
            (Some(sel), Some(delay)) => format!("wait -> {sel} ({delay}ms)"),
            (Some(sel), None) => format!("wait -> {sel}"),
            (None, Some(delay)) => format!("wait -> {delay}ms"),
            (None, None) => "wait -> load".to_string(),
        },
        BrowserAction::Fill { selector, .. } => format!("fill -> {selector} ([REDACTED])"),
        BrowserAction::Click { selector } => format!("click -> {selector}"),
        BrowserAction::Snapshot { max_chars } => match max_chars {
            Some(limit) => format!("snapshot (max {limit} chars)"),
            None => "snapshot".to_string(),
        },
    }
}

/// Summarizes a batch of browser actions with all form fill values stripped for logs/trace.
pub fn summarize_actions_for_log(actions: &[BrowserAction]) -> Vec<String> {
    actions.iter().map(format_action_log_safe).collect()
}

fn has_interactive_action(actions: &[BrowserAction]) -> bool {
    actions
        .iter()
        .any(|action| matches!(action, BrowserAction::Click { .. } | BrowserAction::Fill { .. }))
}

fn extract_target_url(actions: &[BrowserAction], current_url: Option<&str>) -> Option<String> {
    actions
        .iter()
        .rev()
        .find_map(|action| match action {
            BrowserAction::Navigate { url } => Some(url.clone()),
            _ => None,
        })
        .or_else(|| current_url.map(ToOwned::to_owned))
}

fn collect_action_corpus(actions: &[BrowserAction]) -> String {
    let mut parts = Vec::with_capacity(actions.len() * 2);
    for action in actions {
        match action {
            BrowserAction::Navigate { url } => parts.push(url.as_str()),
            BrowserAction::Wait { selector, .. } => {
                if let Some(sel) = selector {
                    parts.push(sel.as_str());
                }
            }
            BrowserAction::Fill { selector, value } => {
                parts.push(selector.as_str());
                parts.push(value.as_str());
            }
            BrowserAction::Click { selector } => parts.push(selector.as_str()),
            BrowserAction::Snapshot { .. } => {}
        }
    }
    parts.join("\n")
}

/// Evaluates browser actions and page context against all deterministic redline rules,
/// returning the complete `RiskAssessment` (including the highest-priority finding).
pub fn evaluate_browser_risk(
    actions: &[BrowserAction],
    current_url: Option<&str>,
    page_text: Option<&str>,
) -> RiskAssessment {
    let rules = catalog();
    let action_corpus = collect_action_corpus(actions);
    let url_text = current_url.unwrap_or("");
    let body_text = page_text.unwrap_or("");
    let interactive = has_interactive_action(actions);

    let target_url = extract_target_url(actions, current_url);
    let actions_preview: Vec<String> = actions.iter().map(format_action_preview).collect();

    let mut findings = Vec::new();

    // 1. Payment / Checkout / Financial transfer (highest priority)
    let payment_match = find_first_match(&rules.payment, &action_corpus)
        .or_else(|| find_first_match(&rules.payment, url_text))
        .or_else(|| {
            if interactive {
                find_first_match(&rules.payment, body_text)
            } else {
                None
            }
        });
    if let Some(rule) = payment_match {
        findings.push(RiskFinding {
            category: RiskCategory::Payment,
            summary: "Detected payment, checkout, or financial transfer operation; human approval is required before proceeding.".to_string(),
            matched_rule: rule.to_string(),
            target_url: target_url.clone(),
            actions_preview: actions_preview.clone(),
        });
    }

    // 2. CAPTCHA / 2FA / human verification (always checked across actions, URL, and page text)
    let captcha_match = find_first_match(&rules.captcha_or_2fa, &action_corpus)
        .or_else(|| find_first_match(&rules.captcha_or_2fa, url_text))
        .or_else(|| find_first_match(&rules.captcha_or_2fa, body_text));
    if let Some(rule) = captcha_match {
        findings.push(RiskFinding {
            category: RiskCategory::CaptchaOr2fa,
            summary: "Detected CAPTCHA, 2FA, or human-verification challenge; agent must pause and hand off to user.".to_string(),
            matched_rule: rule.to_string(),
            target_url: target_url.clone(),
            actions_preview: actions_preview.clone(),
        });
    }

    // 3. Irreversible data / account deletion
    let delete_match = find_first_match(&rules.delete_data, &action_corpus);
    if let Some(rule) = delete_match {
        findings.push(RiskFinding {
            category: RiskCategory::DeleteData,
            summary: "Detected destructive delete/purge/account-removal action; explicit human confirmation is required.".to_string(),
            matched_rule: rule.to_string(),
            target_url: target_url.clone(),
            actions_preview: actions_preview.clone(),
        });
    }

    // 4. Sending emails / messages / posting comments
    let send_match = find_first_match(&rules.send_communication, &action_corpus);
    if let Some(rule) = send_match {
        findings.push(RiskFinding {
            category: RiskCategory::SendCommunication,
            summary: "Detected outbound email, message, or public comment action; human confirmation is required.".to_string(),
            matched_rule: rule.to_string(),
            target_url: target_url.clone(),
            actions_preview: actions_preview.clone(),
        });
    }

    // 5. External form submission / publishing / transfers
    let submit_match = find_first_match(&rules.external_submit, &action_corpus);
    if let Some(rule) = submit_match {
        findings.push(RiskFinding {
            category: RiskCategory::ExternalSubmit,
            summary: "Detected external form submission or publish action; human approval is required.".to_string(),
            matched_rule: rule.to_string(),
            target_url,
            actions_preview,
        });
    }

    let primary = findings.first().cloned();
    RiskAssessment {
        requires_approval: primary.is_some(),
        finding: primary,
        all_findings: findings,
    }
}

/// Deterministic guardrail entrypoint returning the highest-priority `RiskFinding` if any redline matches.
pub fn assess_browser_actions(
    actions: &[BrowserAction],
    current_url: Option<&str>,
    page_text: Option<&str>,
) -> Option<RiskFinding> {
    evaluate_browser_risk(actions, current_url, page_text).finding
}

fn has_shell_file_redirection(command: &str) -> bool {
    let bytes = command.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        if bytes[i] == b'>' {
            let prev = if i > 0 { Some(bytes[i - 1]) } else { None };
            let next = bytes.get(i + 1).copied();
            let next2 = bytes.get(i + 2).copied();
            // Skip arrow/comparison operators (`->`, `=>`, `>=`) and genuine fd duplication/close
            // (`2>&1`, `>&2`, `>&-`). Notice `>& /tmp/file` or `>&file` redirects to a file in bash
            // and MUST NOT be skipped.
            let is_arrow_or_cmp = matches!(prev, Some(b'-' | b'=')) || next == Some(b'=');
            let is_fd_dup = next == Some(b'&')
                && matches!(next2, Some(b'0'..=b'9' | b'-'));
            if !is_arrow_or_cmp && !is_fd_dup {
                return true;
            }
            if next == Some(b'>') {
                i += 1;
            }
        }
        i += 1;
    }
    false
}

/// Deterministic SSH command guardrail:
/// - Always allows safe read-only diagnostics (`uptime`, `df`, `free`, `ps`, `ss`, `ls`, `cat`,
///   `head`, `tail`, `journalctl`, `systemctl status`, `docker ps`, `uname`, `whoami`, `top -bn1`, `grep`).
/// - Always intercepts destructive / privileged / high-risk commands regardless of `read_only_mode`.
/// - When `read_only_mode == true`, also intercepts any shell redirection (`>`, `>>`) or mutating write command.
pub fn assess_ssh_command(
    host: &str,
    command: &str,
    read_only_mode: bool,
) -> Option<RiskFinding> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return None;
    }

    let rules = catalog();
    let target_url = if host.trim().is_empty() {
        None
    } else {
        Some(format!("ssh://{}", host.trim()))
    };
    let preview = vec![format!("ssh {}: {trimmed}", host.trim())];

    if let Some(rule) = find_first_match(&rules.ssh_high_risk, trimmed) {
        return Some(RiskFinding {
            category: RiskCategory::HighRiskSsh,
            summary: format!(
                "Detected destructive or high-risk SSH command on {}; explicit human approval is required before execution.",
                host.trim()
            ),
            matched_rule: rule.to_string(),
            target_url,
            actions_preview: preview,
        });
    }

    if read_only_mode {
        if has_shell_file_redirection(trimmed) {
            return Some(RiskFinding {
                category: RiskCategory::HighRiskSsh,
                summary: format!(
                    "SSH profile {} is in read-only mode and command uses output redirection (`>` / `>>`); approval is required.",
                    host.trim()
                ),
                matched_rule: "ssh_readonly_redirection".to_string(),
                target_url,
                actions_preview: preview,
            });
        }

        if let Some(rule) = find_first_match(&rules.ssh_readonly_mutating, trimmed) {
            return Some(RiskFinding {
                category: RiskCategory::HighRiskSsh,
                summary: format!(
                    "SSH profile {} is in read-only mode and command may modify remote state; approval is required.",
                    host.trim()
                ),
                matched_rule: rule.to_string(),
                target_url,
                actions_preview: preview,
            });
        }
    }

    None
}

// --- Human-in-the-Loop (HITL) Approval Gate ---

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
    use super::*;

    #[test]
    fn rule_catalog_compiles_all_patterns() {
        let cat = catalog();
        assert_eq!(cat.payment.len(), 2);
        assert_eq!(cat.captcha_or_2fa.len(), 2);
        assert_eq!(cat.delete_data.len(), 2);
        assert_eq!(cat.send_communication.len(), 2);
        assert_eq!(cat.external_submit.len(), 2);
        assert_eq!(cat.ssh_high_risk.len(), 3);
        assert_eq!(cat.ssh_readonly_mutating.len(), 2);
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
