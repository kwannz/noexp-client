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

/// Card 5.3: Executing multiple plugin tool calls through `execute_plugin_tool` with a
/// Run-level `PluginToolSnapshot` and `GuardPolicy` MUST perform ZERO per-call `Store` reads
/// (`get_plugin` == 0, `list_user_guard_rules` == 0, `list_guard_rule_exceptions` == 0).
#[test]
fn card5_3_plugin_tool_hot_path_zero_per_call_db_lookups() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingStore {
        inner: store::SqliteStore,
        get_plugin_calls: AtomicUsize,
        guard_rule_calls: AtomicUsize,
    }

    impl CountingStore {
        fn new(inner: store::SqliteStore) -> Self {
            Self {
                inner,
                get_plugin_calls: AtomicUsize::new(0),
                guard_rule_calls: AtomicUsize::new(0),
            }
        }
    }

    impl kernel::Store for CountingStore {
        fn get_config(&self) -> kernel::AppResult<kernel::GlobalConfig> {
            self.inner.get_config()
        }
        fn save_config(&self, config: &kernel::GlobalConfig) -> kernel::AppResult<kernel::GlobalConfig> {
            self.inner.save_config(config)
        }
        fn deduct_balance(&self, amount_usd: f64) -> kernel::AppResult<f64> {
            self.inner.deduct_balance(amount_usd)
        }
        fn list_skills(&self) -> kernel::AppResult<Vec<kernel::Skill>> {
            self.inner.list_skills()
        }
        fn get_skill(&self, skill_id: &str) -> kernel::AppResult<Option<kernel::Skill>> {
            self.inner.get_skill(skill_id)
        }
        fn create_conversation(&self, title: Option<String>, active_model: Option<String>, skill_id: Option<String>) -> kernel::AppResult<kernel::Conversation> {
            self.inner.create_conversation(title, active_model, skill_id)
        }
        fn list_conversations(&self, query: Option<&str>) -> kernel::AppResult<Vec<kernel::Conversation>> {
            self.inner.list_conversations(query)
        }
        fn get_conversation(&self, conversation_id: &str) -> kernel::AppResult<kernel::Conversation> {
            self.inner.get_conversation(conversation_id)
        }
        fn update_conversation_meta(&self, conversation_id: &str, title: Option<&str>, active_model: Option<&str>, skill_id: Option<Option<&str>>, rolling_summary: Option<Option<&str>>) -> kernel::AppResult<kernel::Conversation> {
            self.inner.update_conversation_meta(conversation_id, title, active_model, skill_id, rolling_summary)
        }
        fn rename_conversation(&self, conversation_id: &str, title: &str) -> kernel::AppResult<kernel::Conversation> {
            self.inner.rename_conversation(conversation_id, title)
        }
        fn update_conversation_model(&self, conversation_id: &str, model: &str) -> kernel::AppResult<kernel::Conversation> {
            self.inner.update_conversation_model(conversation_id, model)
        }
        fn update_conversation_skill(&self, conversation_id: &str, skill_id: Option<&str>) -> kernel::AppResult<kernel::Conversation> {
            self.inner.update_conversation_skill(conversation_id, skill_id)
        }
        fn update_conversation_rolling_summary(&self, conversation_id: &str, summary: Option<&str>) -> kernel::AppResult<kernel::Conversation> {
            self.inner.update_conversation_rolling_summary(conversation_id, summary)
        }
        fn delete_conversation(&self, conversation_id: &str) -> kernel::AppResult<bool> {
            self.inner.delete_conversation(conversation_id)
        }
        fn insert_message_node(&self, node: &kernel::MessageNode) -> kernel::AppResult<kernel::MessageNode> {
            self.inner.insert_message_node(node)
        }
        fn update_message_content_and_usage(&self, message_id: &str, content: &str, reasoning: Option<&str>, token_usage: Option<&kernel::TokenUsage>) -> kernel::AppResult<kernel::MessageNode> {
            self.inner.update_message_content_and_usage(message_id, content, reasoning, token_usage)
        }
        fn update_message_reasoning_duration(&self, message_id: &str, duration_ms: Option<u64>) -> kernel::AppResult<kernel::MessageNode> {
            self.inner.update_message_reasoning_duration(message_id, duration_ms)
        }
        fn get_message_node(&self, message_id: &str) -> kernel::AppResult<kernel::MessageNode> {
            self.inner.get_message_node(message_id)
        }
        fn get_conversation_nodes(&self, conversation_id: &str) -> kernel::AppResult<Vec<kernel::MessageNode>> {
            self.inner.get_conversation_nodes(conversation_id)
        }
        fn set_active_child(&self, conversation_id: &str, parent_id: &str, child_id: &str) -> kernel::AppResult<()> {
            self.inner.set_active_child(conversation_id, parent_id, child_id)
        }
        fn delete_message_node(&self, message_id: &str) -> kernel::AppResult<bool> {
            self.inner.delete_message_node(message_id)
        }
        fn set_message_muted(&self, conversation_id: &str, message_id: &str, muted: bool) -> kernel::AppResult<kernel::MessageNode> {
            self.inner.set_message_muted(conversation_id, message_id, muted)
        }
        fn get_tree_view(&self, conversation_id: &str) -> kernel::AppResult<kernel::ConversationTreeView> {
            self.inner.get_tree_view(conversation_id)
        }
        fn get_active_path(&self, conversation_id: &str) -> kernel::AppResult<Vec<kernel::MessageNode>> {
            self.inner.get_active_path(conversation_id)
        }
        fn add_message_branch(&self, conversation_id: &str, parent_id: Option<String>, role: kernel::MessageRole, model: Option<String>, content: String, reasoning: Option<String>, attachments: Vec<kernel::Attachment>, token_usage: Option<kernel::TokenUsage>) -> kernel::AppResult<kernel::MessageNode> {
            self.inner.add_message_branch(conversation_id, parent_id, role, model, content, reasoning, attachments, token_usage)
        }
        fn switch_branch(&self, conversation_id: &str, parent_id: &str, child_id: &str) -> kernel::AppResult<kernel::ConversationTreeView> {
            self.inner.switch_branch(conversation_id, parent_id, child_id)
        }
        fn fork_conversation(&self, conversation_id: &str, from_message_id: &str) -> kernel::AppResult<kernel::Conversation> {
            self.inner.fork_conversation(conversation_id, from_message_id)
        }
        fn set_message_muted_and_budget(&self, conversation_id: &str, message_id: &str, muted: bool) -> kernel::AppResult<kernel::TokenBudget> {
            self.inner.set_message_muted_and_budget(conversation_id, message_id, muted)
        }
        fn get_token_budget(&self, conversation_id: &str) -> kernel::AppResult<kernel::TokenBudget> {
            self.inner.get_token_budget(conversation_id)
        }
        fn save_stored_output(&self, entry: &kernel::StoredOutput) -> kernel::AppResult<kernel::StoredOutput> {
            self.inner.save_stored_output(entry)
        }
        fn get_stored_output(&self, ref_id: &str) -> kernel::AppResult<kernel::StoredOutput> {
            self.inner.get_stored_output(ref_id)
        }
        fn get_stored_output_for_conversation(&self, conversation_id: &str, ref_id: &str) -> kernel::AppResult<kernel::StoredOutput> {
            self.inner.get_stored_output_for_conversation(conversation_id, ref_id)
        }
        fn count_stored_outputs(&self) -> kernel::AppResult<usize> {
            self.inner.count_stored_outputs()
        }
        fn count_stored_outputs_for_conversation(&self, conversation_id: &str) -> kernel::AppResult<usize> {
            self.inner.count_stored_outputs_for_conversation(conversation_id)
        }
        fn list_ssh_profiles(&self) -> kernel::AppResult<Vec<kernel::SshHostConfig>> {
            self.inner.list_ssh_profiles()
        }
        fn get_ssh_profile(&self, profile_id: &str) -> kernel::AppResult<kernel::SshHostConfig> {
            self.inner.get_ssh_profile(profile_id)
        }
        fn save_ssh_profile(&self, profile: &kernel::SshHostConfig) -> kernel::AppResult<kernel::SshHostConfig> {
            self.inner.save_ssh_profile(profile)
        }
        fn delete_ssh_profile(&self, profile_id: &str) -> kernel::AppResult<bool> {
            self.inner.delete_ssh_profile(profile_id)
        }
        fn list_plugins(&self) -> kernel::AppResult<Vec<kernel::PluginRecord>> {
            self.inner.list_plugins()
        }
        fn get_plugin(&self, plugin_id: &str) -> kernel::AppResult<kernel::PluginRecord> {
            self.get_plugin_calls.fetch_add(1, Ordering::Relaxed);
            self.inner.get_plugin(plugin_id)
        }
        fn upsert_plugin(&self, record: &kernel::PluginRecord) -> kernel::AppResult<kernel::PluginRecord> {
            self.inner.upsert_plugin(record)
        }
        fn list_user_guard_rules(&self) -> kernel::AppResult<Vec<kernel::UserGuardRule>> {
            self.guard_rule_calls.fetch_add(1, Ordering::Relaxed);
            self.inner.list_user_guard_rules()
        }
        fn list_guard_rule_exceptions(&self) -> kernel::AppResult<Vec<kernel::GuardRuleException>> {
            self.guard_rule_calls.fetch_add(1, Ordering::Relaxed);
            self.inner.list_guard_rule_exceptions()
        }
    }

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let tmp = tempdir().expect("tempdir");
        let copied_entry = tmp.path().join("server.mjs");
        fs::copy(demo_plugin_path(), &copied_entry).expect("copy demo plugin");
        let entry_str = copied_entry.to_string_lossy().to_string();

        let sqlite = store::SqliteStore::open_in_memory().expect("sqlite");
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

        let counting = CountingStore::new(sqlite);
        let snapshot = PluginToolSnapshot::from_records(&[rec]);
        let policy = GuardPolicy::default();
        let gate = core::AskGate::new();
        let (_tx, mut cancel_rx) = watch::channel(false);
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

        for i in 0..3 {
            let outcome = execute_plugin_tool(
                &counting,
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
            assert!(matches!(outcome, PluginToolOutcome::Output(_)));
        }

        assert_eq!(
            counting.get_plugin_calls.load(Ordering::Relaxed),
            0,
            "plugin call hot path MUST NOT call store.get_plugin on every call"
        );
        assert_eq!(
            counting.guard_rule_calls.load(Ordering::Relaxed),
            0,
            "plugin call hot path MUST NOT re-query guard rules on every call"
        );
        host.stop_plugin("hotpath-demo").await.expect("stop");
    });
}

