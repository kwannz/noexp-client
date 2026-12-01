use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kernel::{
    ApprovalDecision, CapabilityKind, ComputerActionResult, ComputerPermissions,
    ComputerScreenshotResult, ComputerSnapshotResult, ComputerStatus, ComputerTreeDiff,
    ComputerWindowInfo, ErrorClass, HarnessEvent,
};
use store::SqliteStore;

use crate::tools::spec::{to_claude_tools, to_openai_tools};

use super::*;

struct RecordingComputerDriver {
    recorded_actions: Arc<Mutex<Vec<ComputerActionRequest>>>,
    force_noop: bool,
    fail_list_windows: bool,
    windows: Vec<ComputerWindowInfo>,
}

impl RecordingComputerDriver {
    fn default_with(recorded_actions: Arc<Mutex<Vec<ComputerActionRequest>>>, force_noop: bool) -> Self {
        Self {
            recorded_actions,
            force_noop,
            fail_list_windows: false,
            windows: vec![
                ComputerWindowInfo {
                    id: "w-secret".to_string(),
                    app_name: "1Password".to_string(),
                    title: "Personal Vault".to_string(),
                    pid: 777,
                    visible: true,
                    is_focused: false,
                    accessible: true,
                    bounds: None,
                },
                ComputerWindowInfo {
                    id: "w-pay".to_string(),
                    app_name: "Google Chrome".to_string(),
                    title: "Checkout - Payment".to_string(),
                    pid: 888,
                    visible: true,
                    is_focused: false,
                    accessible: true,
                    bounds: None,
                },
                ComputerWindowInfo {
                    id: "w-sys-sec".to_string(),
                    app_name: "System Settings".to_string(),
                    title: "Privacy & Security".to_string(),
                    pid: 999,
                    visible: true,
                    is_focused: false,
                    accessible: true,
                    bounds: None,
                },
            ],
        }
    }
}

#[async_trait]
impl ComputerDriver for RecordingComputerDriver {
    async fn is_available(&self) -> bool {
        true
    }

    async fn status(&self) -> AppResult<ComputerStatus> {
        Ok(ComputerStatus {
            available: true,
            binary_path: Some("/opt/homebrew/bin/agent-desktop".to_string()),
            version: Some("1.3.1".to_string()),
            platform: Some("macos".to_string()),
            permissions: ComputerPermissions::default(),
            supported_surfaces: vec!["window".to_string()],
            detail: None,
        })
    }

    async fn list_windows(&self, app: Option<&str>) -> AppResult<Vec<ComputerWindowInfo>> {
        if self.fail_list_windows {
            return Err(AppError::coded(
                "CMP-063",
                ErrorClass::Transient,
                "simulated list-windows failure",
            ));
        }
        if let Some(filter) = app {
            let filtered: Vec<_> = self
                .windows
                .iter()
                .filter(|w| {
                    w.app_name.eq_ignore_ascii_case(filter)
                        || (filter.eq_ignore_ascii_case("com.google.Chrome")
                            && w.app_name.eq_ignore_ascii_case("Google Chrome"))
                        || (filter.eq_ignore_ascii_case("com.apple.systempreferences")
                            && (w.app_name == "System Settings" || w.app_name == "系統設定"))
                })
                .cloned()
                .collect();
            if filtered.is_empty() {
                return Err(AppError::coded(
                    "CMP-063",
                    ErrorClass::UserFixable,
                    format!(
                        "agent-desktop list-windows failed (APP_NOT_FOUND): No running application matches '{filter}'"
                    ),
                ));
            }
            return Ok(filtered);
        }
        Ok(self.windows.clone())
    }

