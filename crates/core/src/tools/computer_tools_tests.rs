//! 职责：通过真实 `CuaDriver` MCP 子进程（`tests/support/cua_driver_peer.rs`）、真实 `AskGate` 与 SQLite 验证全部 M7 桌面护栏。
//! 边界与依赖：`crates/core/src/tools` 测试模块，驱动真实持久化 `cua-driver mcp` 协议子进程。
//! 核心不变量/约束：覆盖逐窗口授权、`Plan` 模式阻断、整屏截图门槛、`s<hex8>:<idx>` 跨窗口隔离、全局急停与重启后旧快照引用失效。

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use drivers::CuaDriver;
use kernel::{AskDecision, CapabilityKind, EventSink, PermissionMode, RunEvent};
use serde_json::json;
use store::SqliteStore;
use tempfile::TempDir;

use crate::guard::AskGate;
use crate::tools::computer_control::{ComputerControl, RULE_COMPUTER_APP_ACCESS};
use crate::tools::spec::response_tools;

use super::*;

#[path = "../../../../tests/support/cua_driver_peer.rs"]
mod peer;

use peer::{window, CuaDriverPeer};

#[path = "computer_tools_occlusion_tests.rs"]
mod occlusion;

struct Desk {
    _dir: TempDir,
    peer: CuaDriverPeer,
    driver: CuaDriver,
    gate: AskGate,
    control: ComputerControl,
    store: SqliteStore,
    conv: String,
    events: Arc<Mutex<Vec<RunEvent>>>,
    sink: Arc<dyn EventSink>,
}

