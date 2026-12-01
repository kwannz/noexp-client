//! Card 5.5 Item 4 (R15) verification-status truthfulness & M8 v2 Builder JSON parsing E2E tests:
//! - Branch with terminal command exiting 0 -> `verification_status == "passed"`
//! - Branch with terminal command exiting non-zero -> `verification_status == "failed"`
//! - Branch with zero terminal commands -> `verification_status == "unverified"`
//! - Branch returning M8 v2 JSON (`completed` / `incomplete` / `failed`) extracts conclusion & honors status.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use app::{AppContext, SecretBackendMode};
use kernel::{EventSink, GlobalConfig, PermissionMode, RunEvent};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

struct NoopSink;
impl EventSink for NoopSink {
    fn emit(&self, _event: RunEvent) {}
}

fn run_git_sync(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "fanout-verify")
        .env("GIT_AUTHOR_EMAIL", "verify@noexp.local")
        .env("GIT_COMMITTER_NAME", "fanout-verify")
        .env("GIT_COMMITTER_EMAIL", "verify@noexp.local")
        .output()
        .expect("spawn git");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn init_git_repo(dir: &Path) {
    run_git_sync(dir, &["init", "-b", "main"]);
    fs::write(dir.join("app.txt"), "baseline\n").expect("write app.txt");
    run_git_sync(dir, &["add", "."]);
    run_git_sync(dir, &["commit", "-m", "initial"]);
}

fn sse_tool_call(call_id: &str, name: &str, args_json: &str) -> String {
    let c1 = serde_json::json!({
        "id": "cmpl-v",
        "object": "chat.completion.chunk",
        "choices": [{
            "index": 0,
            "delta": {
                "role": "assistant",
                "tool_calls": [{
                    "index": 0,
                    "id": call_id,
                    "type": "function",
                    "function": { "name": name, "arguments": args_json }
                }]
            },
            "finish_reason": null
        }]
    });
    let c2 = serde_json::json!({
        "id": "cmpl-v",
        "object": "chat.completion.chunk",
        "choices": [{ "index": 0, "delta": {}, "finish_reason": "tool_calls" }],
        "usage": { "prompt_tokens": 50, "completion_tokens": 20, "total_tokens": 70 }
    });
    format!("data: {c1}\n\ndata: {c2}\n\ndata: [DONE]\n\n")
}

fn sse_text(text: &str) -> String {
    let c1 = serde_json::json!({
        "id": "cmpl-t",
        "object": "chat.completion.chunk",
        "choices": [{
            "index": 0,
            "delta": { "role": "assistant", "content": text },
            "finish_reason": null
        }]
    });
    let c2 = serde_json::json!({
        "id": "cmpl-t",
        "object": "chat.completion.chunk",
        "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }],
        "usage": { "prompt_tokens": 60, "completion_tokens": 25, "total_tokens": 85 }
    });
    format!("data: {c1}\n\ndata: {c2}\n\ndata: [DONE]\n\n")
}

async fn read_http_body(stream: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let mut content_len: Option<usize> = None;
    let mut header_end: Option<usize> = None;
    loop {
        let n = stream.read(&mut tmp).await.expect("read req");
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if header_end.is_none() {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let headers = String::from_utf8_lossy(&buf[..pos]);
                for line in headers.lines() {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            content_len = v.trim().parse::<usize>().ok();
                        }
                    }
                }
            }
        }
        if let (Some(h), Some(c)) = (header_end, content_len) {
            if buf.len() >= h + c {
                break;
            }
        }
    }
    let slice = match header_end {
        Some(h) => &buf[h..],
        None => &buf[..],
    };
    String::from_utf8_lossy(slice).into_owned()
}

async fn spawn_gw<F>(handler: F) -> (String, tokio::task::JoinHandle<()>)
where
    F: Fn(&str, usize) -> String + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let handler = Arc::new(handler);
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let h = Arc::clone(&handler);
            tokio::spawn(async move {
                let raw = read_http_body(&mut stream).await;
                let parsed: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                let model = parsed.get("model").and_then(Value::as_str).unwrap_or("");
                let tool_count = parsed
                    .get("messages")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter(|m| m.get("role").and_then(Value::as_str) == Some("tool"))
                            .count()
                    })
                    .unwrap_or(0);
                let sse = (h)(model, tool_count);
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    sse.len(),
                    sse
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    (format!("http://127.0.0.1:{}/v1", addr.port()), handle)
}

