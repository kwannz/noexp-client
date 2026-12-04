//! 职责：桌面控制（Computer Use）的隐私应用黑名单、高危系统快捷键拦截与前台提权审批护栏（Layer 0）。
//! 边界与依赖：位于 `crates/core/src/guard`，仅依赖 `kernel`、`chrono` 与 `uuid`。
//! 核心不变量/约束：终端、钥匙串、密码管理器、系统设置与支付窗口无条件拒绝（`CMP-040`）；系统强退/清盘快捷键（`CMP-041`）与强制关应用（`CMP-042`）硬拒绝；前台物理输入必须经 `AskGate` 逐次确认。

use chrono::Utc;
use uuid::Uuid;

use kernel::{
    AppError, AskKind, AskRequest, ComputerAction, ComputerActionRequest, ComputerWindowInfo,
    ErrorClass, RiskCategory, RuleLayer,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComputerGuardFinding {
    pub rule_id: &'static str,
    pub rule_layer: RuleLayer,
    pub category: RiskCategory,
    pub summary: String,
    pub why_asked: String,
    pub matched_snippet: String,
    pub actions_preview: Vec<String>,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComputerGuardDecision {
    AllowHeadless,
    RequireAsk(ComputerGuardFinding),
    HardDeny { code: &'static str, reason: String },
}

#[allow(clippy::too_many_arguments)]
fn require_ask(
    rule_id: &'static str,
    rule_layer: RuleLayer,
    category: RiskCategory,
    summary: String,
    why_asked: impl Into<String>,
    matched_snippet: impl Into<String>,
    preview: String,
    escalate_to_headed: bool,
) -> ComputerGuardDecision {
    ComputerGuardDecision::RequireAsk(ComputerGuardFinding {
        rule_id,
        rule_layer,
        category,
        summary,
        why_asked: why_asked.into(),
        matched_snippet: matched_snippet.into(),
        actions_preview: vec![preview],
        escalate_to_headed,
    })
}

#[rustfmt::skip]
const SENSITIVE_APP_PATTERNS: &[&str] = &[
    "1password", "bitwarden", "keepass", "keepassxc", "lastpass", "dashlane", "enpass", "nordpass",
    "proton pass", "protonpass", "roboform", "keychain access", "钥匙串访问", "钥匙串", "鑰匙圈存取", "鑰匙圈",
    "passwords", "密码", "密碼", "securityagent", "coreautha", "localauthentication", "wallet", "钱包", "錢包",
    "com.apple.keychainaccess", "com.apple.passwords", "com.agilebits.onepassword", "com.bitwarden.desktop",
    "org.keepassxc.keepassxc", "microsoft.windowsterminal", "windows.immersivecontrolpanel", "com.apple.passbook",
    "alipay", "paypal", "wechat pay", "wechatpay", "apple pay", "google pay", "samsung pay", "payment",
    "支付宝", "支付寶", "微信支付",
];

#[rustfmt::skip]
const PROTECTED_APP_NAMES: &[&str] = &[
    "terminal", "terminal emulator", "com.apple.terminal", "终端", "终端模拟器", "終端機", "終端機模擬器",
    "iterm", "iterm2", "com.googlecode.iterm2", "windowsterminal", "windows terminal", "powershell",
    "windows powershell", "pwsh", "command prompt", "cmd", "conhost", "wt", "命令提示符", "命令提示字元",
    "命令提示字元視窗", "命令提示符窗口", "console", "gnome console", "org.gnome.console", "gnome-terminal",
    "org.gnome.terminal", "xterm", "konsole", "org.kde.konsole", "xfce4-terminal", "mate-terminal",
    "alacritty", "org.alacritty", "ghostty", "com.mitchellh.ghostty", "kitty", "net.kovidgoyal.kitty",
    "wezterm", "org.wezfurlong.wezterm", "warp", "dev.warp.warp-stable", "settings", "systemsettings",
    "system settings", "system preferences", "系统设置", "系统偏好设置", "系統設定", "系統偏好設定",
    "com.apple.systempreferences", "com.apple.systemsettings", "org.gnome.settings", "gnome-control-center",
    "systemsettings5", "systemsettings6", "cash app", "venmo",
];

#[rustfmt::skip]
const SENSITIVE_TITLE_PATTERNS: &[&str] = &[
    "password", "passkey", "2fa", "two-factor", "authenticator", "one-time code", "seed phrase",
    "recovery key", "private key", "credit card", "checkout", "payment", "banking", "alipay", "wechat pay",
    "钥匙串", "密码", "密码管理", "通行密钥", "验证码", "收银台", "支付", "付款", "转账", "银行卡", "助记词", "私钥",
    "鑰匙圈", "密碼", "密碼管理", "通行密鑰", "驗證碼", "收銀台", "轉帳", "銀行卡", "信用卡", "結帳", "助記詞", "私鑰",
];

#[rustfmt::skip]
const HIGH_RISK_LABEL_PATTERNS: &[&str] = &[
    "send", "pay", "purchase", "checkout", "transfer", "delete", "remove", "erase", "format", "uninstall",
    "publish", "submit", "allow", "grant", "authorize", "approve", "发送", "支付", "付款", "下单", "转账",
    "删除", "移除", "清空", "卸载", "发布", "提交", "允许", "授权", "發送", "傳送", "下單", "結帳", "轉帳",
    "刪除", "卸載", "解除安裝", "發布", "發佈", "允許", "授權", "核准",
];

pub fn assess_computer_target_privacy(
    app: Option<&str>,
    window_title: Option<&str>,
) -> Option<String> {
    if let Some(app) = app {
        let lower = app.trim().to_ascii_lowercase();
        let name = lower
            .rsplit_once(['/', '\\'])
            .map_or(lower.as_str(), |(_, n)| n);
        let name = name
            .strip_suffix(".app")
            .or_else(|| name.strip_suffix(".exe"))
            .unwrap_or(name);
        if PROTECTED_APP_NAMES.contains(&name)
            || SENSITIVE_APP_PATTERNS.iter().any(|p| lower.contains(p))
        {
            return Some("This application is protected from desktop automation".to_owned());
        }
    }
    if let Some(title) = window_title {
        let lower = title.trim().to_ascii_lowercase();
        if SENSITIVE_TITLE_PATTERNS.iter().any(|p| lower.contains(p)) {
            return Some(
                "This window contains protected payment or credential information".to_owned(),
            );
        }
    }
    None
}

pub(crate) fn retain_discoverable_windows(windows: &mut Vec<ComputerWindowInfo>) {
    windows.retain(|w| {
        !w.app_name.trim().is_empty()
            && assess_computer_target_privacy(Some(&w.app_name), Some(&w.title)).is_none()
    });
}

pub fn enforce_computer_target_privacy(
    app: Option<&str>,
    window_title: Option<&str>,
) -> Result<(), AppError> {
    match assess_computer_target_privacy(app, window_title) {
        Some(reason) => Err(AppError::coded("CMP-040", ErrorClass::UserFixable, reason)),
        None => Ok(()),
    }
}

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
            "esc" | "escape" => keys.push("escape".into()),
            "del" | "delete" | "backspace" => keys.push("delete".into()),
            "enter" | "return" => keys.push("return".into()),
            "space" | "spacebar" => keys.push("space".into()),
            "comma" | "," => keys.push(",".into()),
            other => keys.push(other.to_string()),
        }
    }
    modifiers.sort_unstable();
    modifiers.dedup();
    modifiers
        .into_iter()
        .map(ToString::to_string)
        .chain(keys)
        .collect::<Vec<_>>()
        .join("+")
}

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

