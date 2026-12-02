//! Hard Rust guardrails for Computer Use (`vercel-labs/agent-desktop`).
//!
//! Enforces Orca Mechanisms 3 & 4 unconditionally before any `ComputerDriver` invocation:
//! - Hard block on terminals, password managers, keychains, system settings, payment apps,
//!   and windows with protected credential or payment content across observe,
//!   screenshot, and act.
//! - Hard block on dangerous system shortcuts (`Cmd+Q`, `Alt+F4`, lock/logout, force-quit,
//!   permanent-delete shortcuts) and `close-app --force`.
//! - Interception of background actions that open popups/menus/dialogs over the user.
//! - Mandatory unified `AskGate` HITL confirmation (`RuleLayer::Fixed`) before escalating
//!   from strict headless semantic background execution to foreground physical input (`--headed`).

use chrono::Utc;
use uuid::Uuid;

use kernel::{
    AppError, AskKind, AskRequest, ComputerAction, ComputerActionRequest, ComputerWindowInfo,
    ErrorClass, RiskCategory, RuleLayer,
};

/// Guardrail finding requiring explicit user approval via unified `AskGate`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComputerGuardFinding {
    pub rule_id: &'static str,
    pub rule_layer: RuleLayer,
    pub category: RiskCategory,
    pub summary: String,
    pub why_asked: String,
    pub matched_snippet: String,
    pub actions_preview: Vec<String>,
    /// True when approving this finding grants foreground physical input (`--headed`) for this action.
    pub escalate_to_headed: bool,
}

impl ComputerGuardFinding {
    pub fn into_approval_request(self, conversation_id: String) -> AskRequest {
        AskRequest {
            request_id: Uuid::new_v4().to_string(),
            conversation_id,
            space_id: None,
            kind: AskKind::GuardAction,
            category: self.category,
            summary: self.summary,
            why_asked: self.why_asked,
            rule_id: Some(self.rule_id.to_string()),
            rule_layer: Some(self.rule_layer),
            matched_snippet: Some(self.matched_snippet),
            merged_items: Vec::new(),
            target_url: None,
            actions_preview: self.actions_preview,
            created_at: Utc::now().to_rfc3339(),
        }
    }
}

/// Deterministic decision returned by `assess_computer_action`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComputerGuardDecision {
    AllowHeadless,
    RequireAsk(ComputerGuardFinding),
    HardDeny { code: &'static str, reason: String },
}

const SENSITIVE_APP_PATTERNS: &[&str] = &[
    "1password",
    "bitwarden",
    "keepass",
    "keepassxc",
    "lastpass",
    "dashlane",
    "enpass",
    "nordpass",
    "proton pass",
    "protonpass",
    "roboform",
    "keychain access",
    "钥匙串访问",
    "钥匙串",
    "鑰匙圈存取",
    "鑰匙圈",
    "passwords",
    "密码",
    "密碼",
    "securityagent",
    "coreautha",
    "localauthentication",
    "wallet",
    "钱包",
    "錢包",
    "com.apple.keychainaccess",
    "com.apple.passwords",
    "com.agilebits.onepassword",
    "com.bitwarden.desktop",
    "org.keepassxc.keepassxc",
    "microsoft.windowsterminal",
    "windows.immersivecontrolpanel",
    "com.apple.passbook",
    "alipay",
    "paypal",
    "wechat pay",
    "wechatpay",
    "apple pay",
    "google pay",
    "samsung pay",
    "payment",
    "支付宝",
    "支付寶",
    "微信支付",
];