    async fn snapshot(&self, req: &ComputerSnapshotRequest) -> AppResult<ComputerSnapshotResult> {
        if req.root_ref.as_deref() == Some("@s1:e_pay") {
            return Ok(ComputerSnapshotResult {
                snapshot_id: "s2".to_string(),
                app: "Google Chrome".to_string(),
                window_id: Some("w-pay".to_string()),
                surface: "window".to_string(),
                complete: true,
                ref_count: 1,
                tree: if req.diff_from_last {
                    None
                } else {
                    Some(json!({"role": "window", "name": "Checkout - Payment"}))
                },
                diff: if req.diff_from_last {
                    Some(ComputerTreeDiff {
                        baseline_snapshot_id: "s1".to_string(),
                        current_snapshot_id: "s2".to_string(),
                        changed: true,
                        added_count: 1,
                        removed_count: 0,
                        modified_count: 0,
                        unchanged_count: 1,
                        truncated: false,
                        summary: "+1 ~0 -0 (1 unchanged)".to_string(),
                        changes: Vec::new(),
                    })
                } else {
                    None
                },
                captured_at: String::new(),
            });
        }
        Ok(ComputerSnapshotResult {
            snapshot_id: "s1".to_string(),
            app: req.app.clone().unwrap_or_else(|| "Calculator".to_string()),
            window_id: req.window_id.clone(),
            surface: "window".to_string(),
            complete: true,
            ref_count: 1,
            tree: Some(json!({"role": "window", "name": "Calculator"})),
            diff: None,
            captured_at: String::new(),
        })
    }

    async fn execute_action(
        &self,
        req: &ComputerActionRequest,
    ) -> AppResult<ComputerActionResult> {
        self.recorded_actions
            .lock()
            .expect("lock")
            .push(req.clone());
        Ok(ComputerActionResult {
            ok: true,
            command: req.action.action_name().to_string(),
            headed: req.headed,
            delivery: Some(if req.headed { "physical" } else { "semantic" }.to_string()),
            retry: Some("unsafe".to_string()),
            suspected_noop: self.force_noop,
            noop_reason: if self.force_noop {
                Some("0 AX tree changes".to_string())
            } else {
                None
            },
            tree_diff: Some(ComputerTreeDiff {
                baseline_snapshot_id: "s1".to_string(),
                current_snapshot_id: "s2".to_string(),
                changed: !self.force_noop,
                added_count: 0,
                removed_count: 0,
                modified_count: if self.force_noop { 0 } else { 1 },
                unchanged_count: 4,
                truncated: false,
                summary: if self.force_noop {
                    "no change (4 nodes)".to_string()
                } else {
                    "+0 ~1 -0 (4 unchanged)".to_string()
                },
                changes: Vec::new(),
            }),
            opened_surfaces: Vec::new(),
            raw_data: None,
            error_code: None,
            error_message: None,
            executed_at: String::new(),
        })
    }

    async fn screenshot(
        &self,
        req: &ComputerScreenshotRequest,
    ) -> AppResult<ComputerScreenshotResult> {
        Ok(ComputerScreenshotResult {
            app: req.app.clone(),
            window_id: req.window_id.clone(),
            mime_type: "image/png".to_string(),
            width: Some(100),
            height: Some(100),
            scale_factor: Some(2.0),
            base64_png: "iVBORw0KGgo=".to_string(),
            captured_at: String::new(),
        })
    }
}

#[test]
fn computer_tool_specs_match_identically_between_openai_and_claude() {
    let specs = computer_tool_specs();
    assert_eq!(specs.len(), 3);
    let openai = to_openai_tools(&specs);
    let claude = to_claude_tools(&specs);
    for ((spec, oa), cl) in specs.iter().zip(&openai).zip(&claude) {
        assert_eq!(oa["function"]["name"], spec.name);
        assert_eq!(cl["name"], spec.name);
        assert_eq!(oa["function"]["parameters"], spec.parameters);
        assert_eq!(cl["input_schema"], spec.parameters);
    }
    let act_enum = specs[1].parameters["properties"]["action"]["properties"]["type"]["enum"]
        .as_array()
        .expect("action type enum");
    assert_eq!(act_enum.len(), 22);
}