impl Desk {
    fn new(windows: Vec<serde_json::Value>) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let peer = CuaDriverPeer::start(dir.path(), windows);
        let driver = peer.driver();
        let store = SqliteStore::open_in_memory().expect("store");
        let conv = store
            .create_conversation(Some("Desktop".into()), None, None)
            .expect("conv")
            .id;
        store
            .grant_conversation_capability(&conv, CapabilityKind::Computer)
            .expect("grant computer");
        let events = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&events);
        let sink: Arc<dyn EventSink> =
            Arc::new(move |ev: RunEvent| recorded.lock().expect("events").push(ev));
        Self {
            _dir: dir,
            peer,
            driver,
            gate: AskGate::new(),
            control: ComputerControl::default(),
            store,
            conv,
            events,
            sink,
        }
    }

    fn two_apps() -> Self {
        Self::new(vec![
            window("10", "Calculator", "Calculator", 100, true),
            json!({"window_id": 20, "id": "20", "app_name": "Notes", "title": "Shopping list", "pid": 200, "visible": true,
                   "is_focused": false, "accessible": true,
                   "bounds": {"x": 900.0, "y": 0.0, "width": 400.0, "height": 300.0}}),
        ])
    }

    fn ctx(&self, mode: PermissionMode, run_id: Option<&'static str>) -> ComputerCallContext<'_> {
        ComputerCallContext {
            driver: &self.driver,
            approvals: &self.gate,
            control: &self.control,
            store: Some(&self.store),
            run_id,
            conversation_id: &self.conv,
            message_id: run_id.map(|_| "m-1"),
            mode,
            sink: self.sink.as_ref(),
        }
    }

    fn delivered(&self) -> usize {
        self.peer.delivered().len()
    }

    async fn answer(&self, rule: &str, decision: AskDecision) -> kernel::AskRequest {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(req) = self
                .gate
                .list_pending()
                .into_iter()
                .find(|p| p.rule_id.as_deref() == Some(rule))
            {
                self.gate
                    .resolve_with_decision(&req.request_id, decision)
                    .expect("resolve");
                return req;
            }
            assert!(Instant::now() < deadline, "no pending '{rule}' question");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

fn click(app: &str) -> ComputerActionRequest {
    ComputerActionRequest {
        action: ComputerAction::Click {
            target_ref: "s00000001:1".into(),
        },
        app: Some(app.into()),
        window_id: None,
        window_title: None,
        target_label: None,
        headed: false,
        verify_effect: false,
        timeout_ms: None,
    }
}

fn press(app: &str) -> ComputerActionRequest {
    ComputerActionRequest {
        action: ComputerAction::PressKey {
            combo: "return".into(),
            app: None,
            window_id: None,
        },
        ..click(app)
    }
}

fn tool(name: &str, args: serde_json::Value) -> ToolCallRequest {
    ToolCallRequest {
        id: format!("call-{name}"),
        name: name.into(),
        arguments: args.to_string(),
    }
}

#[test]
fn computer_tools_expose_their_action_schema_in_responses() {
    let specs = computer_tool_specs();
    assert_eq!(specs.len(), 3);
    let tools = response_tools(&specs);
    assert_eq!(tools.len(), specs.len());
    for (spec, tool) in specs.iter().zip(&tools) {
        assert_eq!(tool["type"], "function");
        assert_eq!(tool["name"], spec.name);
        assert_eq!(tool["parameters"], spec.parameters);
    }
    let act_enum = specs[1].parameters["properties"]["action"]["properties"]["type"]["enum"]
        .as_array()
        .expect("action type enum");
    assert_eq!(act_enum.len(), 23);
}

#[tokio::test]
async fn approving_one_app_window_does_not_authorise_another_and_a_replaced_window_asks_again() {
    let desk = Desk::two_apps();
    let ctx = desk.ctx(PermissionMode::Yolo, None);

    let (first, asked) = tokio::join!(
        execute_guarded_computer_action(&ctx, press("Calculator"), None),
        desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::ApproveOnce),
    );
    assert!(first.expect("approved").is_ok());
    assert!(asked.summary.contains("Calculator"), "{}", asked.summary);
    assert_eq!(
        asked.matched_snippet.as_deref(),
        Some("Calculator pid=100 window=10")
    );
    assert_eq!(desk.delivered(), 1);

    let (second, asked_notes) = tokio::join!(
        execute_guarded_computer_action(&ctx, press("Notes"), None),
        desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::Deny { note: None }),
    );
    assert!(asked_notes.summary.contains("Notes"));
    assert!(
        matches!(second, Err(AppError::ApprovalRejected(_))),
        "{second:?}"
    );
    assert_eq!(desk.delivered(), 1);

    execute_guarded_computer_action(&ctx, press("Calculator"), None)
        .await
        .expect("granted")
        .expect("not cancelled");
    assert!(desk.gate.list_pending().is_empty());
    assert_eq!(desk.delivered(), 2);

    desk.peer
        .update(|s| s["windows"][0] = window("11", "Calculator", "Calculator", 101, true));
    let (third, reasked) = tokio::join!(
        execute_guarded_computer_action(&ctx, press("Calculator"), None),
        desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::ApproveOnce),
    );
    assert!(third.expect("re-approved").is_ok());
    assert!(reasked.why_asked.contains("closed or replaced"));
    assert_eq!(
        reasked.matched_snippet.as_deref(),
        Some("Calculator pid=101 window=11")
    );
    assert_eq!(desk.delivered(), 3);

    let announced: Vec<bool> = desk
        .events
        .lock()
        .expect("events")
        .iter()
        .filter_map(|e| match e {
            RunEvent::ComputerControl(p) => Some(p.active),
            _ => None,
        })
        .collect();
    assert!(
        announced.len() >= 8 && announced.chunks(2).all(|pair| pair == [true, false]),
        "{announced:?}"
    );
}

#[tokio::test]
async fn a_window_replaced_while_waiting_for_approval_is_refused_before_delivery() {
    let desk = Desk::two_apps();
    let ctx = desk.ctx(PermissionMode::Collaborate, None);
    let swap = async {
        let deadline = Instant::now() + Duration::from_secs(10);
        while desk.gate.list_pending().is_empty() {
            assert!(Instant::now() < deadline, "no question raised");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        desk.peer
            .update(|s| s["windows"][0] = window("12", "Calculator", "Calculator", 102, true));
        desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::ApproveOnce)
            .await;
    };
    let (outcome, ()) = tokio::join!(
        execute_guarded_computer_action(&ctx, press("Calculator"), None),
        swap
    );
    assert_eq!(outcome.expect_err("window changed").code(), "CMP-046");
    assert_eq!(desk.delivered(), 0);
}