#[test]
fn r15_real_verification_status_from_grounding_ledger_and_m8_v2_json_parsing() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let data_dir = tempfile::tempdir().expect("data dir");
            let repo_dir = tempfile::tempdir().expect("repo dir");
            init_git_repo(repo_dir.path());

            let (gw_url, gw_handle) = spawn_gw(|model, tool_count| match (model, tool_count) {
                // Model 1: runs a passing terminal command (`exit 0`) and returns M8 v2 completed JSON.
                ("model-pass", 0) => sse_tool_call(
                    "c_pass",
                    "workspace_terminal_exec",
                    r#"{"command":"echo verify-ok"}"#,
                ),
                ("model-pass", _) => sse_text(
                    r#"{"status":"completed","summary":"Verified clean build","evidence":[],"unverified":[],"blockers":[]}"#,
                ),
                // Model 2: runs a failing terminal command (`exit 1`) -> verification_status must be "failed".
                ("model-cmd-fail", 0) => sse_tool_call(
                    "c_fail",
                    "workspace_terminal_exec",
                    r#"{"command":"exit 1"}"#,
                ),
                ("model-cmd-fail", _) => sse_text("Tried running check."),
                // Model 3: runs 0 commands and returns M8 v2 incomplete JSON -> unverified + incomplete.
                ("model-incomplete", _) => sse_text(
                    r#"{"status":"incomplete","summary":"Partial patch","evidence":[],"unverified":["unit tests"],"blockers":[]}"#,
                ),
                // Model 4: returns M8 v2 failed JSON -> status="failed", verification_status="failed".
                ("model-json-fail", _) => sse_text(
                    r#"{"status":"failed","summary":"Cannot compile","evidence":[],"unverified":[],"blockers":["missing dep"]}"#,
                ),
                _ => sse_text("unexpected"),
            })
            .await;

            let db_path = data_dir.path().join("fanout-verify.db");
            let ctx = AppContext::open_with_secret_mode(&db_path, SecretBackendMode::File)
                .expect("open ctx");
            let mut cfg: GlobalConfig = ctx.store.get_config().expect("cfg");
            cfg.gateway_base_url = gw_url;
            cfg.api_key = "loopback-key".to_string();
            ctx.store.save_config(&cfg).expect("save cfg");

            let conv = ctx
                .create_conversation(Some("Verify Truth".to_string()), Some("model-pass".to_string()), None)
                .expect("conv");
            let repo_str = repo_dir.path().to_string_lossy().into_owned();
            ctx.bind_workspace(&conv.id, Some(&repo_str)).expect("bind");
            ctx.create_git_worktree(&conv.id, "yolo-verify-wt")
                .await
                .expect("create yolo worktree");
            ctx.set_conversation_permission(&conv.id, PermissionMode::Yolo)
                .await
                .expect("yolo mode");

            let sink = Arc::new(NoopSink);
            let session = ctx
                .start_prompt_fanout(
                    &conv.id,
                    "Verify truthfulness",
                    &[
                        "model-pass".to_string(),
                        "model-cmd-fail".to_string(),
                        "model-incomplete".to_string(),
                        "model-json-fail".to_string(),
                    ],
                    sink.clone(),
                )
                .await
                .expect("start fanout");

            assert_eq!(session.branches.len(), 4);

            let b_pass = session.branches.iter().find(|b| b.model_id == "model-pass").expect("pass");
            assert_eq!(b_pass.status, "completed");
            assert_eq!(b_pass.verification_status, "passed");
            assert_eq!(b_pass.reply, "Verified clean build");

            let b_cmd_fail = session.branches.iter().find(|b| b.model_id == "model-cmd-fail").expect("cmd fail");
            assert_eq!(b_cmd_fail.status, "completed");
            assert_eq!(b_cmd_fail.verification_status, "failed");
            assert_eq!(b_cmd_fail.reply, "Tried running check.");

            let b_inc = session.branches.iter().find(|b| b.model_id == "model-incomplete").expect("inc");
            assert_eq!(b_inc.status, "incomplete");
            assert_eq!(b_inc.verification_status, "unverified");
            assert!(b_inc.reply.contains("Partial patch"));
            assert!(b_inc.reply.contains("Unverified: unit tests"));

            let b_jfail = session.branches.iter().find(|b| b.model_id == "model-json-fail").expect("jfail");
            assert_eq!(b_jfail.status, "failed");
            assert_eq!(b_jfail.verification_status, "failed");
            assert!(b_jfail.reply.contains("Cannot compile"));
            assert!(b_jfail.reply.contains("Blockers: missing dep"));
            assert!(b_jfail.error.is_some());

            ctx.discard_fanout(&session.session_id, sink)
                .await
                .expect("discard cleanup");
            gw_handle.abort();
        });
}