#[tokio::test]
async fn foreground_escalation_routes_through_ask_gate_and_respects_deny_and_approve() {
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let driver = RecordingComputerDriver::default_with(Arc::clone(&recorded), false);
    let gate = ApprovalGate::new();
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});

    // 1. Denied foreground escalation NEVER calls the driver.
    let gate_c = gate.clone();
    let sink_c = Arc::clone(&sink);
    let req_deny = ComputerActionRequest {
        action: ComputerAction::DoubleClick {
            target_ref: "@s1:e2".to_string(),
        },
        app: Some("Finder".to_string()),
        window_id: None,
        window_title: None,
        target_label: None,
        headed: false,
        verify_effect: true,
        timeout_ms: None,
    };
    let drv_deny = RecordingComputerDriver::default_with(Arc::clone(&recorded), false);
    let handle = tokio::spawn(async move {
        execute_guarded_computer_action(
            &drv_deny,
            &gate_c,
            Some("run-fg-deny"),
            "conv-1",
            Some("msg-1"),
            req_deny,
            None,
            sink_c.as_ref(),
        )
        .await
    });

    tokio::time::sleep(Duration::from_millis(20)).await;
    let pending = gate.list_pending();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].rule_id.as_deref(), Some("computer_foreground_escalation"));
    gate.resolve_with_decision(
        &pending[0].request_id,
        ApprovalDecision::Deny {
            note: Some("Stay in background".to_string()),
        },
    )
    .expect("deny escalation");

    let err = handle.await.expect("join").expect_err("denied must error");
    assert!(matches!(err, AppError::ApprovalRejected(_)));
    assert!(recorded.lock().expect("lock").is_empty());

    // 2. Approved foreground escalation sets headed=true and invokes driver.
    let gate_c2 = gate.clone();
    let sink_c2 = Arc::clone(&sink);
    let req_ok = ComputerActionRequest {
        action: ComputerAction::MouseClick {
            x: 42.0,
            y: 84.0,
            button: None,
            count: None,
        },
        app: Some("Calculator".to_string()),
        window_id: None,
        window_title: None,
        target_label: None,
        headed: false,
        verify_effect: true,
        timeout_ms: None,
    };
    let handle2 = tokio::spawn(async move {
        execute_guarded_computer_action(
            &driver,
            &gate_c2,
            Some("run-fg-ok"),
            "conv-1",
            Some("msg-2"),
            req_ok,
            None,
            sink_c2.as_ref(),
        )
        .await
    });

    tokio::time::sleep(Duration::from_millis(20)).await;
    let pending2 = gate.list_pending();
    assert_eq!(pending2.len(), 1);
    gate.resolve_with_decision(&pending2[0].request_id, ApprovalDecision::ApproveOnce)
        .expect("approve escalation");

    let outcome = handle2
        .await
        .expect("join")
        .expect("approved ok")
        .expect("not cancelled");
    assert!(outcome.headed, "approved foreground escalation must execute with headed=true");
    let calls = recorded.lock().expect("lock");
    assert_eq!(calls.len(), 1);
    assert!(calls[0].headed);
}