// These short names are matched in full, so an unrelated app title can use words such as "terminal".
const PROTECTED_APP_NAMES: &[&str] = &[
    "terminal",
    "terminal emulator",
    "com.apple.terminal",
    "终端",
    "终端模拟器",
    "終端機",
    "終端機模擬器",
    "iterm",
    "iterm2",
    "com.googlecode.iterm2",
    "windowsterminal",
    "windows terminal",
    "powershell",
    "windows powershell",
    "pwsh",
    "command prompt",
    "cmd",
    "conhost",
    "wt",
    "命令提示符",
    "命令提示字元",
    "命令提示字元視窗",
    "命令提示符窗口",
    "console",
    "gnome console",
    "org.gnome.console",
    "gnome-terminal",
    "org.gnome.terminal",
    "xterm",
    "konsole",
    "org.kde.konsole",
    "xfce4-terminal",
    "mate-terminal",
    "alacritty",
    "org.alacritty",
    "ghostty",
    "com.mitchellh.ghostty",
    "kitty",
    "net.kovidgoyal.kitty",
    "wezterm",
    "org.wezfurlong.wezterm",
    "warp",
    "dev.warp.warp-stable",
    "settings",
    "systemsettings",
    "system settings",
    "system preferences",
    "系统设置",
    "系统偏好设置",
    "系統設定",
    "系統偏好設定",
    "com.apple.systempreferences",
    "com.apple.systemsettings",
    "org.gnome.settings",
    "gnome-control-center",
    "systemsettings5",
    "systemsettings6",
    "cash app",
    "venmo",
];

const SENSITIVE_TITLE_PATTERNS: &[&str] = &[
    "password",
    "passkey",
    "2fa",
    "two-factor",
    "authenticator",
    "one-time code",
    "seed phrase",
    "recovery key",
    "private key",
    "credit card",
    "checkout",
    "payment",
    "banking",
    "alipay",
    "wechat pay",
    "钥匙串",
    "密码",
    "密码管理",
    "通行密钥",
    "验证码",
    "收银台",
    "支付",
    "付款",
    "转账",
    "银行卡",
    "助记词",
    "私钥",
    "鑰匙圈",
    "密碼",
    "密碼管理",
    "通行密鑰",
    "驗證碼",
    "收銀台",
    "轉帳",
    "銀行卡",
    "信用卡",
    "結帳",
    "助記詞",
    "私鑰",
];

const HIGH_RISK_LABEL_PATTERNS: &[&str] = &[
    "send",
    "pay",
    "purchase",
    "checkout",
    "transfer",
    "delete",
    "remove",
    "erase",
    "format",
    "uninstall",
    "publish",
    "submit",
    "allow",
    "grant",
    "authorize",
    "approve",
    "发送",
    "支付",
    "付款",
    "下单",
    "转账",
    "删除",
    "移除",
    "清空",
    "卸载",
    "发布",
    "提交",
    "允许",
    "授权",
    "發送",
    "傳送",
    "下單",
    "結帳",
    "轉帳",
    "刪除",
    "卸載",
    "解除安裝",
    "發布",
    "發佈",
    "允許",
    "授權",
    "核准",
];

/// Applies fixed application and window privacy rules to both caller hints and OS discovery.
pub fn assess_computer_target_privacy(
    app: Option<&str>,
    window_title: Option<&str>,
) -> Option<String> {
    if let Some(app) = app {
        let lower = app.trim().to_ascii_lowercase();
        let name = lower
            .rsplit_once(['/', '\\'])
            .map_or(lower.as_str(), |(_, name)| name);
        let name = match name
            .strip_suffix(".app")
            .or_else(|| name.strip_suffix(".exe"))
        {
            Some(stem) => stem,
            None => name,
        };
        if PROTECTED_APP_NAMES.contains(&name)
            || SENSITIVE_APP_PATTERNS
                .iter()
                .any(|pattern| lower.contains(pattern))
        {
            return Some("This application is protected from desktop automation".to_owned());
        }
    }
    if let Some(title) = window_title {
        let lower = title.trim().to_ascii_lowercase();
        if SENSITIVE_TITLE_PATTERNS
            .iter()
            .any(|pattern| lower.contains(pattern))
        {
            return Some(
                "This window contains protected payment or credential information".to_owned(),
            );
        }
    }
    None
}

/// Projects raw OS inventory before its metadata leaves the desktop privacy boundary.
pub(crate) fn retain_discoverable_windows(windows: &mut Vec<ComputerWindowInfo>) {
    windows.retain(|window| {
        !window.app_name.trim().is_empty()
            && assess_computer_target_privacy(Some(&window.app_name), Some(&window.title)).is_none()
    });
}

pub fn enforce_computer_target_privacy(
    app: Option<&str>,
    window_title: Option<&str>,
) -> Result<(), AppError> {
    if let Some(reason) = assess_computer_target_privacy(app, window_title) {
        return Err(AppError::coded("CMP-040", ErrorClass::UserFixable, reason));
    }
    Ok(())
}

