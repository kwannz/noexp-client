//! End-to-end tests for Computer Use through `AppContext::dispatch`, `AskGate` HITL escalation,
//! hard privacy/dangerous-shortcut guardrails, `CapabilityKind::Computer` SQLite persistence,
//! and the real `AgentDesktopDriver` subprocess path.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use app::AppContext;
use drivers::{AgentDesktopConfig, AgentDesktopDriver};
use kernel::{
    AskDecision, AskKind, CapabilityKind, Command, ComputerAction, ComputerActionRequest,
    ComputerScreenshotRequest, ComputerSnapshotRequest, EventSink, GlobalConfig, RunEvent,
    RiskCategory, RuleLayer, SendMessageRequest,
};

#[cfg(unix)]
fn write_e2e_agent_desktop_script(dir: &Path) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;

    let script_path = dir.join("e2e-agent-desktop.mjs");
    let argv_log_path = dir.join("e2e-argv.log");
    let state_path = dir.join("e2e-state.json");

    let script = format!(
        r#"#!/usr/bin/env node
import fs from "node:fs";

const ARGV_LOG = {argv_log:?};
const STATE_FILE = {state_file:?};

const rawArgs = process.argv.slice(2);
fs.appendFileSync(ARGV_LOG, JSON.stringify(rawArgs) + "\n");

function readState() {{
  try {{ return JSON.parse(fs.readFileSync(STATE_FILE, "utf8")); }}
  catch {{ return {{ clicks: 0, seq: 0 }}; }}
}}
function writeState(st) {{ fs.writeFileSync(STATE_FILE, JSON.stringify(st)); }}

const headed = rawArgs.includes("--headed");
const args = rawArgs.filter((a) => a !== "--headed");
const cmd = args[0] ?? "";

if (cmd === "status") {{
  console.log(JSON.stringify({{
    version: "2.6", ok: true, command: "status",
    data: {{
      version: "1.3.1", platform: "macos",
      permissions: {{ accessibility: {{ state: "granted" }}, screen_recording: {{ state: "granted" }}, automation: {{ state: "unknown" }} }},
      supported_surfaces: ["window", "dock"]
    }}
  }}));
  process.exit(0);
}}

if (cmd === "list-windows") {{
  console.log(JSON.stringify({{
    version: "2.6", ok: true, command: "list-windows",
    data: [
      {{ id: "w-10", app_name: "Calculator", title: "Calculator", pid: 1001, visible: true, is_focused: false, accessible: true }},
      {{ id: "w-vault", app_name: "1Password", title: "Personal Vault", pid: 1002, visible: true, is_focused: false, accessible: true }}
    ]
  }}));
  process.exit(0);
}}

if (cmd === "snapshot") {{
  const st = readState();
  st.seq += 1;
  writeState(st);
  const sid = `s${{st.seq}}`;
  const interactiveOnly = args.includes("-i") || args.includes("--interactive-only");
  console.log(JSON.stringify({{
    version: "2.6", ok: true, command: "snapshot",
    data: {{
      app: "Calculator",
      window: {{ id: "w-10", title: "Calculator" }},
      snapshot_id: sid, complete: true, ref_count: 2,
      tree: {{
        role: "window", name: "Calculator",
        children: [
          ...(interactiveOnly ? [] : [{{ role: "statictext", name: "Display", value: String(st.clicks) }}]),
          {{ role: "button", name: "1", ref_id: `@${{sid}}:e1` }},
          {{ role: "button", name: "Noop", ref_id: `@${{sid}}:e2` }}
        ]
      }}
    }}
  }}));
  process.exit(0);
}}

if (cmd === "click") {{
  const target = args[1] ?? "";
  const st = readState();
  if (target.endsWith(":e1")) {{
    st.clicks += 1;
    writeState(st);
  }}
  console.log(JSON.stringify({{
    version: "2.6", ok: true, command: "click",
    data: {{ disposition: {{ delivery: headed ? "physical" : "semantic", retry: "unsafe" }} }}
  }}));
  process.exit(0);
}}

if (cmd === "focus-window") {{
  console.log(JSON.stringify({{
    version: "2.6", ok: true, command: "focus-window",
    data: {{ disposition: {{ delivery: "physical", retry: "unsafe" }} }}
  }}));
  process.exit(0);
}}

console.log(JSON.stringify({{
  version: "2.6", ok: true, command: cmd,
  data: {{ disposition: {{ delivery: headed ? "physical" : "semantic", retry: "unsafe" }} }}
}}));
"#,
        argv_log = argv_log_path.to_string_lossy(),
        state_file = state_path.to_string_lossy(),
    );

    fs::write(&script_path, script).expect("write e2e script");
    let mut perms = fs::metadata(&script_path).expect("meta").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&script_path, perms).expect("chmod +x");
    (script_path, argv_log_path)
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
        let (script_path, argv_log_path) = write_e2e_agent_desktop_script(dir.path());
        let driver = Arc::new(AgentDesktopDriver::new(AgentDesktopConfig {
            binary_path: Some(script_path),
            session_id: None,
            timeout_ms: 5_000,
            disable_auto_discovery: true,
        }));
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

        // 2. Status command succeeds via unified dispatch.
        let st_val = ctx
            .dispatch(Command::GetComputerStatus, Arc::clone(&sink))
            .await
            .expect("dispatch GetComputerStatus");
        assert_eq!(st_val["available"], json!(true));
        assert_eq!(st_val["version"], json!("1.3.1"));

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
                        window_id: Some("w-vault".to_string()),
                        window_title: None,
                        ..Default::default()
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect_err("window_id-only access to 1Password must fail with CMP-040");
        assert_eq!(bypass_err.code(), "CMP-040");

        // 4. Dangerous shortcut hard block (`cmd+q`) never spawns subprocess.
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

        // 5. Benign headless click runs immediately without HITL blocking and reports treeDiff.
        let click_val = ctx
            .dispatch(
                Command::ExecuteComputerAction {
                    conversation_id: Some(conv.id.clone()),
                    req: ComputerActionRequest {
                        action: ComputerAction::Click {
                            target_ref: "@s1:e1".to_string(),
                        },
                        app: Some("Calculator".to_string()),
                        window_id: Some("w-10".to_string()),
                        window_title: Some("Calculator".to_string()),
                        target_label: Some("1".to_string()),
                        headed: false,
                        verify_effect: true,
                        timeout_ms: None,
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("headless click succeeds");
        assert_eq!(click_val["ok"], json!(true));
        assert_eq!(click_val["headed"], json!(false));
        assert_eq!(click_val["suspectedNoop"], json!(false));
        assert_eq!(click_val["treeDiff"]["changed"], json!(true));

        // 6. Noop click reports suspectedNoop=true through real post-action treeDiff!
        let noop_val = ctx
            .dispatch(
                Command::ExecuteComputerAction {
                    conversation_id: Some(conv.id.clone()),
                    req: ComputerActionRequest {
                        action: ComputerAction::Click {
                            target_ref: "@s2:e2".to_string(),
                        },
                        app: Some("Calculator".to_string()),
                        window_id: Some("w-10".to_string()),
                        window_title: Some("Calculator".to_string()),
                        target_label: Some("Noop".to_string()),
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

        // 7. Foreground escalation (`FocusWindow`) blocks on AskGate; approving passes `--headed`.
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
                                window_id: Some("w-10".to_string()),
                                title: None,
                            },
                            app: Some("Calculator".to_string()),
                            window_id: Some("w-10".to_string()),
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

        let argv_log = fs::read_to_string(&argv_log_path).expect("read argv log");
        assert!(
            !argv_log.contains("Cmd+Q"),
            "hard-denied shortcut must never reach agent-desktop subprocess"
        );
        assert!(
            argv_log.contains("\"--headed\",\"focus-window\""),
            "approved foreground escalation must invoke agent-desktop with --headed"
        );
    });
}

#[cfg(unix)]
async fn read_http_request_body(sock: &mut tokio::net::TcpStream) -> Option<Value> {
    let mut raw = Vec::new();
    let mut tmp = [0u8; 4096];
    let mut header_end = None;
    let mut content_len = 0usize;
    loop {
        let n = sock.read(&mut tmp).await.ok()?;
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&tmp[..n]);
        if header_end.is_none() {
            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let headers = String::from_utf8_lossy(&raw[..pos]);
                for line in headers.lines() {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            content_len = v.trim().parse().unwrap_or(0);
                        }
                    }
                }
            }
        }
        if let Some(end) = header_end {
            if raw.len() >= end + content_len {
                break;
            }
        }
    }
    let start = header_end?;
    let end = (start + content_len).min(raw.len());
    serde_json::from_slice(&raw[start..end]).ok()
}

