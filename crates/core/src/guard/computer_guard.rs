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
mod tests {
    use super::*;

    fn base_req(action: ComputerAction) -> ComputerActionRequest {
        ComputerActionRequest {
            action,
            app: Some("Calculator".to_string()),
            window_id: Some("w-10".to_string()),
            window_title: Some("Calculator".to_string()),
            target_label: None,
            headed: false,
            verify_effect: true,
            timeout_ms: None,
        }
    }

    #[test]
    fn blocks_sensitive_apps_independently_of_the_window_title() {
        for (app, title) in [
            (Some("com.apple.Terminal"), Some("Untitled")),
            (Some("Terminal"), Some("Untitled")),
            (Some("com.apple.systempreferences"), Some("Wallpaper")),
            (Some("System Settings"), Some("Wallpaper")),
            (Some("Wallet"), Some("Home")),
            (Some("1Password"), Some("Vault")),
            (Some("Bitwarden"), Some("Main")),
            (Some("Keychain Access"), Some("login")),
            (Some("钥匙串访问"), Some("登录")),
            (Some("System Settings"), Some("Privacy & Security")),
            (Some("系统设置"), Some("隐私与安全性")),
            (Some("System Settings"), None),
            (Some("Google Chrome"), Some("Checkout - Payment")),
            (Some("微信"), Some("收银台 - 确认支付")),
        ] {
            assert!(
                assess_computer_target_privacy(app, title).is_some(),
                "expected hard privacy block for app={app:?}, title={title:?}"
            );
        }

        assert!(assess_computer_target_privacy(Some("Calculator"), Some("Calculator")).is_none());
        assert!(assess_computer_target_privacy(Some("Notes"), Some("Meeting Notes")).is_none());
    }

