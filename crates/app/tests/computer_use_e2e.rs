//! 职责：验证 Computer Use 全链路端到端契约（`AppContext::dispatch`、`AskGate` 提权、隐私/高危快捷键硬拦截、`CapabilityKind::Computer` 持久化与真实 `CuaDriver` MCP 子进程）。
//! 边界与依赖：连接 `crates/app`、`crates/core`、`crates/drivers::CuaDriver` 与 `tests/support/cua_driver_peer.rs` 真实子进程对端。
//! 核心不变量/约束：隐私黑名单与高危快捷键在触达驱动前硬拒；`s<hex8>:<idx>` 令牌强绑定已授权窗口；任意非规范令牌或未知 `ActionResult.effect` 均 fail-closed（属性测试兜底）。

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use tempfile::tempdir;
use tokio::net::TcpListener;

use app::{AppContext, Command};
use drivers::{CuaDriver, CuaDriverConfig};
use kernel::{
    AskDecision, CapabilityKind, ComputerAction, ComputerActionRequest, ComputerScreenshotRequest,
    ComputerSnapshotRequest, CuaActionEffect, EventSink, GlobalConfig, RiskCategory, RuleLayer,
    RunEvent, SendMessageRequest, DEFAULT_MODEL_ID,
};

#[cfg(unix)]
#[path = "../../../tests/support/cua_driver_peer.rs"]
mod peer;
#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;

