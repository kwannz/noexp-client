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

/// One `tracing` event emitted by the plugin host: (level, `module` field, `plugin_id` field, message).
type PluginLogRecord = (String, String, String, String);

/// Captures the plugin host's `tracing` events for the current thread. `#[tokio::test]` runs a
/// current-thread runtime, so the stdout/stderr reader tasks emit on this thread too.
struct PluginLogCapture {
    records: std::sync::Arc<std::sync::Mutex<Vec<PluginLogRecord>>>,
}

impl PluginLogCapture {
    fn snapshot(&self) -> Vec<PluginLogRecord> {
        self.records.lock().expect("lock").clone()
    }
}

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for PluginLogCapture {
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        #[derive(Default)]
        struct Fields {
            module: String,
            plugin_id: String,
            message: String,
        }
        impl tracing::field::Visit for Fields {
            fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
                self.record_debug(field, &format_args!("{value}"));
            }
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                let text = format!("{value:?}");
                match field.name() {
                    "module" => self.module = text,
                    "plugin_id" => self.plugin_id = text,
                    "message" => self.message = text,
                    _ => {}
                }
            }
        }
        let mut fields = Fields::default();
        event.record(&mut fields);
        self.records.lock().expect("lock").push((
            event.metadata().level().as_str().to_ascii_lowercase(),
            fields.module,
            fields.plugin_id,
            fields.message,
        ));
    }
}

