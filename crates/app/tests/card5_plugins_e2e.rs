use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use app::AppContext;
#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;
use core::guard::GuardPolicy;
use core::tools::plugin_tool::{execute_plugin_tool, PluginToolOutcome, PluginToolSnapshot};
use kernel::{EventSink, PluginHost, PluginManifest, PluginStatus, RunEvent};
use serde_json::Value;
use store::SecretBackendMode;
use tempfile::tempdir;
use tokio::sync::watch;

fn demo_plugin_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/mcp-demo-plugin/server.mjs")
        .canonicalize()
        .expect("examples/mcp-demo-plugin/server.mjs must exist")
}

/// Card 5.1 E2E: Register + approve + enable plugin, shut down AppContext (simulating app
/// restart), reopen AppContext on the same SQLite DB:
/// - Plugin still reports `Enabled` in `list_plugins`
/// - Process is NOT eagerly spawned on startup (`is_running == false`)
/// - Calling its tool without re-enabling lazily spawns the real Node process and succeeds!
#[test]
fn card5_1_app_restart_enabled_plugin_lazily_starts_and_succeeds() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let tmp = tempdir().expect("tempdir");
        let db_path = tmp.path().join("noexp.db");
        let copied_entry = tmp.path().join("server.mjs");
        fs::copy(demo_plugin_path(), &copied_entry).expect("copy demo plugin");
        let entry_str = copied_entry.to_string_lossy().to_string();

        // Session 1: register -> approve_plugin_start -> enable_plugin_tools -> set auto_approve
        {
            let ctx1 =
                AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File).expect("ctx1");
            let manifest = PluginManifest {
                id: "restart-demo".to_string(),
                name: "Restart Demo Plugin".to_string(),
                version: "0.1.0".to_string(),
                description: "Real Node MCP plugin for restart test".to_string(),
                command: "node".to_string(),
                args: vec![entry_str.clone()],
                entry_path: entry_str.clone(),
                env_allowlist: Vec::new(),
                manifest_hash: String::new(),
                entry_hash: String::new(),
            };
            ctx1.register_plugin_manifest(manifest).expect("register");
            ctx1.approve_plugin_start("restart-demo")
                .await
                .expect("approve");
            ctx1.enable_plugin_tools("restart-demo").expect("enable");
            ctx1.set_plugin_tool_auto_approve("restart-demo", "sum_numbers", true)
                .expect("auto_approve");
            // Cleanly stop process as if app exited.
            ctx1.mcp_plugin_host
                .stop_plugin("restart-demo")
                .await
                .expect("stop");
        }

        // Session 2: fresh AppContext simulating app restart on same SQLite DB.
        let ctx2 =
            AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File).expect("ctx2");
        let listed = ctx2.list_plugins().expect("list_plugins");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].record.status, PluginStatus::Enabled);
        let plugins: Vec<_> = listed.into_iter().map(|listed| listed.record).collect();
        assert!(
            !ctx2.mcp_plugin_host.is_running("restart-demo").await,
            "plugin must NOT be spawned on application startup"
        );

        let conv = ctx2
            .store
            .create_conversation(Some("restart-conv".to_string()), None, None)
            .expect("conv");
        let snapshot = PluginToolSnapshot::from_records(&plugins);
        let policy = GuardPolicy::default();
        let (_tx, mut cancel_rx) = watch::channel(false);
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

        // Calling the enabled plugin tool directly after restart lazily spawns it and returns sum=42!
        let outcome = execute_plugin_tool(
            ctx2.store.as_ref(),
            ctx2.mcp_plugin_host.as_ref(),
            ctx2.approval_gate.as_ref(),
            &policy,
            &snapshot,
            "run-after-restart",
            &conv.id,
            "plugin__restart-demo__sum_numbers",
            r#"{"a": 17, "b": 25}"#,
            &mut cancel_rx,
            sink.as_ref(),
        )
        .await
        .expect("enabled plugin tool must succeed immediately after app restart");

        let PluginToolOutcome::Output(raw_out) = outcome else {
            panic!("expected Output, got {outcome:?}");
        };
        let parsed: Value = serde_json::from_str(&raw_out).expect("parse outcome");
        let sum_text = parsed["result"]["content"][0]["text"]
            .as_str()
            .expect("sum text");
        let sum_json: Value = serde_json::from_str(sum_text).expect("parse sum");
        assert_eq!(sum_json["sum"], serde_json::json!(42));
        assert!(
            ctx2.mcp_plugin_host.is_running("restart-demo").await,
            "plugin should remain resident after lazy start"
        );

        ctx2.mcp_plugin_host
            .stop_plugin("restart-demo")
            .await
            .expect("stop");
    });
}

