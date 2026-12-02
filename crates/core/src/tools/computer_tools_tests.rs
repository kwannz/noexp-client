//! Desktop control through the real `AgentDesktopDriver`, which spawns a local program speaking
//! the agent-desktop envelope protocol (`tests/support/agent_desktop_peer.rs`), with the real
//! `AskGate` and a real SQLite store.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use drivers::AgentDesktopDriver;
use kernel::{AskDecision, CapabilityKind, EventSink, PermissionMode, RunEvent};
use serde_json::json;
use store::SqliteStore;
use tempfile::TempDir;

use crate::guard::AskGate;
use crate::tools::computer_control::{ComputerControl, RULE_COMPUTER_APP_ACCESS};
use crate::tools::spec::response_tools;

use super::*;

#[path = "../../../../tests/support/agent_desktop_peer.rs"]
mod peer;

use peer::{window, DesktopPeer};

struct Desk {
    _dir: TempDir,
    peer: DesktopPeer,
    driver: AgentDesktopDriver,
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
        let peer = DesktopPeer::start(dir.path(), windows);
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
            window("w-10", "Calculator", "Calculator", 100, true),
            json!({"id": "w-20", "app_name": "Notes", "title": "Shopping list", "pid": 200, "visible": true,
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

    /// Waits for the next pending question with `rule` and answers it.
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
            target_ref: "@s1:e1".into(),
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

/// A key press addressed to `app` only (no window id).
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
    assert_eq!(act_enum.len(), 22);
}

#[tokio::test]
async fn approving_one_app_window_does_not_authorise_another_and_a_replaced_window_asks_again() {
    let desk = Desk::two_apps();
    let ctx = desk.ctx(PermissionMode::Yolo, None);

    // First use of Calculator asks, even in YOLO; approving delivers the key press.
    let (first, asked) = tokio::join!(
        execute_guarded_computer_action(&ctx, press("Calculator"), None),
        desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::ApproveOnce),
    );
    assert!(first.expect("approved").is_ok());
    assert!(asked.summary.contains("Calculator"), "{}", asked.summary);
    assert_eq!(
        asked.matched_snippet.as_deref(),
        Some("Calculator pid=100 window=w-10")
    );
    assert_eq!(desk.delivered(), 1);

    // Notes is another app: its own question, and nothing reaches the driver when denied.
    let (second, asked_notes) = tokio::join!(
        execute_guarded_computer_action(&ctx, press("Notes"), None),
        desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::Deny { note: None }),
    );
    assert!(asked_notes.summary.contains("Notes"));
    assert!(
        matches!(second, Err(AppError::ApprovalRejected(_))),
        "{second:?}"
    );
    assert_eq!(
        desk.delivered(),
        1,
        "an unapproved app must never receive input"
    );

    // The approved window needs no further question.
    execute_guarded_computer_action(&ctx, press("Calculator"), None)
        .await
        .expect("granted")
        .expect("not cancelled");
    assert!(desk.gate.list_pending().is_empty());
    assert_eq!(desk.delivered(), 2);

    // Closing and reopening the window yields a new window identity: ask again.
    desk.peer
        .update(|s| s["windows"][0] = window("w-11", "Calculator", "Calculator", 101, true));
    let (third, reasked) = tokio::join!(
        execute_guarded_computer_action(&ctx, press("Calculator"), None),
        desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::ApproveOnce),
    );
    assert!(third.expect("re-approved").is_ok());
    assert!(
        reasked.why_asked.contains("closed or replaced"),
        "{}",
        reasked.why_asked
    );
    assert_eq!(
        reasked.matched_snippet.as_deref(),
        Some("Calculator pid=101 window=w-11")
    );
    assert_eq!(desk.delivered(), 3);

    // The operation was announced to the UI while it ran.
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
            .update(|s| s["windows"][0] = window("w-12", "Calculator", "Calculator", 102, true));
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
            json!({"app": "Calculator", "action": {"type": "click", "targetRef": "@s1:e1"}}),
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
    assert!(
        desk.gate.list_pending().is_empty(),
        "Plan refusals must not ask"
    );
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
    assert_eq!(meta["windowId"], "w-10");
    assert!(
        !output.contains("iVBOR"),
        "the text output must not carry image bytes"
    );
    assert!(desk
        .peer
        .calls()
        .iter()
        .any(|c| c == &["screenshot", "--window-id", "w-10"]));

    // Single-use: nothing was persisted as a stored output, and the trace has no image bytes.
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
    assert!(
        shot_trace.summary.contains("app=Calculator window=w-10"),
        "{}",
        shot_trace.summary
    );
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
    assert!(
        err.to_string().contains("Calculator") && err.to_string().contains("Notes"),
        "{err}"
    );
    assert!(!desk
        .peer
        .calls()
        .iter()
        .any(|c| c.first().map(String::as_str) == Some("screenshot")));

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
        window("w-1", "Calculator", "Calculator", 1, false),
        window("w-2", "Notes", "Notes", 2, false),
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
    assert_eq!(
        err.code(),
        "CMP-045",
        "focus does not prove which overlapping window is on top: {err}"
    );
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
    assert_eq!(
        desk.peer.delivered(),
        vec![vec!["--headed", "mouse-click", "--xy=40,50"]]
    );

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
        "action=mouse-click app=Calculator window=w-10 x=40 y=50 button=left headed=true ok=true"
    );
}