#[tokio::test]
async fn privacy_guard_fails_closed_across_bypass_vectors_and_list_windows_errors() {
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let driver = RecordingComputerDriver::default_with(Arc::clone(&recorded), true);
    let gate = ApprovalGate::new();
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});
    let (_tx, mut cancel_rx) = watch::channel(false);

    // 1. Direct sensitive app block (observe + screenshot).
    let tc_obs = ToolCallRequest {
        id: "t1".to_string(),
        name: COMPUTER_OBSERVE_TOOL_NAME.to_string(),
        arguments: r#"{"mode":"snapshot","app":"1Password"}"#.to_string(),
    };
    let err = execute_computer_agent_tool(
        &tc_obs, None, Some(&driver), &gate, "r1", "c1", "m1", &mut cancel_rx, sink.as_ref(),
    )
    .await
    .err()
    .expect("1Password observe must be blocked");
    assert_eq!(err.code(), "CMP-040");

    let tc_shot = ToolCallRequest {
        id: "t2".to_string(),
        name: COMPUTER_SCREENSHOT_TOOL_NAME.to_string(),
        arguments: r#"{"app":"Keychain Access"}"#.to_string(),
    };
    let err2 = execute_computer_agent_tool(
        &tc_shot, None, Some(&driver), &gate, "r1", "c1", "m1", &mut cancel_rx, sink.as_ref(),
    )
    .await
    .err()
    .expect("Keychain screenshot must be blocked");
    assert_eq!(err2.code(), "CMP-040");

    // 2. window_id-only bypass attempt to 1Password.
    let tc_bypass = ToolCallRequest {
        id: "t2b".to_string(),
        name: COMPUTER_OBSERVE_TOOL_NAME.to_string(),
        arguments: r#"{"mode":"snapshot","window_id":"w-secret"}"#.to_string(),
    };
    let err_bypass = execute_computer_agent_tool(
        &tc_bypass, None, Some(&driver), &gate, "r1", "c1", "m1", &mut cancel_rx, sink.as_ref(),
    )
    .await
    .err()
    .expect("window_id-only access to 1Password must be blocked");
    assert_eq!(err_bypass.code(), "CMP-040");

    // 3. Action-embedded window_id bypass (`PressKey.window_id = w-secret` while `req.app = Calculator`).
    let tc_press_bypass = ToolCallRequest {
        id: "t2c".to_string(),
        name: COMPUTER_ACT_TOOL_NAME.to_string(),
        arguments: r#"{"app":"Calculator","action":{"type":"press_key","combo":"cmd+c","windowId":"w-secret"}}"#
            .to_string(),
    };
    let err_press = execute_computer_agent_tool(
        &tc_press_bypass, None, Some(&driver), &gate, "r1", "c1", "m1", &mut cancel_rx, sink.as_ref(),
    )
    .await
    .err()
    .expect("action-embedded window_id to 1Password must be blocked");
    assert_eq!(err_press.code(), "CMP-040");

    // 4. App-only payment window title bypass (`Google Chrome` showing `Checkout - Payment`).
    let tc_pay = ToolCallRequest {
        id: "t2d".to_string(),
        name: COMPUTER_OBSERVE_TOOL_NAME.to_string(),
        arguments: r#"{"mode":"snapshot","app":"Google Chrome"}"#.to_string(),
    };
    let err_pay = execute_computer_agent_tool(
        &tc_pay, None, Some(&driver), &gate, "r1", "c1", "m1", &mut cancel_rx, sink.as_ref(),
    )
    .await
    .err()
    .expect("Google Chrome showing payment title must be blocked");
    assert_eq!(err_pay.code(), "CMP-040");

    // 5. Spoofed benign window_title on System Settings while live window is Privacy & Security.
    let tc_spoof = ToolCallRequest {
        id: "t2e".to_string(),
        name: COMPUTER_OBSERVE_TOOL_NAME.to_string(),
        arguments: r#"{"mode":"snapshot","app":"System Settings","window_title":"Wallpaper"}"#
            .to_string(),
    };
    let err_spoof = execute_computer_agent_tool(
        &tc_spoof, None, Some(&driver), &gate, "r1", "c1", "m1", &mut cancel_rx, sink.as_ref(),
    )
    .await
    .err()
    .expect("spoofed System Settings title must still be blocked by live window check");
    assert_eq!(err_spoof.code(), "CMP-040");

    // 6. Full-display screenshot (`screen: 0`) blocked while 1Password is visible on screen.
    let tc_screen = ToolCallRequest {
        id: "t2f".to_string(),
        name: COMPUTER_SCREENSHOT_TOOL_NAME.to_string(),
        arguments: r#"{"screen":0}"#.to_string(),
    };
    let err_screen = execute_computer_agent_tool(
        &tc_screen, None, Some(&driver), &gate, "r1", "c1", "m1", &mut cancel_rx, sink.as_ref(),
    )
    .await
    .err()
    .expect("full-display screenshot must fail closed when sensitive window is visible");
    assert_eq!(err_screen.code(), "CMP-040");

    // 7. Unknown window_id fails closed.
    let tc_unknown_wid = ToolCallRequest {
        id: "t2g".to_string(),
        name: COMPUTER_OBSERVE_TOOL_NAME.to_string(),
        arguments: r#"{"mode":"snapshot","window_id":"w-does-not-exist"}"#.to_string(),
    };
    let err_unk = execute_computer_agent_tool(
        &tc_unknown_wid, None, Some(&driver), &gate, "r1", "c1", "m1", &mut cancel_rx, sink.as_ref(),
    )
    .await
    .err()
    .expect("unknown window_id must fail closed");
    assert_eq!(err_unk.code(), "CMP-040");

    // 8. Failing `list_windows` fails closed instead of falling through.
    let mut failing_drv = RecordingComputerDriver::default_with(Arc::clone(&recorded), false);
    failing_drv.fail_list_windows = true;
    let err_fail_closed = verify_computer_target_privacy(
        &failing_drv, None, Some("w-any"), None, None, false,
    )
    .await
    .expect_err("list_windows error must fail closed");
    assert_eq!(err_fail_closed.code(), "CMP-040");

    // 9. Benign headless click surfaces suspectedNoop transparently.
    let tc_act = ToolCallRequest {
        id: "t3".to_string(),
        name: COMPUTER_ACT_TOOL_NAME.to_string(),
        arguments: r#"{"app":"Calculator","action":{"type":"click","targetRef":"@s1:e1"}}"#
            .to_string(),
    };
    let out = execute_computer_agent_tool(
        &tc_act, None, Some(&driver), &gate, "r1", "c1", "m1", &mut cancel_rx, sink.as_ref(),
    )
    .await
    .expect("safe click succeeds");
    match out {
        ToolExecOutcome::Output(json_str) => {
            assert!(json_str.contains("\"suspectedNoop\":true"));
        }
        _ => panic!("expected Output"),
    }
}