#[cfg(unix)]
fn build_sse_tool_call_chunk(id: &str, name: &str, args_json: &str) -> String {
    let delta = json!({
        "choices": [{
            "index": 0,
            "delta": {
                "role": "assistant",
                "tool_calls": [{
                    "index": 0,
                    "id": id,
                    "type": "function",
                    "function": { "name": name, "arguments": args_json }
                }]
            }
        }]
    });
    let finish = json!({
        "choices": [{ "index": 0, "delta": {}, "finish_reason": "tool_calls" }],
        "usage": { "prompt_tokens": 20, "completion_tokens": 12 }
    });
    format!("data: {delta}\n\ndata: {finish}\n\ndata: [DONE]\n\n")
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
        let (script_path, argv_log_path) = write_e2e_agent_desktop_script(dir.path());
        let driver = Arc::new(AgentDesktopDriver::new(AgentDesktopConfig {
            binary_path: Some(script_path),
            session_id: None,
            timeout_ms: 5_000,
            disable_auto_discovery: true,
        }));

        // Local real-TCP loopback gateway driving a 4-turn OpenAI SSE conversation:
        // Turn 1: model calls request_capability("computer") (computer_* NOT exposed yet)
        // Turn 2: after approval, computer_* ARE exposed -> model calls computer_observe(snapshot)
        // Turn 3: model calls computer_act(headed=true) -> pauses on Fixed AskGate -> approved
        // Turn 4: model verifies headed=true & suspectedNoop=false in tool output & finishes.
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind gateway");
        let addr = listener.local_addr().expect("addr");
        let recorded_tool_names: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
        let recorded_tool_outputs: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let names_c = Arc::clone(&recorded_tool_names);
        let outputs_c = Arc::clone(&recorded_tool_outputs);

        let gw_handle = tokio::spawn(async move {
            let mut turn = 0usize;
            while let Ok((mut sock, _)) = listener.accept().await {
                let Some(body) = read_http_request_body(&mut sock).await else {
                    continue;
                };
                turn += 1;
                let tool_names: Vec<String> = body
                    .get("tools")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|t| t.pointer("/function/name").and_then(Value::as_str))
                            .map(ToString::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                names_c.lock().expect("lock").push(tool_names);

                if let Some(msgs) = body.get("messages").and_then(Value::as_array) {
                    if let Some(last_tool) = msgs
                        .iter()
                        .rev()
                        .find(|m| m.get("role").and_then(Value::as_str) == Some("tool"))
                        .and_then(|m| m.get("content").and_then(Value::as_str))
                    {
                        outputs_c.lock().expect("lock").push(last_tool.to_string());
                    }
                }

                let sse = match turn {
                    1 => build_sse_tool_call_chunk(
                        "call_cap_1",
                        "request_capability",
                        r#"{"capability":"computer","reason":"Operate Calculator window"}"#,
                    ),
                    2 => build_sse_tool_call_chunk(
                        "call_obs_1",
                        "computer_observe",
                        r#"{"mode":"snapshot","app":"Calculator","window_id":"w-10"}"#,
                    ),
                    3 => build_sse_tool_call_chunk(
                        "call_act_1",
                        "computer_act",
                        r#"{"app":"Calculator","window_id":"w-10","headed":true,"action":{"type":"click","targetRef":"@s1:e1"}}"#,
                    ),
                    _ => concat!(
                        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Desktop action completed.\"}}]}\n\n",
                        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":30,\"completion_tokens\":6}}\n\n",
                        "data: [DONE]\n\n"
                    )
                    .to_string(),
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    sse.len(),
                    sse
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                if turn >= 4 {
                    break;
                }
            }
        });

        let ctx = AppContext::open_in_memory()
            .expect("in-memory ctx")
            .with_computer_driver(driver);
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

        let mut cfg: GlobalConfig = serde_json::from_value(
            ctx.dispatch(Command::GetConfig, Arc::clone(&sink))
                .await
                .expect("get config"),
        )
        .expect("parse config");
        cfg.gateway_base_url = format!("http://{addr}/v1");
        cfg.max_self_heal_retries = 0;
        ctx.dispatch(Command::SaveConfig { config: cfg }, Arc::clone(&sink))
            .await
            .expect("save config");

        let conv = ctx
            .create_conversation(Some("Runner Computer E2E".to_string()), Some("gpt-4.1".to_string()), None)
            .expect("create conv");

        // Spawn real send_message run on RunEngine.
        let ctx_run = ctx.clone();
        let sink_run = Arc::clone(&sink);
        let conv_id = conv.id.clone();
        let run_handle = tokio::spawn(async move {
            let (_, prepared) = ctx_run.runner.prepare_send_message(&SendMessageRequest {
                conversation_id: conv_id,
                content: "Click 1 in Calculator".to_string(),
                parent_id: None,
                model: Some("gpt-4.1".to_string()),
                skill_id: None,
                reasoning_effort: None,
                direct_delegations: Vec::new(),
                preload_skills: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
                attachments: Vec::new(),
            })?;
            ctx_run.runner.execute_run(prepared, sink_run).await
        });

        // Approval 1: AskKind::EnableCapability for CapabilityKind::Computer
        let mut cap_req = None;
        for _ in 0..120 {
            let pending = ctx.approval_gate.list_pending();
            if let Some(p) = pending.into_iter().find(|p| p.kind == AskKind::EnableCapability) {
                cap_req = Some(p);
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let cap_req = cap_req.expect("must prompt EnableCapability for computer");
        assert_eq!(cap_req.category, RiskCategory::ComputerControl);
        ctx.approval_gate
            .resolve_with_decision(&cap_req.request_id, AskDecision::ApproveOnce)
            .expect("approve computer capability");

        // Approval 2: Fixed foreground escalation for headed computer_act
        let mut fg_req = None;
        for _ in 0..120 {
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

        let outcome = run_handle.await.expect("join").expect("runner completed");
        assert!(!outcome.cancelled);
        assert!(outcome.content.contains("Desktop action completed."));
        let _ = gw_handle.await;

        let turns = recorded_tool_names.lock().expect("lock");
        assert!(turns.len() >= 4, "expected 4 model turns, got {}", turns.len());
        assert!(
            turns[0].iter().any(|t| t == "request_capability"),
            "turn 1 must expose request_capability"
        );
        assert!(
            !turns[0].iter().any(|t| t == "computer_observe"),
            "turn 1 must NOT expose computer_observe before capability approval"
        );
        for required in ["computer_observe", "computer_act", "computer_screenshot"] {
            assert!(
                turns[1].iter().any(|t| t == required),
                "turn 2 must dynamically expose {required} after capability refresh"
            );
        }

        let outputs = recorded_tool_outputs.lock().expect("lock");
        let act_out = outputs
            .iter()
            .find(|s| s.contains("\"suspectedNoop\""))
            .expect("computer_act JSON tool output");
        assert!(act_out.contains("\"headed\":true"));
        assert!(act_out.contains("\"suspectedNoop\":false"));

        let argv_log = fs::read_to_string(&argv_log_path).expect("argv log");
        assert!(
            argv_log.contains("\"--headed\",\"click\""),
            "approved headed computer_act must invoke agent-desktop with --headed click"
        );
    });
}

#[test]
fn protected_desktop_window_discovery_rejects_before_resolving_the_driver_binary() {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async {
    let root = tempdir().expect("temporary desktop test");
    let native = AppContext::open_with_secret_mode(
        root.path().join("workspace.sqlite"), app::SecretBackendMode::File,
    ).expect("isolated application").with_computer_driver(Arc::new(
        AgentDesktopDriver::new(AgentDesktopConfig {
            binary_path: Some(root.path().join("missing-agent-desktop")),
            ..AgentDesktopConfig::test_isolated()
        }),
    ));
    let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
    for (name, code) in [
        ("Terminal", "CMP-040"), ("PayPal", "CMP-040"), ("Calculator", "CMP-051"),
    ] {
        let command = Command::ListComputerWindows { app: Some(name.to_owned()) };
        let error = native.dispatch(command, Arc::clone(&sink)).await.expect_err(name);
        assert_eq!(error.code(), code, "{name}");
    }
    });
}
