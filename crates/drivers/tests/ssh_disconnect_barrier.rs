//! 职责：用临时本机 sshd 验证断开返回时端口和主连接均已释放。
//! 边界与依赖：复用真实 OpenSSH fixture，不替换驱动或控制协议。
//! 核心不变量：关闭回执不等于进程退出；无法确认关闭时必须报告失败。
#![cfg(unix)]

#[path = "../../../tests/support/local_sshd.rs"]
mod local_sshd;

use kernel::SshDriver;
use local_sshd::{process_running, LocalSshd};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::time::{Duration, Instant};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn idle_forward_is_closed_before_disconnect_returns() {
    let dir = tempfile::tempdir().unwrap();
    let server = LocalSshd::start(dir.path());
    let exec = server.executor();
    let host = server.host();
    let service = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let remote_port = service.local_addr().unwrap().port();
    for iteration in 0..128 {
        exec.connect(&host).await.unwrap();
        let master = server.master_pid().unwrap();
        let forward = exec.forward_port(&host, 0, remote_port).await.unwrap();
        assert!(TcpStream::connect(("127.0.0.1", forward.local_port)).is_ok());
        exec.disconnect(&host).await.unwrap();
        let still_accepts = TcpStream::connect(("127.0.0.1", forward.local_port)).is_ok();
        let master_running = process_running(master);
        let deadline = Instant::now() + Duration::from_secs(5);
        while process_running(master) {
            assert!(
                Instant::now() < deadline,
                "master {master} survived disconnect"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(
            !still_accepts,
            "iteration {iteration}: forward {} still accepts after disconnect, master {master} running={master_running}",
            forward.local_port
        );
    }
}

struct PausedMaster(u32);
impl Drop for PausedMaster {
    fn drop(&mut self) {
        let _ = Command::new("kill")
            .args(["-CONT", &self.0.to_string()])
            .status();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unresponsive_master_cannot_report_success_or_lose_its_control_socket() {
    let dir = tempfile::tempdir().unwrap();
    let server = LocalSshd::start(dir.path());
    // This separate owner uses the fixture's socket path, so only its own Drop can close it.
    let exec = drivers::SystemSshExecutor::new(
        "ssh",
        5,
        server.executor().socket_dir().to_path_buf(),
        Some(dir.path().join("ssh_config")),
    );
    let host = server.host();
    exec.connect(&host).await.unwrap();
    let service = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let forward = exec
        .forward_port(&host, 0, service.local_addr().unwrap().port())
        .await
        .unwrap();
    let master = server.master_pid().unwrap();
    assert!(Command::new("kill")
        .args(["-STOP", &master.to_string()])
        .status()
        .unwrap()
        .success());
    let paused = PausedMaster(master);
    let result = exec.disconnect(&host).await;
    let kept_socket =
        drivers::ssh::control_socket_path_for(exec.socket_dir(), &host.alias).exists();
    let still_accepts = TcpStream::connect(("127.0.0.1", forward.local_port)).is_ok();
    drop(paused);
    drop(exec);
    let deadline = Instant::now() + Duration::from_secs(5);
    while process_running(master) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let escaped_cleanup = process_running(master);
    if escaped_cleanup {
        assert!(Command::new("kill")
            .args(["-TERM", &master.to_string()])
            .status()
            .unwrap()
            .success());
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while process_running(master) {
        assert!(Instant::now() < deadline, "test master did not terminate");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        still_accepts,
        "the paused real master still owns its listener"
    );
    assert!(
        result.is_err(),
        "disconnect reported success while the actual master and forward remained alive"
    );
    assert!(
        kept_socket,
        "failed disconnect discarded the live master's only control socket"
    );
    assert!(
        !escaped_cleanup,
        "failed disconnect discarded Drop ownership"
    );
}

#[tokio::test]
async fn disconnect_without_a_master_or_with_a_crashed_master_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let server = LocalSshd::start(dir.path());
    let exec = server.executor();
    let host = server.host();
    exec.disconnect(&host).await.unwrap();
    exec.connect(&host).await.unwrap();
    server.kill_master();
    exec.disconnect(&host).await.unwrap();
    exec.disconnect(&host).await.unwrap();
    assert!(!drivers::ssh::control_socket_path_for(exec.socket_dir(), &host.alias).exists());
}
