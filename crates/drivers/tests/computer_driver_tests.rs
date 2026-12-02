//! Real-subprocess integration tests for `AgentDesktopDriver` (`crates/drivers/src/computer/`).
//!
//! Spawns a real temporary executable speaking the exact `agent-desktop 1.3.1` JSON envelope
//! protocol to verify:
//! - Mechanism 1: incremental `treeDiff` caching & token reduction
//! - Mechanism 2: post-action verification detecting `suspected_noop`
//! - Strict headless-by-default CLI invocation (`--headed` only when explicitly requested)
//! - Safe `--stdin` text delivery, timeout enforcement, error envelopes, and real binary probing.

use std::fs;
use std::path::{Path, PathBuf};

use drivers::{AgentDesktopConfig, AgentDesktopDriver};
use kernel::{
    ComputerAction, ComputerActionRequest, ComputerDriver, ComputerPermissionState,
    ComputerScreenshotRequest, ComputerSnapshotRequest,
};
use tempfile::tempdir;

#[cfg(unix)]
fn write_protocol_script(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;

    let script_path = dir.join("agent-desktop-peer.mjs");
    let state_path = dir.join("state.json");
    let argv_log_path = dir.join("argv.log");

    let script = format!(
        r#"#!/usr/bin/env node
import fs from "node:fs";

const STATE_FILE = {state_file:?};
const ARGV_LOG = {argv_log:?};

const rawArgs = process.argv.slice(2);
fs.appendFileSync(ARGV_LOG, JSON.stringify(rawArgs) + "\n");

function readState() {{
  try {{
    return JSON.parse(fs.readFileSync(STATE_FILE, "utf8"));
  }} catch {{
    return {{ counter: 0, text: "initial", snapSeq: 0 }};
  }}
}}

function writeState(st) {{
  fs.writeFileSync(STATE_FILE, JSON.stringify(st));
}}

function readStdinSync() {{
  try {{
    return fs.readFileSync(0, "utf8");
  }} catch {{
    return "";
  }}
}}

const args = rawArgs.filter((a) => a !== "--headed");
const headed = rawArgs.includes("--headed");
const cmd = args[0] ?? "";

if (cmd === "status") {{
  console.log(JSON.stringify({{
    version: "2.6",
    ok: true,
    command: "status",
    data: {{
      version: "1.3.1",
      platform: "macos",
      permissions: {{
        accessibility: {{ state: "granted" }},
        screen_recording: {{ state: "granted" }},
        automation: {{ state: "unknown" }}
      }},
      supported_surfaces: ["window", "menu", "sheet", "dock"]
    }}
  }}));
  process.exit(0);
}}

if (cmd === "list-windows") {{
  console.log(JSON.stringify({{
    version: "2.6",
    ok: true,
    command: "list-windows",
    data: [{{
      id: "w-101",
      app_name: "Calculator",
      title: "Calculator",
      pid: 4242,
      visible: true,
      is_focused: false,
      accessible: true,
      bounds: {{ x: 10, y: 20, width: 320, height: 480 }}
    }}]
  }}));
  process.exit(0);
}}

if (cmd === "snapshot") {{
  const st = readState();
  st.snapSeq += 1;
  writeState(st);
  const sid = `s${{st.snapSeq}}`;
  const interactiveOnly = args.includes("-i") || args.includes("--interactive-only");
  const skeleton = args.includes("--skeleton");
  const fullChildren = [
    ...(interactiveOnly ? [] : [{{ role: "statictext", name: "Display", value: String(st.counter) }}]),
    {{ role: "textfield", name: "Input", value: st.text, ref_id: `@${{sid}}:e1` }},
    {{ role: "button", name: "Increment", ref_id: `@${{sid}}:e2` }},
    {{ role: "button", name: "NoopButton", ref_id: `@${{sid}}:e3` }}
  ];
  const children = skeleton
    ? [{{ role: "group", name: "Main", children_count: fullChildren.length, ref_id: `@${{sid}}:e0` }}]
    : fullChildren;
  console.log(JSON.stringify({{
    version: "2.6",
    ok: true,
    command: "snapshot",
    data: {{
      app: "Calculator",
      window: {{ id: "w-101", title: "Calculator" }},
      snapshot_id: sid,
      complete: true,
      ref_count: children.length,
      tree: {{
        role: "window",
        name: "Calculator",
        children
      }}
    }}
  }}));
  process.exit(0);
}}

if (cmd === "click") {{
  const targetRef = args[1] ?? "";
  const st = readState();
  if (targetRef.endsWith(":e2")) {{
    st.counter += 1;
    writeState(st);
    console.log(JSON.stringify({{
      version: "2.6",
      ok: true,
      command: "click",
      data: {{
        ref: targetRef,
        disposition: {{ delivery: headed ? "physical" : "semantic", retry: "unsafe" }}
      }}
    }}));
    process.exit(0);
  }}
  if (targetRef.endsWith(":e3")) {{
    // Reports ok:true without mutating UI state (triggers suspected_noop!)
    console.log(JSON.stringify({{
      version: "2.6",
      ok: true,
      command: "click",
      data: {{
        ref: targetRef,
        disposition: {{ delivery: "semantic", retry: "unsafe" }}
      }}
    }}));
    process.exit(0);
  }}
  console.log(JSON.stringify({{
    version: "2.6",
    ok: false,
    command: "click",
    error: {{
      code: "STALE_REF",
      message: "Ref is no longer valid",
      disposition: {{ delivery: "not_delivered", retry: "safe" }}
    }}
  }}));
  process.exit(1);
}}

if (cmd === "right-click") {{
  console.log(JSON.stringify({{
    version: "2.6",
    ok: true,
    command: "right-click",
    data: {{
      surfaces: ["menu"],
      disposition: {{ delivery: "semantic", retry: "unsafe" }}
    }}
  }}));
  process.exit(0);
}}

if (cmd === "type" || cmd === "set-value") {{
  const text = args.includes("--stdin") ? readStdinSync() : (args[2] ?? "");
  const st = readState();
  st.text = text;
  writeState(st);
  console.log(JSON.stringify({{
    version: "2.6",
    ok: true,
    command: cmd,
    data: {{
      disposition: {{ delivery: headed ? "physical" : "semantic", retry: "unsafe" }}
    }}
  }}));
  process.exit(0);
}}

if (cmd === "mouse-click") {{
  const st = readState();
  st.counter += 10;
  writeState(st);
  console.log(JSON.stringify({{
    version: "2.6",
    ok: true,
    command: "mouse-click",
    data: {{
      disposition: {{ delivery: "physical", retry: "unsafe" }}
    }}
  }}));
  process.exit(0);
}}

if (cmd === "screenshot") {{
  // Mirror real agent-desktop 1.3.1 multi-instance behavior: passing BOTH --app and --window-id fails!
  if (args.includes("--app") && args.includes("--window-id")) {{
    console.log(JSON.stringify({{
      version: "2.6",
      ok: false,
      command: "screenshot",
      error: {{ code: "AMBIGUOUS_TARGET", message: "Multiple application instances matched" }}
    }}));
    process.exit(1);
  }}
  console.log(JSON.stringify({{
    version: "2.6",
    ok: true,
    command: "screenshot",
    data: {{
      format: "png",
      width: 320,
      height: 480,
      scale_factor: 2.0,
      data: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
    }}
  }}));
  process.exit(0);
}}

console.log(JSON.stringify({{
  version: "2.6",
  ok: false,
  command: cmd,
  error: {{ code: "UNKNOWN_CMD", message: `Unsupported test command ${{cmd}}` }}
}}));
process.exit(1);
"#,
        state_file = state_path.to_string_lossy(),
        argv_log = argv_log_path.to_string_lossy(),
    );

    fs::write(&script_path, script).expect("write protocol script");
    let mut perms = fs::metadata(&script_path).expect("metadata").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&script_path, perms).expect("chmod +x");
    (script_path, state_path, argv_log_path)
}