fn m15_plugin_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/mcp-demo-plugin/m15-server.mjs")
        .canonicalize()
        .expect("examples/mcp-demo-plugin/m15-server.mjs must exist")
}

fn spawn_loopback_tool_gateway(tool_name: String, tool_args: String) -> String {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback gateway");
    let port = listener.local_addr().expect("local addr").port();
    std::thread::spawn(move || {
        for (req_idx, stream_res) in listener.incoming().take(4).enumerate() {
            let Ok(mut stream) = stream_res else {
                break;
            };
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(200)));
            let mut buf = [0u8; 8192];
            let _ = stream.read(&mut buf);

            let body = if req_idx == 0 {
                let chunk1 = serde_json::json!({
                    "id": "chatcmpl-c5",
                    "object": "chat.completion.chunk",
                    "created": 0,
                    "model": "gpt-4.1",
                    "choices": [{
                        "index": 0,
                        "delta": {
                            "tool_calls": [{
                                "index": 0,
                                "id": "call_c5_slow",
                                "type": "function",
                                "function": {
                                    "name": tool_name,
                                    "arguments": tool_args,
                                }
                            }]
                        },
                        "finish_reason": null
                    }]
                });
                let chunk2 = serde_json::json!({
                    "id": "chatcmpl-c5",
                    "object": "chat.completion.chunk",
                    "created": 0,
                    "model": "gpt-4.1",
                    "choices": [{ "index": 0, "delta": {}, "finish_reason": "tool_calls" }]
                });
                format!("data: {chunk1}\n\ndata: {chunk2}\n\ndata: [DONE]\n\n")
            } else {
                let chunk1 = serde_json::json!({
                    "id": "chatcmpl-c5-done",
                    "object": "chat.completion.chunk",
                    "created": 0,
                    "model": "gpt-4.1",
                    "choices": [{ "index": 0, "delta": { "content": "done" }, "finish_reason": "stop" }]
                });
                format!("data: {chunk1}\n\ndata: [DONE]\n\n")
            };

            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        }
    });
    format!("http://127.0.0.1:{port}/v1")
}

