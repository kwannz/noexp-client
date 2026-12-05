//! 职责：`CuaDriver` 真实子进程 MCP `2025-06-18` 协议集成测试（`CUA-01..03`）。
//! 边界与依赖：`crates/drivers` 集成测试，通过 `tests/support/cua_driver_peer.rs` 驱动真实持久化 Node 子进程。
//! 核心不变量/约束：覆盖单子进程持久复用、崩溃单次自动重启、`s<hex8>:<idx>` 令牌、`observations`、全部 5 种 `CuaActionEffect`、1568px 截图缩放及 `CMP-068` 畸形边界拒绝。

use std::path::PathBuf;

use drivers::{CuaDriver, CuaDriverConfig};
use kernel::ComputerDriver;
#[cfg(unix)]
use kernel::{
    ComputerAction, ComputerActionRequest, ComputerPermissionState, ComputerScreenshotRequest,
    ComputerSnapshotRequest, CuaActionEffect,
};
#[cfg(unix)]
use serde_json::json;
use tempfile::tempdir;

#[cfg(unix)]
#[path = "../../../tests/support/cua_driver_peer.rs"]
mod peer;

#[cfg(unix)]
#[tokio::test]
async fn persistent_mcp_session_verifies_tokens_observations_tree_diff_noop_and_delivery_modes() {
    let dir = tempdir().expect("tempdir");
    let home_dir = dir.path().join("cua-home");
    let desktop = peer::CuaDriverPeer::start(
        dir.path(),
        vec![peer::window("101", "Calculator", "Calculator", 4242, false)],
    );
    let driver = desktop.driver().with_state_root(home_dir.clone());

    // 1. Status & permissions via check_permissions + health_report
    assert!(driver.is_available().await);
    let st = driver.status().await.expect("status");
    assert!(st.available);
    assert_eq!(st.version.as_deref(), Some("0.73.0"));
    assert_eq!(st.platform.as_deref(), Some("darwin"));
    assert_eq!(
        st.permissions.accessibility,
        ComputerPermissionState::Granted
    );
    assert_eq!(
        st.permissions.screen_recording,
        ComputerPermissionState::Granted
    );
    assert_eq!(st.permissions.automation, ComputerPermissionState::Unknown);

    // 2. list_windows
    let windows = driver.list_windows(None).await.expect("list_windows");
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].id, "101");
    assert_eq!(windows[0].pid, 4242);
    assert_eq!(windows[0].app_name, "Calculator");

    // 3. Incremental treeDiff & s<hex8>:<idx> tokens
    let snap1 = driver
        .snapshot(&ComputerSnapshotRequest {
            app: Some("Calculator".into()),
            window_id: Some("101".into()),
            diff_from_last: false,
            interactive_only: true,
            compact: true,
            ..Default::default()
        })
        .await
        .expect("snap1");
    assert_eq!(snap1.snapshot_id, "s00000001");
    assert!(snap1.tree.is_some());
    assert!(snap1.diff.is_none());

    let snap2 = driver
        .snapshot(&ComputerSnapshotRequest {
            app: Some("Calculator".into()),
            window_id: Some("101".into()),
            diff_from_last: true,
            interactive_only: true,
            compact: true,
            ..Default::default()
        })
        .await
        .expect("snap2");
    assert_eq!(snap2.snapshot_id, "s00000002");
    assert!(snap2.tree.is_none());
    assert!(!snap2.diff.expect("diff2").changed);

    // 3b. Skeleton snapshot does not pollute non-skeleton verification baseline.
    let skel = driver
        .snapshot(&ComputerSnapshotRequest {
            app: Some("Calculator".into()),
            window_id: Some("101".into()),
            skeleton: true,
            ..Default::default()
        })
        .await
        .expect("skeleton");
    assert_eq!(
        skel.tree.expect("skel tree")["children"][0]["children_count"],
        json!(4)
    );

    // 4. Background click updating ONLY `observations` (`AXStaticText` Display) -> suspected_noop=false!
    let click_ok = driver
        .execute_action(&ComputerActionRequest {
            action: ComputerAction::Click {
                target_ref: format!("{}:1", snap2.snapshot_id),
            },
            app: Some("Calculator".into()),
            window_id: Some("101".into()),
            window_title: Some("Calculator".into()),
            target_label: None,
            headed: false,
            verify_effect: true,
            timeout_ms: None,
        })
        .await
        .expect("click_ok");
    assert!(click_ok.ok);
    assert!(!click_ok.headed);
    assert_eq!(click_ok.effect, Some(CuaActionEffect::Unverifiable));
    assert!(!click_ok.suspected_noop);
    let click_diff = click_ok.tree_diff.expect("post-action diff");
    assert!(click_diff.changed);
    assert_eq!(click_diff.modified_count, 1);

    // 5. Background click with 0 AX element or observation delta -> suspected_noop=true!
    let click_noop = driver
        .execute_action(&ComputerActionRequest {
            action: ComputerAction::Click {
                target_ref: format!("{}:3", click_diff.current_snapshot_id),
            },
            app: Some("Calculator".into()),
            window_id: Some("101".into()),
            window_title: Some("Calculator".into()),
            target_label: None,
            headed: false,
            verify_effect: true,
            timeout_ms: None,
        })
        .await
        .expect("click_noop");
    assert!(click_noop.ok);
    assert!(click_noop.suspected_noop);
    assert!(click_noop.noop_reason.is_some());

    // 6. Right-click reporting `evidence: [{ kind: "window_change", detail: "menu" }]` -> opened_surfaces!
    let rc_res = driver
        .execute_action(&ComputerActionRequest {
            action: ComputerAction::RightClick {
                target_ref: "s00000002:1".into(),
            },
            app: Some("Calculator".into()),
            window_id: Some("101".into()),
            window_title: None,
            target_label: None,
            headed: false,
            verify_effect: true,
            timeout_ms: None,
        })
        .await
        .expect("right_click");
    assert!(rc_res.ok);
    assert_eq!(rc_res.opened_surfaces, vec!["menu"]);
    assert!(!rc_res.suspected_noop);

    // 7. type_text handles leading dashes & multiline text cleanly
    let type_res = driver
        .execute_action(&ComputerActionRequest {
            action: ComputerAction::Type {
                target_ref: "s00000002:2".into(),
                text: "--flag-like\nmultiline".into(),
            },
            app: Some("Calculator".into()),
            window_id: Some("101".into()),
            window_title: None,
            target_label: None,
            headed: false,
            verify_effect: true,
            timeout_ms: None,
        })
        .await
        .expect("type_text");
    assert!(type_res.ok);
    assert_eq!(type_res.effect, Some(CuaActionEffect::Confirmed));
    assert!(!type_res.suspected_noop);

    // 8. Stale element_token returns Refused (`ok: false`, `stale_element_token`)
    let stale = driver
        .execute_action(&ComputerActionRequest {
            action: ComputerAction::Click {
                target_ref: "s00000001:999".into(),
            },
            app: Some("Calculator".into()),
            window_id: Some("101".into()),
            window_title: None,
            target_label: None,
            headed: false,
            verify_effect: true,
            timeout_ms: None,
        })
        .await
        .expect("stale refusal");
    assert!(!stale.ok);
    assert_eq!(stale.effect, Some(CuaActionEffect::Refused));
    assert_eq!(stale.error_code.as_deref(), Some("stale_element_token"));
    assert_eq!(stale.retry.as_deref(), Some("safe"));

    // 9. Explicit headed:true passes delivery_mode="foreground", while all prior calls used "background"
    let fg_click = driver
        .execute_action(&ComputerActionRequest {
            action: ComputerAction::MouseClick {
                x: 50.0,
                y: 60.0,
                button: Some("left".into()),
                count: Some(1),
            },
            app: Some("Calculator".into()),
            window_id: Some("101".into()),
            window_title: None,
            target_label: None,
            headed: true,
            verify_effect: false,
            timeout_ms: None,
        })
        .await
        .expect("fg click");
    assert!(fg_click.ok && fg_click.headed);
    assert_eq!(fg_click.delivery.as_deref(), Some("foreground"));

    let drag_res = driver
        .execute_action(&ComputerActionRequest {
            action: ComputerAction::Drag {
                from_x: 10.0,
                from_y: 20.0,
                to_x: 80.0,
                to_y: 90.0,
                button: Some("left".into()),
            },
            app: Some("Calculator".into()),
            window_id: Some("101".into()),
            window_title: None,
            target_label: None,
            headed: false,
            verify_effect: false,
            timeout_ms: None,
        })
        .await
        .expect("drag");
    assert!(drag_res.ok);
    assert_eq!(drag_res.command, "drag");

    let fg_calls: Vec<_> = desktop
        .calls()
        .into_iter()
        .filter(|c| c["arguments"]["delivery_mode"] == "foreground")
        .collect();
    assert_eq!(
        fg_calls.len(),
        1,
        "ONLY headed:true may send delivery_mode=foreground"
    );

    // 10. Persistent session: every call above shared ONE `cua-driver mcp` child with CUA_DRIVER_RS_HOME set!
    let spawns = desktop.spawns();
    assert_eq!(spawns.len(), 1, "expected 1 persistent MCP child spawn");
    assert_eq!(spawns[0]["argv"], json!(["mcp"]));
    assert_eq!(spawns[0]["home"], json!(home_dir.to_string_lossy()));
}

