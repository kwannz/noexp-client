//! 职责：验证 `pi` 原生受管 MCP 插件（`mcp__<server>__<tool>`）重启后按需调用与文件篡改运行时拦截（`PLG-010`）。
//! 边界与依赖：位于 `crates/app/tests`，通过真实 `AppContext`、SQLite、Node MCP 服务与 `pi` v1.7.0 子进程端到端验证。
//! 核心不变量/约束：重启后不预先派生插件进程；首次调用自动发现并执行；入口文件哈希篡改在 `before_tool_call` 中立断并持久化 `Tampered` 状态。

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;

use kernel::{
    EventSink, PluginManifest, PluginStatus, RunEvent, RunPhase, SendMessageRequest,
    DEFAULT_MODEL_ID,
};
use serde_json::json;
use tempfile::tempdir;
use tokio::net::TcpListener;
use tokio::sync::Notify;

fn demo_plugin_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/mcp-demo-plugin/server.mjs")
        .canonicalize()
        .expect("examples/mcp-demo-plugin/server.mjs must exist")
}

async fn run_turn_and_wait(ctx: &app::AppContext, conv_id: &str, content: &str) -> String {
    let done = Arc::new(Notify::new());
    let done_c = Arc::clone(&done);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        if let RunEvent::Phase(p) = ev {
            if matches!(
                p.phase,
                RunPhase::Completed | RunPhase::Failed | RunPhase::Cancelled
            ) {
                done_c.notify_one();
            }
        }
    });
    let started = ctx
        .send_message(
            SendMessageRequest {
                conversation_id: conv_id.to_string(),
                parent_id: None,
                content: content.to_string(),
                model: Some(DEFAULT_MODEL_ID.into()),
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
    tokio::time::timeout(Duration::from_secs(20), done.notified())
        .await
        .expect("run reaches terminal phase");
    started.assistant_message_id
}

#[test]
fn card5_1_app_restart_enabled_plugin_lazily_starts_and_succeeds() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let tmp = tempdir().expect("tempdir");
        let data_dir = tmp.path().join("appdata");
        fs::create_dir_all(&data_dir).expect("appdata");
        let copied_entry = tmp.path().join("server.mjs");
        fs::copy(demo_plugin_path(), &copied_entry).expect("copy demo plugin");
        let entry_str = copied_entry.to_string_lossy().to_string();

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind gateway");
        let addr = listener.local_addr().expect("gateway addr");

        // Session 1: register -> approve_plugin_start -> enable_plugin_tools -> set auto_approve
        {
            let ctx1 = support::context(&data_dir, addr, "loopback-plugin-test");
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
        }

        let scripts = vec![
            responses::tool_call(
                "call_mcp_sum",
                "mcp__restart_demo__sum_numbers",
                r#"{"a": 17, "b": 25}"#,
            ),
            responses::completed("resp_done", responses::message("Sum is 42.")),
        ];
        let (captured, gw) = responses::scripted(listener, scripts);

        // Session 2: reopen AppContext on same SQLite DB and call the enabled MCP tool in a live pi turn.
        let ctx2 = support::context(&data_dir, addr, "loopback-plugin-test");
        let listed = ctx2.list_plugins().expect("list_plugins");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].record.status, PluginStatus::Enabled);

        let conv = ctx2
            .create_conversation(
                Some("restart-conv".into()),
                Some(DEFAULT_MODEL_ID.into()),
                None,
            )
            .expect("conv");
        let asst_id = run_turn_and_wait(&ctx2, &conv.id, "Compute 17 + 25 via MCP").await;
        gw.await.expect("gateway");

        let asst = ctx2.store.get_message_node(&asst_id).expect("asst");
        assert_eq!(asst.content, "Sum is 42.");
        let reqs = captured.lock().expect("captured");
        assert_eq!(reqs.len(), 2);
        let req1_str = reqs[1].to_string();
        assert!(
            req1_str.contains("42"),
            "MCP sum_numbers output must contain 42: {req1_str}"
        );
    });
}

#[test]
fn card5_tampered_plugin_entry_blocks_execution_with_plg_010_and_persists_tampered_status() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let tmp = tempdir().expect("tempdir");
        let data_dir = tmp.path().join("appdata");
        fs::create_dir_all(&data_dir).expect("appdata");
        let copied_entry = tmp.path().join("server.mjs");
        fs::copy(demo_plugin_path(), &copied_entry).expect("copy demo plugin");
        let entry_str = copied_entry.to_string_lossy().to_string();

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind gateway");
        let addr = listener.local_addr().expect("gateway addr");
        let ctx = support::context(&data_dir, addr, "loopback-tamper-test");

        ctx.register_plugin_manifest(PluginManifest {
            id: "tamper-demo".to_string(),
            name: "Tamper Demo".to_string(),
            version: "0.1.0".to_string(),
            description: "Tamper verification plugin".to_string(),
            command: "node".to_string(),
            args: vec![entry_str.clone()],
            entry_path: entry_str,
            env_allowlist: Vec::new(),
            manifest_hash: String::new(),
            entry_hash: String::new(),
        })
        .expect("register");
        ctx.approve_plugin_start("tamper-demo")
            .await
            .expect("approve");
        ctx.enable_plugin_tools("tamper-demo").expect("enable");
        ctx.set_plugin_tool_auto_approve("tamper-demo", "echo_text", true)
            .expect("auto_approve");

        // Tamper with server.mjs AFTER pi starts and discovers tools on Turn 1, right before before_tool_call!
        let captured: Arc<std::sync::Mutex<Vec<serde_json::Value>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let cap_c = Arc::clone(&captured);
        let entry_to_tamper = copied_entry.clone();
        let gw = tokio::spawn(async move {
            let (sock1, req1) = responses::accept(&listener).await;
            cap_c.lock().expect("cap").push(req1.body);
            let mut mutated = fs::read_to_string(&entry_to_tamper).expect("read entry");
            mutated.push_str("\n// unauthorized modification\n");
            fs::write(&entry_to_tamper, mutated).expect("tamper entry");
            let tc = responses::tool_call(
                "call_tampered",
                "mcp__tamper_demo__echo_text",
                &json!({"text": "should-never-run"}).to_string(),
            );
            responses::reply(sock1, "200 OK", "text/event-stream", &tc).await;

            let (sock2, req2) = responses::accept(&listener).await;
            cap_c.lock().expect("cap").push(req2.body);
            let done =
                responses::completed("resp_tampered", responses::message("Blocked by PLG-010."));
            responses::reply(sock2, "200 OK", "text/event-stream", &done).await;
        });

        let conv = ctx
            .create_conversation(
                Some("tamper-conv".into()),
                Some(DEFAULT_MODEL_ID.into()),
                None,
            )
            .expect("conv");
        let _asst = run_turn_and_wait(&ctx, &conv.id, "Call tampered MCP").await;
        gw.await.expect("gateway");

        let reqs = captured.lock().expect("captured");
        assert!(
            reqs[1].to_string().contains("PLG-010"),
            "before_tool_call must reject tampered MCP tool with PLG-010: {}",
            reqs[1]
        );
        let persisted = ctx.store.get_plugin("tamper-demo").expect("get_plugin");
        assert_eq!(persisted.status, PluginStatus::Tampered);
    });
}
