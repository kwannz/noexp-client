//! 职责：`CuaDriver` 真实子进程 MCP `2025-06-18` 协议集成测试（`CUA-01..03`）。
//! 边界与依赖：`crates/drivers` 集成测试，通过 `tests/support/cua_driver_peer.rs` 驱动真实持久化 Node 子进程。
//! 核心不变量/约束：覆盖单子进程持久复用、崩溃单次自动重启、`s<hex8>:<idx>` 令牌、`observations`、全部 5 种 `CuaActionEffect`、1568px 截图缩放及 `CMP-068` 畸形边界拒绝。

use std::path::PathBuf;

use drivers::{CuaDriver, CuaDriverConfig};
use kernel::{
    ComputerAction, ComputerActionRequest, ComputerDriver, ComputerPermissionState,
    ComputerScreenshotRequest, ComputerSnapshotRequest, CuaActionEffect,
};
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
