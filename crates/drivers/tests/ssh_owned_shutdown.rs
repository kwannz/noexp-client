//! 职责：在隔离子进程中验证仍被暂停的真实 SSH 主连接也能有界回收。
//! 边界与依赖：复用本机 sshd fixture，父测试保留超时清理能力，不替换 OpenSSH。
//! 核心不变量：失败断开保留的进程在 Drop 时结束，转发关闭且退出不无限等待。
#![cfg(unix)]

#[path = "../../../tests/support/local_sshd.rs"]
mod local_sshd;

use kernel::SshDriver;
use local_sshd::{process_running, LocalSshd};
use std::net::{TcpListener, TcpStream};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn paused_master_drop_child(dir: std::path::PathBuf) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let server = LocalSshd::start(&dir);
            let exec = drivers::SystemSshExecutor::new(
                "ssh",
                5,
                server.executor().socket_dir().to_path_buf(),
                Some(dir.join("ssh_config")),
            );
            let host = server.host();
            exec.connect(&host).await.unwrap();
            let service = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let forward = exec
                .forward_port(&host, 0, service.local_addr().unwrap().port())
                .await
                .unwrap();
            let pid = server.master_pid().unwrap();
            std::fs::write(dir.join("master.pid"), pid.to_string()).unwrap();
            assert!(Command::new("kill")
                .args(["-STOP", &pid.to_string()])
                .status()
                .unwrap()
                .success());
            assert!(exec.disconnect(&host).await.is_err());
            std::fs::write(dir.join("dropping"), "ready").unwrap();
            // The master remains SIGSTOP here. Drop must not need a resume from the test.
            drop(exec);
            assert!(
                !process_running(pid),
                "paused master survived executor Drop"
            );
            assert!(TcpStream::connect(("127.0.0.1", forward.local_port)).is_err());
        });
}

#[test]
fn drop_reclaims_a_still_paused_master_within_a_bounded_budget() {
    if let Some(dir) = std::env::var_os("SSH_SHUTDOWN_CHILD_DIR") {
        return paused_master_drop_child(dir.into());
    }
    let dir = tempfile::tempdir().unwrap();
    let log = std::fs::File::create(dir.path().join("child.log")).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "drop_reclaims_a_still_paused_master_within_a_bounded_budget",
            "--nocapture",
        ])
        .env("SSH_SHUTDOWN_CHILD_DIR", dir.path())
        .stdin(Stdio::null())
        .stdout(log.try_clone().unwrap())
        .stderr(log)
        .process_group(0)
        .spawn()
        .unwrap();
    let started = Instant::now();
    let mut dropping = None;
    let mut exit = None;
    while started.elapsed() < Duration::from_secs(15) {
        exit = child.try_wait().unwrap();
        if exit.is_some() {
            break;
        }
        if dir.path().join("dropping").exists() {
            let when = dropping.get_or_insert_with(Instant::now);
            if when.elapsed() >= Duration::from_secs(4) {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if exit.is_none() {
        if let Ok(pid) = std::fs::read_to_string(dir.path().join("master.pid")) {
            let _ = Command::new("kill").args(["-KILL", pid.trim()]).status();
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while child.try_wait().unwrap().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        if child.try_wait().unwrap().is_none() {
            let _ = Command::new("kill")
                .args(["-KILL", "--", &format!("-{}", child.id())])
                .status();
            let _ = child.kill();
        }
        let _ = child.wait();
    }
    let log = std::fs::read_to_string(dir.path().join("child.log")).unwrap();
    assert!(
        exit.is_some(),
        "executor Drop blocked while the master remained paused:\n{log}"
    );
    assert!(exit.unwrap().success(), "child failed:\n{log}");
}

#[tokio::test]
async fn dropping_an_old_owner_leaves_a_replacement_master_and_forward_alive() {
    let dir = tempfile::tempdir().unwrap();
    let server = LocalSshd::start(dir.path());
    let first = drivers::SystemSshExecutor::new(
        "ssh",
        5,
        server.executor().socket_dir().to_path_buf(),
        Some(dir.path().join("ssh_config")),
    );
    let host = server.host();
    first.connect(&host).await.unwrap();
    server.kill_master();
    let replacement = server.executor();
    replacement.connect(&host).await.unwrap();
    let current_pid = server.master_pid().unwrap();
    let service = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let forward = replacement
        .forward_port(&host, 0, service.local_addr().unwrap().port())
        .await
        .unwrap();
    drop(first);
    let still_running = process_running(current_pid);
    let still_controlled = server.master_pid() == Some(current_pid);
    let still_forwards = TcpStream::connect(("127.0.0.1", forward.local_port)).is_ok();
    replacement.disconnect(&host).await.unwrap();
    assert!(
        !process_running(current_pid),
        "replacement disconnect left its master alive"
    );
    assert!(TcpStream::connect(("127.0.0.1", forward.local_port)).is_err());
    assert!(
        still_controlled,
        "an old cleanup owner removed the replacement control socket"
    );
    assert!(
        still_running,
        "an old cleanup owner stopped a replacement master"
    );
    assert!(
        still_forwards,
        "an old cleanup owner closed a replacement forward"
    );
}

#[tokio::test]
async fn shutdown_reclaims_owned_master_after_control_socket_unlink() {
    let dir = tempfile::tempdir().unwrap();
    let server = LocalSshd::start(dir.path());
    let exec = server.executor();
    let host = server.host();
    exec.connect(&host).await.unwrap();
    let service = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let forward = exec
        .forward_port(&host, 0, service.local_addr().unwrap().port())
        .await
        .unwrap();
    let pid = server.master_pid().unwrap();
    let socket = drivers::ssh::control_socket_path_for(exec.socket_dir(), &host.alias);
    std::fs::remove_file(socket).unwrap();
    assert!(
        process_running(pid),
        "socket removal does not end the master"
    );
    assert!(TcpStream::connect(("127.0.0.1", forward.local_port)).is_ok());
    let outcome = exec.shutdown();
    let survived = process_running(pid);
    let forwarding = TcpStream::connect(("127.0.0.1", forward.local_port)).is_ok();
    if survived {
        // Reclaim this real fixture process even when the regression assertion fails.
        let _ = Command::new("kill")
            .args(["-KILL", &pid.to_string()])
            .status();
    }
    outcome.unwrap();
    assert!(
        !survived,
        "owned master survived after removing its endpoint"
    );
    assert!(!forwarding, "owned forward survived shutdown");
}