#[tokio::test]
async fn global_stop_cancels_an_approval_wait_and_an_in_flight_action_within_one_second() {
    let desk = Desk::two_apps();
    let ctx = desk.ctx(PermissionMode::Collaborate, None);

    // 1. Waiting for the app question.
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
    assert!(
        pressed.elapsed() < Duration::from_secs(1),
        "{:?}",
        pressed.elapsed()
    );
    assert!(
        waiting.expect("stop is not an error").is_err(),
        "the action must end as cancelled"
    );
    assert!(
        desk.gate.list_pending().is_empty(),
        "the question is withdrawn"
    );

    // 2. During delivery: the driver's process is stopped and nothing is delivered.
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
        while !desk
            .peer
            .calls()
            .iter()
            .any(|c| c.first().map(String::as_str) == Some("press"))
        {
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
    assert!(
        pressed.elapsed() < Duration::from_secs(1),
        "{:?}",
        pressed.elapsed()
    );
    assert!(delivering.expect("stop is not an error").is_err());
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        desk.delivered(),
        0,
        "the stopped action must not complete delivery"
    );
}

#[tokio::test]
async fn protected_targets_are_refused_before_any_question_or_delivery() {
    let desk = Desk::new(vec![
        window("w-10", "Calculator", "Calculator", 1, false),
        window("w-secret", "1Password", "Personal Vault", 2, false),
        window("w-pay", "Google Chrome", "Checkout - Payment", 3, false),
        window("w-term", "Terminal", "zsh", 4, false),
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
            json!({"mode": "snapshot", "window_id": "w-secret"}),
        ),
        (
            COMPUTER_ACT_TOOL_NAME,
            json!({"app": "Calculator", "action": {"type": "press_key", "combo": "cmd+c", "windowId": "w-secret"}}),
        ),
        (
            COMPUTER_OBSERVE_TOOL_NAME,
            json!({"mode": "snapshot", "app": "Google Chrome"}),
        ),
        (
            COMPUTER_ACT_TOOL_NAME,
            json!({"app": "Terminal", "action": {"type": "click", "targetRef": "@s1:e1"}}),
        ),
        (COMPUTER_SCREENSHOT_TOOL_NAME, json!({"screen": 0})),
        (
            COMPUTER_OBSERVE_TOOL_NAME,
            json!({"mode": "snapshot", "window_id": "w-missing"}),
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

/// Takes an approved accessibility snapshot of `app` and returns its element reference.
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
        "@{}:e1",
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

    // This conversation approved nothing; a Notes reference named as Calculator is refused
    // before any question, and nothing reaches the desktop.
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

    // A reference that no snapshot here produced cannot prove its window.
    let unknown = ComputerActionRequest {
        action: ComputerAction::Focus {
            target_ref: "@s99:e1".into(),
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

    // Without naming a window, the reference's own window is the one asked about and reached.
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
        Some("Notes pid=200 window=w-20")
    );
    assert_eq!(desk.peer.received(), vec![Some("w-20".to_string())]);
}

#[tokio::test]
async fn a_key_press_named_by_app_goes_to_the_approved_window_even_after_focus_moves() {
    let desk = Desk::new(vec![
        window("w-10", "Calculator", "Calculator", 100, true),
        window("w-11", "Calculator", "Calculator", 101, false),
    ]);
    let ctx = desk.ctx(PermissionMode::Collaborate, None);
    let refocus = async {
        let asked = desk
            .answer(RULE_COMPUTER_APP_ACCESS, AskDecision::ApproveOnce)
            .await;
        // While the user answered, the other Calculator instance came to the front.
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
        Some("Calculator pid=100 window=w-10")
    );
    assert_eq!(
        desk.peer.received(),
        vec![Some("w-10".to_string())],
        "only the approved window may receive the key"
    );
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
            .filter(|c| c.first().map(String::as_str) == Some("snapshot"))
            .count()
    };
    let before = reads();

    // This conversation never approved Notes: the question comes first, and a denial means
    // the window's contents were never read.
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
        Some("Notes pid=200 window=w-20")
    );
    assert_eq!(
        reads(),
        before,
        "nothing may be read before the window is approved"
    );

    // A root reference from a snapshot taken elsewhere cannot prove its window.
    let unknown = ComputerSnapshotRequest {
        root_ref: Some("@s99:e1".into()),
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

    // Approved: the read happens and its references stay pinned to Notes.
    let (approved, _) = tokio::join!(
        snapshot_authorized_window(&ctx, rooted, None),
        desk.answer(RULE_COMPUTER_APP_ACCESS, AskDecision::ApproveOnce),
    );
    let snap = approved.expect("approved").expect("not cancelled");
    assert_eq!(snap.window_id.as_deref(), Some("w-20"));
    assert_eq!(reads(), before + 1);
}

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
    // An unapproved floating Notes panel covers part of the focused Calculator window.
    let desk = Desk::new(vec![
        window("w-10", "Calculator", "Calculator", 100, true),
        json!({"id": "w-20", "app_name": "Notes", "title": "Sticky", "pid": 200, "visible": true,
               "is_focused": false, "accessible": true,
               "bounds": {"x": 0.0, "y": 0.0, "width": 200.0, "height": 200.0}}),
    ]);
    let ctx = desk.ctx(PermissionMode::Collaborate, None);
    let calculator = ComputerScreenshotRequest {
        app: Some("Calculator".into()),
        ..Default::default()
    };
    let (granted, _) = tokio::join!(
        capture_screenshot(&ctx, &calculator, None),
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
    // An unapproved Notes panel is visible but reports no bounds: it may lie over the point.
    let desk = Desk::new(vec![
        window("w-10", "Calculator", "Calculator", 100, true),
        json!({"id": "w-20", "app_name": "Notes", "title": "Sticky", "pid": 200, "visible": true,
               "is_focused": false, "accessible": true}),
    ]);
    let ctx = desk.ctx(PermissionMode::Collaborate, None);
    let calculator = ComputerScreenshotRequest {
        app: Some("Calculator".into()),
        ..Default::default()
    };
    let (granted, _) = tokio::join!(
        capture_screenshot(&ctx, &calculator, None),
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
        // While the user answered, Calculator moved away and Notes now lies under the point.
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

/// Calculator (approved, focused) with an unapproved floating Notes panel over its top-left.
fn calculator_under_a_floating_panel() -> Desk {
    Desk::new(vec![
        window("w-10", "Calculator", "Calculator", 100, true),
        json!({"id": "w-20", "app_name": "Notes", "title": "Sticky", "pid": 200, "visible": true,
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

    // The same headless (semantic) click never moves the pointer, so the panel does not matter.
    let semantic = ComputerActionRequest {
        headed: false,
        ..headed(ComputerAction::Click { target_ref: target })
    };
    execute_guarded_computer_action(&ctx, semantic, None)
        .await
        .expect("semantic click")
        .expect("not cancelled");
    assert_eq!(desk.peer.received(), vec![Some("w-10".to_string())]);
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
    assert_eq!(
        desk.peer.delivered(),
        vec![vec![
            "--headed".to_string(),
            "hover".to_string(),
            target.clone()
        ]]
    );

    // While the user answered, Notes moved over Calculator: the re-check refuses delivery.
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
        assert!(
            err.to_string().contains("name the app or window_id"),
            "{err}"
        );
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
        ("@s1:e1", "@s2:e1")
    );

    // agent-desktop restarted with fresh state: its snapshot ids start over, so `s1` is
    // handed out again and every reference taken before the restart is dead.
    desk.peer.update(|s| {
        s["seq"] = json!(0);
        s["snapshots"] = json!({});
    });
    let fresh = approved_ref_granted(&ctx, "Calculator").await;
    assert_eq!(fresh, "@s1:e1");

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

    // The reference from the new snapshot still reaches its window.
    let focus = ComputerActionRequest {
        action: ComputerAction::Focus { target_ref: fresh },
        app: None,
        ..click("x")
    };
    execute_guarded_computer_action(&ctx, focus, None)
        .await
        .expect("fresh reference")
        .expect("not cancelled");
    assert_eq!(desk.peer.received(), vec![Some("w-10".to_string())]);
}

/// Snapshot of a window this conversation already approved; returns its element reference.
async fn approved_ref_granted(ctx: &ComputerCallContext<'_>, app: &str) -> String {
    let req = ComputerSnapshotRequest {
        app: Some(app.into()),
        ..Default::default()
    };
    let snap = snapshot_authorized_window(ctx, req, None)
        .await
        .expect("snapshot")
        .expect("not cancelled");
    format!("@{}:e1", snap.snapshot_id)
}