#[tokio::test]
async fn plan_mode_allows_only_a_screenshot_of_one_authorised_window() {
    let desk = Desk::two_apps();
    let ctx = desk.ctx(PermissionMode::Plan, Some("run-plan"));
    let (_tx, mut cancel) = watch::channel(false);

    for call in [
        tool(
            COMPUTER_ACT_TOOL_NAME,
            json!({"app": "Calculator", "action": {"type": "click", "targetRef": "s00000001:1"}}),
        ),
        tool(
            COMPUTER_OBSERVE_TOOL_NAME,
            json!({"mode": "snapshot", "app": "Calculator"}),
        ),
        tool(COMPUTER_OBSERVE_TOOL_NAME, json!({"mode": "windows"})),
        tool(COMPUTER_SCREENSHOT_TOOL_NAME, json!({"screen": 0})),
    ] {
        let err = execute_computer_agent_tool(&call, &ctx, &mut cancel)
            .await
            .err()
            .expect("refused in Plan");
        assert_eq!(err.code(), "PRM-015", "{}: {err}", call.arguments);
    }
    assert!(desk.gate.list_pending().is_empty());
    assert_eq!(desk.delivered(), 0);

    let shot_call = tool(COMPUTER_SCREENSHOT_TOOL_NAME, json!({"app": "Calculator"}));
    let (shot, _) = tokio::join!(
        execute_computer_agent_tool(&shot_call, &ctx, &mut cancel),
        desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::ApproveOnce),
    );
    let ToolExecOutcome::Screenshot {
        output,
        image_data_url,
        ..
    } = shot.expect("screenshot")
    else {
        panic!("expected a screenshot outcome");
    };
    assert!(image_data_url.starts_with("data:image/png;base64,iVBOR"));
    let meta: serde_json::Value = serde_json::from_str(&output).expect("metadata json");
    assert_eq!(meta["windowId"], "10");
    assert!(!output.contains("iVBOR"));
    assert!(desk.peer.calls().iter().any(|c| {
        c["name"] == "get_window_state"
            && c["arguments"]["window_id"] == 10
            && c["arguments"]["include_screenshot"] == true
            && c["arguments"]["include_accessibility_tree"] == false
    }));

    assert_eq!(
        desk.store
            .count_stored_outputs_for_conversation(&desk.conv)
            .expect("count"),
        0
    );
    let trace = desk
        .store
        .list_run_trace(Some("run-plan"), None, 50)
        .expect("trace");
    let shot_trace = trace
        .iter()
        .find(|t| t.event == "computer_screenshot")
        .expect("screenshot traced");
    assert!(shot_trace.summary.contains("app=Calculator window=10"));
    assert!(trace.iter().all(|t| !t.summary.contains("iVBOR")));
}

#[tokio::test]
async fn whole_display_capture_requires_every_visible_window_to_be_authorised() {
    let desk = Desk::two_apps();
    let ctx = desk.ctx(PermissionMode::Collaborate, None);
    let screen = ComputerScreenshotRequest {
        screen: Some(0),
        ..Default::default()
    };
    let err = capture_screenshot(&ctx, &screen, None)
        .await
        .err()
        .expect("unauthorised display");
    assert_eq!(err.code(), "CMP-047");
    assert!(err.to_string().contains("Calculator") && err.to_string().contains("Notes"));
    assert!(!desk
        .peer
        .calls()
        .iter()
        .any(|c| c["name"] == "get_desktop_state"));

    for app in ["Calculator", "Notes"] {
        let req = ComputerScreenshotRequest {
            app: Some(app.into()),
            ..Default::default()
        };
        let (res, _) = tokio::join!(
            capture_screenshot(&ctx, &req, None),
            desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::ApproveOnce),
        );
        assert!(res.expect("window capture").is_ok());
    }
    let display = capture_screenshot(&ctx, &screen, None)
        .await
        .expect("authorised display")
        .ok()
        .expect("not cancelled");
    assert!(display.shot.width.is_some());
}