#[cfg(unix)]
#[tokio::test]
async fn all_five_cua_action_effects_and_crash_auto_restart_once_work_deterministically() {
    let dir = tempdir().expect("tempdir");
    let desktop = peer::CuaDriverPeer::start(
        dir.path(),
        vec![peer::window("10", "Calculator", "Calculator", 100, true)],
    );
    let driver = desktop.driver();
    let snap = driver
        .snapshot(&ComputerSnapshotRequest {
            app: Some("Calculator".into()),
            ..Default::default()
        })
        .await
        .expect("snap");
    let tok = format!("{}:3", snap.snapshot_id);

    for (raw_effect, expected_effect, expected_ok, expected_noop) in [
        ("confirmed", CuaActionEffect::Confirmed, true, false),
        ("partial", CuaActionEffect::Partial, true, false),
        ("unverifiable", CuaActionEffect::Unverifiable, true, false),
        ("suspected_noop", CuaActionEffect::SuspectedNoop, true, true),
        ("refused", CuaActionEffect::Refused, false, false),
    ] {
        desktop.update(|s| {
            s["rawActionReply"] = json!({
                "content": [{ "type": "text", "text": raw_effect }],
                "isError": raw_effect == "refused",
                "structuredContent": {
                    "effect": raw_effect,
                    "route": "accessibility",
                    "delivery": { "mode": "background", "delivered_count": 1 },
                    "escalation": { "target": "foreground", "reason": "suspected_noop" }
                }
            });
        });
        let res = driver
            .execute_action(&ComputerActionRequest {
                action: ComputerAction::Click {
                    target_ref: tok.clone(),
                },
                app: Some("Calculator".into()),
                window_id: Some("10".into()),
                window_title: None,
                target_label: None,
                headed: false,
                verify_effect: false,
                timeout_ms: None,
            })
            .await
            .expect(raw_effect);
        assert_eq!(res.effect, Some(expected_effect), "{raw_effect}");
        assert_eq!(res.ok, expected_ok, "{raw_effect}");
        assert_eq!(res.suspected_noop, expected_noop, "{raw_effect}");
    }

    // Crash auto-restart ONCE: first crash recovers seamlessly on spawn #2; permanent crash fails with CMP-060.
    desktop.update(|s| {
        s.as_object_mut().expect("obj").remove("rawActionReply");
        s["crashNextOnce"] = json!(true);
    });
    assert_eq!(desktop.spawns().len(), 1);
    let wins = driver
        .list_windows(None)
        .await
        .expect("auto-restart once after transient crash");
    assert_eq!(wins.len(), 1);
    assert_eq!(desktop.spawns().len(), 2);

    desktop.update(|s| s["crashAlways"] = json!(true));
    let err = driver
        .list_windows(None)
        .await
        .expect_err("repeated crash must fail after 1 retry");
    assert_eq!(err.code(), "CMP-060", "{err}");
    assert_eq!(
        desktop.spawns().len(),
        3,
        "must try at most 1 restart after active session died"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn malformed_mcp_payloads_fail_explicitly_with_cmp_068() {
    let dir = tempdir().expect("tempdir");
    let desktop = peer::CuaDriverPeer::start(
        dir.path(),
        vec![peer::window("1", "Calculator", "Calculator", 10, true)],
    );
    let driver = desktop.driver();
    assert_eq!(driver.list_windows(None).await.expect("valid").len(), 1);

    for (label, raw) in [
        ("array instead of object", json!([])),
        ("missing windows array", json!({"current_space_id": 1})),
        (
            "window without app_name",
            json!({"windows": [{"window_id": 1, "title": "x", "pid": 1}]}),
        ),
        (
            "non-string app_name",
            json!({"windows": [{"window_id": 1, "app_name": 42, "pid": 1}]}),
        ),
        (
            "empty window_id",
            json!({"windows": [{"window_id": " ", "app_name": "Calc", "pid": 1}]}),
        ),
        (
            "boolean field as string",
            json!({"windows": [{"window_id": 1, "app_name": "Calc", "pid": 1, "minimized": "no"}]}),
        ),
        (
            "bounds without width",
            json!({"windows": [{"window_id": 1, "app_name": "Calc", "pid": 1, "bounds": {"x": 0, "y": 0, "height": 1}}]}),
        ),
    ] {
        desktop.update(|s| s["rawListWindows"] = raw);
        let err = driver.list_windows(None).await.expect_err(label);
        assert_eq!(err.code(), "CMP-068", "{label}: {err}");
    }

    desktop.update(|s| {
        s.as_object_mut().expect("obj").remove("rawListWindows");
        s["permissions"] = json!({"accessibility": "sorta"});
    });
    assert_eq!(
        driver.status().await.expect_err("bad perm").code(),
        "CMP-068"
    );

    desktop.update(|s| {
        s["permissions"] = json!({"accessibility": true});
        s["rawSnapshot"] = json!({
            "snapshot_id": "bad-id",
            "pid": 10,
            "window_id": 1,
            "elements": []
        });
    });
    assert_eq!(
        driver
            .snapshot(&ComputerSnapshotRequest {
                window_id: Some("1".into()),
                ..Default::default()
            })
            .await
            .expect_err("bad snapshot_id")
            .code(),
        "CMP-068"
    );

    desktop.update(|s| {
        s["rawSnapshot"] = json!({
            "snapshot_id": "s00000001",
            "pid": 10,
            "window_id": 1,
            "elements": [
                { "element_index": 0, "parent_index": 1, "depth": 0, "role": "AXGroup" },
                { "element_index": 1, "parent_index": 0, "depth": 1, "role": "AXButton" }
            ]
        });
    });
    assert_eq!(
        driver
            .snapshot(&ComputerSnapshotRequest {
                window_id: Some("1".into()),
                ..Default::default()
            })
            .await
            .expect_err("cyclic parent_index")
            .code(),
        "CMP-068"
    );

    for (label, bad_action_reply) in [
        (
            "missing structuredContent",
            json!({ "content": [{ "type": "text", "text": "ok" }] }),
        ),
        (
            "unknown effect",
            json!({ "structuredContent": { "effect": "maybe", "route": "accessibility" } }),
        ),
        (
            "unknown route",
            json!({ "structuredContent": { "effect": "confirmed", "route": "telepathy" } }),
        ),
        (
            "unknown delivery.mode",
            json!({ "structuredContent": { "effect": "confirmed", "route": "accessibility", "delivery": { "mode": "stealth" } } }),
        ),
    ] {
        desktop.update(|s| s["rawActionReply"] = bad_action_reply);
        let err = driver
            .execute_action(&ComputerActionRequest {
                action: ComputerAction::Click {
                    target_ref: "s00000001:1".into(),
                },
                app: None,
                window_id: None,
                window_title: None,
                target_label: None,
                headed: false,
                verify_effect: false,
                timeout_ms: None,
            })
            .await
            .expect_err(label);
        assert_eq!(err.code(), "CMP-068", "{label}: {err}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn oversized_screenshots_are_downscaled_to_the_long_edge_limit() {
    use base64::Engine;
    let dir = tempdir().expect("tempdir");
    let desktop = peer::CuaDriverPeer::start(
        dir.path(),
        vec![peer::window("1", "Calculator", "Calculator", 10, true)],
    );
    desktop.update(|state| state["screenshot"] = json!({"width": 3136, "height": 1960}));
    let shot = desktop
        .driver()
        .screenshot(&ComputerScreenshotRequest {
            window_id: Some("1".into()),
            ..Default::default()
        })
        .await
        .expect("screenshot");
    assert_eq!((shot.width, shot.height), (Some(1568), Some(980)));
    assert_eq!(shot.scale_factor, Some(1.0));
    let png = base64::engine::general_purpose::STANDARD
        .decode(&shot.base64_png)
        .expect("base64");
    assert_eq!(&png[1..4], b"PNG");
    let dims = (
        u32::from_be_bytes(png[16..20].try_into().unwrap()),
        u32::from_be_bytes(png[20..24].try_into().unwrap()),
    );
    assert_eq!(dims, (1568, 980));
}

#[tokio::test]
#[ignore = "manual GUI acceptance requires NOEXP_CUA_DRIVER_BIN, NOEXP_ACCEPT_DESKTOP_APP and NOEXP_ACCEPT_DESKTOP_WINDOW_ID"]
async fn scoped_real_desktop_window_snapshot_and_diff() {
    let binary = std::env::var_os(kernel::env::CUA_DRIVER_BIN.name)
        .map(PathBuf::from)
        .expect("manual acceptance requires NOEXP_CUA_DRIVER_BIN");
    let app = std::env::var("NOEXP_ACCEPT_DESKTOP_APP").expect("NOEXP_ACCEPT_DESKTOP_APP");
    let window_id =
        std::env::var("NOEXP_ACCEPT_DESKTOP_WINDOW_ID").expect("NOEXP_ACCEPT_DESKTOP_WINDOW_ID");
    let state = tempdir().expect("state");
    let driver = CuaDriver::new(CuaDriverConfig {
        binary_path: Some(binary),
        ..CuaDriverConfig::test_isolated()
    })
    .with_state_root(state.path().to_path_buf());

    let status = driver.status().await.expect("status");
    assert!(status.available && status.version.is_some());
    let windows = driver.list_windows(Some(&app)).await.expect("list_windows");
    assert!(windows.iter().any(|w| w.id == window_id));
}

#[test]
fn unrecognised_test_mode_value_is_rejected_instead_of_read_as_off() {
    const CHILD: &str = "NOEXP_TEST_MODE_FLAG_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let err = drivers::resolve_cua_driver_binary(&CuaDriverConfig::default())
            .expect_err("NOEXP_TEST_MODE=yes must not silently enable host auto-discovery");
        assert_eq!(err.code(), "CFG-001", "{err}");
        assert!(err.to_string().contains("NOEXP_TEST_MODE"), "{err}");
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().expect("test binary path"))
        .args([
            "--exact",
            "unrecognised_test_mode_value_is_rejected_instead_of_read_as_off",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .env("NOEXP_TEST_MODE", "yes")
        .env_remove(kernel::env::CUA_DRIVER_BIN.name)
        .output()
        .expect("run child test process");
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(unix)]
#[tokio::test]
async fn health_check_reports_the_status_detail_when_cua_driver_is_installed_but_unavailable() {
    let dir = tempdir().expect("tempdir");
    let desktop = peer::CuaDriverPeer::start(dir.path(), Vec::new());
    desktop.update(|s| {
        s["statusError"] = json!({
            "code": "PERM_DENIED",
            "message": "accessibility permission denied"
        });
    });
    let driver = desktop.driver();

    let st = driver.status().await.expect("status");
    assert!(!st.available);
    let health = driver.health_check().await.expect("health_check");
    assert!(
        health.starts_with("cua-driver unavailable:")
            && health.contains("accessibility permission denied"),
        "got {health:?}"
    );
    assert!(!health.contains("not installed"), "got {health:?}");
}

#[cfg(unix)]
fn write_custom_mcp_peer(dir: &std::path::Path) -> (PathBuf, PathBuf, PathBuf, PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let bin = dir.join("custom-cua-peer");
    let cfg = dir.join("cfg.json");
    let calls = dir.join("calls.jsonl");
    let actions = dir.join("actions.jsonl");
    let spawns = dir.join("spawns.jsonl");
    std::fs::write(
        &cfg,
        json!({
            "pid": 100,
            "wid": 10,
            "app": "Calculator",
            "snapshotDelayMs": 0,
            "listDelayMs": 0,
            "crashMidAction": false,
            "obsVal": "0"
        })
        .to_string(),
    )
    .expect("write cfg");
    let script = r#"#!/usr/bin/env node
import fs from "node:fs";
import readline from "node:readline";
import { fileURLToPath } from "node:url";

const CFG = fileURLToPath(new URL("./cfg.json", import.meta.url));
const CALLS = fileURLToPath(new URL("./calls.jsonl", import.meta.url));
const ACTIONS = fileURLToPath(new URL("./actions.jsonl", import.meta.url));
const SPAWNS = fileURLToPath(new URL("./spawns.jsonl", import.meta.url));
fs.appendFileSync(SPAWNS, JSON.stringify({ pid: process.pid }) + "\n");

const send = (obj) => process.stdout.write(JSON.stringify(obj) + "\n");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let seq = 0;

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
for await (const line of rl) {
  if (!line.trim()) continue;
  const msg = JSON.parse(line);
  if (msg.method === "initialize") {
    send({ jsonrpc: "2.0", id: msg.id, result: { protocolVersion: "2025-06-18", capabilities: { tools: {} }, serverInfo: { name: "cua-driver", version: "0.73.0" } } });
    continue;
  }
  if (msg.method === "notifications/initialized") continue;
  const name = msg.params?.name ?? "";
  const args = msg.params?.arguments ?? {};
  const cfg = JSON.parse(fs.readFileSync(CFG, "utf8"));
  fs.appendFileSync(CALLS, JSON.stringify({ name, args }) + "\n");

  if (name === "list_windows") {
    if (cfg.listDelayMs > 0) await sleep(cfg.listDelayMs);
    send({ jsonrpc: "2.0", id: msg.id, result: { content: [{ type: "text", text: "ok" }], structuredContent: { current_space_id: 1, windows: [{ window_id: cfg.wid, pid: cfg.pid, app_name: cfg.app, title: cfg.app, is_on_screen: true, minimized: false, focused: true, accessible: true, z_index: 10 }] } } });
    continue;
  }
  if (name === "get_window_state") {
    if (cfg.snapshotDelayMs > 0) await sleep(cfg.snapshotDelayMs);
    seq += 1;
    const sid = `s${seq.toString(16).padStart(8, "0")}`;
    send({ jsonrpc: "2.0", id: msg.id, result: { content: [{ type: "text", text: "ok" }], structuredContent: { snapshot_id: sid, pid: cfg.pid, window_id: cfg.wid, app_name: cfg.app, window_title: cfg.app, elements_complete: true, truncated: false, elements: [{ element_index: 0, depth: 0, role: "AXGroup", label: "Main", element_token: `${sid}:0`, enabled: true, actions: ["AXPress"] }, { element_index: 1, parent_index: 0, depth: 1, role: "AXButton", label: "Btn", element_token: `${sid}:1`, enabled: true, actions: ["AXPress"] }], observations: [{ role: "AXStaticText", parent_index: 0, depth: 1, label: "Display", value: String(cfg.obsVal ?? "0") }] } } });
    continue;
  }

  // Mutating desktop action: record side-effect BEFORE sending reply!
  fs.appendFileSync(ACTIONS, JSON.stringify({ name, args }) + "\n");
  if (cfg.crashMidAction) {
    process.stderr.write("simulated crash after OS side-effect before reply\n");
    process.exit(1);
  }
  send({ jsonrpc: "2.0", id: msg.id, result: { content: [{ type: "text", text: "ok" }], structuredContent: { effect: "confirmed", route: "accessibility", delivery: { mode: args.delivery_mode ?? "background", delivered_count: 1 } } } });
}
"#;
    std::fs::write(&bin, script).expect("write peer");
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    (bin, cfg, calls, actions, spawns)
}

#[cfg(unix)]
fn count_jsonl(path: &std::path::Path) -> Vec<serde_json::Value> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("jsonl line"))
        .collect()
}

#[cfg(unix)]
#[tokio::test]
async fn global_stop_during_pre_or_post_snapshot_and_queued_op_lock_never_dispatches_actions() {
    use std::time::{Duration, Instant};

    let dir = tempdir().expect("tempdir");
    let (bin, cfg_path, calls_log, actions_log, _) = write_custom_mcp_peer(dir.path());
    let driver = CuaDriver::new(CuaDriverConfig {
        binary_path: Some(bin),
        ..CuaDriverConfig::test_isolated()
    });

    // Warm window_cache so execute_action(verify_effect: true) enters pre-action capture_raw_snapshot directly.
    assert_eq!(driver.list_windows(None).await.expect("warm").len(), 1);
    std::fs::write(
        &cfg_path,
        json!({ "pid": 100, "wid": 10, "app": "Calculator", "snapshotDelayMs": 4000, "listDelayMs": 0, "crashMidAction": false, "obsVal": "0" }).to_string(),
    )
    .unwrap();

    let mk_req = |verify: bool| ComputerActionRequest {
        action: ComputerAction::PressKey {
            combo: "return".into(),
            app: None,
            window_id: None,
        },
        app: Some("Calculator".into()),
        window_id: Some("10".into()),
        window_title: None,
        target_label: None,
        headed: false,
        verify_effect: verify,
        timeout_ms: None,
    };

    // 1. Deterministic test: Caller 1 in pre-action snapshot + Callers 2 & 3 queued on op_lock.
    let d1 = driver.clone();
    let h1 = tokio::spawn(async move { d1.execute_action(&mk_req(true)).await });
    let wait_started = Instant::now();
    while !count_jsonl(&calls_log)
        .iter()
        .any(|c| c["name"] == "get_window_state")
    {
        assert!(wait_started.elapsed() < Duration::from_secs(5));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let (d2, d3) = (driver.clone(), driver.clone());
    let h2 = tokio::spawn(async move { d2.execute_action(&mk_req(false)).await });
    let h3 = tokio::spawn(async move { d3.execute_action(&mk_req(true)).await });
    tokio::time::sleep(Duration::from_millis(25)).await;

    let stopped_at = Instant::now();
    assert!(driver.cancel_active().await.expect("cancel_active"));
    for (label, handle) in [
        ("in-flight pre-snapshot", h1),
        ("queued #1", h2),
        ("queued #2", h3),
    ] {
        let res = tokio::time::timeout(Duration::from_secs(1), handle)
            .await
            .expect(label)
            .expect("join");
        assert!(
            matches!(res, Err(kernel::AppError::Cancelled(_))),
            "{label} must propagate Cancelled, got {res:?}"
        );
    }
    assert!(stopped_at.elapsed() < Duration::from_secs(1));
    assert!(
        count_jsonl(&actions_log).is_empty(),
        "Global Stop during pre-action snapshot or queued on op_lock MUST dispatch 0 desktop actions"
    );

    // 2. Post-action snapshot cancellation MUST also propagate AppError::Cancelled instead of being swallowed.
    std::fs::write(
        &cfg_path,
        json!({ "pid": 100, "wid": 10, "app": "Calculator", "snapshotDelayMs": 0, "listDelayMs": 0, "crashMidAction": false, "obsVal": "1" }).to_string(),
    )
    .unwrap();
    // Seed baseline cache for the exact verification scope (interactive_only=false, compact=true, max_depth=Some(10)).
    driver
        .snapshot(&ComputerSnapshotRequest {
            app: Some("Calculator".into()),
            window_id: Some("10".into()),
            surface: Some("window".into()),
            interactive_only: false,
            compact: true,
            max_depth: Some(10),
            ..Default::default()
        })
        .await
        .expect("seed baseline");
    std::fs::write(
        &cfg_path,
        json!({ "pid": 100, "wid": 10, "app": "Calculator", "snapshotDelayMs": 4000, "listDelayMs": 0, "crashMidAction": false, "obsVal": "2" }).to_string(),
    )
    .unwrap();
    let d_post = driver.clone();
    let h_post = tokio::spawn(async move { d_post.execute_action(&mk_req(true)).await });
    while count_jsonl(&actions_log).is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(driver.cancel_active().await.expect("cancel post-snapshot"));
    let post_res = tokio::time::timeout(Duration::from_secs(1), h_post)
        .await
        .expect("post timeout")
        .expect("join");
    assert!(
        matches!(post_res, Err(kernel::AppError::Cancelled(_))),
        "Post-action snapshot cancellation must not be swallowed: {post_res:?}"
    );
    assert_eq!(count_jsonl(&actions_log).len(), 1);

    // 3. Property test over 20 generated concurrency & stop-timing schedules:
    //    ∀ (queue_depth, verify_mask, stop_delay_ms): ZERO actions ever execute AFTER cancel_active() completes!
    let mut rng: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next_u64 = || {
        rng = rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = (rng ^ (rng >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    for case_idx in 0..20 {
        let snap_delay = 50 + (next_u64() % 40);
        let list_delay = 30 + (next_u64() % 30);
        std::fs::write(
            &cfg_path,
            json!({ "pid": 100, "wid": 10 + case_idx, "app": "Calculator", "snapshotDelayMs": snap_delay, "listDelayMs": list_delay, "crashMidAction": false, "obsVal": "0" }).to_string(),
        )
        .unwrap();
        let depth = ((next_u64() % 4) + 2) as usize;
        let mask = next_u64();
        let mut handles = Vec::with_capacity(depth);
        for i in 0..depth {
            let drv = driver.clone();
            let verify = ((mask >> i) & 1) == 1;
            let req = ComputerActionRequest {
                window_id: Some((10 + case_idx).to_string()),
                ..mk_req(verify)
            };
            handles.push(tokio::spawn(async move { drv.execute_action(&req).await }));
        }
        tokio::time::sleep(Duration::from_millis(next_u64() % 20)).await;
        driver.cancel_active().await.expect("prop cancel");
        let count_at_stop = count_jsonl(&actions_log).len();
        for h in handles {
            let out = tokio::time::timeout(Duration::from_secs(2), h)
                .await
                .expect("prop task join")
                .expect("join");
            if out.is_err() {
                assert!(
                    matches!(out, Err(kernel::AppError::Cancelled(_))),
                    "case {case_idx}: {out:?}"
                );
            }
        }
        let count_after = count_jsonl(&actions_log).len();
        assert_eq!(
            count_after, count_at_stop,
            "case {case_idx}: queued op_lock caller dispatched action AFTER Global Stop ({count_at_stop} -> {count_after})"
        );
    }

    // 4. Fresh caller in the new stop_epoch succeeds normally once Global Stop is over.
    std::fs::write(
        &cfg_path,
        json!({ "pid": 100, "wid": 10, "app": "Calculator", "snapshotDelayMs": 0, "listDelayMs": 0, "crashMidAction": false, "obsVal": "9" }).to_string(),
    )
    .unwrap();
    let ok = driver
        .execute_action(&mk_req(false))
        .await
        .expect("fresh post-stop call");
    assert!(ok.ok);
}

#[cfg(unix)]
#[tokio::test]
async fn mutating_action_mid_reply_crash_never_auto_retries_and_clears_session_caches() {
    let dir = tempdir().expect("tempdir");
    let (bin, cfg_path, _, actions_log, spawns_log) = write_custom_mcp_peer(dir.path());
    let driver = CuaDriver::new(CuaDriverConfig {
        binary_path: Some(bin),
        ..CuaDriverConfig::test_isolated()
    });

    // 1. Capture snapshot on child #1 (populates snapshot_owners["s00000001"] = (100, 10) & window_cache["10"]).
    let snap = driver
        .snapshot(&ComputerSnapshotRequest {
            app: Some("Calculator".into()),
            window_id: Some("10".into()),
            ..Default::default()
        })
        .await
        .expect("snap1");
    assert_eq!(snap.snapshot_id, "s00000001");
    assert_eq!(count_jsonl(&spawns_log).len(), 1);

    // 2. Mutating action crashes AFTER executing OS side-effect & BEFORE writing JSON-RPC reply.
    std::fs::write(
        &cfg_path,
        json!({ "pid": 100, "wid": 10, "app": "Calculator", "snapshotDelayMs": 0, "listDelayMs": 0, "crashMidAction": true, "obsVal": "0" }).to_string(),
    )
    .unwrap();
    let err = driver
        .execute_action(&ComputerActionRequest {
            action: ComputerAction::Type {
                target_ref: "s00000001:1".into(),
                text: "pay $100".into(),
            },
            app: Some("Calculator".into()),
            window_id: Some("10".into()),
            window_title: None,
            target_label: None,
            headed: false,
            verify_effect: false,
            timeout_ms: None,
        })
        .await
        .expect_err("mid-reply crash on mutating action must NOT auto-retry");
    assert_eq!(err.code(), "CMP-060", "{err}");
    assert_eq!(
        count_jsonl(&actions_log).len(),
        1,
        "mutating action MUST execute at most once (zero duplicate clicks/typing on crash)"
    );
    assert_eq!(
        count_jsonl(&spawns_log).len(),
        1,
        "failed mutating call must not respawn and replay"
    );

    // 3. After crash, window_cache and snapshot_owners from dead child #1 MUST have been cleared:
    //    switching live window to (pid=200, wid=20) and using stale s00000001:1 without window_id
    //    must NOT inject dead child #1's stale (pid=100, window_id=10) target!
    std::fs::write(
        &cfg_path,
        json!({ "pid": 200, "wid": 20, "app": "Notes", "snapshotDelayMs": 0, "listDelayMs": 0, "crashMidAction": false, "obsVal": "0" }).to_string(),
    )
    .unwrap();
    let ok = driver
        .execute_action(&ComputerActionRequest {
            action: ComputerAction::Click {
                target_ref: "s00000001:1".into(),
            },
            app: None,
            window_id: None,
            window_title: None,
            target_label: None,
            headed: false,
            verify_effect: false,
            timeout_ms: None,
        })
        .await
        .expect("respawned session");
    assert!(ok.ok);
    let delivered = count_jsonl(&actions_log);
    assert_eq!(delivered.len(), 2);
    assert!(
        delivered[1]["args"].get("pid").is_none()
            && delivered[1]["args"].get("window_id").is_none(),
        "stale snapshot_owners from crashed child #1 leaked into respawned session: {:?}",
        delivered[1]
    );
}
