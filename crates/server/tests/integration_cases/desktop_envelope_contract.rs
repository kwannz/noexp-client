//! 职责：`crates/server` 集成测试用例模块 `desktop_envelope_contract`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! CRATE-01 contract: the desktop window and the HTTP shell send the same command envelope
//! (`{"cmd": ..., "args": ...}`) to the same registry dispatch, so they get the same result or
//! the same error. The desktop side calls `AppContext::dispatch_desktop`, the whole body of the
//! desktop shell's single Tauri command `invoke_command`; the HTTP side posts the same JSON to a
//! real loopback HTTP shell with an issued session and CSRF token. Both shells share one
//! application context, so the conversation each one creates is visible to the other.
//! The only intended difference: `desktop_only` commands run on the desktop and are unknown
//! over HTTP.

use std::fs;

use serde_json::{json, Value};
use server::start_server_with_context;
use tempfile::tempdir;

#[allow(dead_code)] // each binary uses a subset of the shared HTTP helpers
use crate::shell;
#[allow(dead_code)] // each binary uses a subset of the shared fixture
use crate::support;

/// One shell's answer to an envelope: `Ok(result)` or `Err(serialized AppError)`.
type Outcome = Result<Value, Value>;

struct Shells {
    ctx: app::AppContext,
    port: u16,
    headers: Vec<(String, String)>,
}

impl Shells {
    async fn desktop(&self, envelope: &Value) -> Outcome {
        self.ctx
            .dispatch_desktop(envelope.clone(), self.ctx.broadcast_sink())
            .await
            .map_err(|err| serde_json::to_value(&err).expect("serialize AppError"))
    }

    async fn http(&self, envelope: &Value) -> Outcome {
        let headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        let body = serde_json::to_string(envelope).expect("serialize envelope");
        let response = shell::request(self.port, "POST", "/api/command", &headers, &body).await;
        let parsed: Value = serde_json::from_str(&response.body)
            .unwrap_or_else(|err| panic!("HTTP body is JSON ({err}): {}", response.body));
        if response.status == 200 {
            Ok(parsed)
        } else {
            Err(parsed)
        }
    }

    async fn both(&self, envelope: Value) -> (Outcome, Outcome) {
        (self.desktop(&envelope).await, self.http(&envelope).await)
    }
}

fn error_code(outcome: &Outcome) -> &str {
    outcome
        .as_ref()
        .expect_err("expected an error")
        .get("code")
        .and_then(Value::as_str)
        .expect("error code")
}

fn without_identity(mut conversation: Value) -> Value {
    let object = conversation.as_object_mut().expect("conversation object");
    for key in ["id", "createdAt", "updatedAt"] {
        assert!(object.remove(key).is_some(), "conversation has '{key}'");
    }
    conversation
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn desktop_entry_and_http_shell_answer_the_same_envelope_alike() {
    let dir = tempdir().expect("tempdir");
    let dist = dir.path().join("dist");
    fs::create_dir_all(&dist).expect("dist dir");
    fs::write(
        dist.join("index.html"),
        "<!doctype html><title>noexp</title>",
    )
    .expect("index");
    // No model call is made; the gateway address is never contacted.
    let ctx = support::open(dir.path(), "127.0.0.1:9".parse().expect("address"));
    let server = start_server_with_context(ctx.clone(), dist, 0, None)
        .await
        .expect("start HTTP shell");
    let port = server.port();
    let (origin, cookie, csrf) = shell::open_session(port).await;
    let shells = Shells {
        ctx,
        port,
        headers: vec![
            ("Origin".into(), origin),
            ("Cookie".into(), cookie),
            ("X-Noexp-Csrf".into(), csrf),
        ],
    };

    // create_conversation: both create a conversation of the same shape.
    let create = json!({
        "cmd": "create_conversation",
        "args": { "title": "Contract", "activeModel": null, "skillId": null }
    });
    let (desktop, http) = shells.both(create).await;
    let desktop = desktop.expect("desktop creates a conversation");
    let http = http.expect("HTTP creates a conversation");
    assert_ne!(desktop["id"], http["id"], "each shell created its own row");
    assert_eq!(without_identity(desktop.clone()), without_identity(http));

    // list_conversations: identical answers, and both see both conversations.
    let (desktop_list, http_list) = shells
        .both(json!({ "cmd": "list_conversations", "args": { "query": null } }))
        .await;
    let desktop_list = desktop_list.expect("desktop lists conversations");
    assert_eq!(Ok(desktop_list.clone()), http_list);
    assert_eq!(desktop_list.as_array().expect("list").len(), 2);

    // Unknown command: the same not-found error from both.
    let (desktop, http) = shells.both(json!({ "cmd": "no_such_command" })).await;
    assert_eq!(error_code(&desktop), "STO-404");
    assert_eq!(desktop, http);

    // Envelope without a command name.
    let (desktop, http) = shells.both(json!({ "args": {} })).await;
    assert_eq!(error_code(&desktop), "APP-400");
    assert_eq!(desktop, http);

    // Invalid arguments: a missing field and an unknown field are rejected identically.
    let (desktop, http) = shells
        .both(json!({ "cmd": "rename_conversation", "args": { "conversationId": "x" } }))
        .await;
    assert_eq!(error_code(&desktop), "APP-400");
    assert_eq!(desktop, http);
    let (desktop, http) = shells
        .both(json!({
            "cmd": "create_conversation",
            "args": { "title": null, "activeModel": null, "skillId": null, "presetId": "p" }
        }))
        .await;
    assert_eq!(error_code(&desktop), "APP-400");
    assert_eq!(desktop, http);

    // desktop_only: the desktop entry reaches the command, the HTTP shell does not know it.
    let id = desktop_list[0]["id"].clone();
    let reveal = json!({ "cmd": "reveal_workspace", "args": { "conversationId": id } });
    let (desktop, http) = shells.both(reveal).await;
    let http_error = http.expect_err("HTTP rejects a desktop-only command");
    assert_eq!(http_error["code"], "STO-404");
    assert_eq!(
        http_error["message"],
        "Not found: Unknown command: reveal_workspace; send a supported command name, for example get_config, list_conversations or get_conversation_tree"
    );
    let desktop_error = desktop.expect_err("a conversation without a folder cannot be revealed");
    assert!(
        !desktop_error["message"]
            .as_str()
            .expect("message")
            .contains("Unknown command"),
        "the desktop entry dispatched reveal_workspace: {desktop_error}"
    );

    server.shutdown().await.expect("shutdown HTTP shell");
}
