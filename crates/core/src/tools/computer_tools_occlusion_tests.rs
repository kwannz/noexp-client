//! 职责：验证桌面物理/前景输入在窗口重叠、无坐标窗口与焦点漂移场景下的单接收方证明（`CMP-045` / `CMP-046`）。
//! 边界与依赖：`crates/core/src/tools` 测试子模块，复用父模块的 `Desk` 与真实 `CuaDriver` MCP 子进程。
//! 核心不变量/约束：任何前景指针或键盘事件若无法唯一证明落入已授权窗口则必被拒绝且 0 投递。

use super::*;

fn mouse_click(app: &str, x: f64, y: f64) -> ComputerActionRequest {
    ComputerActionRequest {
        action: ComputerAction::MouseClick {
            x,
            y,
            button: None,
            count: None,
        },
        ..press(app)
    }
}

#[tokio::test]
async fn a_click_where_an_unapproved_window_overlaps_the_focused_one_is_refused() {
    let desk = Desk::new(vec![
        window("10", "Calculator", "Calculator", 100, true),
        json!({"window_id": 20, "id": "20", "app_name": "Notes", "title": "Sticky", "pid": 200, "visible": true,
               "is_focused": false, "accessible": true,
               "bounds": {"x": 0.0, "y": 0.0, "width": 200.0, "height": 200.0}}),
    ]);
    let ctx = desk.ctx(PermissionMode::Collaborate, None);
    let calculator = ComputerScreenshotRequest {
        app: Some("Calculator".into()),
        ..Default::default()
    };
    let (granted, _) = tokio::join!(
        capture_authorized_screenshot(&ctx, &calculator, None),
        desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::ApproveOnce),
    );
    assert!(granted.expect("authorise").is_ok());

    let refused = tokio::time::timeout(
        Duration::from_secs(5),
        execute_guarded_computer_action(&ctx, mouse_click("Calculator", 40.0, 50.0), None),
    )
    .await
    .expect("refused without waiting for a question");
    assert_eq!(refused.expect_err("covered point").code(), "CMP-045");
    assert!(desk.gate.list_pending().is_empty());
    assert_eq!(desk.delivered(), 0);
}

#[tokio::test]
async fn a_click_is_refused_while_a_visible_window_reports_no_position() {
    let desk = Desk::new(vec![
        window("10", "Calculator", "Calculator", 100, true),
        json!({"window_id": 20, "id": "20", "app_name": "Notes", "title": "Sticky", "pid": 200, "visible": true,
               "is_focused": false, "accessible": true}),
    ]);
    let ctx = desk.ctx(PermissionMode::Collaborate, None);
    let calculator = ComputerScreenshotRequest {
        app: Some("Calculator".into()),
        ..Default::default()
    };
    let (granted, _) = tokio::join!(
        capture_authorized_screenshot(&ctx, &calculator, None),
        desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::ApproveOnce),
    );
    assert!(granted.expect("authorise").is_ok());

    for request in [
        mouse_click("Calculator", 40.0, 50.0),
        ComputerActionRequest {
            app: None,
            ..mouse_click("x", 40.0, 50.0)
        },
    ] {
        let refused = tokio::time::timeout(
            Duration::from_secs(5),
            execute_guarded_computer_action(&ctx, request, None),
        )
        .await
        .expect("refused without waiting for a question");
        let err = refused.expect_err("Notes may cover the point");
        assert_eq!(err.code(), "CMP-045", "{err}");
        assert!(
            err.to_string().contains("Notes report no position"),
            "{err}"
        );
    }
    assert!(desk.gate.list_pending().is_empty());
    assert_eq!(desk.delivered(), 0);
}

#[tokio::test]
async fn a_click_whose_point_moved_to_another_window_during_approval_is_refused() {
    let desk = Desk::two_apps();
    let ctx = desk.ctx(PermissionMode::Collaborate, None);
    let approvals = async {
        desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::ApproveOnce)
            .await;
        desk.peer.update(|s| {
            s["windows"][0]["bounds"]["x"] = json!(2000.0);
            s["windows"][1]["bounds"]["x"] = json!(0.0);
        });
        desk.answer("computer_foreground_escalation", AskDecision::ApproveOnce)
            .await;
    };
    let (clicked, ()) = tokio::join!(
        execute_guarded_computer_action(&ctx, mouse_click("Calculator", 40.0, 50.0), None),
        approvals,
    );
    let err = clicked.expect_err("the point now lands in Notes");
    assert_eq!(err.code(), "CMP-046", "{err}");
    assert!(err.to_string().contains("Notes"), "{err}");
    assert_eq!(desk.delivered(), 0, "Notes was never approved");
}

fn calculator_under_a_floating_panel() -> Desk {
    Desk::new(vec![
        window("10", "Calculator", "Calculator", 100, true),
        json!({"window_id": 20, "id": "20", "app_name": "Notes", "title": "Sticky", "pid": 200, "visible": true,
               "is_focused": false, "accessible": true,
               "bounds": {"x": 0.0, "y": 0.0, "width": 200.0, "height": 200.0}}),
    ])
}