pub fn is_background_dialog_shortcut(combo: &str) -> bool {
    matches!(
        normalize_key_combo(combo).as_str(),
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

pub fn effective_action_target(
    req: &ComputerActionRequest,
) -> (Option<&str>, Option<&str>, Option<&str>) {
    let app = match &req.action {
        ComputerAction::PressKey { app, .. } | ComputerAction::FocusWindow { app, .. } => {
            app.as_deref().or(req.app.as_deref())
        }
        ComputerAction::LaunchApp { app, .. } | ComputerAction::CloseApp { app, .. } => {
            Some(app.as_str())
        }
        _ => req.app.as_deref(),
    }
    .filter(|s| !s.trim().is_empty());
    let wid = match &req.action {
        ComputerAction::PressKey { window_id, .. }
        | ComputerAction::FocusWindow { window_id, .. } => {
            window_id.as_deref().or(req.window_id.as_deref())
        }
        _ => req.window_id.as_deref(),
    }
    .filter(|s| !s.trim().is_empty());
    let title = match &req.action {
        ComputerAction::FocusWindow { title, .. } => {
            title.as_deref().or(req.window_title.as_deref())
        }
        _ => req.window_title.as_deref(),
    }
    .filter(|s| !s.trim().is_empty());
    (app, wid, title)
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
        ComputerAction::Type { target_ref, text } => format!(
            "[{mode}] type ({} chars) into {target_ref} on {app}",
            text.chars().count()
        ),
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

pub fn assess_computer_action(req: &ComputerActionRequest) -> ComputerGuardDecision {
    let (target_app, target_wid, target_title) = effective_action_target(req);
    if let Some(reason) = assess_computer_target_privacy(target_app, target_title)
        .or_else(|| assess_computer_target_privacy(req.app.as_deref(), req.window_title.as_deref()))
    {
        return ComputerGuardDecision::HardDeny {
            code: "CMP-040",
            reason,
        };
    }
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
            reason: format!("Blocked forced termination of '{app}' (`close-app --force` is disabled to prevent unsaved data loss)"),
        };
    }

    let preview = format_action_preview(req);
    let app_display = target_app
        .or(target_wid)
        .unwrap_or("active foreground window");

    if let ComputerAction::CloseApp {
        ref app,
        force: false,
    } = req.action
    {
        return require_ask(
            "computer_close_app",
            RuleLayer::Fixed,
            RiskCategory::DeleteData,
            format!("Confirm closing desktop application '{app}'"),
            format!(
                "Closing '{app}' may discard unsaved changes and requires explicit confirmation."
            ),
            preview.clone(),
            preview,
            req.headed,
        );
    }
    let untargeted_press = matches!(req.action, ComputerAction::PressKey { .. })
        && target_app.is_none()
        && target_wid.is_none();
    if req.headed || req.action.requires_foreground_escalation() || untargeted_press {
        return require_ask(
            "computer_foreground_escalation",
            RuleLayer::Fixed,
            RiskCategory::ComputerControl,
            format!("Confirm foreground desktop control on {app_display} ({})", req.action.action_name()),
            format!("This action escalates from headless background mode to foreground physical input (--headed) on '{app_display}', which will bring the window forward or move the pointer/keyboard focus."),
            preview.clone(),
            preview,
            true,
        );
    }
    if matches!(req.action, ComputerAction::RightClick { .. }) {
        return require_ask(
            "computer_background_popup",
            RuleLayer::Default,
            RiskCategory::ComputerControl,
            format!("Confirm opening context menu on {app_display}"),
            "Right-clicking in background mode opens a floating context menu overlay over your screen and requires confirmation.",
            preview.clone(),
            preview,
            false,
        );
    }
    if let ComputerAction::PressKey { ref combo, .. } = req.action {
        if is_background_dialog_shortcut(combo) {
            return require_ask(
                "computer_background_dialog_shortcut",
                RuleLayer::Default,
                RiskCategory::ComputerControl,
                format!("Confirm shortcut '{combo}' on {app_display}"),
                format!("Shortcut '{combo}' can open a system/file dialog or switch foreground windows over your work."),
                combo.clone(),
                preview,
                false,
            );
        }
    }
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
            return require_ask(
                "computer_sensitive_target_action",
                RuleLayer::Fixed,
                RiskCategory::ComputerControl,
                format!("Confirm sensitive desktop action '{label}' on {app_display}"),
                format!("Target control '{label}' matches high-risk action keyword '{pat}' and requires confirmation."),
                label,
                preview,
                false,
            );
        }
    }
    ComputerGuardDecision::AllowHeadless
}

#[cfg(test)]
#[path = "computer_guard_tests.rs"]
mod tests;