/// Normalizes a keyboard shortcut combo into canonical sorted modifiers + canonical key.
pub fn normalize_key_combo(raw: &str) -> String {
    let mut modifiers: Vec<&'static str> = Vec::new();
    let mut keys: Vec<String> = Vec::new();

    for part in raw.split('+').map(str::trim).filter(|s| !s.is_empty()) {
        let lower = part.to_ascii_lowercase();
        match lower.as_str() {
            "cmd" | "command" | "meta" => modifiers.push("cmd"),
            "win" | "super" | "windows" => modifiers.push("super"),
            "ctrl" | "control" => modifiers.push("ctrl"),
            "alt" | "opt" | "option" => modifiers.push("alt"),
            "shift" => modifiers.push("shift"),
            "esc" | "escape" => keys.push("escape".to_string()),
            "del" | "delete" | "backspace" => keys.push("delete".to_string()),
            "enter" | "return" => keys.push("return".to_string()),
            "space" | "spacebar" => keys.push("space".to_string()),
            "comma" | "," => keys.push(",".to_string()),
            other => keys.push(other.to_string()),
        }
    }

    modifiers.sort_unstable();
    modifiers.dedup();
    let mut all: Vec<String> = modifiers.into_iter().map(ToString::to_string).collect();
    all.extend(keys);
    all.join("+")
}

/// Returns `Some(reason)` if `combo` is a dangerous system-level quit/lock/logout/wipe shortcut.
pub fn check_dangerous_system_shortcut(combo: &str) -> Option<String> {
    let norm = normalize_key_combo(combo);
    let reason = match norm.as_str() {
        "cmd+q" | "alt+cmd+q" | "cmd+shift+q" | "alt+cmd+shift+q" => {
            "application quit / macOS logout shortcut"
        }
        "alt+f4" => "window/application force-close shortcut (Alt+F4)",
        "alt+cmd+escape" => "macOS Force Quit dialog shortcut",
        "alt+ctrl+delete" => "OS security/reboot interrupt shortcut (Ctrl+Alt+Delete)",
        "cmd+ctrl+q" | "alt+ctrl+l" | "super+l" | "alt+cmd+eject" => {
            "screen lock / sleep / session lock shortcut"
        }
        "cmd+shift+delete" | "shift+delete" => "permanent delete / empty trash shortcut",
        "alt+cmd+ctrl+eject" | "cmd+ctrl+power" => "system shutdown / restart shortcut",
        _ => return None,
    };
    Some(format!(
        "Blocked dangerous system shortcut '{combo}' (normalized '{norm}'): {reason}"
    ))
}

/// Returns true if a shortcut commonly spawns modal OS/file dialogs, switches foreground windows,
/// closes windows/tabs, or moves items to trash when invoked in background mode.
pub fn is_background_dialog_shortcut(combo: &str) -> bool {
    let norm = normalize_key_combo(combo);
    matches!(
        norm.as_str(),
        "cmd+o"
            | "ctrl+o"
            | "cmd+s"
            | "ctrl+s"
            | "cmd+shift+s"
            | "ctrl+shift+s"
            | "cmd+p"
            | "ctrl+p"
            | "cmd+space"
            | "alt+space"
            | "cmd+tab"
            | "alt+tab"
            | "cmd+,"
            | "ctrl+,"
            | "cmd+w"
            | "ctrl+w"
            | "cmd+shift+w"
            | "ctrl+shift+w"
            | "cmd+delete"
    )
}

/// Extracts effective `(app, window_id, window_title)` from a `ComputerActionRequest`,
/// preferring action-embedded target metadata over top-level request metadata.
pub fn effective_action_target(
    req: &ComputerActionRequest,
) -> (Option<&str>, Option<&str>, Option<&str>) {
    let app = action_target_app(req).filter(|s| !s.trim().is_empty());
    let wid = match &req.action {
        ComputerAction::PressKey { window_id, .. }
        | ComputerAction::FocusWindow { window_id, .. } => {
            window_id.as_deref().or(req.window_id.as_deref())
        }
        _ => req.window_id.as_deref(),
    }
    .filter(|s| !s.trim().is_empty());
    let title = action_target_title(req).filter(|s| !s.trim().is_empty());
    (app, wid, title)
}