fn capture_plugin_logs() -> (PluginLogCapture, tracing::subscriber::DefaultGuard) {
    use tracing_subscriber::layer::SubscriberExt;
    let records = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let layer = PluginLogCapture {
        records: std::sync::Arc::clone(&records),
    };
    let guard = tracing::subscriber::set_default(tracing_subscriber::registry().with(layer));
    (PluginLogCapture { records }, guard)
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
    assert_ne!(
        pid_after, pid_before,
        "restarted plugin must have a fresh PID"
    );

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

/// Card 5.2: Concurrent calls to the same plugin overlap in wall-clock time via JSON-RPC `id`
/// multiplexing (two 250ms calls finish in < 420ms, proving zero per-plugin global lock).
#[tokio::test]
async fn m15_card5_2_concurrent_calls_overlap_in_wall_clock_time() {
    let tmp = tempdir().expect("tempdir");
    let entry = tmp.path().join("m15-server.mjs");
    fs::copy(m15_plugin_script_path(), &entry).expect("copy m15 server");
    let manifest = make_manifest("m15-mux", &entry);

    let host = McpStdioPluginHost::new();
    // Warm up once so startup latency is excluded from concurrency timing.
    let warm = host
        .call_tool_with_options(
            &manifest,
            "echo_text",
            json!({ "text": "warm" }),
            Some(Duration::from_secs(5)),
            None,
        )
        .await
        .expect("warm");
    let pid = parse_tool_json(&warm)["pid"].as_u64().expect("pid");

    let t0 = Instant::now();
    let (r1, r2) = tokio::join!(
        host.call_tool_with_options(
            &manifest,
            "echo_text",
            json!({ "text": "alpha", "delayMs": 250 }),
            Some(Duration::from_secs(5)),
            None,
        ),
        host.call_tool_with_options(
            &manifest,
            "echo_text",
            json!({ "text": "beta", "delayMs": 250 }),
            Some(Duration::from_secs(5)),
            None,
        ),
    );
    let elapsed = t0.elapsed();

    let p1 = parse_tool_json(&r1.expect("call alpha"));
    let p2 = parse_tool_json(&r2.expect("call beta"));
    assert_eq!(p1["echo"], json!("alpha"));
    assert_eq!(p2["echo"], json!("beta"));
    assert_eq!(p1["pid"].as_u64(), Some(pid));
    assert_eq!(p2["pid"].as_u64(), Some(pid));
    assert!(
        elapsed < Duration::from_millis(420),
        "two concurrent 250ms plugin calls took {:?}, expected < 420ms (no global serialization lock)",
        elapsed
    );

    host.stop_plugin("m15-mux").await.expect("stop");
}

/// Card 5.2: Killing / crashing plugin while multiple requests are in-flight immediately fails
/// ALL waiters (< 500ms), never waiting for their 10s timeouts.
#[tokio::test]
async fn m15_card5_2_crash_wakes_all_concurrent_waiters_immediately() {
    let tmp = tempdir().expect("tempdir");
    let entry = tmp.path().join("m15-server.mjs");
    fs::copy(m15_plugin_script_path(), &entry).expect("copy m15 server");
    let manifest = make_manifest("m15-crash-all", &entry);

    let host = McpStdioPluginHost::new();
    host.call_tool_with_options(
        &manifest,
        "echo_text",
        json!({ "text": "warm" }),
        Some(Duration::from_secs(5)),
        None,
    )
    .await
    .expect("warm");

    let t0 = Instant::now();
    let host_slow = host.clone();
    let manifest_slow = manifest.clone();
    let slow_task = tokio::spawn(async move {
        host_slow
            .call_tool_with_options(
                &manifest_slow,
                "slow_work",
                json!({ "delayMs": 10_000 }),
                Some(Duration::from_secs(10)),
                None,
            )
            .await
    });

    tokio::time::sleep(Duration::from_millis(40)).await;
    let crash_res = host
        .call_tool_with_options(
            &manifest,
            "protocol_anomaly",
            json!({ "mode": "crash_mid_call" }),
            Some(Duration::from_secs(10)),
            None,
        )
        .await;
    let slow_res = slow_task.await.expect("join slow task");
    let elapsed = t0.elapsed();

    assert_eq!(
        crash_res.expect_err("crash call must fail").code(),
        "PLG-004"
    );
    assert_eq!(
        slow_res
            .expect_err("slow waiter must fail immediately")
            .code(),
        "PLG-004"
    );
    assert!(
        elapsed < Duration::from_millis(500),
        "all waiters must terminate immediately on crash, took {:?}",
        elapsed
    );
}

/// Card 5.2: Receiving a duplicate second response for an already-resolved JSON-RPC `id` OR an
/// unregistered `id` MUST log a defect through `tracing`, immediately stop the process, and disable it.
#[tokio::test]
async fn m15_card5_2_duplicate_and_unknown_id_log_defect_stop_and_disable_plugin() {
    let tmp = tempdir().expect("tempdir");
    let entry = tmp.path().join("m15-server.mjs");
    fs::copy(m15_plugin_script_path(), &entry).expect("copy m15 server");

    // Case A: duplicate response for the same id
    {
        let manifest = make_manifest("m15-dup-id", &entry);
        let (sink, _log_guard) = capture_plugin_logs();
        let host = McpStdioPluginHost::new();

        // First call returns the first response, then immediately receives the duplicate 2nd frame.
        let _first = host
            .call_tool_with_options(
                &manifest,
                "protocol_anomaly",
                json!({ "mode": "duplicate_id" }),
                Some(Duration::from_secs(5)),
                None,
            )
            .await;

        // Allow background stdout reader a brief moment to process the immediate 2nd frame.
        tokio::time::sleep(Duration::from_millis(80)).await;

        assert!(
            !host.is_running("m15-dup-id").await,
            "duplicate id must stop the plugin immediately"
        );
        assert!(
            host.defect_disabled_reason("m15-dup-id").is_some(),
            "duplicate id must mark plugin defect-disabled"
        );
        let logs = sink.snapshot();
        assert!(
            logs.iter()
                .any(|(lvl, mod_name, _plugin, msg)| lvl == "error"
                    && mod_name == "PLG"
                    && msg.contains("duplicate JSON-RPC response")),
            "defect must be logged through tracing; got: {logs:?}"
        );

        // Subsequent calls MUST be refused with PLG-011!
        let next_err = host
            .call_tool_with_options(
                &manifest,
                "echo_text",
                json!({ "text": "blocked" }),
                Some(Duration::from_secs(5)),
                None,
            )
            .await
            .expect_err("defect-disabled plugin must refuse subsequent calls");
        assert_eq!(next_err.code(), "PLG-011");
    }

    // Case B: unregistered id
    {
        let manifest = make_manifest("m15-unknown-id", &entry);
        let (sink, _log_guard) = capture_plugin_logs();
        let host = McpStdioPluginHost::new();

        let err = host
            .call_tool_with_options(
                &manifest,
                "protocol_anomaly",
                json!({ "mode": "unknown_id" }),
                Some(Duration::from_secs(5)),
                None,
            )
            .await
            .expect_err("unregistered id must fail in-flight request with PLG-011");
        assert_eq!(err.code(), "PLG-011");
        assert!(!host.is_running("m15-unknown-id").await);
        assert!(host.defect_disabled_reason("m15-unknown-id").is_some());
        let logs = sink.snapshot();
        assert!(
            logs.iter()
                .any(|(lvl, mod_name, _plugin, msg)| lvl == "error"
                    && mod_name == "PLG"
                    && msg.contains("unregistered JSON-RPC response id")),
            "unregistered id defect must be logged through tracing; got: {logs:?}"
        );
    }
}

/// Card 5.2: Untrusted malformed JSON stdout line fails ONLY that call (`PLG-005`) without
/// crashing the host process; subsequent valid calls still succeed.
#[tokio::test]
async fn m15_card5_2_malformed_stdout_fails_only_that_call_without_crashing_host() {
    let tmp = tempdir().expect("tempdir");
    let entry = tmp.path().join("m15-server.mjs");
    fs::copy(m15_plugin_script_path(), &entry).expect("copy m15 server");
    let manifest = make_manifest("m15-malformed", &entry);

    let host = McpStdioPluginHost::new();
    let bad = host
        .call_tool_with_options(
            &manifest,
            "protocol_anomaly",
            json!({ "mode": "malformed_json" }),
            Some(Duration::from_secs(5)),
            None,
        )
        .await
        .expect_err("malformed JSON stdout must return PLG-005");
    assert_eq!(bad.code(), "PLG-005");

    // Host and plugin process remain usable for subsequent valid calls.
    let ok = host
        .call_tool_with_options(
            &manifest,
            "echo_text",
            json!({ "text": "still-alive" }),
            Some(Duration::from_secs(5)),
            None,
        )
        .await
        .expect("subsequent valid call must succeed");
    assert_eq!(parse_tool_json(&ok)["echo"], json!("still-alive"));
    host.stop_plugin("m15-malformed").await.expect("stop");
}

/// Card 5.3: Integrity check records `(size, mtime)` on start and skips SHA-256 recomputation
/// while unchanged; modifying the entry file triggers `spawn_blocking` recomputation, stops the
/// plugin, invalidates the tool snapshot cache, and reports `PLG-010`.
#[tokio::test]
async fn m15_card5_3_startup_only_integrity_check_tool_cache_and_tamper_detection() {
    let tmp = tempdir().expect("tempdir");
    let entry = tmp.path().join("m15-server.mjs");
    fs::copy(m15_plugin_script_path(), &entry).expect("copy m15 server");
    let manifest = make_manifest("m15-integrity", &entry);

    let host = McpStdioPluginHost::new();
    assert_eq!(host.hash_compute_count(), 0);
    assert!(host.cached_tools_for_manifest(&manifest).await.is_none());

    // First call lazily starts plugin, computes SHA-256 ONCE on spawn_blocking, and populates cache.
    for i in 0..5 {
        let res = host
            .call_tool_with_options(
                &manifest,
                "echo_text",
                json!({ "text": format!("call-{i}") }),
                Some(Duration::from_secs(5)),
                None,
            )
            .await
            .expect("unmodified call must succeed");
        assert_eq!(parse_tool_json(&res)["echo"], json!(format!("call-{i}")));
    }

    assert_eq!(
        host.hash_compute_count(),
        1,
        "5 calls on unmodified resident plugin must compute SHA-256 ONLY once on start"
    );

    // Tool snapshot cache hits for matching manifest and misses if manifest hash changed.
    let cached = host
        .cached_tools_for_manifest(&manifest)
        .await
        .expect("cached tools snapshot should be populated after start");
    assert!(!cached.is_empty());
    let mut changed_manifest = manifest.clone();
    changed_manifest.manifest_hash = "different-hash".to_string();
    assert!(
        host.cached_tools_for_manifest(&changed_manifest)
            .await
            .is_none(),
        "tool snapshot cache must invalidate on manifest change"
    );

    // Tamper entry file on disk (size & mtime change) -> detected, stopped, cache invalidated, PLG-010!
    fs::write(&entry, "// TAMPERED M15 ENTRY\nprocess.exit(0);\n").expect("tamper file");
    let tamper_err = host
        .call_tool_with_options(
            &manifest,
            "echo_text",
            json!({ "text": "must-be-blocked" }),
            Some(Duration::from_secs(5)),
            None,
        )
        .await
        .expect_err("tampered entry file must be refused with PLG-010");
    assert_eq!(tamper_err.code(), "PLG-010");
    assert_eq!(
        host.hash_compute_count(),
        2,
        "changed (size, mtime) must trigger SHA-256 recomputation"
    );
    assert!(!host.is_running("m15-integrity").await);
    assert!(
        host.cached_tools_for_manifest(&manifest).await.is_none(),
        "tamper detection must invalidate cached tools snapshot"
    );
}

/// Card 5.4: `tools/list` MUST follow `nextCursor` across all pages until exhausted.
#[tokio::test]
async fn m15_card5_4_tools_list_pagination_follows_next_cursor() {
    let tmp = tempdir().expect("tempdir");
    let entry = tmp.path().join("m15-server.mjs");
    fs::copy(m15_plugin_script_path(), &entry).expect("copy m15 server");
    let manifest = make_manifest("m15-pages", &entry);

    let host = McpStdioPluginHost::new();
    let tools = host
        .start_and_discover(&manifest)
        .await
        .expect("paginated tools/list");
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        tools.len(),
        4,
        "tools/list must follow nextCursor across all pages; got {names:?}"
    );
    assert!(names.contains(&"echo_text"));
    assert!(names.contains(&"slow_work"));
    assert!(names.contains(&"fail_tool"));
    assert!(names.contains(&"protocol_anomaly"));

    host.stop_plugin("m15-pages").await.expect("stop");
}