#[cfg(unix)]
#[tokio::test]
async fn driver_verifies_tree_diff_token_reduction_suspected_noop_and_headless_flag() {
    let dir = tempdir().expect("tempdir");
    let (script_path, _state_path, argv_log_path) = write_protocol_script(dir.path());

    let driver = AgentDesktopDriver::new(AgentDesktopConfig {
        binary_path: Some(script_path),
        session_id: None,
        timeout_ms: 5_000,
        disable_auto_discovery: true,
    });

    // 1. Status & permissions parsing
    assert!(driver.is_available().await);
    let st = driver.status().await.expect("status");
    assert!(st.available);
    assert_eq!(st.version.as_deref(), Some("1.3.1"));
    assert_eq!(
        st.permissions.accessibility,
        ComputerPermissionState::Granted
    );
    assert_eq!(
        st.permissions.screen_recording,
        ComputerPermissionState::Granted
    );
    assert_eq!(st.permissions.automation, ComputerPermissionState::Unknown);

    // 2. list-windows parsing
    let windows = driver.list_windows(None).await.expect("list_windows");
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].id, "w-101");
    assert_eq!(windows[0].app_name, "Calculator");

    // 3. Mechanism 1 (treeDiff): initial snapshot returns full tree; second diff_from_last returns NO full tree.
    let snap1 = driver
        .snapshot(&ComputerSnapshotRequest {
            app: Some("Calculator".to_string()),
            window_id: Some("w-101".to_string()),
            diff_from_last: false,
            interactive_only: true,
            compact: true,
            ..Default::default()
        })
        .await
        .expect("snap1");
    assert!(snap1.tree.is_some());
    assert!(snap1.diff.is_none());

    let snap2 = driver
        .snapshot(&ComputerSnapshotRequest {
            app: Some("Calculator".to_string()),
            window_id: Some("w-101".to_string()),
            diff_from_last: true,
            interactive_only: true,
            compact: true,
            ..Default::default()
        })
        .await
        .expect("snap2");
    assert!(
        snap2.tree.is_none(),
        "diff_from_last must omit full tree payload when baseline exists"
    );
    let diff2 = snap2.diff.expect("incremental diff present");
    assert!(!diff2.changed, "unchanged UI must report changed=false");

    // 3b. Skeleton snapshot MUST NOT collide in baseline cache with post-action full verification.
    let _skel = driver
        .snapshot(&ComputerSnapshotRequest {
            app: Some("Calculator".to_string()),
            window_id: Some("w-101".to_string()),
            diff_from_last: false,
            interactive_only: true,
            compact: true,
            skeleton: true,
            ..Default::default()
        })
        .await
        .expect("skeleton snap");

    // 4. Headless click that ONLY changes a non-interactive statictext Display node ->
    // MUST yield suspected_noop == false, tree_diff.changed == true even though `-i` strips statictext!
    let click_ok = driver
        .execute_action(&ComputerActionRequest {
            action: ComputerAction::Click {
                target_ref: format!("@{}:e2", snap2.snapshot_id),
            },
            app: Some("Calculator".to_string()),
            window_id: Some("w-101".to_string()),
            window_title: Some("Calculator".to_string()),
            target_label: None,
            headed: false,
            verify_effect: true,
            timeout_ms: None,
        })
        .await
        .expect("click_ok");
    assert!(click_ok.ok);
    assert!(!click_ok.headed);
    assert!(!click_ok.suspected_noop);
    let click_diff = click_ok.tree_diff.expect("post-action tree_diff");
    assert!(click_diff.changed);
    assert_eq!(click_diff.modified_count, 1);

    // 5. Mechanism 2 (suspected noop): click reports ok:true yet AX tree has 0 changes -> suspected_noop == true!
    let click_noop = driver
        .execute_action(&ComputerActionRequest {
            action: ComputerAction::Click {
                target_ref: format!("@{}:e3", click_diff.current_snapshot_id),
            },
            app: Some("Calculator".to_string()),
            window_id: Some("w-101".to_string()),
            window_title: Some("Calculator".to_string()),
            target_label: None,
            headed: false,
            verify_effect: true,
            timeout_ms: None,
        })
        .await
        .expect("click_noop");
    assert!(click_noop.ok);
    assert!(
        click_noop.suspected_noop,
        "action reporting ok:true with 0 AX tree changes must flag suspected_noop"
    );
    assert!(click_noop.noop_reason.is_some());
    assert!(!click_noop.tree_diff.expect("noop diff").changed);

    // 6. Overlay surface opening (`surfaces: ["menu"]`) is NOT a false-positive noop.
    let rc_res = driver
        .execute_action(&ComputerActionRequest {
            action: ComputerAction::RightClick {
                target_ref: "@s4:e2".to_string(),
            },
            app: Some("Calculator".to_string()),
            window_id: Some("w-101".to_string()),
            window_title: None,
            target_label: None,
            headed: false,
            verify_effect: true,
            timeout_ms: None,
        })
        .await
        .expect("right-click");
    assert!(rc_res.ok);
    assert_eq!(rc_res.opened_surfaces, vec!["menu"]);
    assert!(!rc_res.suspected_noop);

    // 7. Type via --stdin handles leading dashes and newlines safely & triggers tree_diff.
    let type_res = driver
        .execute_action(&ComputerActionRequest {
            action: ComputerAction::Type {
                target_ref: "@s4:e1".to_string(),
                text: "--flag-like\nmultiline".to_string(),
            },
            app: Some("Calculator".to_string()),
            window_id: Some("w-101".to_string()),
            window_title: None,
            target_label: None,
            headed: false,
            verify_effect: true,
            timeout_ms: None,
        })
        .await
        .expect("type");
    assert!(type_res.ok);
    assert!(!type_res.suspected_noop);
    assert!(type_res.tree_diff.expect("type diff").changed);

    // 8. Stale ref error envelope propagates cleanly (`ok: false`, `error_code: STALE_REF`).
    let stale = driver
        .execute_action(&ComputerActionRequest {
            action: ComputerAction::Click {
                target_ref: "@s1:e999".to_string(),
            },
            app: Some("Calculator".to_string()),
            window_id: Some("w-101".to_string()),
            window_title: None,
            target_label: None,
            headed: false,
            verify_effect: true,
            timeout_ms: None,
        })
        .await
        .expect("stale envelope");
    assert!(!stale.ok);
    assert_eq!(stale.error_code.as_deref(), Some("STALE_REF"));
    assert_eq!(stale.retry.as_deref(), Some("safe"));

    // 9. Explicit headed action passes `--headed` while all previous calls omitted it.
    let headed_res = driver
        .execute_action(&ComputerActionRequest {
            action: ComputerAction::MouseClick {
                x: 50.0,
                y: 60.0,
                button: Some("left".to_string()),
                count: Some(1),
            },
            app: Some("Calculator".to_string()),
            window_id: Some("w-101".to_string()),
            window_title: None,
            target_label: None,
            headed: true,
            verify_effect: true,
            timeout_ms: None,
        })
        .await
        .expect("headed mouse-click");
    assert!(headed_res.ok);
    assert!(headed_res.headed);

    let argv_lines: Vec<String> = fs::read_to_string(&argv_log_path)
        .expect("read argv log")
        .lines()
        .map(ToString::to_string)
        .collect();
    let headed_calls: Vec<&String> = argv_lines
        .iter()
        .filter(|line| line.contains("\"--headed\""))
        .collect();
    assert_eq!(
        headed_calls.len(),
        1,
        "ONLY the explicit headed:true mouse-click should receive --headed"
    );
    assert!(headed_calls[0].contains("mouse-click"));

    // 10. Screenshot returns base64 PNG metadata cleanly.
    let shot = driver
        .screenshot(&ComputerScreenshotRequest {
            app: Some("Calculator".to_string()),
            window_id: Some("w-101".to_string()),
            window_title: None,
            screen: None,
        })
        .await
        .expect("screenshot");
    assert_eq!(shot.mime_type, "image/png");
    // The size is read from the delivered PNG itself, not from the envelope's claim.
    assert_eq!(shot.width, Some(1));
    assert_eq!(shot.height, Some(1));
    assert!(!shot.base64_png.is_empty());
}