fn action_target_app(req: &ComputerActionRequest) -> Option<&str> {
    match &req.action {
        ComputerAction::PressKey { app, .. } => app.as_deref().or(req.app.as_deref()),
        ComputerAction::FocusWindow { app, .. } => app.as_deref().or(req.app.as_deref()),
        ComputerAction::LaunchApp { app, .. } | ComputerAction::CloseApp { app, .. } => {
            Some(app.as_str())
        }
        _ => req.app.as_deref(),
    }
}

fn action_target_title(req: &ComputerActionRequest) -> Option<&str> {
    match &req.action {
        ComputerAction::FocusWindow { title, .. } => {
            title.as_deref().or(req.window_title.as_deref())
        }
        _ => req.window_title.as_deref(),
    }
}

fn format_action_preview(req: &ComputerActionRequest) -> String {
    let (eff_app, eff_wid, _) = effective_action_target(req);
    let app = eff_app.or(eff_wid).unwrap_or("active-window");
    let untargeted_press = matches!(req.action, ComputerAction::PressKey { .. })
        && eff_app.is_none()
        && eff_wid.is_none();
    let mode = if req.headed || req.action.requires_foreground_escalation() || untargeted_press {
        "headed/foreground"
    } else {
        "headless/background"
    };
    let base = match &req.action {
        ComputerAction::Click { target_ref } => format!("[{mode}] click {target_ref} on {app}"),
        ComputerAction::Type { target_ref, text } => {
            format!(
                "[{mode}] type ({} chars) into {target_ref} on {app}",
                text.chars().count()
            )
        }
        ComputerAction::SetValue { target_ref, value } => format!(
            "[{mode}] set-value ({} chars) on {target_ref} ({app})",
            value.chars().count()
        ),
        ComputerAction::PressKey { combo, .. } => format!("[{mode}] press '{combo}' on {app}"),
        ComputerAction::RightClick { target_ref } => {
            format!("[{mode}] right-click {target_ref} on {app}")
        }
        ComputerAction::DoubleClick { target_ref } => {
            format!("[{mode}] double-click {target_ref} on {app}")
        }
        ComputerAction::TripleClick { target_ref } => {
            format!("[{mode}] triple-click {target_ref} on {app}")
        }
        ComputerAction::Hover { target_ref } => format!("[{mode}] hover {target_ref} on {app}"),
        ComputerAction::MouseClick { x, y, button, .. } => format!(
            "[{mode}] mouse-click ({}, {}) button={} on {app}",
            x.round() as i64,
            y.round() as i64,
            button.as_deref().unwrap_or("left")
        ),
        ComputerAction::FocusWindow { .. } => format!("[{mode}] focus-window on {app}"),
        ComputerAction::LaunchApp { app, activate } => {
            format!("[{mode}] launch '{app}' (activate={activate})")
        }
        ComputerAction::CloseApp { app, force } => {
            format!("[{mode}] close-app '{app}' (force={force})")
        }
        other => format!("[{mode}] {} on {app}", other.action_name()),
    };
    match req
        .target_label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(lbl) => format!("{base} (label: {lbl})"),
        None => base,
    }
}