#[tokio::test]
async fn execute_computer_agent_tool_enforces_conversation_capability_grant() {
    let db = SqliteStore::open_in_memory().expect("in-memory store");
    let conv = db
        .create_conversation(Some("Cap Gate".to_string()), None, None)
        .expect("conv");
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let driver = RecordingComputerDriver::default_with(Arc::clone(&recorded), false);
    let gate = ApprovalGate::new();
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});
    let (_tx, mut cancel_rx) = watch::channel(false);

    let tc = ToolCallRequest {
        id: "cap-1".to_string(),
        name: COMPUTER_OBSERVE_TOOL_NAME.to_string(),
        arguments: r#"{"mode":"status"}"#.to_string(),
    };

    // Without CapabilityKind::Computer grant -> fails closed with CMP-043.
    let err = execute_computer_agent_tool(
        &tc, Some(&db), Some(&driver), &gate, "r1", &conv.id, "m1", &mut cancel_rx, sink.as_ref(),
    )
    .await
    .err()
    .expect("must reject ungranted computer tool call");
    assert_eq!(err.code(), "CMP-043");

    // After granting CapabilityKind::Computer -> succeeds.
    db.grant_conversation_capability(&conv.id, CapabilityKind::Computer)
        .expect("grant");
    let out = execute_computer_agent_tool(
        &tc, Some(&db), Some(&driver), &gate, "r1", &conv.id, "m1", &mut cancel_rx, sink.as_ref(),
    )
    .await
    .expect("granted tool call succeeds");
    assert!(matches!(out, ToolExecOutcome::Output(_)));

    // After revoking -> blocked again with CMP-043.
    db.revoke_conversation_capability(&conv.id, CapabilityKind::Computer)
        .expect("revoke");
    let err_revoked = execute_computer_agent_tool(
        &tc, Some(&db), Some(&driver), &gate, "r1", &conv.id, "m1", &mut cancel_rx, sink.as_ref(),
    )
    .await
    .err()
    .expect("revoked capability must block again");
    assert_eq!(err_revoked.code(), "CMP-043");
}