#[cfg(unix)]
#[path = "../../../tests/support/agent_desktop_peer.rs"]
mod peer;

/// INT-M7-07: malformed external data fails at the protocol boundary instead of reading as an
/// empty or unknown state.
#[cfg(unix)]
#[tokio::test]
async fn malformed_desktop_payloads_fail_explicitly_at_the_protocol_boundary() {
    let dir = tempdir().expect("tempdir");
    let desktop = peer::DesktopPeer::start(
        dir.path(),
        vec![peer::window("w-1", "Calculator", "Calculator", 10, true)],
    );
    let driver = desktop.driver();
    assert_eq!(
        driver
            .list_windows(None)
            .await
            .expect("well-formed list")
            .len(),
        1
    );

    for (label, raw) in [
        (
            "windows object instead of array",
            serde_json::json!({"windows": []}),
        ),
        (
            "window without app_name",
            serde_json::json!([{"id": "w-1", "title": "x"}]),
        ),
        (
            "non-string app",
            serde_json::json!([{"id": "w-1", "app_name": 42}]),
        ),
        (
            "empty window id",
            serde_json::json!([{"id": " ", "app_name": "Calculator"}]),
        ),
        (
            "boolean field as string",
            serde_json::json!([{"id": "w-1", "app_name": "A", "visible": "yes"}]),
        ),
        (
            "bounds without width",
            serde_json::json!([{"id": "w-1", "app_name": "A", "bounds": {"x": 0, "y": 0, "height": 1}}]),
        ),
    ] {
        desktop.update(|state| state["rawListWindows"] = raw);
        let err = driver.list_windows(None).await.expect_err(label);
        assert_eq!(err.code(), "CMP-068", "{label}: {err}");
    }

    desktop.update(|state| {
        state
            .as_object_mut()
            .expect("state")
            .remove("rawListWindows");
        state["permissions"] = serde_json::json!({"accessibility": {"state": "sorta"}});
    });
    let err = driver
        .status()
        .await
        .expect_err("unrecognised permission state");
    assert_eq!(err.code(), "CMP-068", "{err}");
    desktop.update(|state| {
        state["permissions"] = serde_json::json!({"accessibility": {"state": "granted"}})
    });
    let status = driver
        .status()
        .await
        .expect("absent states read as unknown");
    assert_eq!(
        status.permissions.accessibility,
        ComputerPermissionState::Granted
    );
    assert_eq!(
        status.permissions.automation,
        ComputerPermissionState::Unknown
    );
}

