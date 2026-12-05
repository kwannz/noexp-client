//! 职责：验证真实 CLI 二进制及同内核 JSONL 会话的成功、失败、取消、审批和队列。
//! 边界与依赖：只使用临时 SQLite/Git、真实 pi 进程与真实环回网关协议。
//! 核心不变量：不写用户目录或钥匙串；每次关闭后检查 pi 进程池已清空。

use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tempfile::TempDir;
#[path = "support/cli.rs"]
mod cli_support;
use cli_support::{Client, Gateway, Step};

fn cli(dir: &TempDir) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_noexp"));
    command
        .env("NOEXP_TEST_MODE", "1")
        .env("NOEXP_SECRET_BACKEND", "file")
        .arg("--db")
        .arg(dir.path().join("app.db"));
    command
}

#[test]
fn binary_help_and_invalid_arguments_do_not_open_storage() {
    let dir = tempfile::tempdir().unwrap();
    for command in [
        vec!["--help"],
        vec!["login", "--help"],
        vec!["status", "--help"],
        vec!["diagnose", "--help"],
        vec!["--rpc", "--help"],
        vec!["-p", "text", "--help"],
    ] {
        let result = cli(&dir).args(command).output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(String::from_utf8_lossy(&result.stdout).contains("Examples:"));
    }
    for args in [
        vec!["--unknown"],
        vec!["-p"],
        vec!["-p", " \n\t"],
        vec!["status", "--rpc"],
        vec!["-p", "x", "--mode", "invented"],
    ] {
        assert_eq!(
            cli(&dir).args(args).output().unwrap().status.code(),
            Some(2)
        );
    }
    assert!(!dir.path().join("app.db").exists());
}

#[test]
fn binary_rejects_secret_configuration_before_creating_profile_files() {
    for (backend, code) in [
        ("keychain", "CFG-001"),
        ("os", "CFG-001"),
        ("invalid", "CFG-001"),
        ("memory", "STO-016"),
    ] {
        for action in ["status", "--rpc"] {
            let dir = tempfile::tempdir().unwrap();
            let data = dir.path().join("unopened-profile");
            let output = Command::new(env!("CARGO_BIN_EXE_noexp"))
                .env_remove("NOEXP_TEST_MODE")
                .env("NOEXP_SECRET_BACKEND", backend)
                .arg("--db")
                .arg(data.join("app.db"))
                .arg(action)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(1));
            assert!(String::from_utf8_lossy(&output.stderr).contains(code));
            if action == "--rpc" {
                let frame: Value = serde_json::from_slice(&output.stdout).unwrap();
                assert_eq!(frame["type"], "error");
                assert_eq!(frame["code"], code);
            }
            assert!(!data.exists(), "{backend}/{action} created profile files");
        }
    }
}

#[test]
fn binary_status_and_rpc_empty_and_error_states_are_real_json() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let status = cli(&dir).arg("status").output().unwrap();
    assert!(
        status.status.success(),
        "{}",
        String::from_utf8_lossy(&status.stderr)
    );
    let value: Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(value["signedIn"], false);
    assert_eq!(value["hasApiKey"], false);
    assert!(dir.path().join("app.db").is_file());
    let empty = cli(&dir)
        .arg("--rpc")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(empty.status.success());
    assert!(empty.stdout.is_empty());
    let mut child = cli(&dir)
        .arg("--rpc")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"{broken}\n{\"type\":\"cancel\"}\n{\"type\":\"prompt\",\"prompt\":\"  \"}\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let frames: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(frames.len(), 3);
    assert!(frames
        .iter()
        .all(|frame| frame["type"] == "error" && frame["code"].is_string()));
}

#[tokio::test]
async fn rpc_success_and_follow_up_use_real_pi_and_persist_both_turns() {
    let gateway = Gateway::start(vec![
        Step::Text("first answer"),
        Step::Text("second answer"),
    ])
    .await;
    let mut client = Client::start(&gateway);
    client
        .send(json!({"type":"prompt","prompt":"first question"}))
        .await;
    client
        .send(json!({"type":"follow_up","text":"second question"}))
        .await;
    let mut frames = client.until(|frame| frame["type"] == "done").await;
    frames.extend(client.until(|frame| frame["type"] == "done").await);
    assert!(frames
        .iter()
        .filter(|frame| frame["type"] == "done")
        .all(|frame| frame["outcome"] == "completed"));
    let texts: String = frames
        .iter()
        .filter(|frame| frame["event"]["event"] == "run:delta")
        .filter_map(|frame| frame["event"]["payload"]["delta"].as_str())
        .collect();
    assert!(
        texts.contains("first answer") && texts.contains("second answer"),
        "{frames:?}"
    );
    let conv = client.ctx.list_conversations(None).unwrap().remove(0);
    let tree = client.ctx.get_conversation_tree(&conv.id).unwrap();
    let projection = serde_json::to_string(&tree).unwrap();
    assert!(projection.contains("first question") && projection.contains("second question"));
    assert!(gateway.seen.lock().unwrap().len() >= 2);
    client.finish(0).await;
}