fn headed(action: ComputerAction) -> ComputerActionRequest {
    ComputerActionRequest {
        action,
        app: None,
        headed: true,
        ..click("x")
    }
}

#[tokio::test]
async fn headed_element_click_and_hover_are_refused_where_an_unapproved_window_covers_the_target() {
    let desk = calculator_under_a_floating_panel();
    let ctx = desk.ctx(PermissionMode::Collaborate, None);
    let target = approved_ref(&desk, &ctx, "Calculator").await;
    for action in [
        ComputerAction::Click {
            target_ref: target.clone(),
        },
        ComputerAction::Hover {
            target_ref: target.clone(),
        },
        ComputerAction::DoubleClick {
            target_ref: target.clone(),
        },
        ComputerAction::Scroll {
            target_ref: target.clone(),
            direction: "down".into(),
            amount: None,
        },
    ] {
        let name = action.action_name();
        let refused = tokio::time::timeout(
            Duration::from_secs(5),
            execute_guarded_computer_action(&ctx, headed(action), None),
        )
        .await
        .unwrap_or_else(|_| panic!("{name}: refused without asking for foreground control"));
        let err = refused.expect_err("covered window");
        assert_eq!(err.code(), "CMP-045", "{name}: {err}");
        assert!(err.to_string().contains("Notes"), "{name}: {err}");
    }
    assert!(desk.gate.list_pending().is_empty());
    assert_eq!(
        desk.delivered(),
        0,
        "physical input must not reach a window that may be covered"
    );

    // Background semantic click never moves the physical pointer, so overlapping panel does not block it.
    let semantic = ComputerActionRequest {
        headed: false,
        ..headed(ComputerAction::Click { target_ref: target })
    };
    execute_guarded_computer_action(&ctx, semantic, None)
        .await
        .expect("semantic click")
        .expect("not cancelled");
    assert_eq!(desk.peer.received(), vec![Some("10".to_string())]);
}

#[tokio::test]
async fn a_headed_hover_is_delivered_to_an_uncovered_window_and_rechecked_after_approval() {
    let desk = Desk::two_apps();
    let ctx = desk.ctx(PermissionMode::Collaborate, None);
    let target = approved_ref(&desk, &ctx, "Calculator").await;
    let hover = || {
        headed(ComputerAction::Hover {
            target_ref: target.clone(),
        })
    };

    let (ok, _) = tokio::join!(
        execute_guarded_computer_action(&ctx, hover(), None),
        desk.answer("computer_foreground_escalation", AskDecision::ApproveOnce),
    );
    ok.expect("uncovered window").expect("not cancelled");
    let delivered = desk.peer.delivered();
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0]["name"], "click");
    assert_eq!(delivered[0]["arguments"]["action"], "show_alternate_ui");
    assert_eq!(delivered[0]["arguments"]["delivery_mode"], "foreground");
    assert_eq!(delivered[0]["arguments"]["element_token"], target);

    let cover = async {
        let deadline = Instant::now() + Duration::from_secs(10);
        while desk.gate.list_pending().is_empty() {
            assert!(Instant::now() < deadline, "no question raised");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        desk.peer
            .update(|s| s["windows"][1]["bounds"]["x"] = json!(100.0));
        desk.answer("computer_foreground_escalation", AskDecision::ApproveOnce)
            .await;
    };
    let (covered, ()) = tokio::join!(execute_guarded_computer_action(&ctx, hover(), None), cover);
    let err = covered.expect_err("covered during approval");
    assert_eq!(err.code(), "CMP-045", "{err}");
    assert_eq!(desk.delivered(), 1);
}

#[tokio::test]
async fn headed_typing_is_refused_when_keyboard_focus_moved_to_another_window_during_approval() {
    let desk = Desk::two_apps();
    let ctx = desk.ctx(PermissionMode::Collaborate, None);
    let target = approved_ref(&desk, &ctx, "Calculator").await;
    let refocus = async {
        let deadline = Instant::now() + Duration::from_secs(10);
        while desk.gate.list_pending().is_empty() {
            assert!(Instant::now() < deadline, "no question raised");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        desk.peer.update(|s| {
            s["windows"][0]["is_focused"] = json!(false);
            s["windows"][1]["is_focused"] = json!(true);
        });
        desk.answer("computer_foreground_escalation", AskDecision::ApproveOnce)
            .await;
    };
    let typed = headed(ComputerAction::Type {
        target_ref: target,
        text: "42".into(),
    });
    let (outcome, ()) = tokio::join!(execute_guarded_computer_action(&ctx, typed, None), refocus);
    let err = outcome.expect_err("keys would reach Notes");
    assert_eq!(err.code(), "CMP-046", "{err}");
    assert!(err.to_string().contains("Notes"), "{err}");
    assert_eq!(desk.delivered(), 0);
}