#[tokio::test]
async fn a_click_whose_receiving_window_cannot_be_proven_is_refused() {
    let desk = Desk::new(vec![
        window("1", "Calculator", "Calculator", 1, false),
        window("2", "Notes", "Notes", 2, false),
    ]);
    let ctx = desk.ctx(PermissionMode::Collaborate, None);
    let mouse = |app: Option<&str>| ComputerActionRequest {
        action: ComputerAction::MouseClick {
            x: 40.0,
            y: 50.0,
            button: None,
            count: None,
        },
        app: app.map(ToString::to_string),
        ..click("Calculator")
    };
    let err = execute_guarded_computer_action(&ctx, mouse(None), None)
        .await
        .expect_err("overlap");
    assert_eq!(err.code(), "CMP-045", "{err}");

    desk.peer
        .update(|s| s["windows"][1]["is_focused"] = json!(true));
    let err = execute_guarded_computer_action(&ctx, mouse(Some("Calculator")), None)
        .await
        .expect_err("Notes overlaps");
    assert_eq!(err.code(), "CMP-045", "{err}");
    let err = execute_guarded_computer_action(
        &ctx,
        ComputerActionRequest {
            app: None,
            ..click("x")
        },
        None,
    )
    .await
    .expect_err("bare element reference");
    assert_eq!(err.code(), "CMP-045");
    assert!(desk.gate.list_pending().is_empty());
    assert_eq!(desk.delivered(), 0);
}

#[tokio::test]
async fn the_run_trajectory_records_action_app_and_coordinates_but_no_screenshot() {
    let desk = Desk::two_apps();
    let ctx = desk.ctx(PermissionMode::Collaborate, Some("run-traj"));
    let (_tx, mut cancel) = watch::channel(false);
    let call = tool(
        COMPUTER_ACT_TOOL_NAME,
        json!({"app": "Calculator", "action": {"type": "mouse_click", "x": 40, "y": 50}}),
    );
    let approvals = async {
        desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::ApproveOnce)
            .await;
        desk.answer("computer_foreground_escalation", AskDecision::ApproveOnce)
            .await;
    };
    let (out, ()) = tokio::join!(
        execute_computer_agent_tool(&call, &ctx, &mut cancel),
        approvals
    );
    assert!(matches!(out.expect("click"), ToolExecOutcome::Output(_)));
    let delivered = desk.peer.delivered();
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0]["name"], "click");
    assert_eq!(delivered[0]["arguments"]["delivery_mode"], "foreground");
    assert_eq!(delivered[0]["arguments"]["x"], 40.0);
    assert_eq!(delivered[0]["arguments"]["y"], 50.0);

    let trace = desk
        .store
        .list_run_trace(Some("run-traj"), None, 50)
        .expect("trace");
    let step = trace
        .iter()
        .find(|t| t.event == "computer_action")
        .expect("trajectory entry");
    assert_eq!(
        step.summary,
        "action=mouse-click app=Calculator window=10 x=40 y=50 button=left headed=true ok=true"
    );
}