/// M7 image rule: the delivered screenshot's long edge is at most 1568 px, and the reported
/// scale maps delivered pixels back to screen points.
#[cfg(unix)]
#[tokio::test]
async fn oversized_screenshots_are_downscaled_to_the_long_edge_limit() {
    use base64::Engine;
    let dir = tempdir().expect("tempdir");
    let desktop = peer::DesktopPeer::start(
        dir.path(),
        vec![peer::window("w-1", "Calculator", "Calculator", 10, true)],
    );
    desktop
        .update(|state| state["screenshot"] = serde_json::json!({"width": 3136, "height": 1960}));
    let shot = desktop
        .driver()
        .screenshot(&ComputerScreenshotRequest {
            window_id: Some("w-1".into()),
            ..Default::default()
        })
        .await
        .expect("screenshot");
    assert_eq!((shot.width, shot.height), (Some(1568), Some(980)));
    assert_eq!(
        shot.scale_factor,
        Some(1.0),
        "a 2x capture halved to fit is one pixel per point"
    );
    let png = base64::engine::general_purpose::STANDARD
        .decode(&shot.base64_png)
        .expect("base64");
    assert_eq!(&png[1..4], b"PNG");
    let dims = (
        u32::from_be_bytes(png[16..20].try_into().unwrap()),
        u32::from_be_bytes(png[20..24].try_into().unwrap()),
    );
    assert_eq!(
        dims,
        (1568, 980),
        "the PNG header itself must carry the bounded size"
    );
}

