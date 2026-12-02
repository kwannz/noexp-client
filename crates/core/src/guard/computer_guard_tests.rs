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
    assert!(
        assess_computer_target_privacy(Some("com.apple.systempreferences"), Some("Wallpaper"))
            .is_some()
    );

    // Traditional Chinese high-risk action labels require Fixed HITL confirmation
    for label in ["立即轉帳", "刪除檔案", "傳送訊息", "允許存取", "授權登入"] {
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
        other => {
            panic!("expected Fixed foreground escalation for untargeted PressKey, got {other:?}")
        }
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
