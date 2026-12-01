use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use drivers::{stamp_manifest_hashes, McpStdioPluginHost};
use kernel::{HealthCheckStatus, PluginHost, PluginManifest};
use serde_json::{json, Value};
use tempfile::tempdir;

fn m15_plugin_script_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/mcp-demo-plugin/m15-server.mjs")
        .canonicalize()
        .expect("examples/mcp-demo-plugin/m15-server.mjs must exist")
}

fn make_manifest(id: &str, entry_path: &PathBuf) -> PluginManifest {
    let entry_str = entry_path.to_string_lossy().to_string();
    let mut manifest = PluginManifest {
        id: id.to_string(),
        name: format!("M15 Plugin {id}"),
        version: "0.1.0".to_string(),
        description: "M15 real-process integration test plugin".to_string(),
        command: "node".to_string(),
        args: vec![entry_str.clone()],
        entry_path: entry_str,
        env_allowlist: Vec::new(),
        manifest_hash: String::new(),
        entry_hash: String::new(),
    };
    stamp_manifest_hashes(&mut manifest).expect("stamp hashes");
    manifest
}

fn parse_tool_json(res: &Value) -> Value {
    let text = res["content"][0]["text"]
        .as_str()
        .expect("tool content[0].text string");
    serde_json::from_str(text).expect("parse JSON text payload")
}

/// Card 5.1: Lazy start on first call (e.g. after app restart without re-enabling),
/// resident reuse across calls (same PID), and health check treats lazy idle plugin as Ok.
#[tokio::test]
async fn m15_card5_1_lazy_start_and_resident_reuse() {
    let tmp = tempdir().expect("tempdir");
    let entry = tmp.path().join("m15-server.mjs");
    fs::copy(m15_plugin_script_path(), &entry).expect("copy m15 server");
    let manifest = make_manifest("m15-lazy", &entry);

    let host = McpStdioPluginHost::new();
    // Before first call: NOT spawned on startup, yet health check for enabled lazy plugin is Ok.
    assert!(!host.is_running("m15-lazy").await);
    let health = host
        .health_check_plugins(&["m15-lazy".to_string()])
        .await
        .expect("health check");
    assert_eq!(health.len(), 1);
    assert_eq!(health[0].status, HealthCheckStatus::Ok);

    // First call lazily spawns the real Node process without prior start_and_discover.
    let res1 = host
        .call_tool_with_options(
            &manifest,
            "echo_text",
            json!({ "text": "after-restart" }),
            Some(Duration::from_secs(5)),
            None,
        )
        .await
        .expect("lazy start first call must succeed");
    let p1 = parse_tool_json(&res1);
    assert_eq!(p1["echo"], json!("after-restart"));
    let pid1 = p1["pid"].as_u64().expect("pid1");
    assert!(host.is_running("m15-lazy").await);

    // Second call reuses the exact same resident process (same OS PID).
    let res2 = host
        .call_tool_with_options(
            &manifest,
            "echo_text",
            json!({ "text": "resident-second" }),
            Some(Duration::from_secs(5)),
            None,
        )
        .await
        .expect("resident second call must succeed");
    let p2 = parse_tool_json(&res2);
    assert_eq!(p2["echo"], json!("resident-second"));
    assert_eq!(
        p2["pid"].as_u64().expect("pid2"),
        pid1,
        "resident process must be reused without respawning"
    );

    host.stop_plugin("m15-lazy").await.expect("stop");
}

/// Card 5.1: Mid-call process crash immediately terminates in-flight waiters (< 500ms, never
/// waiting for 10s timeout), and the NEXT call performs 1 automatic restart and succeeds.
#[tokio::test]
async fn m15_card5_1_crash_immediate_fail_and_single_auto_restart() {
    let tmp = tempdir().expect("tempdir");
    let entry = tmp.path().join("m15-server.mjs");
    fs::copy(m15_plugin_script_path(), &entry).expect("copy m15 server");
    let manifest = make_manifest("m15-crash", &entry);

    let host = McpStdioPluginHost::new();

    // Warm up resident process.
    let warm = host
        .call_tool_with_options(
            &manifest,
            "echo_text",
            json!({ "text": "warm" }),
            Some(Duration::from_secs(5)),
            None,
        )
        .await
        .expect("warm call");
    let pid_before = parse_tool_json(&warm)["pid"].as_u64().expect("pid_before");

    // Trigger mid-call crash with a generous 10s timeout; MUST fail immediately (< 500ms).
    let t0 = Instant::now();
    let crash_err = host
        .call_tool_with_options(
            &manifest,
            "protocol_anomaly",
            json!({ "mode": "crash_mid_call" }),
            Some(Duration::from_secs(10)),
            None,
        )
        .await
        .expect_err("mid-call crash must fail immediately");
    let elapsed = t0.elapsed();
    assert_eq!(crash_err.code(), "PLG-004");
    assert!(
        elapsed < Duration::from_millis(500),
        "mid-call crash waiter took {:?}, must terminate immediately (< 500ms)",
        elapsed
    );

    // Next call automatically restarts once and succeeds with a new PID!
    let recovered = host
        .call_tool_with_options(
            &manifest,
            "echo_text",
            json!({ "text": "after-crash-restart" }),
            Some(Duration::from_secs(5)),
            None,
        )
        .await
        .expect("next call after crash must auto-restart once and succeed");
    let rec_json = parse_tool_json(&recovered);
    assert_eq!(rec_json["echo"], json!("after-crash-restart"));
    let pid_after = rec_json["pid"].as_u64().expect("pid_after");
    assert_ne!(pid_after, pid_before, "restarted plugin must have a fresh PID");

    host.stop_plugin("m15-crash").await.expect("stop");
}