/// Carbon P0 Fix #1 & #2:
/// - `AppContext::cancel_background_task("plugin:...")` genuinely cancels the in-flight plugin
///   call in < 1s (returns `Ok(true)`, never a no-op `false`).
/// - Cooperative plugin (`ignoreCancel: false`) ends as `BackgroundTaskStatus::Cancelled`.
/// - Unresponsive plugin (`ignoreCancel: true`, matching T2) ends as `BackgroundTaskStatus::MayStillBeRunning`.
#[test]
fn card5_carbon_p0_cancel_background_task_cancels_plugin_truthfully_under_1s() {
    use std::sync::Mutex as StdMutex;
    use std::time::{Duration, Instant};
    use kernel::{BackgroundTaskKind, BackgroundTaskStatus, RunPhase, SendMessageRequest};

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let tmp = tempdir().expect("tempdir");
        let db_path = tmp.path().join("noexp-cancel.db");
        let copied_entry = tmp.path().join("m15-server.mjs");
        fs::copy(m15_plugin_path(), &copied_entry).expect("copy m15 plugin");
        let entry_str = copied_entry.to_string_lossy().to_string();

        let ctx =
            AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File).expect("ctx");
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

        for (case_label, ignore_cancel, expected_status) in [
            ("cooperative", false, BackgroundTaskStatus::Cancelled),
            (
                "unresponsive",
                true,
                BackgroundTaskStatus::MayStillBeRunning,
            ),
        ] {
            let gateway_url = spawn_loopback_tool_gateway(
                "plugin__cancel-e2e__slow_work".to_string(),
                format!(r#"{{"delayMs": 10000, "ignoreCancel": {ignore_cancel}}}"#),
            );
            let mut cfg = ctx.store.get_config().expect("get_config");
            cfg.gateway_base_url = gateway_url;
            cfg.api_key = "test-loopback-key".to_string();
            ctx.store.save_config(&cfg).expect("save_config");

            let conv = ctx
                .store
                .create_conversation(
                    Some(format!("cancel-conv-{case_label}")),
                    Some("gpt-4.1".to_string()),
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
                        model: Some("gpt-4.1".to_string()),
                        skill_id: None,
                        attachments: Vec::new(),
                        enable_thinking: false,
                        enable_browser: false,
                        reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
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

        ctx.mcp_plugin_host
            .stop_plugin("cancel-e2e")
            .await
            .expect("stop");
    });
}