#[tokio::test]
async fn privacy_guard_blocks_bundle_id_cross_locale_spoof_and_diff_only_root_ref() {
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let mut driver = RecordingComputerDriver::default_with(Arc::clone(&recorded), false);
    driver.windows.push(ComputerWindowInfo {
        id: "w-sys-tw".to_string(),
        app_name: "系統設定".to_string(),
        title: "隱私權與安全性".to_string(),
        pid: 1001,
        visible: true,
        is_focused: false,
        accessible: true,
        bounds: None,
    });
    let gate = ApprovalGate::new();
    let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});
    let (_tx, mut cancel_rx) = watch::channel(false);

    // 1. Bundle ID (`com.google.Chrome`) with window_title omitted during screenshot
    //    must resolve live Chrome windows and block `Checkout - Payment`.
    let tc_bundle_shot = ToolCallRequest {
        id: "b1".to_string(),
        name: COMPUTER_SCREENSHOT_TOOL_NAME.to_string(),
        arguments: r#"{"app":"com.google.Chrome"}"#.to_string(),
    };
    let err_bundle = execute_computer_agent_tool(
        &tc_bundle_shot, None, Some(&driver), &gate, "r1", "c1", "m1", &mut cancel_rx, sink.as_ref(),
    )
    .await
    .err()
    .expect("bundle ID screenshot on Chrome payment window must fail with CMP-040");
    assert_eq!(err_bundle.code(), "CMP-040");

    // 2. Cross-locale System Settings spoof (`com.apple.systempreferences` + `Wallpaper`)
    //    when live window is localized `系統設定` / `隱私權與安全性`.
    let mut tw_only_driver = RecordingComputerDriver::default_with(Arc::clone(&recorded), false);
    tw_only_driver.windows.retain(|w| w.id != "w-sys-sec");
    tw_only_driver.windows.push(ComputerWindowInfo {
        id: "w-sys-tw".to_string(),
        app_name: "系統設定".to_string(),
        title: "隱私權與安全性".to_string(),
        pid: 1001,
        visible: true,
        is_focused: false,
        accessible: true,
        bounds: None,
    });
    let tc_cross_locale = ToolCallRequest {
        id: "b2".to_string(),
        name: COMPUTER_SCREENSHOT_TOOL_NAME.to_string(),
        arguments: r#"{"app":"com.apple.systempreferences","window_title":"Wallpaper"}"#.to_string(),
    };
    let err_locale = execute_computer_agent_tool(
        &tc_cross_locale, None, Some(&tw_only_driver), &gate, "r1", "c1", "m1", &mut cancel_rx, sink.as_ref(),
    )
    .await
    .err()
    .expect("cross-locale System Settings spoof must fail with CMP-040");
    assert_eq!(err_locale.code(), "CMP-040");

    // 3. `root_ref` + `diff_from_last: true` returns `tree: None`, yet resolves to `w-pay`
    //    (`Checkout - Payment`) and MUST still be blocked post-capture with CMP-040.
    let tc_diff_root = ToolCallRequest {
        id: "b3".to_string(),
        name: COMPUTER_OBSERVE_TOOL_NAME.to_string(),
        arguments: r#"{"mode":"snapshot","root_ref":"@s1:e_pay","diff_from_last":true}"#.to_string(),
    };
    let err_diff = execute_computer_agent_tool(
        &tc_diff_root, None, Some(&driver), &gate, "r1", "c1", "m1", &mut cancel_rx, sink.as_ref(),
    )
    .await
    .err()
    .expect("diff_from_last + root_ref pointing to payment window must fail with CMP-040");
    assert_eq!(err_diff.code(), "CMP-040");
}