/// Card 5.3: Executing multiple plugin tool calls through `execute_plugin_tool` with a
/// Run-level `PluginToolSnapshot` and `GuardPolicy` must keep using those snapshots.
/// Removing their source tables makes any accidental lookup fail on the real SQLite path.
#[test]
fn card5_3_plugin_calls_use_snapshots_with_source_tables_unavailable() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let tmp = tempdir().expect("tempdir");
        let copied_entry = tmp.path().join("server.mjs");
        fs::copy(demo_plugin_path(), &copied_entry).expect("copy demo plugin");
        let entry_str = copied_entry.to_string_lossy().to_string();

        let db_path = tmp.path().join("hotpath.db");
        let sqlite = store::SqliteStore::open_with_secret_mode(&db_path, SecretBackendMode::File)
            .expect("real SQLite file");
        let conv = sqlite
            .create_conversation(Some("hotpath".to_string()), None, None)
            .expect("conv");
        let mut manifest = PluginManifest {
            id: "hotpath-demo".to_string(),
            name: "Hotpath Demo".to_string(),
            version: "0.1.0".to_string(),
            description: "Hotpath DB read test".to_string(),
            command: "node".to_string(),
            args: vec![entry_str.clone()],
            entry_path: entry_str,
            env_allowlist: Vec::new(),
            manifest_hash: String::new(),
            entry_hash: String::new(),
        };
        drivers::stamp_manifest_hashes(&mut manifest).expect("stamp");
        let host = drivers::McpStdioPluginHost::new();
        let mut tools = host.start_and_discover(&manifest).await.expect("discover");
        for t in &mut tools {
            t.auto_approve = true;
        }
        let rec = kernel::PluginRecord {
            manifest,
            status: PluginStatus::Enabled,
            tools,
            last_error: None,
            updated_at: String::new(),
        };
        sqlite.upsert_plugin(&rec).expect("upsert");

        let snapshot =
            PluginToolSnapshot::from_records(&sqlite.list_plugins().expect("real plugin snapshot"));
        let policy = core::guard::user_rules::load_guard_policy_for_target(&sqlite, "plugin");
        let fault = rusqlite::Connection::open(&db_path).expect("fault injection connection");
        fault
            .execute_batch(
                "ALTER TABLE plugins RENAME TO unavailable_plugins;
            ALTER TABLE user_guard_rules RENAME TO unavailable_user_guard_rules;
            ALTER TABLE guard_rule_exceptions RENAME TO unavailable_guard_rule_exceptions;",
            )
            .expect("make only snapshot source tables unavailable");
        // Positive controls: the real lookups fail; execution must not require these source tables.
        assert!(sqlite.get_plugin("hotpath-demo").is_err());
        assert!(sqlite.list_user_guard_rules().is_err());
        assert!(sqlite.list_guard_rule_exceptions().is_err());
        let gate = core::AskGate::new();
        let (_tx, mut cancel_rx) = watch::channel(false);
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

        for i in 0..3 {
            let outcome = execute_plugin_tool(
                &sqlite,
                &host,
                &gate,
                &policy,
                &snapshot,
                "run-hotpath",
                &conv.id,
                "plugin__hotpath-demo__sum_numbers",
                &format!(r#"{{"a": {i}, "b": 10}}"#),
                &mut cancel_rx,
                sink.as_ref(),
            )
            .await
            .expect("hotpath call");
            let PluginToolOutcome::Output(raw) = outcome else {
                panic!("plugin did not execute")
            };
            let envelope: Value = serde_json::from_str(&raw).expect("tool output envelope");
            let measured: Value = serde_json::from_str(
                envelope["result"]["content"][0]["text"]
                    .as_str()
                    .expect("plugin result"),
            )
            .expect("actual Node plugin sum");
            assert_eq!(measured["sum"], i + 10);
        }

        host.stop_plugin("hotpath-demo").await.expect("stop");
    });
}

