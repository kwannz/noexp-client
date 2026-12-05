//! 职责：验证 RPC 与 HTTP 关闭在上下文副本仍存活时也关闭真实 SSH 连接。
//! 边界与依赖：共享真实 pi/网关设施、本机 sshd 与临时目录；失败只清理已观察的测试进程。
//! 核心不变量：外壳关闭前主连接、转发与服务端会话已结束，配置保留且关闭后不能重新入场。
#![cfg(unix)]

#[path = "support/cli.rs"]
mod cli_support;
#[path = "../../../tests/support/local_sshd.rs"]
mod local_sshd;
#[path = "support/commands.rs"]
mod shell;
use cli_support::{Client, Gateway, Step};
use local_sshd::{master_pid_at, process_running, LocalSshd};
use serde_json::json;
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::time::Duration;

struct ObservedMaster {
    pid: u32,
    identity: Vec<u8>,
}
impl ObservedMaster {
    fn identity(pid: u32) -> Vec<u8> {
        Command::new("ps")
            .args(["-p", &pid.to_string(), "-o", "lstart=,command="])
            .output()
            .unwrap()
            .stdout
    }
}
impl Drop for ObservedMaster {
    fn drop(&mut self) {
        if process_running(self.pid) && Self::identity(self.pid) == self.identity {
            let _ = Command::new("kill")
                .args(["-KILL", &self.pid.to_string()])
                .status();
        }
    }
}