/// Run explicitly with the display name and window ID of a dedicated, already-open test app.
#[tokio::test]
#[ignore = "manual GUI acceptance requires AGENT_DESKTOP_BIN, NOEXP_ACCEPT_DESKTOP_APP and NOEXP_ACCEPT_DESKTOP_WINDOW_ID"]
async fn scoped_real_desktop_window_snapshot_and_diff() {
    let binary = std::env::var_os("AGENT_DESKTOP_BIN")
        .map(PathBuf::from)
        .expect("manual acceptance requires AGENT_DESKTOP_BIN for the installed desktop driver");
    let app = std::env::var("NOEXP_ACCEPT_DESKTOP_APP")
        .expect("set NOEXP_ACCEPT_DESKTOP_APP to the dedicated acceptance app's display name");
    let window_id = std::env::var("NOEXP_ACCEPT_DESKTOP_WINDOW_ID")
        .expect("set NOEXP_ACCEPT_DESKTOP_WINDOW_ID to that app's dedicated window");
    assert!(
        binary.is_absolute() && binary.is_file(),
        "provide an absolute desktop executable"
    );
    assert!(
        !app.trim().is_empty() && !window_id.trim().is_empty(),
        "provide both target selectors"
    );

    let state = tempdir().expect("create isolated desktop driver state");
    let driver = AgentDesktopDriver::new(AgentDesktopConfig {
        binary_path: Some(binary),
        ..AgentDesktopConfig::test_isolated()
    })
    .with_state_root(state.path().to_path_buf());

    let status = driver.status().await.expect("read real driver status");
    assert!(
        status.available && status.version.is_some(),
        "{:?}",
        status.detail
    );
    let windows = driver
        .list_windows(Some(&app))
        .await
        .expect("list only the acceptance app's windows");
    assert!(
        windows
            .iter()
            .any(|w| w.id == window_id && w.app_name == app),
        "the designated window was not reported for the acceptance app"
    );

    let request = ComputerSnapshotRequest {
        window_id: Some(window_id),
        interactive_only: true,
        compact: true,
        skeleton: true,
        ..Default::default()
    };
    let first = driver
        .snapshot(&request)
        .await
        .expect("read the acceptance window");
    assert!(
        first.tree.is_some(),
        "the first snapshot must expose the actual window tree"
    );
    let second = driver
        .snapshot(&ComputerSnapshotRequest {
            diff_from_last: true,
            ..request
        })
        .await
        .expect("read the same acceptance window again");
    assert!(
        second.tree.is_none() && second.diff.is_some(),
        "expected a diff for the same window"
    );
}

