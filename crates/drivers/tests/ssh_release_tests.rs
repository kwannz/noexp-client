//! SSH-01: cancel, disconnect and executor close stop the remote command's whole process group
//! and close forwards. The remote is a temporary loopback sshd, so `ps` on this machine sees
//! the remote processes.
#![cfg(unix)]

#[path = "../../../tests/support/local_sshd.rs"]
mod local_sshd;

use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use drivers::ssh::control_socket_path_for;
use drivers::SystemSshExecutor;
use kernel::{AppError, SshDriver};
use local_sshd::{kill_matching, pids_matching, unrecorded_sleep, LocalSshd};
use tokio::sync::watch;

/// A `sleep` whose argument is unique to this test, so `ps` finds only its processes.
fn marked_sleep(tag: u32) -> (String, String) {
    let marker = format!("6000.{}{tag}", std::process::id());
    (format!("sleep {marker}; echo never"), marker)
}

async fn wait_until(what: &str, within: Duration, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + within;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_a_remote_command_stops_its_remote_process_group() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = LocalSshd::start(dir.path());
    let exec = server.executor();
    let host = server.host();
    exec.connect(&host).await.expect("connect");
    let (command, marker) = marked_sleep(1);
    let (cancel_tx, cancel_rx) = watch::channel(false);
    let run = {
        let exec = exec.clone();
        let host = host.clone();
        tokio::spawn(async move {
            exec.run_command(&host, &command, Duration::from_secs(60), Some(cancel_rx))
                .await
        })
    };
    wait_until("the remote sleep to start", Duration::from_secs(5), || {
        pids_matching(&marker).len() >= 2
    })
    .await;

    let cancelled_at = Instant::now();
    cancel_tx.send(true).expect("cancel");
    let err = run.await.expect("join").expect_err("cancelled");
    assert!(
        cancelled_at.elapsed() < Duration::from_secs(1),
        "R-03: cancel took {:?}",
        cancelled_at.elapsed()
    );
    assert!(
        matches!(err, AppError::Cancelled(ref text) if text.contains("remote command was stopped")),
        "{err:?}"
    );
    assert!(
        pids_matching(&marker).is_empty(),
        "remote processes left: {:?}",
        pids_matching(&marker)
    );
    exec.disconnect(&host).await.expect("disconnect");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disconnect_stops_running_remote_commands_and_closes_forwards() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = LocalSshd::start(dir.path());
    let exec = server.executor();
    let host = server.host();
    exec.connect(&host).await.expect("connect");
    let service = TcpListener::bind(("127.0.0.1", 0)).expect("service");
    let service_port = service.local_addr().expect("addr").port();
    let local = TcpListener::bind(("127.0.0.1", 0))
        .expect("probe")
        .local_addr()
        .expect("addr")
        .port();
    let forward = exec
        .forward_port(&host, local, service_port)
        .await
        .expect("forward");
    assert!(
        TcpStream::connect(("127.0.0.1", forward.local_port)).is_ok(),
        "forward listens"
    );

    let (command, marker) = marked_sleep(2);
    let run = {
        let exec = exec.clone();
        let host = host.clone();
        tokio::spawn(async move {
            exec.run_command(&host, &command, Duration::from_secs(60), None)
                .await
        })
    };
    wait_until("the remote sleep to start", Duration::from_secs(5), || {
        pids_matching(&marker).len() >= 2
    })
    .await;

    exec.disconnect(&host).await.expect("disconnect");
    let out = tokio::time::timeout(Duration::from_secs(5), run)
        .await
        .expect("command returns")
        .expect("join");
    assert!(
        out.map(|o| o.exit_code != 0).unwrap_or(true),
        "the stopped command must not report success"
    );
    assert!(
        pids_matching(&marker).is_empty(),
        "remote processes left: {:?}",
        pids_matching(&marker)
    );
    assert!(server.master_pid().is_none(), "the master must be gone");
    assert!(
        TcpStream::connect(("127.0.0.1", forward.local_port)).is_err(),
        "the forward must be closed"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_the_executor_stops_remote_commands_and_the_master() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = LocalSshd::start(dir.path());
    let host = server.host();
    let sock_dir = dir.path().join("own");
    let exec = SystemSshExecutor::new(
        "ssh",
        5,
        sock_dir.clone(),
        Some(dir.path().join("ssh_config")),
    );
    exec.connect(&host).await.expect("connect");
    let (command, marker) = marked_sleep(3);
    let run = {
        let exec = exec.clone();
        let host = host.clone();
        tokio::spawn(async move {
            exec.run_command(&host, &command, Duration::from_secs(60), None)
                .await
        })
    };
    wait_until("the remote sleep to start", Duration::from_secs(5), || {
        pids_matching(&marker).len() >= 2
    })
    .await;

    // App close: running command tasks are dropped, then the executor itself.
    run.abort();
    assert!(run.await.expect_err("aborted").is_cancelled());
    drop(exec);
    assert!(
        pids_matching(&marker).is_empty(),
        "remote processes left: {:?}",
        pids_matching(&marker)
    );
    assert!(
        !control_socket_path_for(&sock_dir, &host.alias).exists(),
        "the master socket must be gone"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disconnect_reports_remote_commands_it_could_not_confirm_stopped() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = LocalSshd::start(dir.path());
    let exec = server.executor();
    let host = server.host();
    exec.connect(&host).await.expect("connect");
    // The stop on disconnect cannot find the command's process group, so it cannot confirm it.
    let marker = format!("6000.{}4", std::process::id());
    let command = unrecorded_sleep(&marker);
    let run = {
        let exec = exec.clone();
        let host = host.clone();
        tokio::spawn(async move {
            exec.run_command(&host, &command, Duration::from_secs(60), None)
                .await
        })
    };
    wait_until("the remote sleep to start", Duration::from_secs(5), || {
        pids_matching(&marker).len() >= 2
    })
    .await;

    let result = exec.disconnect(&host).await;
    // The remote processes are on this machine; end them before asserting so a failure leaves none.
    kill_matching(&marker);
    let _ = tokio::time::timeout(Duration::from_secs(5), run).await;
    let err = result.expect_err("an unconfirmed stop must be reported");
    assert_eq!(err.code(), "SSH-033", "{err}");
    assert!(err.to_string().contains("may still be running"), "{err}");
    assert!(
        server.master_pid().is_none(),
        "the master must still be closed"
    );
}
