//! M7 global stop through the real command surface: `StopComputerControl` ends an agent run
//! that is waiting for a desktop approval, and a desktop IPC action that is being delivered,
//! each within one second on the same monotonic clock. The desktop is the real
//! `AgentDesktopDriver` spawning a local agent-desktop protocol program; the model is a
//! loopback Responses gateway.
#![cfg(unix)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use app::{AppContext, Command};
use kernel::{
    CapabilityKind, ComputerAction, ComputerActionRequest, EventSink, RunEvent, SendMessageRequest,
    DEFAULT_MODEL_ID,
};
use serde_json::json;
use tempfile::tempdir;
use tokio::net::TcpListener;

#[path = "../../../tests/support/agent_desktop_peer.rs"]
mod peer;
#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;

async fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

fn press_calculator() -> ComputerActionRequest {
    ComputerActionRequest {
        action: ComputerAction::PressKey {
            combo: "return".into(),
            app: None,
            window_id: None,
        },
        app: Some("Calculator".into()),
        window_id: None,
        window_title: None,
        target_label: None,
        headed: false,
        verify_effect: false,
        timeout_ms: None,
    }
}

fn block_on(test: impl std::future::Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(test);
}

#[test]
fn global_stop_cancels_a_run_waiting_for_desktop_approval_within_one_second() {
    block_on(stop_waiting_run());
}

#[test]
fn global_stop_cancels_desktop_ipc_delivery_and_the_queued_action_behind_it() {
    block_on(stop_delivery_and_queue());
}

async fn stop_waiting_run() {
    let dir = tempdir().expect("tempdir");
    let desktop = peer::DesktopPeer::start(
        dir.path(),
        vec![peer::window("w-10", "Calculator", "Calculator", 100, true)],
    );
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind gateway");
    let addr = listener.local_addr().expect("addr");
    let gateway = tokio::spawn(async move {
        let (sock, _request) = responses::accept(&listener).await;
        let call = json!({"app": "Calculator", "action": {"type": "press_key", "combo": "return"}})
            .to_string();
        responses::reply(
            sock,
            "200 OK",
            "text/event-stream",
            &responses::tool_call("call_act", "computer_act", &call),
        )
        .await;
    });
    let ctx = support::context(dir.path(), addr, "loopback-test")
        .with_computer_driver(Arc::new(desktop.driver()));
    let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
    let conv = ctx
        .create_conversation(Some("Stop".into()), Some(DEFAULT_MODEL_ID.into()), None)
        .expect("conv");
    ctx.store
        .update_conversation_permission(&conv.id, kernel::PermissionMode::Collaborate)
        .expect("collaborate");
    ctx.store
        .grant_conversation_capability(&conv.id, CapabilityKind::Computer)
        .expect("grant");

    let (done_tx, done_rx) = tokio::sync::oneshot::channel::<kernel::RunPhase>();
    let done_tx = std::sync::Mutex::new(Some(done_tx));
    let run_sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        if let RunEvent::Phase(p) = ev {
            if p.terminal {
                if let Some(tx) = done_tx.lock().expect("done lock").take() {
                    let _ = tx.send(p.phase);
                }
            }
        }
    });
    ctx.send_message(
        SendMessageRequest {
            conversation_id: conv.id.clone(),
            content: "Press return in Calculator".into(),
            parent_id: None,
            model: Some(DEFAULT_MODEL_ID.into()),
            skill_id: None,
            reasoning_effort: None,
            direct_delegations: Vec::new(),
            preload_skills: Vec::new(),
            enable_thinking: false,
            enable_browser: false,
            attachments: Vec::new(),
        },
        run_sink,
    )
    .expect("send_message");

    wait_for("the desktop approval question", || {
        ctx.approval_gate
            .list_pending()
            .iter()
            .any(|p| p.rule_id.as_deref() == Some("computer_app_access"))
    })
    .await;
    let pressed = Instant::now();
    let stopped = ctx
        .dispatch(Command::StopComputerControl, Arc::clone(&sink))
        .await
        .expect("stop");
    assert_eq!(stopped, json!(1), "exactly the one desktop run was stopped");
    let final_phase = tokio::time::timeout(Duration::from_secs(1), done_rx)
        .await
        .expect("the run must end within one second of the stop")
        .expect("done channel");
    assert!(
        pressed.elapsed() < Duration::from_secs(1),
        "{:?}",
        pressed.elapsed()
    );
    assert_eq!(
        final_phase,
        kernel::RunPhase::Cancelled,
        "the run ends as cancelled"
    );
    assert!(
        ctx.approval_gate.list_pending().is_empty(),
        "the approval question is withdrawn"
    );
    assert!(
        desktop.delivered().is_empty(),
        "nothing was delivered to the desktop"
    );
    gateway.await.expect("gateway");
}

async fn stop_delivery_and_queue() {
    let dir = tempdir().expect("tempdir");
    let desktop = peer::DesktopPeer::start(
        dir.path(),
        vec![peer::window("w-10", "Calculator", "Calculator", 100, true)],
    );
    let ctx = AppContext::open_in_memory()
        .expect("ctx")
        .with_computer_driver(Arc::new(desktop.driver()));
    let started = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&started);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        if matches!(ev, RunEvent::ComputerControl(ref p) if p.active) {
            counter.fetch_add(1, Ordering::SeqCst);
        }
    });
    let dispatch_press = |ctx: &AppContext| {
        let (ctx, sink) = (ctx.clone(), Arc::clone(&sink));
        tokio::spawn(async move {
            ctx.dispatch(
                Command::ExecuteComputerAction {
                    conversation_id: None,
                    req: press_calculator(),
                },
                sink,
            )
            .await
        })
    };

    // Approve the window once, then make delivery slow.
    let first = dispatch_press(&ctx);
    wait_for("the window question", || {
        !ctx.approval_gate.list_pending().is_empty()
    })
    .await;
    let pending = ctx.approval_gate.list_pending().remove(0);
    ctx.approval_gate
        .resolve_with_decision(&pending.request_id, kernel::AskDecision::ApproveOnce)
        .expect("approve");
    first
        .await
        .expect("join")
        .expect("first key press delivered");
    assert_eq!(desktop.delivered().len(), 1);
    desktop.update(|state| state["actionDelayMs"] = json!(5_000));

    let delivering = dispatch_press(&ctx);
    wait_for("delivery to start", || {
        desktop.calls().iter().filter(|c| c[0] == "press").count() == 2
    })
    .await;
    let queued = dispatch_press(&ctx);
    wait_for("the queued action to be announced", || {
        started.load(Ordering::SeqCst) == 3
    })
    .await;

    let pressed = Instant::now();
    ctx.dispatch(Command::StopComputerControl, Arc::clone(&sink))
        .await
        .expect("stop");
    for (label, handle) in [("delivering", delivering), ("queued", queued)] {
        let result = tokio::time::timeout(Duration::from_secs(1), handle)
            .await
            .expect(label)
            .expect("join");
        assert_eq!(result.expect_err(label).code(), "RUN-499", "{label}");
    }
    assert!(
        pressed.elapsed() < Duration::from_secs(1),
        "{:?}",
        pressed.elapsed()
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        desktop.delivered().len(),
        1,
        "only the action before the stop was delivered"
    );
}