fn m15_plugin_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/mcp-demo-plugin/m15-server.mjs")
        .canonicalize()
        .expect("examples/mcp-demo-plugin/m15-server.mjs must exist")
}

/// Carbon P0 Fix #1 & #2:
/// - `AppContext::cancel_background_task("plugin:...")` genuinely cancels the in-flight plugin
///   call in < 1s (returns `Ok(true)`, never a no-op `false`).
/// - Cooperative plugin (`ignoreCancel: false`) ends as `BackgroundTaskStatus::Cancelled`.
/// - Unresponsive plugin (`ignoreCancel: true`, matching T2) ends as `BackgroundTaskStatus::MayStillBeRunning`.
#[test]
fn card5_carbon_p0_cancel_background_task_cancels_plugin_truthfully_under_1s() {
    use kernel::{BackgroundTaskKind, BackgroundTaskStatus, RunPhase, SendMessageRequest};
    use std::sync::Mutex as StdMutex;
    use std::time::{Duration, Instant};

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let tmp = tempdir().expect("tempdir");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("temporary gateway");
        let address = listener.local_addr().expect("gateway address");
        let peer = tokio::spawn(async move {
            for ignore_cancel in [false, true] {
                let args = serde_json::json!({"delayMs":10000,"ignoreCancel":ignore_cancel});
                let body = responses::tool_call(
                    "call_c5_slow",
                    "plugin__cancel-e2e__slow_work",
                    &args.to_string(),
                );
                let request =
                    responses::serve(&listener, "200 OK", "text/event-stream", &body).await;
                assert!(request.has_bearer);
                assert_eq!(request.body["model"], kernel::DEFAULT_MODEL_ID);
            }
        });
        let copied_entry = tmp.path().join("m15-server.mjs");
        fs::copy(m15_plugin_path(), &copied_entry).expect("copy m15 plugin");
        let entry_str = copied_entry.to_string_lossy().to_string();

        let ctx = support::context(tmp.path(), address, "local-plugin-cancel-test");
        let manifest = PluginManifest {
            id: "cancel-e2e".to_string(),
            name: "Cancel E2E Plugin".to_string(),
            version: "0.1.0".to_string(),
            description: "Real Node M15 plugin for cancel_background_task E2E".to_string(),
            command: "node".to_string(),
            args: vec![entry_str.clone()],
            entry_path: entry_str,
            env_allowlist: Vec::new(),
            manifest_hash: String::new(),
            entry_hash: String::new(),
        };
        ctx.register_plugin_manifest(manifest).expect("register");
        ctx.approve_plugin_start("cancel-e2e")
            .await
            .expect("approve");
        ctx.enable_plugin_tools("cancel-e2e").expect("enable");
        ctx.set_plugin_tool_auto_approve("cancel-e2e", "slow_work", true)
            .expect("auto_approve");

        for (case_label, expected_status) in [
            ("cooperative", BackgroundTaskStatus::Cancelled),
            ("unresponsive", BackgroundTaskStatus::MayStillBeRunning),
        ] {
            let conv = ctx
                .store
                .create_conversation(
                    Some(format!("cancel-conv-{case_label}")),
                    Some(kernel::DEFAULT_MODEL_ID.into()),
                    None,
                )
                .expect("conv");

            let terminal_phase = Arc::new(StdMutex::new(None::<RunPhase>));
            let terminal_clone = Arc::clone(&terminal_phase);
            let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
                if let RunEvent::Phase(p) = ev {
                    if p.terminal {
                        *terminal_clone.lock().expect("lock") = Some(p.phase);
                    }
                }
            });

            let started = ctx
                .send_message(
                    SendMessageRequest {
                        conversation_id: conv.id.clone(),
                        parent_id: None,
                        content: format!("run slow plugin ({case_label})"),
                        model: Some(kernel::DEFAULT_MODEL_ID.into()),
                        skill_id: None,
                        attachments: Vec::new(),
                        enable_thinking: false,
                        enable_browser: false,
                        reasoning_effort: None,
                        direct_delegations: Vec::new(),
                        preload_skills: Vec::new(),
                    },
                    sink,
                )
                .expect("send_message");
            let run_id = started.run_id;

            // Wait until BackgroundTaskTracker records the active plugin background task.
            let mut plugin_task_id = None;
            for _ in 0..200 {
                let tasks = ctx.list_background_tasks().expect("list_background_tasks");
                if let Some(t) = tasks.iter().find(|t| {
                    t.kind == BackgroundTaskKind::Plugin
                        && t.run_id.as_deref() == Some(run_id.as_str())
                        && t.status == BackgroundTaskStatus::Running
                }) {
                    plugin_task_id = Some(t.task_id.clone());
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let task_id = plugin_task_id.expect("active plugin background task must be tracked");

            let t0 = Instant::now();
            let cancel_ok = ctx
                .cancel_background_task(&task_id)
                .await
                .expect("cancel_background_task");
            assert!(
                cancel_ok,
                "{case_label}: cancel_background_task on plugin task MUST return true"
            );

            // Wait until the run reaches its terminal phase.
            while terminal_phase.lock().expect("lock").is_none() {
                assert!(
                    t0.elapsed() < Duration::from_secs(2),
                    "{case_label}: run did not reach terminal phase after cancel_background_task"
                );
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let elapsed = t0.elapsed();
            assert_eq!(
                *terminal_phase.lock().expect("lock"),
                Some(RunPhase::Cancelled),
                "{case_label}: run must terminate with RunPhase::Cancelled"
            );
            assert!(
                elapsed < Duration::from_secs(1),
                "{case_label}: cancel_background_task took {:?}, must finish < 1s",
                elapsed
            );

            let tasks_after = ctx.list_background_tasks().expect("list_background_tasks");
            let task_after = tasks_after
                .iter()
                .find(|t| t.task_id == task_id)
                .expect("plugin task still present in tracker");
            assert_eq!(
                task_after.status, expected_status,
                "{case_label}: expected final status {:?}, got {:?}",
                expected_status, task_after.status
            );
        }

        peer.await.expect("both actual model tool requests");
        ctx.mcp_plugin_host
            .stop_plugin("cancel-e2e")
            .await
            .expect("stop");
    });
}