/// Card 5.4: `result.isError == true` MUST map to an explicit `Err(AppError)` (never success).
#[tokio::test]
async fn m15_card5_4_is_error_true_maps_to_explicit_app_error() {
    let tmp = tempdir().expect("tempdir");
    let entry = tmp.path().join("m15-server.mjs");
    fs::copy(m15_plugin_script_path(), &entry).expect("copy m15 server");
    let manifest = make_manifest("m15-is-error", &entry);

    let host = McpStdioPluginHost::new();
    let err = host
        .call_tool_with_options(
            &manifest,
            "fail_tool",
            json!({ "message": "remote quota exceeded" }),
            Some(Duration::from_secs(5)),
            None,
        )
        .await
        .expect_err("isError=true must return Err, never Ok");
    assert_eq!(err.code(), "PLG-008");
    assert!(
        err.to_string().contains("remote quota exceeded"),
        "error message should preserve tool error text: {err}"
    );

    host.stop_plugin("m15-is-error").await.expect("stop");
}

/// Card 5.4: Cancellation sends `notifications/cancelled` with matching `requestId`, returns
/// within < 1s for cooperative plugins (leaving process alive), and kills unresponsive plugins
/// within < 1s. Stderr and `notifications/progress` are captured into structured logs.
#[tokio::test]
async fn m15_card5_4_cancel_under_1s_stderr_capture_and_progress_logging() {
    use kernel::AppError;
    use tokio::sync::watch;

    let tmp = tempdir().expect("tempdir");
    let entry = tmp.path().join("m15-server.mjs");
    fs::copy(m15_plugin_script_path(), &entry).expect("copy m15 server");

    // 1. Stderr capture + server-initiated `notifications/progress` logging
    {
        let manifest = make_manifest("m15-logs", &entry);
        let (sink, _log_guard) = capture_plugin_logs();
        let host = McpStdioPluginHost::new();

        let res = host
            .call_tool_with_options(
                &manifest,
                "echo_text",
                json!({
                    "text": "log-check",
                    "emitStderr": "stderr-sentinel-m15",
                    "emitProgress": true
                }),
                Some(Duration::from_secs(5)),
                None,
            )
            .await
            .expect("echo_text with stderr and progress");
        assert_eq!(parse_tool_json(&res)["echo"], json!("log-check"));

        tokio::time::sleep(Duration::from_millis(60)).await;
        let logs = sink.snapshot();
        assert!(
            logs.iter().any(|(_lvl, m, plugin, msg)| m == "PLG"
                && plugin == "m15-logs"
                && msg.contains("stderr")
                && msg.contains("stderr-sentinel-m15")),
            "stderr line must be captured into structured logs tagged with plugin name; got: {logs:?}"
        );
        assert!(
            logs.iter().any(|(_lvl, m, plugin, msg)| m == "PLG"
                && plugin == "m15-logs"
                && msg.contains("notifications/progress")),
            "server progress notification must be logged cleanly; got: {logs:?}"
        );
        host.stop_plugin("m15-logs").await.expect("stop");
    }

    // 2. Cooperative cancellation: sends notifications/cancelled, returns < 1s, process stays alive
    {
        let manifest = make_manifest("m15-cancel-coop", &entry);
        let (sink, _log_guard) = capture_plugin_logs();
        let host = McpStdioPluginHost::new();

        // Warm up
        host.call_tool_with_options(
            &manifest,
            "echo_text",
            json!({ "text": "warm" }),
            Some(Duration::from_secs(5)),
            None,
        )
        .await
        .expect("warm");

        let (cancel_tx, cancel_rx) = watch::channel(false);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            let _ = cancel_tx.send(true);
        });

        let t0 = Instant::now();
        let err = host
            .call_tool_with_options(
                &manifest,
                "slow_work",
                json!({ "delayMs": 10_000, "ignoreCancel": false }),
                Some(Duration::from_secs(10)),
                Some(cancel_rx),
            )
            .await
            .expect_err("cancelled call must return Err(Cancelled)");
        let elapsed = t0.elapsed();
        assert!(
            matches!(err, AppError::Cancelled(_)),
            "expected AppError::Cancelled, got {err:?}"
        );
        assert!(
            elapsed < Duration::from_secs(1),
            "cooperative cancel took {:?}, must finish < 1s",
            elapsed
        );

        tokio::time::sleep(Duration::from_millis(50)).await;
        let logs = sink.snapshot();
        assert!(
            logs.iter().any(|(_lvl, _m, _plugin, msg)| msg.contains("cancelled:")),
            "plugin must have received notifications/cancelled with matching requestId; stderr logs: {logs:?}"
        );
        assert!(
            host.is_running("m15-cancel-coop").await,
            "cooperative cancelled plugin should remain alive and reusable"
        );
        host.stop_plugin("m15-cancel-coop").await.expect("stop");
    }

    // 3. Unresponsive cancellation: kills process and returns < 1s
    {
        let manifest = make_manifest("m15-cancel-hang", &entry);
        let host = McpStdioPluginHost::new();
        host.call_tool_with_options(
            &manifest,
            "echo_text",
            json!({ "text": "warm" }),
            Some(Duration::from_secs(5)),
            None,
        )
        .await
        .expect("warm");

        let (cancel_tx, cancel_rx) = watch::channel(false);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            let _ = cancel_tx.send(true);
        });

        let t0 = Instant::now();
        let err = host
            .call_tool_with_options(
                &manifest,
                "slow_work",
                json!({ "delayMs": 10_000, "ignoreCancel": true }),
                Some(Duration::from_secs(10)),
                Some(cancel_rx),
            )
            .await
            .expect_err("unresponsive cancelled call must return Err(Cancelled)");
        let elapsed = t0.elapsed();
        assert!(matches!(err, AppError::Cancelled(_)));
        assert!(
            elapsed < Duration::from_secs(1),
            "unresponsive plugin cancel + kill took {:?}, must finish < 1s",
            elapsed
        );
        assert!(
            !host.is_running("m15-cancel-hang").await,
            "unresponsive plugin must be killed on cancel"
        );
    }
}

