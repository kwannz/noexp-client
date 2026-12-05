//! 职责：验证真实 SSH 连接重建、端口转发与关闭失败的运行态报告。
//! 边界与依赖：SshManager 使用临时本机 sshd、真实驱动和 SQLite，不替换协议或对象。
//! 核心不变量：转发传输真实字节；未确认本地关闭时不声称已停止，保留可重试状态。

#[path = "../../../../../tests/support/local_sshd.rs"]
mod local_sshd;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kernel::{RunEvent, SshDriver, SshHostState, SshHostSummary, Store};
use local_sshd::{kill_matching, pids_matching, unrecorded_sleep, LocalSshd};
use store::SqliteStore;

use super::SshManager;
use crate::tools::ssh_reconnect::SSH_RECONNECTING_ERROR_MESSAGE;

struct Resume(u32);
impl Drop for Resume {
    fn drop(&mut self) {
        let _ = std::process::Command::new("kill")
            .args(["-CONT", &self.0.to_string()])
            .status();
    }
}

/// A loopback echo server standing in for a service on the remote host (the remote is this machine).
fn start_echo_service() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind echo service");
    let port = listener.local_addr().expect("echo addr").port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            std::thread::spawn(move || {
                let mut buf = [0_u8; 256];
                while let Ok(n) = stream.read(&mut buf) {
                    if n == 0 || stream.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
            });
        }
    });
    port
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_local_disconnect_preserves_forward_state_and_reports_failure() {
    let dir = tempfile::tempdir().unwrap();
    let server = LocalSshd::start(dir.path());
    let store = Arc::new(
        SqliteStore::open_with_secret_mode(
            dir.path().join("app.db"),
            store::SecretBackendMode::File,
        )
        .unwrap(),
    );
    let emitted = Arc::new(std::sync::Mutex::new(Vec::<SshHostSummary>::new()));
    let updates = Arc::clone(&emitted);
    let mgr = SshManager::new(store, Arc::new(server.executor())).with_status_sink(Arc::new(
        move |event: RunEvent| {
            if let RunEvent::SshStatusUpdated(summary) = event {
                updates.lock().unwrap().push(summary);
            }
        },
    ));
    let host = mgr.save_profile(&server.host()).await.unwrap();
    mgr.connect_profile(&host.id, true).await.unwrap();
    let service = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let active = mgr
        .add_port_forward(&host.id, 0, service.local_addr().unwrap().port())
        .await
        .unwrap();
    let master = server.master_pid().unwrap();
    assert!(std::process::Command::new("kill")
        .args(["-STOP", &master.to_string()])
        .status()
        .unwrap()
        .success());
    let paused = Resume(master);
    let result = mgr.disconnect_profile(&host.id).await;
    let report = emitted.lock().unwrap().last().cloned().unwrap();
    let still_accepts = TcpStream::connect(("127.0.0.1", active.forwards[0].local_port)).is_ok();
    let deleted = mgr.delete_profile(&host.id).await;
    let retained = mgr.get_profile(&host.id).await.is_ok();
    drop(paused);
    server.executor().disconnect(&server.host()).await.unwrap();
    assert!(result.is_err());
    assert!(still_accepts);
    assert!(
        deleted.is_err(),
        "deletion discarded the live SSH connection after failed cleanup"
    );
    assert!(retained, "failed deletion removed the saved host");
    assert_eq!(report.state, SshHostState::Failed);
    assert_eq!(report.forwards, active.forwards);
    assert!(report.last_error.is_some());
    assert!(TcpStream::connect(("127.0.0.1", active.forwards[0].local_port)).is_err());
    assert!(mgr.delete_profile(&host.id).await.unwrap());
}

fn free_port() -> u16 {
    TcpListener::bind(("127.0.0.1", 0))
        .expect("bind")
        .local_addr()
        .expect("addr")
        .port()
}

fn echo_through(port: u16, payload: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.write_all(payload)?;
    let mut got = vec![0_u8; payload.len()];
    stream.read_exact(&mut got)?;
    Ok(got)
}