#[test]
fn unrecognised_test_mode_value_is_rejected_instead_of_read_as_off() {
    const CHILD: &str = "NOEXP_TEST_MODE_FLAG_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let err = drivers::resolve_agent_desktop_binary(&AgentDesktopConfig::default())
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
        .env_remove(drivers::ENV_AGENT_DESKTOP_BIN)
        .output()
        .expect("run child test process");
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// INFRA-01: the `ComputerDriver::health_check` default must report what `status` found, not a
/// fixed "not installed" text, when agent-desktop is installed but its status call fails.
#[cfg(unix)]
#[tokio::test]
async fn health_check_reports_the_status_detail_when_agent_desktop_is_installed_but_unavailable() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempdir().expect("tempdir");
    let script_path = dir.path().join("agent-desktop-denied.mjs");
    fs::write(
        &script_path,
        r#"#!/usr/bin/env node
console.log(JSON.stringify({
  version: "2.6",
  ok: false,
  command: process.argv[2] ?? "",
  error: { code: "PERM_DENIED", message: "accessibility permission denied" }
}));
process.exit(1);
"#,
    )
    .expect("write script");
    fs::set_permissions(&script_path, fs::Permissions::from_mode(0o755)).expect("chmod");

    let driver = AgentDesktopDriver::new(AgentDesktopConfig {
        binary_path: Some(script_path),
        session_id: None,
        timeout_ms: 5_000,
        disable_auto_discovery: true,
    });

    let st = driver.status().await.expect("status");
    assert!(!st.available);
    let health = driver.health_check().await.expect("health_check");
    assert!(
        health.contains("accessibility permission denied"),
        "health_check must carry the status detail, got {health:?}"
    );
    assert!(
        !health.contains("not installed"),
        "an installed agent-desktop must not be reported as not installed, got {health:?}"
    );
}