#[tokio::test]
async fn global_stop_cancels_an_approval_wait_and_an_in_flight_action_within_one_second() {
    let desk = Desk::two_apps();
    let ctx = desk.ctx(PermissionMode::Collaborate, None);

    let stop_while_asking = async {
        while desk.gate.list_pending().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let pressed = Instant::now();
        desk.control.stop_all();
        pressed
    };
    let (waiting, pressed) = tokio::join!(
        execute_guarded_computer_action(&ctx, press("Calculator"), None),
        stop_while_asking
    );
    assert!(pressed.elapsed() < Duration::from_secs(1));
    assert!(waiting.expect("stop is not an error").is_err());
    assert!(desk.gate.list_pending().is_empty());

    let calculator = ComputerScreenshotRequest {
        app: Some("Calculator".into()),
        ..Default::default()
    };
    let (granted, _) = tokio::join!(
        capture_screenshot(&ctx, &calculator, None),
        desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::ApproveOnce),
    );
    assert!(granted.expect("authorise").is_ok());
    desk.peer.update(|s| s["actionDelayMs"] = json!(5_000));
    let stop_while_delivering = async {
        while !desk.peer.calls().iter().any(|c| c["name"] == "press_key") {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let pressed = Instant::now();
        desk.control.stop_all();
        pressed
    };
    let (delivering, pressed) = tokio::join!(
        execute_guarded_computer_action(&ctx, press("Calculator"), None),
        stop_while_delivering
    );
    assert!(pressed.elapsed() < Duration::from_secs(1));
    assert!(delivering.expect("stop is not an error").is_err());
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(desk.delivered(), 0);
}

#[tokio::test]
async fn protected_targets_are_refused_before_any_question_or_delivery() {
    let desk = Desk::new(vec![
        window("10", "Calculator", "Calculator", 1, false),
        window("91", "1Password", "Personal Vault", 2, false),
        window("92", "Google Chrome", "Checkout - Payment", 3, false),
        window("93", "Terminal", "zsh", 4, false),
    ]);
    let ctx = desk.ctx(PermissionMode::Yolo, Some("run-privacy"));
    let (_tx, mut cancel) = watch::channel(false);
    for args in [
        (
            COMPUTER_OBSERVE_TOOL_NAME,
            json!({"mode": "snapshot", "app": "1Password"}),
        ),
        (
            COMPUTER_SCREENSHOT_TOOL_NAME,
            json!({"app": "Keychain Access"}),
        ),
        (
            COMPUTER_OBSERVE_TOOL_NAME,
            json!({"mode": "snapshot", "window_id": "91"}),
        ),
        (
            COMPUTER_ACT_TOOL_NAME,
            json!({"app": "Calculator", "action": {"type": "press_key", "combo": "cmd+c", "windowId": "91"}}),
        ),
        (
            COMPUTER_OBSERVE_TOOL_NAME,
            json!({"mode": "snapshot", "app": "Google Chrome"}),
        ),
        (
            COMPUTER_ACT_TOOL_NAME,
            json!({"app": "Terminal", "action": {"type": "click", "targetRef": "s00000001:1"}}),
        ),
        (COMPUTER_SCREENSHOT_TOOL_NAME, json!({"screen": 0})),
        (
            COMPUTER_OBSERVE_TOOL_NAME,
            json!({"mode": "snapshot", "window_id": "9999"}),
        ),
    ] {
        let err = execute_computer_agent_tool(&tool(args.0, args.1.clone()), &ctx, &mut cancel)
            .await
            .err()
            .expect("protected");
        assert_eq!(err.code(), "CMP-040", "{}: {err}", args.1);
    }
    assert!(desk.gate.list_pending().is_empty());
    assert_eq!(desk.delivered(), 0);
}

#[tokio::test]
async fn model_tools_require_the_conversation_computer_capability() {
    let desk = Desk::two_apps();
    let ctx = desk.ctx(PermissionMode::Collaborate, Some("run-cap"));
    let (_tx, mut cancel) = watch::channel(false);
    let status = tool(COMPUTER_OBSERVE_TOOL_NAME, json!({"mode": "status"}));
    assert!(matches!(
        execute_computer_agent_tool(&status, &ctx, &mut cancel)
            .await
            .expect("granted"),
        ToolExecOutcome::Output(_)
    ));
    desk.store
        .revoke_conversation_capability(&desk.conv, CapabilityKind::Computer)
        .expect("revoke");
    let err = execute_computer_agent_tool(&status, &ctx, &mut cancel)
        .await
        .err()
        .expect("revoked");
    assert_eq!(err.code(), "CMP-043");
}