async fn wait_for_state(
    mgr: &SshManager,
    id: &str,
    want: SshHostState,
    within: Duration,
) -> SshHostSummary {
    let deadline = Instant::now() + within;
    loop {
        let summary = mgr.get_profile(id).await.expect("get profile");
        if summary.state == want {
            return summary;
        }
        assert!(
            Instant::now() < deadline,
            "expected {want:?}, still {:?} ({:?})",
            summary.state,
            summary.last_error
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn killed_master_reconnects_with_backoff_restores_forwards_and_stops_after_the_limit() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut server = LocalSshd::start(dir.path());
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().expect("store"));
    let driver: Arc<dyn SshDriver> = Arc::new(server.executor());
    let mgr = SshManager::new(Arc::clone(&store), driver).with_reconnect_timing(
        Duration::from_millis(200),
        Duration::from_millis(800),
        Duration::from_secs(4),
    );
    let host = mgr.save_profile(&server.host()).await.expect("save host");
    assert_eq!(
        mgr.connect_profile(&host.id, true)
            .await
            .expect("connect")
            .state,
        SshHostState::Connected
    );

    let service = start_echo_service();
    let local = free_port();
    let with_forward = mgr
        .add_port_forward(&host.id, local, service)
        .await
        .expect("add forward");
    assert_eq!(with_forward.forwards.len(), 1);
    let local = with_forward.forwards[0].local_port;
    assert_eq!(
        echo_through(local, b"before").expect("forward carries bytes"),
        b"before"
    );

    // The network drops: sshd refuses new connections and the master dies.
    server.stop_server();
    let killed = server.kill_master();
    assert!(
        echo_through(local, b"x").is_err(),
        "the forward must be gone with master {killed}"
    );

    let err = mgr
        .execute_command_for_conversation(None, &host.id, "echo hi", 4096, None)
        .await
        .expect_err("tool call while the master is dead");
    assert_eq!(err.code(), "SSH-024", "{err}");
    assert!(
        err.to_string().contains(SSH_RECONNECTING_ERROR_MESSAGE),
        "{err}"
    );
    let again = mgr
        .add_port_forward(&host.id, free_port(), service)
        .await
        .expect_err("forward while reconnecting");
    assert!(
        again.to_string().contains(SSH_RECONNECTING_ERROR_MESSAGE),
        "{again}"
    );

    // Attempts keep failing while sshd is down and the attempt counter advances.
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let summary = mgr.get_profile(&host.id).await.expect("profile");
        assert_eq!(summary.state, SshHostState::Reconnecting);
        if summary.reconnect_attempt.unwrap_or(0) >= 2 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "reconnect attempts did not advance: {summary:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // sshd returns: the manager reconnects by itself and restores the forward.
    server.start_server();
    let back = wait_for_state(
        &mgr,
        &host.id,
        SshHostState::Connected,
        Duration::from_secs(5),
    )
    .await;
    assert_eq!(back.forwards.len(), 1, "{back:?}");
    assert_eq!(
        echo_through(back.forwards[0].local_port, b"after").expect("restored forward"),
        b"after"
    );
    let out = mgr
        .execute_command_for_conversation(None, &host.id, "printf reconnected", 4096, None)
        .await
        .expect("command after reconnect");
    assert_eq!(out.stdout, "reconnected");

    // sshd stays down past the limit: the manager stops retrying and waits for the user.
    server.stop_server();
    server.kill_master();
    let err = mgr
        .execute_command_for_conversation(None, &host.id, "echo hi", 4096, None)
        .await
        .expect_err("dead master again");
    assert_eq!(err.code(), "SSH-024");
    let failed = wait_for_state(&mgr, &host.id, SshHostState::Failed, Duration::from_secs(8)).await;
    assert!(
        failed
            .last_error
            .as_deref()
            .is_some_and(|e| e.contains("retry manually")),
        "{failed:?}"
    );
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    assert_eq!(
        mgr.get_profile(&host.id).await.expect("profile").state,
        SshHostState::Failed,
        "no retry after the limit"
    );

    // Manual retry after sshd returns reconnects and restores the forward again.
    server.start_server();
    let manual = mgr
        .connect_profile(&host.id, true)
        .await
        .expect("manual retry");
    assert_eq!(manual.state, SshHostState::Connected);
    assert_eq!(manual.forwards.len(), 1);
    assert_eq!(
        echo_through(manual.forwards[0].local_port, b"manual").expect("forward after manual retry"),
        b"manual"
    );
    mgr.disconnect_profile(&host.id).await.expect("disconnect");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopped_and_failed_hosts_are_distinct_states_that_refuse_tool_calls_until_connected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut server = LocalSshd::start(dir.path());
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().expect("store"));
    let mgr = SshManager::new(Arc::clone(&store), Arc::new(server.executor()));
    let host = mgr.save_profile(&server.host()).await.expect("save host");
    assert_eq!(
        host.state,
        SshHostState::Disconnected,
        "never connected: offline"
    );

    mgr.connect_profile(&host.id, true).await.expect("connect");
    let stopped = mgr.disconnect_profile(&host.id).await.expect("disconnect");
    assert_eq!(stopped.state, SshHostState::Stopped);
    assert_eq!(
        mgr.get_profile(&host.id).await.expect("profile").state,
        SshHostState::Stopped
    );
    assert_eq!(
        mgr.list_profiles().await.expect("list")[0].state,
        SshHostState::Stopped
    );
    let err = mgr
        .execute_command_for_conversation(None, &host.id, "echo hi", 4096, None)
        .await
        .expect_err("a stopped host must not reconnect behind the user's back");
    assert_eq!(err.code(), "SSH-034", "{err}");
    assert!(
        server.master_pid().is_none(),
        "no master may be opened for a stopped host"
    );

    // A failed connection is Failed, and stays refused after sshd returns until a manual connect.
    server.stop_server();
    assert!(mgr.connect_profile(&host.id, true).await.is_err());
    assert_eq!(
        mgr.get_profile(&host.id).await.expect("profile").state,
        SshHostState::Failed
    );
    server.start_server();
    let err = mgr
        .execute_command_for_conversation(None, &host.id, "echo hi", 4096, None)
        .await
        .expect_err("a failed host waits for a manual retry");
    assert_eq!(err.code(), "SSH-034", "{err}");
    assert!(server.master_pid().is_none());

    assert_eq!(
        mgr.connect_profile(&host.id, true)
            .await
            .expect("manual connect")
            .state,
        SshHostState::Connected
    );
    let out = mgr
        .execute_command_for_conversation(None, &host.id, "printf ok", 4096, None)
        .await
        .expect("command after manual connect");
    assert_eq!(out.stdout, "ok");
    mgr.disconnect_profile(&host.id).await.expect("disconnect");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disconnect_that_cannot_confirm_remote_commands_stopped_tells_the_user() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = LocalSshd::start(dir.path());
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().expect("store"));
    let driver: Arc<dyn SshDriver> = Arc::new(server.executor());
    let emitted = Arc::new(std::sync::Mutex::new(Vec::<SshHostSummary>::new()));
    let sink = {
        let emitted = Arc::clone(&emitted);
        move |event: RunEvent| {
            if let RunEvent::SshStatusUpdated(summary) = event {
                emitted.lock().unwrap().push(summary);
            }
        }
    };
    let mgr =
        SshManager::new(Arc::clone(&store), Arc::clone(&driver)).with_status_sink(Arc::new(sink));
    let host = mgr.save_profile(&server.host()).await.expect("save host");
    mgr.connect_profile(&host.id, true).await.expect("connect");
    let marker = format!("6000.{}5", std::process::id());
    let run = {
        let (driver, cfg, command) = (
            Arc::clone(&driver),
            store.get_ssh_profile(&host.id).expect("cfg"),
            unrecorded_sleep(&marker),
        );
        tokio::spawn(async move {
            driver
                .run_command(&cfg, &command, Duration::from_secs(60), None)
                .await
        })
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while pids_matching(&marker).len() < 2 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let result = mgr.disconnect_profile(&host.id).await;
    kill_matching(&marker);
    let _ = tokio::time::timeout(Duration::from_secs(5), run).await;
    let err = result.expect_err("an unconfirmed remote stop must reach the user");
    assert_eq!(err.code(), "SSH-033", "{err}");
    assert!(err.to_string().contains("may still be running"), "{err}");
    let last = emitted
        .lock()
        .unwrap()
        .last()
        .cloned()
        .expect("a status update");
    assert_eq!(last.state, SshHostState::Stopped);
    assert!(
        last.last_error
            .as_deref()
            .is_some_and(|e| e.contains("may still be running")),
        "{last:?}"
    );
    assert!(
        server.master_pid().is_none(),
        "the connection is still closed"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn delete_serializes_explicit_connect_and_forward_before_removing_the_profile() {
    let dir = tempfile::tempdir().unwrap();
    let server = LocalSshd::start(dir.path());
    let store: Arc<dyn Store> = Arc::new(
        SqliteStore::open_with_secret_mode(
            dir.path().join("app.db"),
            store::SecretBackendMode::File,
        )
        .unwrap(),
    );
    let mgr = SshManager::new(Arc::clone(&store), Arc::new(server.executor()));
    let host = mgr.save_profile(&server.host()).await.unwrap();
    mgr.connect_profile(&host.id, true).await.unwrap();
    let master = server.master_pid().unwrap();
    assert!(std::process::Command::new("kill")
        .args(["-STOP", &master.to_string()])
        .status()
        .unwrap()
        .success());
    let paused = Resume(master);
    let deleting = {
        let mgr = mgr.clone();
        let id = host.id.clone();
        tokio::spawn(async move { mgr.delete_profile(&id).await })
    };
    let deadline = Instant::now() + Duration::from_secs(1);
    while mgr.runtime.snapshot(&host.id).state.to_host_state() != SshHostState::Stopped {
        assert!(Instant::now() < deadline, "deletion did not begin cleanup");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let connecting = {
        let mgr = mgr.clone();
        let id = host.id.clone();
        tokio::spawn(async move { mgr.connect_profile(&id, false).await })
    };
    let forwarding = {
        let mgr = mgr.clone();
        let id = host.id.clone();
        tokio::spawn(async move { mgr.add_port_forward(&id, 0, 9).await })
    };
    let commanding = {
        let mgr = mgr.clone();
        let id = host.id.clone();
        tokio::spawn(async move {
            mgr.execute_command_for_conversation(None, &id, "printf late", 100, None)
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(75)).await;
    let unchanged_during_cleanup = store.get_ssh_profile(&host.id).unwrap().read_only_mode;
    drop(paused);
    let deleted = deleting.await.unwrap();
    let connected = connecting.await.unwrap();
    let forwarded = forwarding.await.unwrap();
    let commanded = commanding.await.unwrap();
    let leftover_master = server.master_pid();
    // Capture the real outcome before fixture cleanup, including any replacement master.
    let cleanup = server.executor().disconnect(&server.host()).await;
    assert!(cleanup.is_ok(), "cleanup: {cleanup:?}");
    assert!(unchanged_during_cleanup, "Connect changed the profile while Delete owned cleanup: deleted={deleted:?}, connected={connected:?}, forwarded={forwarded:?}, leftover={leftover_master:?}");
    assert!(deleted.unwrap());
    assert!(
        matches!(connected, Err(kernel::AppError::NotFound(_))),
        "{connected:?}"
    );
    assert!(
        matches!(forwarded, Err(kernel::AppError::NotFound(_))),
        "{forwarded:?}"
    );
    assert!(
        matches!(commanded, Err(kernel::AppError::NotFound(_))),
        "{commanded:?}"
    );
    assert!(leftover_master.is_none(), "deleted host left a live master");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn delete_cancels_parallel_commands_and_awaits_their_actual_remote_exit() {
    let dir = tempfile::tempdir().unwrap();
    let server = LocalSshd::start(dir.path());
    let store: Arc<dyn Store> = Arc::new(
        SqliteStore::open_with_secret_mode(
            dir.path().join("app.db"),
            store::SecretBackendMode::File,
        )
        .unwrap(),
    );
    let mgr = SshManager::new(store, Arc::new(server.executor()));
    let host = mgr.save_profile(&server.host()).await.unwrap();
    mgr.connect_profile(&host.id, true).await.unwrap();
    let mut runs = Vec::new();
    let mut pidfiles = Vec::new();
    for index in 0..2 {
        let pidfile = dir.path().join(format!("running-{index}.pid"));
        let command = format!("echo $$ > '{}'; exec sleep 60", pidfile.display());
        pidfiles.push(pidfile);
        let (mgr, id) = (mgr.clone(), host.id.clone());
        runs.push(tokio::spawn(async move {
            mgr.execute_command_for_conversation(None, &id, &command, 100, None)
                .await
        }));
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while !pidfiles.iter().all(|file| file.exists()) {
        assert!(
            Instant::now() < deadline,
            "commands could not run concurrently"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let pids: Vec<u32> = pidfiles
        .iter()
        .map(|file| {
            std::fs::read_to_string(file)
                .unwrap()
                .trim()
                .parse()
                .unwrap()
        })
        .collect();
    assert!(pids.iter().all(|pid| local_sshd::process_running(*pid)));
    assert!(
        tokio::time::timeout(Duration::from_secs(4), mgr.delete_profile(&host.id))
            .await
            .unwrap()
            .unwrap()
    );
    let mut outcomes = Vec::new();
    for run in runs {
        outcomes.push(
            tokio::time::timeout(Duration::from_secs(1), run)
                .await
                .unwrap()
                .unwrap(),
        );
    }
    assert!(
        pids.iter().all(|pid| !local_sshd::process_running(*pid)),
        "delete returned before remote processes exited"
    );
    assert!(server.master_pid().is_none());
    assert!(
        outcomes
            .iter()
            .all(|outcome| matches!(outcome, Err(kernel::AppError::Cancelled(_)))),
        "Delete did not cancel the active commands: {outcomes:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn aborted_command_waiter_is_drained_before_disconnect() {
    let dir = tempfile::tempdir().unwrap();
    let server = LocalSshd::start(dir.path());
    let store: Arc<dyn Store> = Arc::new(
        SqliteStore::open_with_secret_mode(
            dir.path().join("app.db"),
            store::SecretBackendMode::File,
        )
        .unwrap(),
    );
    let mgr = SshManager::new(store, Arc::new(server.executor()));
    let host = mgr.save_profile(&server.host()).await.unwrap();
    mgr.connect_profile(&host.id, true).await.unwrap();
    let pidfile = dir.path().join("aborted.pid");
    let command = format!("echo $$ > '{}'; exec sleep 60", pidfile.display());
    let run = {
        let (mgr, id) = (mgr.clone(), host.id.clone());
        tokio::spawn(async move {
            mgr.execute_command_for_conversation(None, &id, &command, 100, None)
                .await
        })
    };
    let deadline = Instant::now() + Duration::from_secs(3);
    while !pidfile.exists() {
        assert!(Instant::now() < deadline, "remote command did not start");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let pid: u32 = std::fs::read_to_string(pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(local_sshd::process_running(pid));
    run.abort();
    assert!(run.await.unwrap_err().is_cancelled());
    let master = server.master_pid().unwrap();
    assert!(std::process::Command::new("kill")
        .args(["-STOP", &master.to_string()])
        .status()
        .unwrap()
        .success());
    let paused = Resume(master);
    let failed = mgr.disconnect_profile(&host.id).await.unwrap_err();
    assert_ne!(
        failed.code(),
        "SSH-033",
        "local shutdown is still unconfirmed"
    );
    drop(paused);
    let result = mgr.disconnect_profile(&host.id).await;
    assert_eq!(
        result.unwrap_err().code(),
        "SSH-033",
        "dropped callers cannot confirm remote completion"
    );
    assert!(!local_sshd::process_running(pid));
    assert!(server.master_pid().is_none());
}