#[tokio::test]
async fn rpc_cancel_reclaims_the_actual_pi_process() {
    let gateway = Gateway::start(vec![Step::Hold]).await;
    let mut client = Client::start(&gateway);
    client
        .send(json!({"type":"prompt","prompt":"keep running"}))
        .await;
    client
        .until(|frame| frame["event"]["event"] == "run:delta")
        .await;
    assert!(client.ctx.pi.pool_telemetry().live_processes > 0);
    client.send(json!({"type":"cancel"})).await;
    let frames = client.until(|frame| frame["type"] == "done").await;
    assert_eq!(frames.last().unwrap()["outcome"], "cancelled");
    client.finish(130).await;
}

#[tokio::test]
async fn rpc_resolve_ask_controls_real_file_write_and_rejects_unknown_request() {
    let gateway = Gateway::start(vec![Step::Write, Step::Text("write finished")]).await;
    let mut client = Client::start(&gateway);
    client
        .send(json!({"type":"prompt","prompt":"write the requested file"}))
        .await;
    let frames = client
        .until(|frame| frame["event"]["event"] == "ask:required")
        .await;
    let id = frames.last().unwrap()["event"]["payload"]["requestId"]
        .as_str()
        .unwrap()
        .to_owned();
    let file = client.dir.path().join("project/approved.txt");
    assert!(!file.exists());
    client.send(json!({"type":"resolve_ask","requestId":"missing","decision":{"decision":"approve_once"}})).await;
    assert_eq!(client.next().await["type"], "error");
    assert!(!file.exists());
    client
        .send(json!({"type":"resolve_ask","requestId":id,"decision":{"decision":"approve_once"}}))
        .await;
    let frames = client.until(|frame| frame["type"] == "done").await;
    assert_eq!(frames.last().unwrap()["outcome"], "completed");
    assert_eq!(std::fs::read_to_string(file).unwrap(), "approved");
    client.finish(1).await;
}

#[tokio::test]
async fn rpc_eof_with_pending_ask_cancels_without_writing() {
    let gateway = Gateway::start(vec![Step::Write]).await;
    let mut client = Client::start(&gateway);
    client
        .send(json!({"type":"prompt","prompt":"write a file"}))
        .await;
    client
        .until(|frame| frame["event"]["event"] == "ask:required")
        .await;
    assert!(!client.dir.path().join("project/approved.txt").exists());
    client.finish(1).await;
}

#[tokio::test]
async fn rpc_steer_reaches_the_next_model_request_inside_the_running_turn() {
    let release = Arc::new(tokio::sync::Notify::new());
    let gateway = Gateway::start(vec![
        Step::SteerGate(Arc::clone(&release)),
        Step::Text("steered answer"),
    ])
    .await;
    let mut client = Client::start(&gateway);
    client
        .send(json!({"type":"prompt","prompt":"initial work"}))
        .await;
    client
        .until(|frame| frame["event"]["event"] == "run:delta")
        .await;
    client
        .send(json!({"type":"steer","text":"include the steering marker"}))
        .await;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let conversation = client.ctx.list_conversations(None).unwrap().remove(0);
            if !client
                .ctx
                .store
                .list_message_queue(&conversation.id)
                .unwrap()
                .items
                .is_empty()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    release.notify_one();
    let frames = client.until(|frame| frame["type"] == "done").await;
    assert_eq!(frames.last().unwrap()["outcome"], "completed");
    let requests = gateway.seen.lock().unwrap().clone();
    assert!(requests.len() >= 2, "{requests:?}");
    assert!(requests[1]
        .to_string()
        .contains("include the steering marker"));
    client.finish(0).await;
}