async fn approved_ref(desk: &Desk, ctx: &ComputerCallContext<'_>, app: &str) -> String {
    let req = ComputerSnapshotRequest {
        app: Some(app.into()),
        ..Default::default()
    };
    let (snap, _) = tokio::join!(
        snapshot_authorized_window(ctx, req, None),
        desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::ApproveOnce),
    );
    format!(
        "{}:1",
        snap.expect("snapshot").expect("not cancelled").snapshot_id
    )
}

#[tokio::test]
async fn an_element_reference_is_delivered_only_to_the_window_its_snapshot_read() {
    let desk = Desk::two_apps();
    let other = desk
        .store
        .create_conversation(Some("Other".into()), None, None)
        .expect("conv")
        .id;
    let mut other_ctx = desk.ctx(PermissionMode::Collaborate, None);
    other_ctx.conversation_id = &other;
    let notes_ref = approved_ref(&desk, &other_ctx, "Notes").await;

    let ctx = desk.ctx(PermissionMode::Collaborate, None);
    let disguised = ComputerActionRequest {
        action: ComputerAction::SetValue {
            target_ref: notes_ref.clone(),
            value: "x".into(),
        },
        ..click("Calculator")
    };
    let err = execute_guarded_computer_action(&ctx, disguised, None)
        .await
        .expect_err("foreign reference");
    assert_eq!(err.code(), "CMP-046", "{err}");
    assert!(desk.gate.list_pending().is_empty());
    assert_eq!(desk.delivered(), 0);

    let unknown = ComputerActionRequest {
        action: ComputerAction::Focus {
            target_ref: "s00000099:1".into(),
        },
        ..click("Calculator")
    };
    assert_eq!(
        execute_guarded_computer_action(&ctx, unknown, None)
            .await
            .expect_err("unknown")
            .code(),
        "CMP-045"
    );

    let typed = ComputerActionRequest {
        action: ComputerAction::Type {
            target_ref: notes_ref,
            text: "milk".into(),
        },
        app: None,
        ..click("x")
    };
    let (typed, asked) = tokio::join!(
        execute_guarded_computer_action(&ctx, typed, None),
        desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::ApproveOnce),
    );
    assert!(typed.expect("approved").is_ok());
    assert_eq!(
        asked.matched_snippet.as_deref(),
        Some("Notes pid=200 window=20")
    );
    assert_eq!(desk.peer.received(), vec![Some("20".to_string())]);
}

#[tokio::test]
async fn a_key_press_named_by_app_goes_to_the_approved_window_even_after_focus_moves() {
    let desk = Desk::new(vec![
        window("10", "Calculator", "Calculator", 100, true),
        window("11", "Calculator", "Calculator", 101, false),
    ]);
    let ctx = desk.ctx(PermissionMode::Collaborate, None);
    let refocus = async {
        let asked = desk
            .answer(RULE_COMPUTER_APP_ACCESS, AskDecision::ApproveOnce)
            .await;
        desk.peer.update(|s| {
            s["windows"][0]["is_focused"] = json!(false);
            s["windows"][1]["is_focused"] = json!(true);
        });
        asked
    };
    let (pressed, asked) = tokio::join!(
        execute_guarded_computer_action(&ctx, press("Calculator"), None),
        refocus
    );
    assert!(pressed.expect("delivered").is_ok());
    assert_eq!(
        asked.matched_snippet.as_deref(),
        Some("Calculator pid=100 window=10")
    );
    assert_eq!(desk.peer.received(), vec![Some("10".to_string())]);
}