/// Carbon P1 Fix #3 & #4:
/// - Post-response asynchronous `duplicate_id` immediately persists `PluginStatus::Disabled` to
///   SQLite, where the next run reads it, WITHOUT needing `list_plugins()`.
/// - Reopening a fresh `AppContext` on the same DB still sees `PluginStatus::Disabled`.
/// - Explicitly calling `enable_plugin_tools` clears host fault state so `list_plugins()` keeps
///   `PluginStatus::Enabled` and subsequent tool calls succeed.
#[test]
fn card5_carbon_p1_async_duplicate_id_persists_disabled_and_reenable_clears_fault_state() {
    use std::time::Duration;

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let tmp = tempdir().expect("tempdir");
        let db_path = tmp.path().join("noexp-defect.db");
        let copied_entry = tmp.path().join("m15-server.mjs");
        fs::copy(m15_plugin_path(), &copied_entry).expect("copy m15 plugin");
        let entry_str = copied_entry.to_string_lossy().to_string();

        let ctx =
            AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File).expect("ctx");
        let manifest = PluginManifest {
            id: "dup-e2e".to_string(),
            name: "Duplicate ID E2E".to_string(),
            version: "0.1.0".to_string(),
            description: "Real Node M15 plugin for async duplicate_id defect test".to_string(),
            command: "node".to_string(),
            args: vec![entry_str.clone()],
            entry_path: entry_str,
            env_allowlist: Vec::new(),
            manifest_hash: String::new(),
            entry_hash: String::new(),
        };
        ctx.register_plugin_manifest(manifest).expect("register");
        ctx.approve_plugin_start("dup-e2e").await.expect("approve");
        ctx.enable_plugin_tools("dup-e2e").expect("enable");
        ctx.set_plugin_tool_auto_approve("dup-e2e", "protocol_anomaly", true)
            .expect("auto_approve anomaly");
        ctx.set_plugin_tool_auto_approve("dup-e2e", "echo_text", true)
            .expect("auto_approve echo");

        let conv = ctx
            .store
            .create_conversation(Some("dup-conv".to_string()), None, None)
            .expect("conv");
        let plugins: Vec<_> = ctx
            .list_plugins()
            .expect("list_plugins")
            .into_iter()
            .map(|listed| listed.record)
            .collect();
        let snapshot = PluginToolSnapshot::from_records(&plugins);
        let policy = GuardPolicy::default();
        let (_tx, mut cancel_rx) = watch::channel(false);
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

        // Trigger post-response duplicate_id: Frame 1 resolves Ok, Frame 2 fires on_defect asynchronously!
        let _frame1 = execute_plugin_tool(
            ctx.store.as_ref(),
            ctx.mcp_plugin_host.as_ref(),
            ctx.approval_gate.as_ref(),
            &policy,
            &snapshot,
            "run-dup-1",
            &conv.id,
            "plugin__dup-e2e__protocol_anomaly",
            r#"{"mode": "duplicate_id"}"#,
            &mut cancel_rx,
            sink.as_ref(),
        )
        .await;

        // Wait briefly for Frame 2 to be processed by background stdout reader (NO list_plugins() call!).
        tokio::time::sleep(Duration::from_millis(120)).await;

        let persisted = ctx.store.get_plugin("dup-e2e").expect("get_plugin");
        assert_eq!(
            persisted.status,
            PluginStatus::Disabled,
            "async post-response duplicate_id MUST persist Disabled immediately to SQLite"
        );
        assert!(
            persisted.last_error.is_some(),
            "persisted record must record PLG-011 defect reason"
        );

        // Fresh AppContext simulating restart BEFORE list_plugins() still sees Disabled!
        {
            let restarted = AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File)
                .expect("restarted ctx");
            let rec = restarted
                .store
                .get_plugin("dup-e2e")
                .expect("restarted get");
            assert_eq!(rec.status, PluginStatus::Disabled);
        }

        // User explicitly re-enables plugin -> clears host fault state, list_plugins() stays Enabled,
        // and next tool call lazily spawns & succeeds!
        let reenabled = ctx.enable_plugin_tools("dup-e2e").expect("re-enable");
        assert_eq!(reenabled.status, PluginStatus::Enabled);
        let listed: Vec<_> = ctx
            .list_plugins()
            .expect("list_plugins after re-enable")
            .into_iter()
            .map(|listed| listed.record)
            .collect();
        assert_eq!(
            listed[0].status,
            PluginStatus::Enabled,
            "list_plugins must NOT flip re-enabled plugin back to Disabled"
        );
        let fresh_snap = PluginToolSnapshot::from_records(&listed);
        let recovered = execute_plugin_tool(
            ctx.store.as_ref(),
            ctx.mcp_plugin_host.as_ref(),
            ctx.approval_gate.as_ref(),
            &policy,
            &fresh_snap,
            "run-dup-recovered",
            &conv.id,
            "plugin__dup-e2e__echo_text",
            r#"{"text": "recovered-after-reenable"}"#,
            &mut cancel_rx,
            sink.as_ref(),
        )
        .await
        .expect("re-enabled plugin must work after fault state cleared");
        let PluginToolOutcome::Output(raw) = recovered else {
            panic!("expected Output after re-enable");
        };
        assert!(raw.contains("recovered-after-reenable"));

        ctx.mcp_plugin_host
            .stop_plugin("dup-e2e")
            .await
            .expect("stop");
    });
}