/// Card 5.4: Timeout sends `notifications/cancelled`, kills an unresponsive plugin process,
/// and returns `PLG-007` promptly without leaving wedged processes behind.
#[tokio::test]
async fn m15_card5_4_timeout_kills_unresponsive_plugin_and_returns_plg_007() {
    let tmp = tempdir().expect("tempdir");
    let entry = tmp.path().join("m15-server.mjs");
    fs::copy(m15_plugin_script_path(), &entry).expect("copy m15 server");
    let manifest = make_manifest("m15-timeout-hang", &entry);

    let host = McpStdioPluginHost::new();
    host.call_tool_with_options(
        &manifest,
        "echo_text",
        json!({ "text": "warm" }),
        Some(Duration::from_secs(5)),
        None,
    )
    .await
    .expect("warm");

    let t0 = Instant::now();
    let err = host
        .call_tool_with_options(
            &manifest,
            "slow_work",
            json!({ "delayMs": 10_000, "ignoreCancel": true }),
            Some(Duration::from_millis(180)),
            None,
        )
        .await
        .expect_err("timed-out unresponsive call must return PLG-007");
    let elapsed = t0.elapsed();
    assert_eq!(err.code(), "PLG-007");
    assert!(
        elapsed < Duration::from_secs(1),
        "timeout + unresponsive kill took {:?}, expected < 1s",
        elapsed
    );
    assert!(
        !host.is_running("m15-timeout-hang").await,
        "unresponsive timed-out plugin must be killed"
    );
}
