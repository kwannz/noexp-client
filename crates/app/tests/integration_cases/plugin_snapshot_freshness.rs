//! 职责：`crates/app` 集成测试用例模块 `plugin_snapshot_freshness`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! GOV-032: every run reads the plugin tool list from SQLite at run start. A plugin change made
//! through `AppContext`, or written straight to the store, is visible to the next run's tool
//! declarations without any cache invalidation call.
//!
//! Real SQLite file, real `AppContext`, the real Node demo MCP plugin, and a loopback gateway.

use crate::responses;
use crate::support;

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use app::AppContext;
use kernel::{EventSink, PluginManifest, PluginStatus, RunEvent, RunPhase, SendMessageRequest};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::Notify;

const PLUGIN_ID: &str = "fresh-demo";
const PLUGIN_TOOL: &str = "mcp__fresh_demo__sum_numbers";

fn demo_plugin_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/mcp-demo-plugin/server.mjs")
        .canonicalize()
        .expect("examples/mcp-demo-plugin/server.mjs must exist")
}

async fn run_once(ctx: &AppContext, conversation_id: &str, content: &str) {
    let done = Arc::new(Notify::new());
    let signal = Arc::clone(&done);
    let sink: Arc<dyn EventSink> = Arc::new(move |event: RunEvent| {
        if let RunEvent::Phase(p) = event {
            if matches!(
                p.phase,
                RunPhase::Completed | RunPhase::Failed | RunPhase::Cancelled
            ) {
                signal.notify_one();
            }
        }
    });
    ctx.send_message(
        SendMessageRequest {
            conversation_id: conversation_id.to_string(),
            parent_id: None,
            content: content.to_string(),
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
    .expect("send message");
    tokio::time::timeout(Duration::from_secs(20), done.notified())
        .await
        .expect("run reaches a terminal phase");
}

fn declares_plugin_tool(request: &Value) -> bool {
    request["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .any(|tool| tool["name"].as_str() == Some(PLUGIN_TOOL))
}

#[test]
fn plugin_changes_reach_the_next_run_without_invalidation() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    runtime.block_on(async {
        let dir = tempfile::tempdir().expect("tempdir");
        let entry = dir.path().join("server.mjs");
        fs::copy(demo_plugin_path(), &entry).expect("copy demo plugin");
        let entry = entry.to_string_lossy().to_string();

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind gateway");
        let address = listener.local_addr().expect("gateway address");
        let replies = (1..=4)
            .map(|n| responses::completed(&format!("resp_{n}"), responses::message("ok")))
            .collect();
        let (captured, gateway) = responses::scripted(listener, replies);
        let data_dir = dir.path().join("appdata");
        fs::create_dir_all(&data_dir).expect("appdata");
        let ctx = support::context(&data_dir, address, "temporary-test-value");
        let conversation = ctx
            .create_conversation(
                Some("GOV-032".into()),
                Some(kernel::DEFAULT_MODEL_ID.into()),
                None,
            )
            .expect("conversation");

        // Run 1: no plugin registered yet.
        run_once(&ctx, &conversation.id, "first").await;

        // Register, start and enable through the real AppContext.
        ctx.register_plugin_manifest(PluginManifest {
            id: PLUGIN_ID.to_string(),
            name: "Fresh Demo Plugin".to_string(),
            version: "0.1.0".to_string(),
            description: "Real Node MCP plugin".to_string(),
            command: "node".to_string(),
            args: vec![entry.clone()],
            entry_path: entry.clone(),
            env_allowlist: Vec::new(),
            manifest_hash: String::new(),
            entry_hash: String::new(),
        })
        .expect("register");
        ctx.approve_plugin_start(PLUGIN_ID)
            .await
            .expect("approve start");
        ctx.enable_plugin_tools(PLUGIN_ID).expect("enable");

        // Run 2: the enabled plugin's tool is declared.
        run_once(&ctx, &conversation.id, "second").await;

        // Disable by writing the SQLite record directly: no AppContext method, no invalidate call.
        let mut record = ctx.store.get_plugin(PLUGIN_ID).expect("plugin record");
        record.status = PluginStatus::Disabled;
        ctx.store.upsert_plugin(&record).expect("store write");

        // Run 3: the store write alone removes the tool.
        run_once(&ctx, &conversation.id, "third").await;

        // Re-enable through AppContext; run 4 declares the tool again.
        ctx.enable_plugin_tools(PLUGIN_ID).expect("re-enable");
        run_once(&ctx, &conversation.id, "fourth").await;
        gateway.await.expect("gateway served four turns");

        let requests = captured.lock().expect("captured requests");
        assert_eq!(requests.len(), 4);
        assert!(
            !declares_plugin_tool(&requests[0]),
            "run 1 precedes plugin registration"
        );
        assert!(
            declares_plugin_tool(&requests[1]),
            "run 2 must see the plugin enabled through AppContext"
        );
        assert!(
            !declares_plugin_tool(&requests[2]),
            "run 3 must see the plugin disabled by the store write"
        );
        assert!(
            declares_plugin_tool(&requests[3]),
            "run 4 must see the plugin enabled again"
        );
    });
}