#[tokio::test]
async fn a_snapshot_rooted_at_an_element_asks_for_its_window_before_reading_it() {
    let desk = Desk::two_apps();
    let other = desk
        .store
        .create_conversation(Some("Other".into()), None, None)
        .expect("conv")
        .id;
    let mut other_ctx = desk.ctx(PermissionMode::Collaborate, None);
    other_ctx.conversation_id = &other;
    let notes_ref = approved_ref(&desk, &other_ctx, "Notes").await;
    let reads = || {
        desk.peer
            .calls()
            .iter()
            .filter(|c| c["name"] == "get_window_state")
            .count()
    };
    let before = reads();

    let ctx = desk.ctx(PermissionMode::Collaborate, None);
    let rooted = ComputerSnapshotRequest {
        root_ref: Some(notes_ref.clone()),
        ..Default::default()
    };
    let (denied, asked) = tokio::join!(
        snapshot_authorized_window(&ctx, rooted.clone(), None),
        desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::Deny { note: None }),
    );
    assert!(
        matches!(denied, Err(AppError::ApprovalRejected(_))),
        "{denied:?}"
    );
    assert_eq!(
        asked.matched_snippet.as_deref(),
        Some("Notes pid=200 window=20")
    );
    assert_eq!(reads(), before);

    let unknown = ComputerSnapshotRequest {
        root_ref: Some("s00000099:1".into()),
        ..Default::default()
    };
    assert_eq!(
        snapshot_authorized_window(&ctx, unknown, None)
            .await
            .err()
            .expect("unknown")
            .code(),
        "CMP-045"
    );

    let (approved, _) = tokio::join!(
        snapshot_authorized_window(&ctx, rooted, None),
        desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::ApproveOnce),
    );
    let snap = approved.expect("approved").expect("not cancelled");
    assert_eq!(snap.window_id.as_deref(), Some("20"));
    assert_eq!(reads(), before + 1);
}

#[tokio::test]
async fn focusing_a_window_without_naming_its_app_or_window_is_refused() {
    let desk = Desk::two_apps();
    let ctx = desk.ctx(PermissionMode::Collaborate, None);
    for title in [None, Some("Calculator".to_string())] {
        let focus = ComputerActionRequest {
            action: ComputerAction::FocusWindow {
                app: None,
                window_id: None,
                title,
            },
            app: None,
            ..click("x")
        };
        let refused = tokio::time::timeout(
            Duration::from_secs(5),
            execute_guarded_computer_action(&ctx, focus, None),
        )
        .await
        .expect("refused without asking");
        let err = refused.expect_err("no named window");
        assert_eq!(err.code(), "CMP-045", "{err}");
        assert!(err.to_string().contains("name the app or window_id"));
    }
    assert!(desk.gate.list_pending().is_empty());
    assert_eq!(desk.delivered(), 0);
}

#[tokio::test]
async fn references_from_before_the_desktop_driver_restarted_no_longer_name_a_window() {
    let desk = Desk::two_apps();
    let ctx = desk.ctx(PermissionMode::Collaborate, None);
    let calculator_ref = approved_ref(&desk, &ctx, "Calculator").await;
    let notes_ref = approved_ref(&desk, &ctx, "Notes").await;
    assert_eq!(
        (calculator_ref.as_str(), notes_ref.as_str()),
        ("s00000001:1", "s00000002:1")
    );

    desk.peer.update(|s| {
        s["seq"] = json!(0);
        s["snapshots"] = json!({});
    });
    let fresh = approved_ref_granted(&ctx, "Calculator").await;
    assert_eq!(fresh, "s00000001:1");

    let stale = ComputerActionRequest {
        action: ComputerAction::Focus {
            target_ref: notes_ref,
        },
        app: None,
        ..click("x")
    };
    let err = execute_guarded_computer_action(&ctx, stale, None)
        .await
        .expect_err("stale reference");
    assert_eq!(err.code(), "CMP-045", "{err}");
    assert_eq!(desk.delivered(), 0);

    let focus = ComputerActionRequest {
        action: ComputerAction::Focus { target_ref: fresh },
        app: None,
        ..click("x")
    };
    execute_guarded_computer_action(&ctx, focus, None)
        .await
        .expect("fresh reference")
        .expect("not cancelled");
    assert_eq!(desk.peer.received(), vec![Some("10".to_string())]);
}

async fn approved_ref_granted(ctx: &ComputerCallContext<'_>, app: &str) -> String {
    let req = ComputerSnapshotRequest {
        app: Some(app.into()),
        ..Default::default()
    };
    let snap = snapshot_authorized_window(ctx, req, None)
        .await
        .expect("snapshot")
        .expect("not cancelled");
    format!("{}:1", snap.snapshot_id)
}
