use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use app::AppContext;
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
        let plugins = ctx2.list_plugins().expect("list_plugins");
        assert_eq!(plugins.len(), 1);
        assert_eq!(plugins[0].status, PluginStatus::Enabled);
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