#[cfg(feature = "test-gateway")]
#[tokio::test]
async fn binary_prompt_and_rpc_stream_real_gateway_answers() {
    use cli_support::application;
    use tokio::io::AsyncWriteExt;

    let gateway = Gateway::start(vec![
        Step::Text("binary prompt answer"),
        Step::Text("binary rpc answer"),
    ])
    .await;
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("project");
    std::fs::create_dir(&workspace).unwrap();
    let ctx = application::context(
        &dir.path().join("data"),
        gateway.addr,
        "sk-cli-binary-test-not-a-real-key",
    );
    drop(ctx);
    for rpc in [false, true] {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_noexp"));
        command
            .env("NOEXP_TEST_MODE", "1")
            .env("NOEXP_SECRET_BACKEND", "file")
            .env("NOEXP_TEST_GATEWAY_ADDR", gateway.addr.to_string())
            .arg("--db")
            .arg(dir.path().join("data/app.db"))
            .current_dir(&workspace)
            .arg("--cwd")
            .arg(if rpc {
                workspace.as_os_str()
            } else {
                std::ffi::OsStr::new(".")
            })
            .args(["--mode", "plan"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if rpc {
            command.arg("--rpc");
        } else {
            command.args(["-p", "binary question"]);
        }
        let mut child = command.spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        if rpc {
            input
                .write_all(b"{\"type\":\"prompt\",\"prompt\":\"binary rpc question\"}\n")
                .await
                .unwrap();
        }
        drop(input);
        let output = tokio::time::timeout(Duration::from_secs(30), child.wait_with_output())
            .await
            .unwrap()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let text = String::from_utf8(output.stdout).unwrap();
        if rpc {
            let frames: Vec<Value> = text
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            assert!(frames
                .iter()
                .any(|frame| frame["type"] == "done" && frame["outcome"] == "completed"));
            assert!(frames
                .iter()
                .any(|frame| frame["event"]["payload"]["delta"] == "binary rpc answer"));
        } else {
            assert_eq!(text.trim(), "binary prompt answer");
        }
    }
}

#[tokio::test]
async fn rpc_gateway_error_emits_kernel_error_and_failed_outcome() {
    let gateway = Gateway::start(vec![Step::Refuse]).await;
    let mut client = Client::start(&gateway);
    client
        .send(json!({"type":"prompt","prompt":"request a response"}))
        .await;
    let frames = client.until(|frame| frame["type"] == "done").await;
    assert_eq!(frames.last().unwrap()["outcome"], "failed");
    assert!(frames
        .iter()
        .any(|frame| frame["event"]["event"] == "run:error"
            && frame["event"]["payload"]["terminal"] == true
            && frame["event"]["payload"]["errorCode"].is_string()));
    assert_eq!(gateway.seen.lock().unwrap().len(), 1);
    client.finish(1).await;
}

#[tokio::test]
async fn rpc_explicit_yolo_uses_a_real_dedicated_worktree() {
    let gateway = Gateway::start(vec![
        Step::Text("worktree ready"),
        Step::Text("same worktree"),
    ])
    .await;
    let mut client = Client::start(&gateway);
    client
        .send(json!({"type":"prompt","prompt":"inspect the project","options":{"mode":"yolo"}}))
        .await;
    let frames = client.until(|frame| frame["type"] == "done").await;
    assert_eq!(frames.last().unwrap()["outcome"], "completed", "{frames:?}");
    let conversation = client.ctx.list_conversations(None).unwrap().remove(0);
    assert_eq!(conversation.permission_mode, kernel::PermissionMode::Yolo);
    let worktree = conversation.worktree_path.unwrap();
    assert_ne!(Some(&worktree), conversation.workspace_root.as_ref());
    assert!(std::path::Path::new(&worktree).join(".git").is_file());
    client
        .send(
            json!({"type":"prompt","prompt":"continue in this checkout","options":{"mode":"yolo"}}),
        )
        .await;
    let next = client
        .until(|frame| frame["type"] == "done" || frame["type"] == "error")
        .await;
    assert_eq!(next.last().unwrap()["type"], "done", "{next:?}");
    assert_eq!(
        client
            .ctx
            .store
            .get_conversation(&conversation.id)
            .unwrap()
            .worktree_path
            .as_deref(),
        Some(worktree.as_str())
    );
    assert!(!client
        .ctx
        .store
        .list_git_checkpoints(&conversation.id)
        .unwrap()
        .is_empty());
    client.finish(0).await;
}

#[test]
fn binary_rpc_reports_startup_lock_failure_as_json() {
    let dir = tempfile::tempdir().unwrap();
    let _lock = app::InstanceLock::acquire_in_dir(dir.path()).unwrap();
    let output = cli(&dir)
        .arg("--rpc")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let frame: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(frame["type"], "error");
    assert!(frame["message"]
        .as_str()
        .unwrap()
        .contains("already running"));
}

#[tokio::test]
async fn rpc_sequential_prompts_keep_the_workspace_and_saved_context() {
    let gateway = Gateway::start(vec![
        Step::Text("first reply"),
        Step::Text("continued reply"),
    ])
    .await;
    let mut client = Client::start(&gateway);
    client
        .send(json!({"type":"prompt","prompt":"remember the first question"}))
        .await;
    client.until(|frame| frame["type"] == "done").await;
    let before = client.ctx.list_conversations(None).unwrap().remove(0);
    client
        .send(json!({"type":"prompt","prompt":"continue the same conversation"}))
        .await;
    let frames = client
        .until(|frame| frame["type"] == "done" || frame["type"] == "error")
        .await;
    assert_eq!(frames.last().unwrap()["type"], "done", "{frames:?}");
    assert_eq!(frames.last().unwrap()["outcome"], "completed");
    let after = client.ctx.list_conversations(None).unwrap().remove(0);
    assert_eq!(after.id, before.id);
    assert_eq!(after.workspace_root, before.workspace_root);
    assert!(gateway.seen.lock().unwrap()[1]
        .to_string()
        .contains("remember the first question"));
    client.finish(0).await;
}