async fn closes_ssh_on(end: &str) {
    let ssh_dir = tempfile::tempdir().unwrap();
    let ssh = LocalSshd::start(ssh_dir.path());
    let gateway = Gateway::start(vec![if end == "cancel" {
        Step::Hold
    } else {
        Step::Text("done")
    }])
    .await;
    let mut client = Client::start(&gateway);
    std::fs::copy(
        ssh_dir.path().join("ssh_config"),
        client.dir.path().join("data/ssh_config"),
    )
    .unwrap();
    let ctx = client.ctx.clone();
    let host = ctx.ssh.save_profile(&ssh.host()).await.unwrap();
    if end == "error" {
        let failed = ctx
            .ssh
            .execute_command_for_conversation(None, &host.id, "exit 7", 100, None)
            .await
            .unwrap();
        assert_eq!(
            failed.exit_code, 7,
            "the first implicit connection must execute the real failing command"
        );
    } else {
        ctx.ssh.connect_profile(&host.id, true).await.unwrap();
    }
    let service = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let forwarded = ctx
        .ssh
        .add_port_forward(&host.id, 0, service.local_addr().unwrap().port())
        .await
        .unwrap();
    let port = forwarded.forwards[0].local_port;
    assert!(TcpStream::connect(("127.0.0.1", port)).is_ok());
    let socket = drivers::ssh::control_socket_path_for(
        &client.dir.path().join("data/ssh-sockets"),
        &host.alias,
    );
    let pid = master_pid_at(&socket, &host.alias).unwrap();
    let master = ObservedMaster {
        pid,
        identity: ObservedMaster::identity(pid),
    };
    let sessions = ssh.session_pids();
    assert!(
        !sessions.is_empty(),
        "the SSH peer must have actual server sessions"
    );
    let code = match end {
        "normal" => {
            client
                .send(json!({"type":"prompt","prompt":"finish normally"}))
                .await;
            assert_eq!(
                client.until(|f| f["type"] == "done").await.last().unwrap()["outcome"],
                "completed"
            );
            0
        }
        "cancel" => {
            client
                .send(json!({"type":"prompt","prompt":"wait for stop"}))
                .await;
            client.until(|f| f["event"]["event"] == "run:delta").await;
            client.send(json!({"type":"cancel"})).await;
            assert_eq!(
                client.until(|f| f["type"] == "done").await.last().unwrap()["outcome"],
                "cancelled"
            );
            130
        }
        "error" => {
            client.send(json!({"type":"resolve_ask","requestId":"missing","decision":{"decision":"deny"}})).await;
            assert_eq!(client.next().await["type"], "error");
            1
        }
        "paused" => {
            assert!(Command::new("kill")
                .args(["-STOP", &pid.to_string()])
                .status()
                .unwrap()
                .success());
            0
        }
        "eof" => 0,
        _ => unreachable!(),
    };
    client.finish(code).await;
    assert!(
        !process_running(master.pid),
        "{end}: RPC returned with its master alive"
    );
    assert!(
        TcpStream::connect(("127.0.0.1", port)).is_err(),
        "{end}: forward survived shutdown"
    );
    tokio::time::timeout(Duration::from_secs(2), async {
        while sessions.iter().any(|pid| process_running(*pid)) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("SSH server sessions survived their closed transport");
    assert!(ctx.ssh.get_profile(&host.id).await.is_ok());
    assert!(ctx.ssh.connect_profile(&host.id, true).await.is_err());
    assert!(ctx
        .ssh
        .execute_command_for_conversation(None, &host.id, "echo late", 100, None)
        .await
        .is_err());
    assert!(ctx.shutdown().await.is_ok(), "shutdown must be idempotent");
}

#[tokio::test]
async fn normal_reply_closes_ssh_with_a_retained_context() {
    closes_ssh_on("normal").await;
}
#[tokio::test]
async fn eof_closes_ssh_with_a_retained_context() {
    closes_ssh_on("eof").await;
}
#[tokio::test]
async fn cancellation_closes_ssh_with_a_retained_context() {
    closes_ssh_on("cancel").await;
}
#[tokio::test]
async fn error_closes_ssh_with_a_retained_context() {
    closes_ssh_on("error").await;
}
#[tokio::test]
async fn paused_master_is_reclaimed_before_rpc_shutdown_returns() {
    closes_ssh_on("paused").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_shutdowns_of_two_busy_profiles_complete_without_deadlock() {
    let first_dir = tempfile::tempdir().unwrap();
    let second_dir = tempfile::tempdir().unwrap();
    let first = LocalSshd::start(first_dir.path());
    let second = LocalSshd::start(second_dir.path());
    let gateway = Gateway::start(vec![]).await;
    for attempt in 0..8 {
        let (dir, ctx, _) = cli_support::isolated_context(&gateway);
        let config = std::fs::read_to_string(first_dir.path().join("ssh_config")).unwrap()
            + &std::fs::read_to_string(second_dir.path().join("ssh_config"))
                .unwrap()
                .replace("noexp-loopback", "noexp-second");
        std::fs::write(dir.path().join("data/ssh_config"), config).unwrap();
        let mut other = second.host();
        other.id = "second".into();
        other.alias = "noexp-second".into();
        let mut runs = Vec::new();
        let mut masters = Vec::new();
        let mut pidfiles = Vec::new();
        for (index, host) in [first.host(), other].into_iter().enumerate() {
            let host = ctx.ssh.save_profile(&host).await.unwrap();
            ctx.ssh.connect_profile(&host.id, true).await.unwrap();
            let socket = drivers::ssh::control_socket_path_for(
                &dir.path().join("data/ssh-sockets"),
                &host.alias,
            );
            let pid = master_pid_at(&socket, &host.alias).unwrap();
            masters.push(ObservedMaster {
                pid,
                identity: ObservedMaster::identity(pid),
            });
            let pidfile = dir.path().join(format!("active-{attempt}-{index}.pid"));
            let command = format!("echo $$ > '{}'; exec sleep 60", pidfile.display());
            pidfiles.push(pidfile);
            let manager = ctx.ssh.clone();
            runs.push(tokio::spawn(async move {
                manager
                    .execute_command_for_conversation(None, &host.id, &command, 100, None)
                    .await
            }));
        }
        tokio::time::timeout(Duration::from_secs(3), async {
            while !pidfiles.iter().all(|file| file.exists()) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(3));
        let mut stops = Vec::new();
        for _ in 0..2 {
            let (manager, barrier) = (ctx.ssh.clone(), barrier.clone());
            stops.push(tokio::spawn(async move {
                barrier.wait().await;
                manager.shutdown().await
            }));
        }
        barrier.wait().await;
        let completed = tokio::time::timeout(Duration::from_secs(4), async {
            for stop in &mut stops {
                stop.await.unwrap().unwrap();
            }
        })
        .await
        .is_ok();
        if !completed {
            for stop in stops {
                stop.abort();
                let _ = stop.await;
            }
            ctx.shutdown().await.unwrap();
        }
        for run in runs {
            assert!(matches!(
                run.await.unwrap(),
                Err(kernel::AppError::Cancelled(_))
            ));
        }
        assert!(masters.iter().all(|master| !process_running(master.pid)));
        assert!(
            completed,
            "concurrent shutdowns held different profile gates and deadlocked"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn http_shutdown_cancels_ssh_before_waiting_for_its_inflight_handler() {
    let ssh_dir = tempfile::tempdir().unwrap();
    let ssh = LocalSshd::start(ssh_dir.path());
    let gateway = Gateway::start(vec![]).await;
    let (dir, ctx, _) = cli_support::isolated_context(&gateway);
    std::fs::copy(
        ssh_dir.path().join("ssh_config"),
        dir.path().join("data/ssh_config"),
    )
    .unwrap();
    let mut host = ssh.host();
    host.read_only_mode = false;
    let host = ctx.ssh.save_profile(&host).await.unwrap();
    let server = server::start_server_with_context(ctx.clone(), dir.path().join("dist"), 0, None)
        .await
        .unwrap();
    let port = server.port();
    let (origin, cookie, csrf) = shell::open_session(port).await;
    let pidfile = dir.path().join("http-command.pid");
    let command = app::Command::ExecuteSshCommand {
        req: kernel::SshExecRequest {
            conversation_id: None,
            profile_id: host.id.clone(),
            command: format!("echo $$ > '{}'; exec sleep 60", pidfile.display()),
            exec_id: Some("http-shutdown".into()),
        },
    };
    let response = tokio::spawn(async move {
        shell::post_cmd(
            port,
            &[
                ("Origin", &origin),
                ("Cookie", &cookie),
                ("X-Noexp-CSRF", &csrf),
            ],
            &command,
        )
        .await
    });
    tokio::time::timeout(Duration::from_secs(3), async {
        while !pidfile.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("HTTP handler must start its real SSH command");
    let remote_pid: u32 = std::fs::read_to_string(pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let service = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let forwarded = ctx
        .ssh
        .add_port_forward(&host.id, 0, service.local_addr().unwrap().port())
        .await
        .unwrap();
    let forward_port = forwarded.forwards[0].local_port;
    let socket =
        drivers::ssh::control_socket_path_for(&dir.path().join("data/ssh-sockets"), &host.alias);
    let pid = master_pid_at(&socket, &host.alias).unwrap();
    let master = ObservedMaster {
        pid,
        identity: ObservedMaster::identity(pid),
    };
    let sessions = ssh.session_pids();
    let mut closing = tokio::spawn(server.shutdown());
    let timely = tokio::time::timeout(Duration::from_secs(3), &mut closing).await;
    let finished = timely.is_ok();
    if let Ok(outcome) = timely {
        outcome.unwrap().unwrap();
    } else {
        ctx.shutdown().await.unwrap();
        closing.await.unwrap().unwrap();
    }
    let response = tokio::time::timeout(Duration::from_secs(2), response)
        .await
        .unwrap()
        .unwrap();
    assert!(
        response.status >= 400 && response.body.contains("RUN-499"),
        "{} {}",
        response.status,
        response.body
    );
    assert!(!process_running(remote_pid));
    assert!(!process_running(master.pid));
    assert!(TcpStream::connect(("127.0.0.1", forward_port)).is_err());
    tokio::time::timeout(Duration::from_secs(2), async {
        while sessions.iter().any(|pid| process_running(*pid)) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(
        finished,
        "HTTP drain waited for the command it had not cancelled"
    );
}