/// Waits for the next pending question with `rule` and approves it once.
async fn approve_next(ctx: &AppContext, rule: &str) -> kernel::AskRequest {
    for _ in 0..400 {
        if let Some(req) = ctx
            .approval_gate
            .list_pending()
            .into_iter()
            .find(|p| p.rule_id.as_deref() == Some(rule))
        {
            ctx.approval_gate
                .resolve_with_decision(&req.request_id, AskDecision::ApproveOnce)
                .expect("approve");
            return req;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("no pending '{rule}' question");
}

#[cfg(unix)]
#[test]
fn dispatch_enforces_privacy_dangerous_shortcuts_hitl_escalation_and_capability_storage() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let desktop = peer::CuaDriverPeer::start(
            dir.path(),
            vec![
                peer::window("10", "Calculator", "Calculator", 1001, false),
                peer::window("99", "1Password", "Personal Vault", 1002, false),
            ],
        );
        let driver = Arc::new(desktop.driver());
        let ctx = AppContext::open_in_memory()
            .expect("in-memory ctx")
            .with_computer_driver(driver);
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

        // 1. CapabilityKind::Computer round-trips through SQLite cleanly.
        let conv = ctx
            .create_conversation(Some("Computer Use E2E".to_string()), None, None)
            .expect("create conv");
        ctx.store
            .grant_conversation_capability(&conv.id, CapabilityKind::Computer)
            .expect("grant computer capability");
        let caps = ctx
            .list_conversation_capabilities(&conv.id)
            .expect("list caps");
        assert_eq!(caps.len(), 1);
        assert_eq!(caps[0].capability, CapabilityKind::Computer);
        assert!(ctx
            .revoke_conversation_capability(&conv.id, CapabilityKind::Computer)
            .expect("revoke computer capability"));
        assert!(ctx
            .list_conversation_capabilities(&conv.id)
            .expect("list empty caps")
            .is_empty());

        // 2. Status command succeeds via unified dispatch against real MCP `cua-driver` peer.
        let st_val = ctx
            .dispatch(Command::GetComputerStatus, Arc::clone(&sink))
            .await
            .expect("dispatch GetComputerStatus");
        assert_eq!(st_val["available"], json!(true));
        assert_eq!(st_val["version"], json!("0.73.0"));

        // 3. Privacy hard block via IPC commands (observe, screenshot, act).
        let obs_err = ctx
            .dispatch(
                Command::SnapshotComputer {
                    req: ComputerSnapshotRequest {
                        app: Some("1Password".to_string()),
                        ..Default::default()
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect_err("1Password snapshot must fail with CMP-040");
        assert_eq!(obs_err.code(), "CMP-040");

        let shot_err = ctx
            .dispatch(
                Command::CaptureComputerScreenshot {
                    req: ComputerScreenshotRequest {
                        app: Some("Google Chrome".to_string()),
                        window_id: None,
                        window_title: Some("Checkout Payment Page".to_string()),
                        screen: None,
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect_err("payment screenshot must fail with CMP-040");
        assert_eq!(shot_err.code(), "CMP-040");

        // 3b. Privacy bypass attempt via window_id alone (omitting app/title) MUST still be blocked!
        let bypass_err = ctx
            .dispatch(
                Command::SnapshotComputer {
                    req: ComputerSnapshotRequest {
                        app: None,
                        window_id: Some("99".to_string()),
                        window_title: None,
                        ..Default::default()
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect_err("window_id-only access to 1Password must fail with CMP-040");
        assert_eq!(bypass_err.code(), "CMP-040");

        // 4. Dangerous shortcut hard block (`cmd+q`) never reaches cua-driver subprocess.
        let shortcut_err = ctx
            .dispatch(
                Command::ExecuteComputerAction {
                    conversation_id: Some(conv.id.clone()),
                    req: ComputerActionRequest {
                        action: ComputerAction::PressKey {
                            combo: "Cmd+Q".to_string(),
                            app: Some("Calculator".to_string()),
                            window_id: None,
                        },
                        app: Some("Calculator".to_string()),
                        window_id: None,
                        window_title: None,
                        target_label: None,
                        headed: false,
                        verify_effect: true,
                        timeout_ms: None,
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect_err("Cmd+Q must fail with CMP-041");
        assert_eq!(shortcut_err.code(), "CMP-041");

        // 5. Element tokens (`s<hex8>:<idx>`) come from an approved snapshot of their window.
        let (snap_val, _) = tokio::join!(
            ctx.dispatch(
                Command::SnapshotComputer {
                    req: ComputerSnapshotRequest {
                        app: Some("Calculator".to_string()),
                        ..Default::default()
                    },
                },
                Arc::clone(&sink),
            ),
            approve_next(&ctx, "computer_app_access"),
        );
        let sid = snap_val.expect("approved snapshot")["snapshotId"]
            .as_str()
            .expect("snapshot id")
            .to_string();
        let (click_val, asked) = tokio::join!(
            ctx.dispatch(
                Command::ExecuteComputerAction {
                    conversation_id: Some(conv.id.clone()),
                    req: ComputerActionRequest {
                        action: ComputerAction::Click {
                            target_ref: format!("{sid}:1"),
                        },
                        app: Some("Calculator".to_string()),
                        window_id: Some("10".to_string()),
                        window_title: Some("Calculator".to_string()),
                        target_label: Some("Increment".to_string()),
                        headed: false,
                        verify_effect: true,
                        timeout_ms: None,
                    },
                },
                Arc::clone(&sink),
            ),
            approve_next(&ctx, "computer_app_access")
        );
        let click_val = click_val.expect("background click succeeds");
        assert_eq!(asked.category, RiskCategory::ComputerControl);
        assert_eq!(asked.rule_layer, Some(RuleLayer::Fixed));
        assert_eq!(
            asked.matched_snippet.as_deref(),
            Some("Calculator pid=1001 window=10")
        );
        assert_eq!(click_val["ok"], json!(true));
        assert_eq!(click_val["headed"], json!(false));
        assert_eq!(click_val["delivery"], json!("background"));
        assert_eq!(click_val["suspectedNoop"], json!(false));
        assert_eq!(click_val["treeDiff"]["changed"], json!(true));

        // 6. Noop click reports suspectedNoop=true through real post-action treeDiff!
        let noop_val = ctx
            .dispatch(
                Command::ExecuteComputerAction {
                    conversation_id: Some(conv.id.clone()),
                    req: ComputerActionRequest {
                        action: ComputerAction::Click {
                            target_ref: format!("{sid}:3"),
                        },
                        app: Some("Calculator".to_string()),
                        window_id: Some("10".to_string()),
                        window_title: Some("Calculator".to_string()),
                        target_label: Some("NoopButton".to_string()),
                        headed: false,
                        verify_effect: true,
                        timeout_ms: None,
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("noop click completes with diagnostic flag");
        assert_eq!(noop_val["ok"], json!(true));
        assert_eq!(noop_val["suspectedNoop"], json!(true));

        // 7. Foreground escalation (`FocusWindow`) blocks on AskGate; approving invokes `bring_to_front`.
        let ctx_c = ctx.clone();
        let sink_c = Arc::clone(&sink);
        let conv_id_c = conv.id.clone();
        let handle = tokio::spawn(async move {
            ctx_c
                .dispatch(
                    Command::ExecuteComputerAction {
                        conversation_id: Some(conv_id_c),
                        req: ComputerActionRequest {
                            action: ComputerAction::FocusWindow {
                                app: Some("Calculator".to_string()),
                                window_id: Some("10".to_string()),
                                title: None,
                            },
                            app: Some("Calculator".to_string()),
                            window_id: Some("10".to_string()),
                            window_title: None,
                            target_label: None,
                            headed: false,
                            verify_effect: false,
                            timeout_ms: None,
                        },
                    },
                    sink_c,
                )
                .await
        });

        let mut pending = Vec::new();
        for _ in 0..80 {
            pending = ctx.approval_gate.list_pending();
            if !pending.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].category, RiskCategory::ComputerControl);
        assert_eq!(pending[0].rule_layer, Some(RuleLayer::Fixed));
        assert_eq!(
            pending[0].rule_id.as_deref(),
            Some("computer_foreground_escalation")
        );
        ctx.approval_gate
            .resolve_with_decision(&pending[0].request_id, AskDecision::ApproveOnce)
            .expect("approve foreground escalation");

        let escalated_val = handle.await.expect("join").expect("approved escalation");
        assert_eq!(escalated_val["headed"], json!(true));

        let calls = desktop.calls();
        assert!(
            !calls.iter().any(|c| c["name"] == "hotkey"),
            "hard-denied Cmd+Q shortcut must never reach cua-driver subprocess: {calls:?}"
        );
        assert!(
            calls.iter().any(|c| c["name"] == "bring_to_front"
                && c["arguments"]["pid"] == 1001
                && c["arguments"]["window_id"] == 10),
            "approved FocusWindow escalation must invoke cua-driver bring_to_front: {calls:?}"
        );
    });
}

#[cfg(unix)]
#[test]
fn harness_runner_request_capability_computer_refreshes_tools_and_enforces_hitl_escalation() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let desktop = peer::CuaDriverPeer::start(
            dir.path(),
            vec![peer::window("10", "Calculator", "Calculator", 1001, false)],
        );
        let driver = Arc::new(desktop.driver());

        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind gateway");
        let addr = listener.local_addr().expect("addr");
        let recorded_tool_names: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
        let recorded_tool_outputs: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let names_c = Arc::clone(&recorded_tool_names);
        let outputs_c = Arc::clone(&recorded_tool_outputs);

        let gw_handle = tokio::spawn(async move {
            for turn in 1..=3 {
                let (sock, request) = responses::accept(&listener).await;
                let body = request.body;
                let tool_names: Vec<String> = body["tools"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|t| t["name"].as_str())
                            .map(ToString::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                names_c.lock().expect("lock").push(tool_names);

                if let Some(last_output) = body["input"].as_array().and_then(|items| {
                    items
                        .iter()
                        .rev()
                        .find(|i| i["type"] == "function_call_output")
                        .and_then(|i| i["output"].as_str())
                }) {
                    outputs_c.lock().expect("lock").push(last_output.to_string());
                }

                let sse = match turn {
                    1 => responses::tool_call(
                        "call_obs_1",
                        "computer_observe",
                        r#"{"mode":"snapshot","app":"Calculator","window_id":"10"}"#,
                    ),
                    2 => responses::tool_call(
                        "call_act_1",
                        "computer_act",
                        r#"{"app":"Calculator","window_id":"10","headed":true,"action":{"type":"click","targetRef":"s00000001:1"}}"#,
                    ),
                    _ => responses::streamed(
                        "resp_final",
                        "",
                        &["Desktop action completed."],
                        Some(json!({"input_tokens":30,"output_tokens":6,"total_tokens":36})),
                    ),
                };
                responses::reply(sock, "200 OK", "text/event-stream", &sse).await;
            }
        });

        let ctx = support::context(dir.path(), addr, "loopback-test").with_computer_driver(driver);
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

        let mut cfg: GlobalConfig = serde_json::from_value(
            ctx.dispatch(Command::GetConfig, Arc::clone(&sink))
                .await
                .expect("get config"),
        )
        .expect("parse config");
        cfg.max_self_heal_retries = 0;
        ctx.dispatch(Command::SaveConfig { config: cfg }, Arc::clone(&sink))
            .await
            .expect("save config");

        let conv = ctx
            .create_conversation(
                Some("Runner Computer E2E".to_string()),
                Some(DEFAULT_MODEL_ID.to_string()),
                None,
            )
            .expect("create conv");
        ctx.store
            .update_conversation_permission(&conv.id, kernel::PermissionMode::Collaborate)
            .expect("collaborate");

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
        let started = ctx
            .send_message(
                SendMessageRequest {
                    conversation_id: conv.id.clone(),
                    content: "Click Increment in Calculator".to_string(),
                    parent_id: None,
                    model: Some(DEFAULT_MODEL_ID.to_string()),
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

        // Approval 1: the Calculator window itself (asked once, before the snapshot).
        let window_req = approve_next(&ctx, "computer_app_access").await;
        assert!(
            window_req.summary.contains("Calculator"),
            "{}",
            window_req.summary
        );

        // Approval 2: Fixed foreground escalation for headed computer_act
        let mut fg_req = None;
        for _ in 0..160 {
            let pending = ctx.approval_gate.list_pending();
            if let Some(p) = pending
                .into_iter()
                .find(|p| p.rule_id.as_deref() == Some("computer_foreground_escalation"))
            {
                fg_req = Some(p);
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let fg_req = fg_req.expect("must prompt Fixed foreground escalation");
        assert_eq!(fg_req.rule_layer, Some(RuleLayer::Fixed));
        ctx.approval_gate
            .resolve_with_decision(&fg_req.request_id, AskDecision::ApproveOnce)
            .expect("approve foreground escalation");

        let final_phase = tokio::time::timeout(Duration::from_secs(20), done_rx)
            .await
            .expect("run finishes")
            .expect("done channel");
        assert_eq!(final_phase, kernel::RunPhase::Completed);
        let asst_node = ctx
            .store
            .get_message_node(&started.assistant_message_id)
            .expect("assistant node");
        assert!(asst_node.content.contains("Desktop action completed."));
        gw_handle.await.expect("gateway handle");

        let turns = recorded_tool_names.lock().expect("lock");
        assert_eq!(
            turns.len(),
            3,
            "expected 3 model turns, got {}",
            turns.len()
        );
        for required in ["computer_observe", "computer_act", "computer_screenshot"] {
            assert!(
                turns[0].iter().any(|t| t == required),
                "turn 1 must declare bridged {required}"
            );
        }

        let outputs = recorded_tool_outputs.lock().expect("lock");
        let act_out = outputs
            .iter()
            .find(|s| s.contains("\"suspectedNoop\""))
            .expect("computer_act JSON tool output");
        assert!(act_out.contains("\"headed\":true"));
        assert!(act_out.contains("\"suspectedNoop\":false"));

        let calls = desktop.calls();
        assert!(
            calls.iter().any(|c| c["name"] == "click"
                && c["arguments"]["delivery_mode"] == "foreground"
                && c["arguments"]["element_token"] == "s00000001:1"),
            "approved headed computer_act must invoke cua-driver click with delivery_mode='foreground': {calls:?}"
        );
    });
}

#[test]
fn protected_desktop_window_discovery_rejects_before_resolving_the_driver_binary() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let root = tempdir().expect("temporary desktop test");
        let native = AppContext::open_with_secret_mode(
            root.path().join("workspace.sqlite"),
            app::SecretBackendMode::File,
        )
        .expect("isolated application")
        .with_computer_driver(Arc::new(CuaDriver::new(CuaDriverConfig {
            binary_path: Some(root.path().join("missing-cua-driver")),
            ..CuaDriverConfig::test_isolated()
        })));
        let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
        for (name, code) in [
            ("Terminal", "CMP-040"),
            ("PayPal", "CMP-040"),
            ("Calculator", "CMP-051"),
        ] {
            let command = Command::ListComputerWindows {
                app: Some(name.to_owned()),
            };
            let error = native
                .dispatch(command, Arc::clone(&sink))
                .await
                .expect_err(name);
            assert_eq!(error.code(), code, "{name}");
        }
    });
}

#[test]
fn closed_cua_action_effect_and_forged_token_proptests() {
    use proptest::prop_oneof;
    use proptest::test_runner::{Config, TestCaseError, TestRunner};

    let cfg = || Config {
        failure_persistence: None,
        ..Config::with_cases(64)
    };
    let mut runner = TestRunner::new(cfg());
    runner
        .run(&".*", |raw| {
            let parsed = serde_json::from_value::<CuaActionEffect>(json!(raw));
            let is_known = matches!(
                raw.as_str(),
                "confirmed" | "partial" | "unverifiable" | "suspected_noop" | "refused"
            );
            if parsed.is_ok() != is_known {
                return Err(TestCaseError::fail(format!(
                    "unexpected CuaActionEffect parse for {raw:?}: {parsed:?}"
                )));
            }
            Ok(())
        })
        .expect("proptest closed CuaActionEffect");

    #[cfg(unix)]
    {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        let root = tempdir().expect("tempdir");
        let desktop = peer::CuaDriverPeer::start(
            root.path(),
            vec![peer::window("10", "Calculator", "Calculator", 1001, true)],
        );
        let ctx = AppContext::open_in_memory()
            .expect("ctx")
            .with_computer_driver(Arc::new(desktop.driver()));
        let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});

        let mut token_runner = TestRunner::new(cfg());
        let strategy = prop_oneof![".*", "s[0-9a-f]{8}:[0-9]{1,4}"];
        token_runner
            .run(&strategy, |forged| {
                let code = rt.block_on(async {
                    ctx.dispatch(
                        Command::ExecuteComputerAction {
                            conversation_id: None,
                            req: ComputerActionRequest {
                                action: ComputerAction::Click { target_ref: forged },
                                app: Some("Calculator".into()),
                                window_id: None,
                                window_title: None,
                                target_label: None,
                                headed: false,
                                verify_effect: false,
                                timeout_ms: None,
                            },
                        },
                        Arc::clone(&sink),
                    )
                    .await
                    .expect_err("forged or unissued element token must fail closed with CMP-045")
                    .code()
                    .to_string()
                });
                if code != "CMP-045" {
                    return Err(TestCaseError::fail(format!("expected CMP-045, got {code}")));
                }
                if !desktop.delivered().is_empty() {
                    return Err(TestCaseError::fail(
                        "forged token must never deliver an action to cua-driver",
                    ));
                }
                Ok(())
            })
            .expect("proptest forged element tokens");
    }
}