/// Card 5.1: 10m idle reclaim (configured to 180ms in test) terminates idle process cleanly
/// without marking it crashed; subsequent call lazily respawns a fresh process and succeeds.
#[tokio::test]
async fn m15_card5_1_idle_reclaim_and_lazy_respawn() {
    let tmp = tempdir().expect("tempdir");
    let entry = tmp.path().join("m15-server.mjs");
    fs::copy(m15_plugin_script_path(), &entry).expect("copy m15 server");
    let manifest = make_manifest("m15-idle", &entry);

    let host = McpStdioPluginHost::new().with_idle_timeout(Duration::from_millis(180));

    let res1 = host
        .call_tool_with_options(
            &manifest,
            "echo_text",
            json!({ "text": "before-idle" }),
            Some(Duration::from_secs(5)),
            None,
        )
        .await
        .expect("first call");
    let pid1 = parse_tool_json(&res1)["pid"].as_u64().expect("pid1");
    assert!(host.is_running("m15-idle").await);

    // Wait past idle timeout -> watchdog reclaims process cleanly.
    tokio::time::sleep(Duration::from_millis(320)).await;
    assert!(
        !host.is_running("m15-idle").await,
        "idle plugin process must be reclaimed after idle timeout"
    );

    // Health check treats cleanly reclaimed lazy plugin as Ok (not crashed).
    let health = host
        .health_check_plugins(&["m15-idle".to_string()])
        .await
        .expect("health check");
    assert_eq!(health[0].status, HealthCheckStatus::Ok);

    // Next call lazily respawns with a fresh PID.
    let res2 = host
        .call_tool_with_options(
            &manifest,
            "echo_text",
            json!({ "text": "after-idle" }),
            Some(Duration::from_secs(5)),
            None,
        )
        .await
        .expect("respawn after idle reclaim");
    let p2 = parse_tool_json(&res2);
    assert_eq!(p2["echo"], json!("after-idle"));
    assert_ne!(p2["pid"].as_u64().expect("pid2"), pid1);

    host.stop_plugin("m15-idle").await.expect("stop");
}

/// Card 5.1: After a crash, at most 1 automatic restart is attempted; if that restart also
/// crashes, the caller gets an explicit error and subsequent calls do not loop restarting.
#[tokio::test]
async fn m15_card5_1_single_restart_exhausted_returns_explicit_error() {
    let tmp = tempdir().expect("tempdir");
    let entry = tmp.path().join("m15-server.mjs");
    fs::copy(m15_plugin_script_path(), &entry).expect("copy m15 server");
    let manifest = make_manifest("m15-crash-twice", &entry);

    let host = McpStdioPluginHost::new();

    // Crash #1
    let err1 = host
        .call_tool_with_options(
            &manifest,
            "protocol_anomaly",
            json!({ "mode": "crash_mid_call" }),
            Some(Duration::from_secs(5)),
            None,
        )
        .await
        .expect_err("first crash");
    assert_eq!(err1.code(), "PLG-004");

    // Crash #2 during the single automatic restart -> restart budget is now exhausted!
    let err2 = host
        .call_tool_with_options(
            &manifest,
            "protocol_anomaly",
            json!({ "mode": "crash_mid_call" }),
            Some(Duration::from_secs(5)),
            None,
        )
        .await
        .expect_err("second crash during auto-restart");
    assert_eq!(err2.code(), "PLG-004");

    // Subsequent call MUST fail immediately with explicit error (no second auto-restart loop).
    let err3 = host
        .call_tool_with_options(
            &manifest,
            "echo_text",
            json!({ "text": "should-fail-explicitly" }),
            Some(Duration::from_secs(5)),
            None,
        )
        .await
        .expect_err("restart budget exhausted must return explicit error");
    assert_eq!(err3.code(), "PLG-004");
    assert!(
        err3.to_string().contains("automatic restart"),
        "error should explain automatic restart failure: {err3}"
    );
}
