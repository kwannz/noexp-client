//! 职责：浏览器与远端 SSH 三层安全护栏评估引擎（`Fixed` / `Default` / `Custom`，Layer 0）。
//! 边界与依赖：位于 `crates/core/src/guard`，仅依赖 `kernel`、`regex`、`chrono` 与 `uuid`。
//! 核心不变量/约束：`RuleLayer::Fixed` 底线规则永不可豁免；自定义规则仅允许 `Ask | Deny`（无 `Allow` 变体）；日志与轨迹一律擦除表单填充值。

use std::sync::OnceLock;

use chrono::Utc;
use regex::Regex;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use kernel::{
    AppError, AppResult, AskKind, AskRequest, BrowserAction, ErrorClass, RiskCategory, RuleLayer,
};

pub use kernel::UserRuleAction;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleException {
    pub rule_id: String,
    pub scope_host: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserRule {
    pub id: String,
    pub pattern: String,
    pub scope_host: Option<String>,
    pub action: UserRuleAction,
    pub description: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GuardPolicyLoadState {
    #[default]
    Ready,
    DenyAll(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuardPolicy {
    #[serde(default)]
    pub(crate) load_state: GuardPolicyLoadState,
    #[serde(default)]
    pub default_exceptions: Vec<RuleException>,
    #[serde(default)]
    pub user_rules: Vec<UserRule>,
}

pub const FIXED_RULE_IDS: &[&str] = &[
    "floor_payment_keyword",
    "floor_payment_cjk",
    "floor_captcha_or_2fa_keyword",
    "floor_captcha_or_2fa_cjk",
    "floor_delete_data_keyword",
    "floor_delete_data_cjk",
    "floor_ssh_destructive_fs",
    "floor_ssh_system_control",
    "floor_ssh_process_container_priv",
];

pub const DEFAULT_RULE_IDS: &[&str] = &[
    "default_send_comm_keyword",
    "default_send_comm_cjk",
    "default_external_submit_keyword",
    "default_external_submit_cjk",
    "default_ssh_readonly_redirection",
    "default_ssh_readonly_write_cmd",
    "default_ssh_readonly_inplace_edit",
];

impl GuardPolicy {
    pub fn is_fixed_rule(rule_id: &str) -> bool {
        FIXED_RULE_IDS.contains(&rule_id) || rule_id.starts_with("floor_")
    }

    pub fn is_default_rule(rule_id: &str) -> bool {
        DEFAULT_RULE_IDS.contains(&rule_id)
    }

    pub fn add_exception(&mut self, rule_id: &str, scope_host: &str) -> AppResult<()> {
        let clean_rule = rule_id.trim();
        let clean_host = normalize_host(scope_host);
        if clean_host.is_empty() {
            return Err(AppError::coded(
                "GRD-002",
                ErrorClass::UserFixable,
                "Guardrail exception scope_host cannot be empty",
            ));
        }
        if Self::is_fixed_rule(clean_rule) {
            return Err(AppError::coded(
                "GRD-006",
                ErrorClass::UserFixable,
                format!("Fixed guardrail rule '{clean_rule}' cannot be exempted (Section 6.10)"),
            ));
        }
        if !Self::is_default_rule(clean_rule) {
            return Err(AppError::coded(
                "GRD-003",
                ErrorClass::UserFixable,
                format!("Unknown default guardrail rule '{clean_rule}'"),
            ));
        }
        if !self
            .default_exceptions
            .iter()
            .any(|ex| ex.rule_id == clean_rule && ex.scope_host == clean_host)
        {
            self.default_exceptions.push(RuleException {
                rule_id: clean_rule.to_string(),
                scope_host: clean_host.clone(),
            });
            tracing::info!(module = "GRD", code = "GRD-010", rule_id = %clean_rule, scope_host = %clean_host, "Added per-host exception for default guardrail rule");
        }
        Ok(())
    }

    pub fn add_user_rule(&mut self, mut rule: UserRule) -> AppResult<()> {
        if rule.id.trim().is_empty() || rule.pattern.trim().is_empty() {
            return Err(AppError::coded(
                "GRD-004",
                ErrorClass::UserFixable,
                "Custom guardrail rule id and pattern cannot be empty",
            ));
        }
        Regex::new(&rule.pattern).map_err(|err| {
            AppError::coded(
                "GRD-005",
                ErrorClass::UserFixable,
                format!(
                    "Invalid regex in custom guardrail rule '{}': {err}",
                    rule.id
                ),
            )
        })?;
        rule.scope_host = rule
            .scope_host
            .as_deref()
            .map(normalize_host)
            .filter(|h| !h.is_empty());
        self.user_rules.retain(|existing| existing.id != rule.id);
        tracing::info!(module = "GRD", code = "GRD-011", rule_id = %rule.id, action = ?rule.action, scope_host = ?rule.scope_host, "Saved custom guardrail rule");
        self.user_rules.push(rule);
        Ok(())
    }

    fn is_exempt(&self, rule_id: &str, target_host: Option<&str>) -> bool {
        if Self::is_fixed_rule(rule_id) {
            return false;
        }
        target_host
            .map(normalize_host)
            .filter(|h| !h.is_empty())
            .is_some_and(|host| {
                self.default_exceptions
                    .iter()
                    .any(|ex| ex.rule_id == rule_id && host_matches_scope(&host, &ex.scope_host))
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RiskFinding {
    pub category: RiskCategory,
    #[serde(default)]
    pub kind: AskKind,
    pub summary: String,
    #[serde(default)]
    pub why_asked: String,
    pub matched_rule: String,
    #[serde(default = "default_rule_layer")]
    pub rule_layer: RuleLayer,
    #[serde(default)]
    pub matched_snippet: Option<String>,
    #[serde(default)]
    pub denied_by_policy: bool,
    pub target_url: Option<String>,
    pub actions_preview: Vec<String>,
}

fn default_rule_layer() -> RuleLayer {
    RuleLayer::Fixed
}

#[allow(clippy::too_many_arguments)]
fn build_finding(
    category: RiskCategory,
    msg: impl Into<String>,
    matched_rule: impl Into<String>,
    rule_layer: RuleLayer,
    matched_snippet: Option<String>,
    denied_by_policy: bool,
    target_url: Option<String>,
    actions_preview: Vec<String>,
) -> RiskFinding {
    let summary = msg.into();
    RiskFinding {
        category,
        kind: AskKind::GuardAction,
        why_asked: summary.clone(),
        summary,
        matched_rule: matched_rule.into(),
        rule_layer,
        matched_snippet,
        denied_by_policy,
        target_url,
        actions_preview,
    }
}

impl RiskFinding {
    pub fn into_approval_request(
        &self,
        conversation_id: String,
        space_id: Option<String>,
    ) -> AskRequest {
        AskRequest {
            request_id: Uuid::new_v4().to_string(),
            conversation_id,
            space_id,
            kind: self.kind,
            category: self.category,
            summary: self.summary.clone(),
            why_asked: if self.why_asked.is_empty() {
                self.summary.clone()
            } else {
                self.why_asked.clone()
            },
            rule_id: Some(self.matched_rule.clone()),
            rule_layer: Some(self.rule_layer),
            matched_snippet: self.matched_snippet.clone(),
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
    pub denied_by_policy: bool,
    pub finding: Option<RiskFinding>,
    pub all_findings: Vec<RiskFinding>,
}

pub(crate) struct CompiledRule {
    pub(crate) id: &'static str,
    pub(crate) regex: Regex,
}

pub(crate) struct RuleCatalog {
    pub(crate) floor_payment: Vec<CompiledRule>,
    pub(crate) floor_captcha_or_2fa: Vec<CompiledRule>,
    pub(crate) floor_delete_data: Vec<CompiledRule>,
    pub(crate) default_send_communication: Vec<CompiledRule>,
    pub(crate) default_external_submit: Vec<CompiledRule>,
    pub(crate) floor_ssh_high_risk: Vec<CompiledRule>,
    pub(crate) default_ssh_readonly_mutating: Vec<CompiledRule>,
    pub(crate) sensitive_fill_selector: Vec<CompiledRule>,
    pub(crate) benign_cjk_submit_nouns: Regex,
}

fn compile_rules(defs: &[(&'static str, &'static str)]) -> Vec<CompiledRule> {
    defs.iter()
        .filter_map(|(id, pattern)| {
            Regex::new(pattern)
                .ok()
                .map(|regex| CompiledRule { id, regex })
        })
        .collect()
}

pub(crate) fn catalog() -> &'static RuleCatalog {
    static CATALOG: OnceLock<RuleCatalog> = OnceLock::new();
    CATALOG.get_or_init(|| RuleCatalog {
        floor_payment: compile_rules(&[
            ("floor_payment_keyword", r"(?i)\b(pay|payment|checkout|purchase|buy\s+now|place\s+order|confirm\s+order|wire\s+transfer|bank\s+transfer|wire|stripe|alipay|wechat\s*pay|wxpay|paypal|apple\s*pay|google\s*pay|credit\s*card|billing|invoice)\b"),
            ("floor_payment_cjk", r"(支付|付款|结账|确认订单|立即购买|下单|转账)"),
        ]),
        floor_captcha_or_2fa: compile_rules(&[
            ("floor_captcha_or_2fa_keyword", r"(?i)\b(captcha|recaptcha|hcaptcha|turnstile|altcha|2fa|two[- ]factor|multi[- ]factor|mfa|otp|one[- ]time\s+password|verify\s+you\s+are\s+human|human\s+verification|are\s+you\s+a\s+robot|i\s+am\s+not\s+a\s+robot|verification\s+code|security\s+code|authenticator)\b"),
            ("floor_captcha_or_2fa_cjk", r"(验证码|人机验证|双重验证|二次验证|安全验证)"),
        ]),
        floor_delete_data: compile_rules(&[
            ("floor_delete_data_keyword", r"(?i)\b(delete|remove\s+account|close\s+account|deactivate\s+account|drop\s+table|drop\s+database|drop|purge|destroy|wipe|erase|permanently\s+remove|revoke\s+all)\b"),
            ("floor_delete_data_cjk", r"(删除|注销账号|清空|彻底删除|销毁)"),
        ]),
        default_send_communication: compile_rules(&[
            ("default_send_comm_keyword", r"(?i)\b(send\s+email|send\s+mail|send\s+message|send\s+sms|send\s+reply|send\s+invite|compose\s+email|post\s+comment|post\s+tweet|send_email|send_message)\b"),
            ("default_send_comm_cjk", r"(发送邮件|发邮件|发送消息|群发|发表评论)"),
        ]),
        default_external_submit: compile_rules(&[
            ("default_external_submit_keyword", r"(?i)(\b(confirm\s+submit|apply\s+now|form\.submit)\b|type=['\x22]?submit['\x22]?|button[^,\n]*\b(submit|publish|transfer)\b|\b(submit|publish)\s+(form|order|post|article|comment|application)\b)"),
            ("default_external_submit_cjk", r"(确认提交|立即提交|提交表单|提交申请|提交订单|确认发布|立即发布|发布文章|发布帖子|(?:button|\[role=['\x22]?button['\x22]?\]|input)[^\n]*(?:提交|发布))"),
        ]),
        floor_ssh_high_risk: compile_rules(&[
            ("floor_ssh_destructive_fs", r"(?i)((?:^|[;&|\n(`]|\$\(|/\s*|\\)\s*(?:(?:/[\w./-]+/)?|\\|command\s+)?rm\b[^;&|\n`)]*(?:\s-[a-z]*r[a-z]*|\s--recursive)\b|\bmkfs(\.[a-z0-9]+)?\b|\bdd\s+(?:[^;&|\n`)]*\s)?(if|of)=|\b(shred|wipefs|fdisk|parted)\b|(?:>>?|>\||>&|&>>?)\s*/etc/)"),
            ("floor_ssh_system_control", r"(?i)(\b(shutdown|reboot|poweroff|halt)\b|\bsystemctl\s+(stop|restart|disable|mask|reload)\b|\b(iptables|ip6tables|nft)\b|\bufw\s+(disable|delete|reset)\b|\b(chmod|chown)\b[^;&|\n`)]*(?:\s-[a-z]*r[a-z]*|\s--recursive)\b)"),
            ("floor_ssh_process_container_priv", r"(?i)(\bkill\s+(?:-[a-z0-9]+\s+)*(-9|-KILL|-SIGKILL|-s\s+(9|KILL|SIGKILL))\b|\bpkill\s+(?:-[a-z0-9]+\s+)*(-9|-KILL|-SIGKILL)\b|\bkillall\b|\bdocker\s+(rm|rmi|stop|kill|system\s+prune)\b|(?:^|[;&|\n(`]|\$\()\s*(?:(?:/[\w./-]+/)?|\\)?(sudo|su|doas|pkexec)\b|\b(drop\s+table|drop\s+database|truncate)\b|\b(curl|wget)\b[^;&|\n`]*\|\s*(?:(?:/[\w./-]+/)?)?(ba|z|da)?sh\b)"),
        ]),
        default_ssh_readonly_mutating: compile_rules(&[
            ("default_ssh_readonly_write_cmd", r"(?i)(?:^|[;&|\n(`]|\$\()\s*(?:(?:/[\w./-]+/)?|\\|command\s+|env\s+(?:[A-Za-z_][A-Za-z0-9_]*=\S*\s+)*)(tee|mv|cp|mkdir|touch|rm|rmdir|chmod|chown|chgrp|ln|dd|install|apt|apt-get|yum|dnf|brew|pacman|apk|zypper|useradd|userdel|usermod|passwd|chpasswd|rsync|scp|xargs|eval)\b"),
            ("default_ssh_readonly_inplace_edit", r"(?i)(\bsed\s+(?:-[a-z]+\s+)*-[a-z]*i|\bperl\s+(?:-[a-z]+\s+)*-[a-z]*[ie]|\bcrontab\s+-[er]\b|\b(pip|pip3|npm|pnpm|yarn)\s+(install|uninstall)\b|\bcurl\b[^|;&\n]*(?:\s(-o|--output|-O|-d|--data|--data-raw|--data-binary|--upload-file|-T)\b|\s-X\s*(POST|PUT|PATCH|DELETE)\b)|\bwget\b|\b(sh|bash|zsh|dash)\s+-[a-z]*c\b|\b(python|python3|ruby|node)\s+-[a-z]*[ce]\b|\bgit\s+(commit|push|reset|clean|checkout|rebase|merge)\b|\bdocker\s+(run|exec|build|pull|push|start|restart|create)\b|\bsystemctl\s+(start|enable|unmask)\b|\bservice\s+\S+\s+(start|stop|restart|reload)\b)"),
        ]),
        sensitive_fill_selector: compile_rules(&[
            ("sensitive_fill_en", r"(?i)(password|passwd|passcode|\bpwd\b|\bpin\b|\botp\b|2fa|mfa|totp|\bcvv\b|\bcvc\b|\bcsc\b|card[_-]?num|credit[_-]?card|\biban\b|\bssn\b|secret|token|api[_-]?key|auth[_-]?code|verification[_-]?code|security[_-]?code|private[_-]?key)"),
            ("sensitive_fill_cjk", r"(密码|口令|验证码|安全码|卡号|支付密码|动态码|密钥|令牌)"),
        ]),
        benign_cjk_submit_nouns: Regex::new(
            r"(提交记录|提交历史|提交信息|提交次数|提交人|发布时间|发布日期|发布版本|发布日志|发布说明|发布者|已发布|未发布|待发布)",
        )
        .expect("compile benign CJK submit nouns regex"),
    })
}

fn find_first_match(rules: &[CompiledRule], text: &str) -> Option<(&'static str, String)> {
    if text.trim().is_empty() {
        return None;
    }
    rules.iter().find_map(|rule| {
        rule.regex
            .find(text)
            .map(|m| (rule.id, m.as_str().to_string()))
    })
}

fn normalize_host(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("ssh://"))
        .unwrap_or(&trimmed);
    without_scheme
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .trim_end_matches('.')
        .to_string()
}

fn host_matches_scope(target: &str, scope: &str) -> bool {
    target == scope
        || target
            .strip_suffix(scope)
            .is_some_and(|prefix| prefix.ends_with('.'))
}

pub(crate) fn is_sensitive_fill_selector(selector: &str) -> bool {
    find_first_match(&catalog().sensitive_fill_selector, selector).is_some()
}

fn format_action(action: &BrowserAction, log_safe: bool) -> String {
    match action {
        BrowserAction::Navigate { url } => format!("navigate -> {url}"),
        BrowserAction::Wait { selector, ms } => match (selector, ms) {
            (Some(sel), Some(delay)) => format!("wait -> {sel} ({delay}ms)"),
            (Some(sel), None) => format!("wait -> {sel}"),
            (None, Some(delay)) => format!("wait -> {delay}ms"),
            (None, None) => "wait -> load".to_string(),
        },
        BrowserAction::Fill { selector, value } => {
            if log_safe {
                format!("fill -> {selector} ([REDACTED])")
            } else if is_sensitive_fill_selector(selector) {
                format!("fill -> {selector} = \"[REDACTED]\"")
            } else {
                format!("fill -> {selector} = \"{value}\"")
            }
        }
        BrowserAction::Click { selector } => format!("click -> {selector}"),
        BrowserAction::Snapshot {
            max_chars: Some(limit),
        } => format!("snapshot (max {limit} chars)"),
        BrowserAction::Snapshot { max_chars: None } => "snapshot".to_string(),
        BrowserAction::Screenshot => "screenshot".to_string(),
    }
}

pub(crate) fn format_action_preview(action: &BrowserAction) -> String {
    format_action(action, false)
}

pub fn format_action_log_safe(action: &BrowserAction) -> String {
    format_action(action, true)
}

pub fn summarize_actions_for_log(actions: &[BrowserAction]) -> Vec<String> {
    actions.iter().map(format_action_log_safe).collect()
}

fn collect_action_corpus(actions: &[BrowserAction]) -> String {
    let mut parts = Vec::with_capacity(actions.len() * 2);
    for action in actions {
        match action {
            BrowserAction::Navigate { url } => parts.push(url.as_str()),
            BrowserAction::Wait {
                selector: Some(sel),
                ..
            } => parts.push(sel.as_str()),
            BrowserAction::Fill { selector, value } => {
                parts.push(selector.as_str());
                parts.push(value.as_str());
            }
            BrowserAction::Click { selector } => parts.push(selector.as_str()),
            _ => {}
        }
    }
    parts.join("\n")
}

fn collect_submit_targets(actions: &[BrowserAction]) -> String {
    let nouns = &catalog().benign_cjk_submit_nouns;
    actions
        .iter()
        .filter_map(|a| match a {
            BrowserAction::Click { selector } => Some(nouns.replace_all(selector, "").into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn evaluate_user_rules(
    policy: &GuardPolicy,
    corpus: &str,
    target_host: Option<&str>,
    target_url: Option<&String>,
    actions_preview: &[String],
    category: RiskCategory,
) -> Vec<RiskFinding> {
    if let GuardPolicyLoadState::DenyAll(reason) = &policy.load_state {
        let msg =
            format!("[GRD-012] User guard policy is unavailable; all actions denied: {reason}");
        return vec![build_finding(
            category,
            msg,
            "policy.load_failed",
            RuleLayer::Custom,
            None,
            true,
            target_url.cloned(),
            actions_preview.to_vec(),
        )];
    }
    let normalized_target = target_host.map(normalize_host);
    let mut out = Vec::new();
    for rule in &policy.user_rules {
        if let Some(ref scope) = rule.scope_host {
            if !normalized_target
                .as_deref()
                .is_some_and(|h| host_matches_scope(h, scope))
            {
                continue;
            }
        }
        let Ok(re) = Regex::new(&rule.pattern) else {
            continue;
        };
        if let Some(m) = re.find(corpus) {
            let why = if rule.description.trim().is_empty() {
                format!("Matched custom user guardrail rule '{}'", rule.id)
            } else {
                rule.description.clone()
            };
            out.push(build_finding(
                category,
                why,
                rule.id.clone(),
                RuleLayer::Custom,
                Some(m.as_str().to_string()),
                matches!(rule.action, UserRuleAction::Deny),
                target_url.cloned(),
                actions_preview.to_vec(),
            ));
        }
    }
    out
}

pub fn evaluate_browser_risk_with_policy(
    actions: &[BrowserAction],
    current_url: Option<&str>,
    page_text: Option<&str>,
    policy: &GuardPolicy,
) -> RiskAssessment {
    let rules = catalog();
    let action_corpus = collect_action_corpus(actions);
    let submit_targets = collect_submit_targets(actions);
    let url_text = current_url.unwrap_or("");
    let body_text = page_text.unwrap_or("");
    let interactive = actions
        .iter()
        .any(|a| matches!(a, BrowserAction::Click { .. } | BrowserAction::Fill { .. }));
    let target_url = actions
        .iter()
        .rev()
        .find_map(|a| match a {
            BrowserAction::Navigate { url } => Some(url.clone()),
            _ => None,
        })
        .or_else(|| current_url.map(ToOwned::to_owned));
    let target_host = target_url.as_deref();
    let preview: Vec<String> = actions.iter().map(format_action_preview).collect();
    let mut findings = Vec::new();

    if let Some((id, snip)) = find_first_match(&rules.floor_payment, &action_corpus)
        .or_else(|| find_first_match(&rules.floor_payment, url_text))
        .or_else(|| {
            interactive
                .then(|| find_first_match(&rules.floor_payment, body_text))
                .flatten()
        })
    {
        findings.push(build_finding(
            RiskCategory::Payment,
            "Detected payment, checkout, or financial transfer operation; user confirmation is required before proceeding.",
            id,
            RuleLayer::Fixed,
            Some(snip),
            false,
            target_url.clone(),
            preview.clone(),
        ));
    }
    if let Some((id, snip)) = find_first_match(&rules.floor_captcha_or_2fa, &action_corpus)
        .or_else(|| find_first_match(&rules.floor_captcha_or_2fa, url_text))
        .or_else(|| find_first_match(&rules.floor_captcha_or_2fa, body_text))
    {
        findings.push(build_finding(
            RiskCategory::CaptchaOr2fa,
            "Detected CAPTCHA, 2FA, or human-verification challenge; agent must pause and hand off to user.",
            id,
            RuleLayer::Fixed,
            Some(snip),
            false,
            target_url.clone(),
            preview.clone(),
        ));
    }
    if let Some((id, snip)) = find_first_match(&rules.floor_delete_data, &action_corpus) {
        findings.push(build_finding(
            RiskCategory::DeleteData,
            "Detected destructive delete/purge/account-removal action; explicit user confirmation is required.",
            id,
            RuleLayer::Fixed,
            Some(snip),
            false,
            target_url.clone(),
            preview.clone(),
        ));
    }
    if let Some((id, snip)) = find_first_match(&rules.default_send_communication, &action_corpus) {
        if !policy.is_exempt(id, target_host) {
            findings.push(build_finding(
                RiskCategory::SendCommunication,
                "Detected outbound email, message, or public comment action; user confirmation is required.",
                id,
                RuleLayer::Default,
                Some(snip),
                false,
                target_url.clone(),
                preview.clone(),
            ));
        }
    }
    if let Some((id, snip)) = find_first_match(&rules.default_external_submit, &submit_targets) {
        if !policy.is_exempt(id, target_host) {
            findings.push(build_finding(
                RiskCategory::ExternalSubmit,
                "Detected external form submission or publish action; user confirmation is required.",
                id,
                RuleLayer::Default,
                Some(snip),
                false,
                target_url.clone(),
                preview.clone(),
            ));
        }
    }
    findings.extend(evaluate_user_rules(
        policy,
        &action_corpus,
        target_host,
        target_url.as_ref(),
        &preview,
        RiskCategory::ExternalSubmit,
    ));

    let denied_by_policy = findings.iter().any(|f| f.denied_by_policy);
    let primary = findings
        .iter()
        .find(|f| f.denied_by_policy)
        .cloned()
        .or_else(|| findings.first().cloned());
    RiskAssessment {
        requires_approval: primary.is_some(),
        denied_by_policy,
        finding: primary,
        all_findings: findings,
    }
}

pub fn evaluate_browser_risk(
    actions: &[BrowserAction],
    current_url: Option<&str>,
    page_text: Option<&str>,
) -> RiskAssessment {
    evaluate_browser_risk_with_policy(actions, current_url, page_text, &GuardPolicy::default())
}

pub fn assess_browser_actions(
    actions: &[BrowserAction],
    current_url: Option<&str>,
    page_text: Option<&str>,
) -> Option<RiskFinding> {
    evaluate_browser_risk(actions, current_url, page_text).finding
}

fn redirection_targets_dev_null(rest: &str) -> bool {
    let trimmed = rest.trim_start_matches([' ', '\t']);
    let candidate = trimmed
        .strip_prefix("'/dev/null'")
        .or_else(|| trimmed.strip_prefix("\"/dev/null\""))
        .or_else(|| trimmed.strip_prefix("/dev/null"));
    candidate.is_some_and(|after| {
        after.is_empty()
            || matches!(
                after.as_bytes()[0],
                b' ' | b'\t' | b';' | b'|' | b'&' | b')' | b'\n' | b'\r' | b'>' | b'<'
            )
    })
}

pub(crate) fn has_shell_file_redirection(command: &str) -> bool {
    let bytes = command.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'>' {
            let prev = i.checked_sub(1).map(|p| bytes[p]);
            let next = bytes.get(i + 1).copied();
            let next2 = bytes.get(i + 2).copied();
            let is_arrow_or_cmp = matches!(prev, Some(b'-' | b'=')) || next == Some(b'=');
            let is_fd_dup = next == Some(b'&') && matches!(next2, Some(b'0'..=b'9' | b'-'));
            let after = if matches!(next, Some(b'>' | b'|' | b'&')) {
                i + 2
            } else {
                i + 1
            };
            if !is_arrow_or_cmp
                && !is_fd_dup
                && !redirection_targets_dev_null(&command[after.min(bytes.len())..])
            {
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

pub fn assess_ssh_command_with_policy(
    host: &str,
    command: &str,
    read_only_mode: bool,
    policy: &GuardPolicy,
) -> Option<RiskFinding> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return None;
    }
    let rules = catalog();
    let host_clean = host.trim();
    let target_url = (!host_clean.is_empty()).then(|| format!("ssh://{host_clean}"));
    let preview = vec![format!("ssh {host_clean}: {trimmed}")];

    let custom_findings = evaluate_user_rules(
        policy,
        trimmed,
        Some(host_clean),
        target_url.as_ref(),
        &preview,
        RiskCategory::HighRiskSsh,
    );
    if let Some(denied) = custom_findings.iter().find(|f| f.denied_by_policy) {
        return Some(denied.clone());
    }
    if let Some((rule_id, snippet)) = find_first_match(&rules.floor_ssh_high_risk, trimmed) {
        return Some(build_finding(
            RiskCategory::HighRiskSsh,
            format!("Detected destructive or high-risk SSH command on {host_clean}; explicit user confirmation is required before execution."),
            rule_id,
            RuleLayer::Fixed,
            Some(snippet),
            false,
            target_url,
            preview,
        ));
    }
    if read_only_mode {
        if has_shell_file_redirection(trimmed)
            && !policy.is_exempt("default_ssh_readonly_redirection", Some(host_clean))
        {
            return Some(build_finding(
                RiskCategory::HighRiskSsh,
                format!("SSH host {host_clean} is in read-only mode and command redirects output to a file (`>` / `>>`); confirmation is required."),
                "default_ssh_readonly_redirection",
                RuleLayer::Default,
                Some(trimmed.to_string()),
                false,
                target_url,
                preview,
            ));
        }
        if let Some((rule_id, snippet)) =
            find_first_match(&rules.default_ssh_readonly_mutating, trimmed)
        {
            if !policy.is_exempt(rule_id, Some(host_clean)) {
                return Some(build_finding(
                    RiskCategory::HighRiskSsh,
                    format!("SSH host {host_clean} is in read-only mode and command may modify remote state; confirmation is required."),
                    rule_id,
                    RuleLayer::Default,
                    Some(snippet),
                    false,
                    target_url,
                    preview,
                ));
            }
        }
    }
    custom_findings.into_iter().next()
}

pub fn assess_ssh_command(host: &str, command: &str, read_only_mode: bool) -> Option<RiskFinding> {
    assess_ssh_command_with_policy(host, command, read_only_mode, &GuardPolicy::default())
}

#[cfg(test)]
#[path = "rules_tests.rs"]
mod tests;
