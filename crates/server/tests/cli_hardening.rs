//! 职责：验证 SSH 模式及队列权限与阻塞 stdout 时的 CLI 取消边界。
//! 边界与依赖：共享真实 pi/网关测试设施；SSH 只连接测试启动的本机 sshd。
//! 核心不变量：输入控制不会被输出阻塞；后续回合不能绕过统一 SSH 审批。
#[path = "support/cli.rs"]
mod cli_support;
#[cfg(unix)]
#[path = "../../../tests/support/local_sshd.rs"]
mod local_sshd;
use cli_support::{Client, Gateway, Step};
use serde_json::json;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

async fn wait_for(mut condition: impl FnMut() -> bool) -> bool {
    tokio::time::timeout(Duration::from_secs(8), async {
        while !condition() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .is_ok()
}

#[tokio::test]
async fn blocked_stdout_still_consumes_cancel_and_reclaims_pi() {
    let gateway = Gateway::start(vec![Step::Hold]).await;
    let mut client = Client::bounded(&gateway, 32);
    client
        .send(json!({"type":"prompt","prompt":"wait for cancellation"}))
        .await;
    assert!(wait_for(|| !gateway.seen.lock().unwrap().is_empty()).await);
    client.send(json!({"type":"cancel"})).await;
    client.input.shutdown().await.unwrap();
    let stopped = wait_for(|| client.ctx.pi.pool_telemetry().active_leases == 0).await;
    if !stopped {
        stop_failed_client(&mut client).await;
    }
    assert!(
        stopped,
        "stdout backpressure prevented RPC Cancel from reclaiming the run"
    );
    let completed = tokio::time::timeout(Duration::from_secs(5), &mut client.run).await;
    if completed.is_err() {
        stop_failed_client(&mut client).await;
    }
    assert!(
        completed.is_ok(),
        "RPC failed to finish with blocked stdout after EOF"
    );
    assert!(
        completed.unwrap().unwrap().is_err(),
        "undelivered output must be reported"
    );
    assert_eq!(client.ctx.pi.pool_telemetry().live_processes, 0);
}

#[tokio::test]
#[cfg(unix)]
async fn ssh_yolo_binds_remote_before_local_worktree_checks() {
    let ssh_dir = tempfile::tempdir().unwrap();
    let _ssh = local_sshd::LocalSshd::start(ssh_dir.path());
    let gateway = Gateway::start(vec![Step::Text("remote ready")]).await;
    let mut client = Client::start(&gateway);
    std::fs::copy(
        ssh_dir.path().join("ssh_config"),
        client.dir.path().join("data/ssh_config"),
    )
    .unwrap();
    client.send(json!({"type":"prompt","prompt":"inspect remote","options":{"ssh":"noexp-loopback","mode":"yolo"}})).await;
    let frames = client
        .until(|frame| frame["type"] == "done" || frame["type"] == "error")
        .await;
    let outcome = frames.last().unwrap().clone();
    client.finish(0).await;
    assert_eq!(outcome["type"], "done", "{frames:?}");
    assert_eq!(outcome["outcome"], "completed");
}

#[tokio::test]
#[cfg(unix)]
async fn follow_up_ssh_file_write_keeps_the_profile_approval_boundary() {
    for queue_while_active in [false, true] {
        require_follow_up_approval(queue_while_active, AskEnd::Approve).await;
    }
}

#[derive(Clone, Copy, Debug)]
#[cfg(unix)]
enum AskEnd {
    Approve,
    Deny,
    Cancel,
    Eof,
}

#[tokio::test]
#[cfg(unix)]
async fn ssh_follow_up_denial_cancel_and_eof_clear_the_real_pending_ask() {
    for end in [AskEnd::Deny, AskEnd::Cancel, AskEnd::Eof] {
        require_follow_up_approval(false, end).await;
    }
}

#[tokio::test]
#[cfg(unix)]
async fn ssh_follow_up_cancel_does_not_leave_a_host_trust_ask() {
    let ssh_dir = tempfile::tempdir().unwrap();
    let ssh = local_sshd::LocalSshd::start(ssh_dir.path());
    let gateway = Gateway::start(vec![
        Step::Text("first reply"),
        Step::Ssh {
            profile: "noexp-loopback".into(),
            command: "pwd".into(),
        },
        Step::Text("host check finished"),
    ])
    .await;
    let mut client = Client::start(&gateway);
    std::fs::copy(
        ssh_dir.path().join("ssh_config"),
        client.dir.path().join("data/ssh_config"),
    )
    .unwrap();
    client.ctx.store.save_ssh_profile(&ssh.host()).unwrap();
    std::fs::write(ssh_dir.path().join("known_hosts"), "").unwrap();
    client
        .send(json!({"type":"prompt","prompt":"first local turn"}))
        .await;
    client.until(|frame| frame["type"] == "done").await;
    let conversation = client.ctx.list_conversations(None).unwrap().remove(0);
    client
        .ctx
        .bind_conversation_ssh(&conversation.id, Some("noexp-loopback"))
        .await
        .unwrap();
    client
        .send(json!({"type":"follow_up","text":"inspect remote directory"}))
        .await;
    let frames = client
        .until(|frame| frame["event"]["event"] == "ask:required" || frame["type"] == "done")
        .await;
    assert_eq!(
        frames.last().unwrap()["event"]["payload"]["kind"],
        "trust_host",
        "{}",
        gateway.seen.lock().unwrap().last().unwrap()["input"]
    );
    client.send(json!({"type":"cancel"})).await;
    client.until(|frame| frame["type"] == "done").await;
    let cleared = wait_for(|| client.ctx.list_pending_asks().is_empty()).await;
    if !cleared {
        for ask in client.ctx.list_pending_asks() {
            client.send(json!({"type":"resolve_ask","requestId":ask.request_id,"decision":{"decision":"deny"}})).await;
        }
    }
    assert!(cleared, "Cancelled SSH left a pending host-trust approval");
    client.finish(130).await;
    assert!(std::fs::read_to_string(ssh_dir.path().join("known_hosts"))
        .unwrap()
        .is_empty());
}

#[cfg(unix)]
async fn require_follow_up_approval(queue_while_active: bool, end: AskEnd) {
    let release = std::sync::Arc::new(tokio::sync::Notify::new());
    let ssh_dir = tempfile::tempdir().unwrap();
    let ssh = local_sshd::LocalSshd::start(ssh_dir.path());
    let file = ssh_dir.path().join("must-be-approved.txt");
    let gateway = Gateway::start(vec![
        if queue_while_active {
            Step::SteerGate(release.clone())
        } else {
            Step::Text("first reply")
        },
        Step::Ssh {
            profile: "noexp-loopback".into(),
            command: format!("printf approved > '{}'", file.display()),
        },
        Step::Text("tool finished"),
    ])
    .await;
    let mut client = Client::start(&gateway);
    std::fs::copy(
        ssh_dir.path().join("ssh_config"),
        client.dir.path().join("data/ssh_config"),
    )
    .unwrap();
    client.ctx.store.save_ssh_profile(&ssh.host()).unwrap();
    client.send(json!({"type":"prompt","prompt":"first remote turn","options":{"ssh":"noexp-loopback","mode":"collaborate"}})).await;
    if queue_while_active {
        client
            .until(|frame| frame["event"]["event"] == "run:delta")
            .await;
    } else {
        let first = client
            .until(|frame| frame["type"] == "done" || frame["type"] == "error")
            .await;
        assert_eq!(first.last().unwrap()["type"], "done", "{first:?}");
    }
    client
        .send(json!({"type":"follow_up","text":"write the requested temporary file"}))
        .await;
    if queue_while_active {
        assert!(
            wait_for(|| client
                .ctx
                .list_conversations(None)
                .unwrap()
                .first()
                .is_some_and(|conv| !client
                    .ctx
                    .store
                    .list_message_queue(&conv.id)
                    .unwrap()
                    .items
                    .is_empty()))
            .await
        );
        release.notify_one();
        client.until(|frame| frame["type"] == "done").await;
    }
    let frames = client
        .until(|frame| frame["event"]["event"] == "ask:required" || frame["type"] == "done")
        .await;
    let asked = frames.last().unwrap()["event"]["event"] == "ask:required";
    if asked {
        let request_id = frames.last().unwrap()["event"]["payload"]["requestId"].clone();
        assert!(!file.exists());
        match end {
            AskEnd::Approve => client.send(json!({"type":"resolve_ask","requestId":request_id,"decision":{"decision":"approve_once"}})).await,
            AskEnd::Deny => client.send(json!({"type":"resolve_ask","requestId":request_id,"decision":{"decision":"deny"}})).await,
            AskEnd::Cancel => client.send(json!({"type":"cancel"})).await,
            AskEnd::Eof => client.input.shutdown().await.unwrap(),
        }
        client.until(|frame| frame["type"] == "done").await;
    }
    let ctx = client.ctx.clone();
    client
        .finish(match end {
            AskEnd::Approve | AskEnd::Deny => 0,
            AskEnd::Cancel => 130,
            AskEnd::Eof => 1,
        })
        .await;
    assert!(
        asked,
        "FollowUp bypassed the SSH profile's approval: {frames:?}"
    );
    assert!(ctx.list_pending_asks().is_empty(), "{end:?}");
    assert!(
        ctx.list_background_tasks()
            .unwrap()
            .iter()
            .all(|task| !task.cancellable),
        "{end:?}: unfinished background task"
    );
    if matches!(end, AskEnd::Approve) {
        assert_eq!(std::fs::read_to_string(file).unwrap(), "approved");
    } else {
        assert!(
            !file.exists(),
            "{end:?}: SSH write executed without approval"
        );
    }
}

async fn stop_failed_client(client: &mut Client) {
    client.run.abort();
    client.ctx.shutdown_terminals();
    for conversation in client.ctx.list_conversations(None).unwrap() {
        client.ctx.pi.cancel_conversation_runs(&conversation.id);
        client
            .ctx
            .pi
            .wait_for_conversation_runs(&conversation.id)
            .await
            .unwrap();
    }
    client.ctx.pi.shutdown().await;
}

#[tokio::test]
async fn blocked_stdout_observes_eof_and_cancels_a_pending_ask() {
    let gateway = Gateway::start(vec![Step::Write]).await;
    let mut client = Client::bounded(&gateway, 32);
    client
        .send(json!({"type":"prompt","prompt":"request a write"}))
        .await;
    assert!(wait_for(|| !client.ctx.list_pending_asks().is_empty()).await);
    client.input.shutdown().await.unwrap();
    let finished = tokio::time::timeout(Duration::from_secs(6), &mut client.run).await;
    if finished.is_err() {
        stop_failed_client(&mut client).await;
    }
    assert!(
        finished.is_ok(),
        "stdout prevented EOF from reaching the pending Ask"
    );
    assert!(finished.unwrap().unwrap().is_err());
    assert!(!client.dir.path().join("project/approved.txt").exists());
    assert!(client.ctx.list_pending_asks().is_empty());
    assert_eq!(client.ctx.pi.pool_telemetry().live_processes, 0);
}

#[tokio::test]
async fn output_overflow_is_bounded_reported_and_reclaims_pi() {
    let gateway = Gateway::start(vec![Step::Burst]).await;
    let mut client = Client::bounded(&gateway, 32);
    client
        .send(json!({"type":"prompt","prompt":"produce the requested reply"}))
        .await;
    client.input.shutdown().await.unwrap();
    let finished = tokio::time::timeout(Duration::from_secs(6), &mut client.run).await;
    if finished.is_err() {
        stop_failed_client(&mut client).await;
    }
    assert!(finished.is_ok(), "unconsumed output kept the CLI alive");
    let error = finished.unwrap().unwrap().unwrap_err().to_string();
    assert!(error.contains("buffer limit"), "{error}");
    assert_eq!(client.ctx.pi.pool_telemetry().live_processes, 0);
}

#[tokio::test]
async fn delayed_stdout_reader_preserves_complete_jsonl_frames() {
    let gateway = Gateway::start(vec![Step::Text("all bytes preserved")]).await;
    let mut client = Client::bounded(&gateway, 32);
    client
        .send(json!({"type":"prompt","prompt":"write the reply"}))
        .await;
    client.input.shutdown().await.unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;
    let frames = client.until(|frame| frame["type"] == "done").await;
    assert!(frames
        .iter()
        .any(|frame| frame["event"]["payload"]["delta"] == "all bytes preserved"));
    assert_eq!(frames.last().unwrap()["outcome"], "completed");
    client.finish(0).await;
}

#[tokio::test]
async fn continuously_reading_stdout_preserves_a_large_delta_burst() {
    let gateway = Gateway::start(vec![Step::Burst]).await;
    let mut client = Client::start(&gateway);
    client
        .send(json!({"type":"prompt","prompt":"stream the complete reply"}))
        .await;
    let frames = client.until(|frame| frame["type"] == "done").await;
    let text: String = frames
        .iter()
        .filter_map(|frame| frame["event"]["payload"]["delta"].as_str())
        .collect();
    assert_eq!(text, "burst".repeat(2000));
    assert_eq!(frames.last().unwrap()["outcome"], "completed");
    client.finish(0).await;
}

#[cfg(feature = "test-gateway")]
#[tokio::test]
async fn binary_saved_yolo_without_mode_uses_a_real_dedicated_worktree() {
    use std::process::Stdio;
    let gateway = Gateway::start(vec![Step::Text("default yolo"), Step::Text("default rpc")]).await;
    let (dir, ctx, workspace) = cli_support::isolated_context(&gateway);
    ctx.save_config(&kernel::GlobalConfig {
        default_permission_mode: kernel::PermissionMode::Yolo,
        ..ctx.store.get_config().unwrap()
    })
    .unwrap();
    for rpc in [false, true] {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_noexp"));
        command
            .env("NOEXP_TEST_MODE", "1")
            .env("NOEXP_SECRET_BACKEND", "file")
            .env("NOEXP_TEST_GATEWAY_ADDR", gateway.addr.to_string())
            .arg("--db")
            .arg(dir.path().join("data/app.db"))
            .arg("--cwd")
            .arg(&workspace)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if rpc {
            command.arg("--rpc");
        } else {
            command.args(["-p", "inspect the project"]);
        }
        let mut child = command.spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        if rpc {
            input
                .write_all(b"{\"type\":\"prompt\",\"prompt\":\"inspect the project\"}\n")
                .await
                .unwrap();
        }
        drop(input);
        let output = tokio::time::timeout(Duration::from_secs(15), child.wait_with_output())
            .await
            .unwrap()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let conversations = ctx.list_conversations(None).unwrap();
        for conversation in conversations {
            assert_eq!(conversation.permission_mode, kernel::PermissionMode::Yolo);
            let worktree = conversation
                .worktree_path
                .expect("Saved Yolo must use the local workspace guard when --mode is omitted");
            assert_ne!(std::path::Path::new(&worktree), workspace);
            assert!(std::path::Path::new(&worktree).join(".git").is_file());
        }
    }
}

#[cfg(all(unix, feature = "test-gateway"))]
#[tokio::test]
async fn binary_ctrl_c_with_blocked_stdout_exits_and_leaves_no_pi() {
    use std::process::Stdio;
    use tokio::io::AsyncReadExt;
    let gateway = Gateway::start(vec![Step::LargeHold]).await;
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let data = dir.path().join("data");
    let workspace = dir.path().join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    let context = cli_support::application::context(&data, gateway.addr, "sk-cli-signal-test-only");
    drop(context);
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_noexp"))
        .env("NOEXP_TEST_MODE", "1")
        .env("NOEXP_SECRET_BACKEND", "file")
        .env("NOEXP_TEST_GATEWAY_ADDR", gateway.addr.to_string())
        .arg("--db")
        .arg(data.join("app.db"))
        .arg("--cwd")
        .arg(&workspace)
        .args(["--mode", "plan", "--rpc"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"{\"type\":\"prompt\",\"prompt\":\"produce a large reply\"}\n")
        .await
        .unwrap();
    assert!(wait_for(|| !gateway.seen.lock().unwrap().is_empty()).await);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let pid = child.id().unwrap();
    assert!(std::process::Command::new("kill")
        .args(["-INT", &pid.to_string()])
        .status()
        .unwrap()
        .success());
    let finished = tokio::time::timeout(Duration::from_secs(8), child.wait()).await;
    let needle = data.join("pi").to_string_lossy().into_owned();
    if finished.is_err() {
        child.kill().await.unwrap();
        child.wait().await.unwrap();
        local_sshd::kill_matching(&needle);
    }
    assert!(
        finished.is_ok(),
        "Ctrl-C could not interrupt blocked stdout"
    );
    let mut errors = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut errors)
        .await
        .unwrap();
    assert!(errors.contains("Output remained blocked"), "{errors}");
    assert!(local_sshd::pids_matching(&needle).is_empty());
}