/// Evaluates a `ComputerActionRequest` against all hard privacy, dangerous-operation,
/// background-popup, and foreground-escalation guardrails.
pub fn assess_computer_action(req: &ComputerActionRequest) -> ComputerGuardDecision {
    let (target_app, target_wid, target_title) = effective_action_target(req);

    // 1. Privacy / sensitive app & window hard deny (cannot be approved around).
    if let Some(reason) = assess_computer_target_privacy(target_app, target_title)
        .or_else(|| assess_computer_target_privacy(req.app.as_deref(), req.window_title.as_deref()))
    {
        return ComputerGuardDecision::HardDeny {
            code: "CMP-040",
            reason,
        };
    }

    // 2. Dangerous system shortcuts & force-kill hard deny.
    if let ComputerAction::PressKey { ref combo, .. } = req.action {
        if let Some(reason) = check_dangerous_system_shortcut(combo) {
            return ComputerGuardDecision::HardDeny {
                code: "CMP-041",
                reason,
            };
        }
    }
    if let ComputerAction::CloseApp {
        ref app,
        force: true,
    } = req.action
    {
        return ComputerGuardDecision::HardDeny {
            code: "CMP-042",
            reason: format!(
                "Blocked forced termination of '{app}' (`close-app --force` is disabled to prevent unsaved data loss)"
            ),
        };
    }

    let preview = format_action_preview(req);
    let app_display = target_app
        .or(target_wid)
        .unwrap_or("active foreground window");

    // 3. Graceful app close requires Fixed-layer confirmation.
    if let ComputerAction::CloseApp {
        ref app,
        force: false,
    } = req.action
    {
        return ComputerGuardDecision::RequireAsk(ComputerGuardFinding {
            rule_id: "computer_close_app",
            rule_layer: RuleLayer::Fixed,
            category: RiskCategory::DeleteData,
            summary: format!("Confirm closing desktop application '{app}'"),
            why_asked: format!(
                "Closing '{app}' may discard unsaved changes and requires explicit confirmation."
            ),
            matched_snippet: preview.clone(),
            actions_preview: vec![preview],
            escalate_to_headed: req.headed,
        });
    }

    // 4. Mechanism 4 — HITL foreground escalation (`--headed`, inherently physical/focus actions,
    // or untargeted `PressKey` with neither `app` nor `window_id` which types into the user's active window).
    let untargeted_press = matches!(req.action, ComputerAction::PressKey { .. })
        && target_app.is_none()
        && target_wid.is_none();
    if req.headed || req.action.requires_foreground_escalation() || untargeted_press {
        return ComputerGuardDecision::RequireAsk(ComputerGuardFinding {
            rule_id: "computer_foreground_escalation",
            rule_layer: RuleLayer::Fixed,
            category: RiskCategory::ComputerControl,
            summary: format!(
                "Confirm foreground desktop control on {app_display} ({})",
                req.action.action_name()
            ),
            why_asked: format!(
                "This action escalates from headless background mode to foreground physical input (--headed) on '{app_display}', which will bring the window forward or move the pointer/keyboard focus."
            ),
            matched_snippet: preview.clone(),
            actions_preview: vec![preview],
            escalate_to_headed: true,
        });
    }

    // 5. Mechanism 3 — Intercept background actions that pop menus/dialogs over the user.
    if matches!(req.action, ComputerAction::RightClick { .. }) {
        return ComputerGuardDecision::RequireAsk(ComputerGuardFinding {
            rule_id: "computer_background_popup",
            rule_layer: RuleLayer::Default,
            category: RiskCategory::ComputerControl,
            summary: format!("Confirm opening context menu on {app_display}"),
            why_asked: "Right-clicking in background mode opens a floating context menu overlay over your screen and requires confirmation.".to_string(),
            matched_snippet: preview.clone(),
            actions_preview: vec![preview],
            escalate_to_headed: false,
        });
    }

    if let ComputerAction::PressKey { ref combo, .. } = req.action {
        if is_background_dialog_shortcut(combo) {
            return ComputerGuardDecision::RequireAsk(ComputerGuardFinding {
                rule_id: "computer_background_dialog_shortcut",
                rule_layer: RuleLayer::Default,
                category: RiskCategory::ComputerControl,
                summary: format!("Confirm shortcut '{combo}' on {app_display}"),
                why_asked: format!(
                    "Shortcut '{combo}' can open a system/file dialog or switch foreground windows over your work."
                ),
                matched_snippet: combo.clone(),
                actions_preview: vec![preview],
                escalate_to_headed: false,
            });
        }
    }

    // 6. Intercept sensitive UI target labels (send / pay / delete / authorize / submit).
    if let Some(label) = req
        .target_label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let lower = label.to_ascii_lowercase();
        if let Some(pat) = HIGH_RISK_LABEL_PATTERNS
            .iter()
            .find(|kw| lower.contains(**kw))
        {
            return ComputerGuardDecision::RequireAsk(ComputerGuardFinding {
                rule_id: "computer_sensitive_target_action",
                rule_layer: RuleLayer::Fixed,
                category: RiskCategory::ComputerControl,
                summary: format!("Confirm sensitive desktop action '{label}' on {app_display}"),
                why_asked: format!(
                    "Target control '{label}' matches high-risk action keyword '{pat}' and requires confirmation."
                ),
                matched_snippet: label.to_string(),
                actions_preview: vec![preview],
                escalate_to_headed: false,
            });
        }
    }

    ComputerGuardDecision::AllowHeadless
}

#[cfg(test)]
#[path = "computer_guard_tests.rs"]
mod tests;