    #[test]
    fn discovery_retains_only_identified_windows_that_pass_the_fixed_privacy_rules() {
        let mut windows: Vec<_> = [
            ("TextEdit", "Notes"),
            ("Terminal", "private marker"),
            ("", "unknown owner"),
            ("Firefox", "Checkout"),
            ("PayPal", "Home"),
            ("Calculator", "Calculator"),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (app, title))| ComputerWindowInfo {
            id: index.to_string(),
            app_name: app.to_string(),
            title: title.to_string(),
            pid: 1,
            visible: true,
            is_focused: false,
            accessible: true,
            bounds: None,
        })
        .collect();
        retain_discoverable_windows(&mut windows);
        let apps: Vec<_> = windows
            .iter()
            .map(|window| window.app_name.as_str())
            .collect();
        assert_eq!(apps, ["TextEdit", "Calculator"]);
    }

    #[test]
    fn protected_display_names_and_application_ids_deny_access_before_action_approval() {
        for app in [
            "com.googlecode.iterm2",
            "iTerm2",
            "org.gnome.Console",
            "WindowsTerminal.exe",
            "終端機",
            "终端",
            "org.gnome.Settings",
            "SystemSettings.exe",
            "系統偏好設定",
            "PayPal",
            "支付寶",
            "微信支付",
            "Alipay",
            "1Password",
            "Keychain Access",
        ] {
            let mut request = base_req(ComputerAction::FocusWindow {
                app: Some(app.to_owned()),
                window_id: None,
                title: Some("Home".to_owned()),
            });
            request.window_id = None;
            request.app = None;
            request.window_title = None;
            assert!(
                matches!(
                    assess_computer_action(&request),
                    ComputerGuardDecision::HardDeny {
                        code: "CMP-040",
                        ..
                    }
                ),
                "{app}"
            );
        }
        let title = "Checkout – private window marker";
        let detail = enforce_computer_target_privacy(Some("Browser"), Some(title)).unwrap_err();
        assert_eq!(detail.code(), "CMP-040");
        assert!(!detail.to_string().contains("private window marker"));
        assert!(enforce_computer_target_privacy(Some("Terminal Velocity"), Some("Home")).is_ok());
    }

    #[test]
    fn blocks_traditional_chinese_apps_panes_titles_high_risk_labels_and_macos_bundle_ids() {
        // Traditional Chinese (zh-TW) sensitive apps & macOS bundle IDs
        for (app, title) in [
            (Some("鑰匙圈存取"), Some("登入")),
            (Some("鑰匙圈"), None),
            (Some("密碼"), Some("所有項目")),
            (Some("錢包"), Some("Apple Pay")),
            (Some("com.apple.keychainaccess"), Some("login")),
            (Some("com.apple.passwords"), Some("Passwords")),
            (Some("com.agilebits.onepassword"), Some("Vault")),
            (Some("com.agilebits.onepassword7"), Some("Vault")),
            (Some("com.bitwarden.desktop"), Some("Vault")),
            (Some("org.keepassxc.keepassxc"), Some("Database")),
            // Traditional Chinese System Settings & bundle ID with sensitive panes or empty title
            (Some("系統設定"), None),
            (Some("系統偏好設定"), Some("隱私權與安全性")),
            (Some("系統設定"), Some("隱私")),
            (Some("系統設定"), Some("輔助使用")),
            (Some("系統設定"), Some("螢幕錄製")),
            (Some("系統設定"), Some("觸控 ID 與密碼")),
            (Some("com.apple.systempreferences"), None),
            (
                Some("com.apple.systempreferences"),
                Some("Privacy & Security"),
            ),
            (Some("com.apple.systempreferences"), Some("輔助使用")),
            // Traditional & Simplified Chinese sensitive titles in ordinary apps
            (Some("Safari"), Some("銀行轉帳確認")),
            (Some("Messages"), Some("登入驗證碼")),
            (Some("Notes"), Some("錢包助記詞備份")),
            (Some("TextEdit"), Some("SSH 私鑰")),
            (Some("Chrome"), Some("密碼管理工具")),
            (Some("Safari"), Some("輸入密碼")),
            (Some("Chrome"), Some("修改密码 - 账户中心")),
            (Some("系统设置"), Some("登录项")),
            (Some("系統設定"), Some("檔案保險箱")),
            (Some("系统设置"), Some("文件保险箱")),
        ] {
            assert!(
                assess_computer_target_privacy(app, title).is_some(),
                "expected hard privacy block for app={app:?}, title={title:?}"
            );
        }

        assert!(assess_computer_target_privacy(Some("系統設定"), Some("背景圖片")).is_some());
        assert!(assess_computer_target_privacy(
            Some("com.apple.systempreferences"),
            Some("Wallpaper")
        )
        .is_some());

        // Traditional Chinese high-risk action labels require Fixed HITL confirmation
        for label in ["立即轉帳", "刪除檔案", "傳送訊息", "允許存取", "授權登入"]
        {
            let mut req = base_req(ComputerAction::Click {
                target_ref: "@s1:e9".to_string(),
            });
            req.target_label = Some(label.to_string());
            let decision = assess_computer_action(&req);
            match decision {
                ComputerGuardDecision::RequireAsk(finding) => {
                    assert_eq!(finding.rule_id, "computer_sensitive_target_action");
                    assert_eq!(finding.rule_layer, RuleLayer::Fixed);
                    assert_eq!(
                        finding.actions_preview[0].matches(&format!("(label: {label})")).count(),
                        1,
                        "actions_preview must not duplicate label suffix: {}",
                        finding.actions_preview[0]
                    );
                }
                other => panic!(
                    "expected Fixed HITL for Traditional Chinese high-risk label '{label}', got {other:?}"
                ),
            }
        }
    }

    #[test]
    fn hard_denies_dangerous_system_shortcuts_regardless_of_case_or_modifier_order() {
        for combo in [
            "cmd+q",
            "CMD+Q",
            "cmd+option+q",
            "Command+Shift+Q",
            "shift+meta+q",
            "Alt+F4",
            "option+f4",
            "ctrl+cmd+q",
            "cmd+alt+esc",
            "ctrl+alt+del",
            "win+l",
            "super+l",
            "cmd+shift+delete",
        ] {
            let req = base_req(ComputerAction::PressKey {
                combo: combo.to_string(),
                app: Some("Notes".to_string()),
                window_id: None,
            });
            assert!(
                matches!(
                    assess_computer_action(&req),
                    ComputerGuardDecision::HardDeny {
                        code: "CMP-041",
                        ..
                    }
                ),
                "expected CMP-041 hard deny for shortcut '{combo}'"
            );
        }

        // Benign non-dialog shortcuts remain allowed headless.
        let copy_req = base_req(ComputerAction::PressKey {
            combo: "cmd+c".to_string(),
            app: Some("Notes".to_string()),
            window_id: None,
        });
        assert_eq!(
            assess_computer_action(&copy_req),
            ComputerGuardDecision::AllowHeadless
        );
    }

    #[test]
    fn intercepts_background_popups_dialogs_and_sensitive_labels() {
        let rc = base_req(ComputerAction::RightClick {
            target_ref: "@s1:e2".to_string(),
        });
        assert!(matches!(
            assess_computer_action(&rc),
            ComputerGuardDecision::RequireAsk(ComputerGuardFinding {
                rule_id: "computer_background_popup",
                escalate_to_headed: false,
                ..
            })
        ));

        let open_dlg = base_req(ComputerAction::PressKey {
            combo: "cmd+o".to_string(),
            app: Some("TextEdit".to_string()),
            window_id: None,
        });
        assert!(matches!(
            assess_computer_action(&open_dlg),
            ComputerGuardDecision::RequireAsk(ComputerGuardFinding {
                rule_id: "computer_background_dialog_shortcut",
                ..
            })
        ));

        let mut send_click = base_req(ComputerAction::Click {
            target_ref: "@s1:e5".to_string(),
        });
        send_click.target_label = Some("Send Message".to_string());
        assert!(matches!(
            assess_computer_action(&send_click),
            ComputerGuardDecision::RequireAsk(ComputerGuardFinding {
                rule_id: "computer_sensitive_target_action",
                rule_layer: RuleLayer::Fixed,
                ..
            })
        ));
    }

    #[test]
    fn requires_fixed_hitl_confirmation_for_foreground_escalation() {
        let mut explicit_headed = base_req(ComputerAction::Click {
            target_ref: "@s1:e1".to_string(),
        });
        explicit_headed.headed = true;
        assert!(matches!(
            assess_computer_action(&explicit_headed),
            ComputerGuardDecision::RequireAsk(ComputerGuardFinding {
                rule_id: "computer_foreground_escalation",
                rule_layer: RuleLayer::Fixed,
                escalate_to_headed: true,
                ..
            })
        ));

        // Physical action forces foreground escalation even if caller passed headed=false.
        let mouse = base_req(ComputerAction::MouseClick {
            x: 100.0,
            y: 200.0,
            button: None,
            count: None,
        });
        assert!(matches!(
            assess_computer_action(&mouse),
            ComputerGuardDecision::RequireAsk(ComputerGuardFinding {
                rule_id: "computer_foreground_escalation",
                rule_layer: RuleLayer::Fixed,
                escalate_to_headed: true,
                ..
            })
        ));

        // Plain headless semantic click on benign app proceeds directly.
        let safe_click = base_req(ComputerAction::Click {
            target_ref: "@s1:e1".to_string(),
        });
        assert_eq!(
            assess_computer_action(&safe_click),
            ComputerGuardDecision::AllowHeadless
        );

        // Untargeted PressKey (no app, no window_id) injects into active foreground window -> Fixed HITL!
        let untargeted_key = ComputerActionRequest {
            action: ComputerAction::PressKey {
                combo: "return".to_string(),
                app: None,
                window_id: None,
            },
            app: None,
            window_id: None,
            window_title: None,
            target_label: Some("Submit".to_string()),
            headed: false,
            verify_effect: true,
            timeout_ms: None,
        };
        match assess_computer_action(&untargeted_key) {
            ComputerGuardDecision::RequireAsk(finding) => {
                assert_eq!(finding.rule_id, "computer_foreground_escalation");
                assert_eq!(finding.rule_layer, RuleLayer::Fixed);
                assert!(finding.escalate_to_headed);
                assert!(
                    finding.actions_preview[0].contains("(label: Submit)"),
                    "preview must expose target_label"
                );
            }
            other => panic!(
                "expected Fixed foreground escalation for untargeted PressKey, got {other:?}"
            ),
        }

        // Window-close shortcut (cmd+w) requires confirmation in background mode.
        let close_win = base_req(ComputerAction::PressKey {
            combo: "cmd+w".to_string(),
            app: Some("Notes".to_string()),
            window_id: None,
        });
        assert!(matches!(
            assess_computer_action(&close_win),
            ComputerGuardDecision::RequireAsk(ComputerGuardFinding {
                rule_id: "computer_background_dialog_shortcut",
                ..
            })
        ));
    }
}