/// Carbon P1 Fix #3 & #4:
/// - Post-response asynchronous `duplicate_id` immediately persists `PluginStatus::Disabled` to
///   SQLite and invalidates `RunEngine`'s cached snapshot WITHOUT needing `list_plugins()`.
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
        ctx.approve_plugin_start("dup-e2e")
            .await
            .expect("approve");
        ctx.enable_plugin_tools("dup-e2e").expect("enable");
        ctx.set_plugin_tool_auto_approve("dup-e2e", "protocol_anomaly", true)
            .expect("auto_approve anomaly");
        ctx.set_plugin_tool_auto_approve("dup-e2e", "echo_text", true)
            .expect("auto_approve echo");

        let conv = ctx
            .store
            .create_conversation(Some("dup-conv".to_string()), None, None)
            .expect("conv");
        let plugins = ctx.list_plugins().expect("list_plugins");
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
            let rec = restarted.store.get_plugin("dup-e2e").expect("restarted get");
            assert_eq!(rec.status, PluginStatus::Disabled);
        }

        // User explicitly re-enables plugin -> clears host fault state, list_plugins() stays Enabled,
        // and next tool call lazily spawns & succeeds!
        let reenabled = ctx.enable_plugin_tools("dup-e2e").expect("re-enable");
        assert_eq!(reenabled.status, PluginStatus::Enabled);
        let listed = ctx.list_plugins().expect("list_plugins after re-enable");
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
