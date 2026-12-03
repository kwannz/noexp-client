//! `SystemSshExecutor` against a real, test-owned OpenSSH server on loopback.
//!
//! Every test starts `/usr/sbin/sshd` through `tests/support/local_sshd.rs` and drives the
//! real `ssh`, `ssh-keyscan` and `ssh-keygen` binaries. Nothing touches `~/.ssh` or a user host.
#![cfg(unix)]

#[path = "../../../tests/support/local_sshd.rs"]
mod local_sshd;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use drivers::ssh::{append_trusted_host_key, control_socket_path_for, scan_host_key};
use drivers::SystemSshExecutor;
use kernel::{AppError, SshDriver, SshHostState};
use local_sshd::LocalSshd;
use tokio::sync::watch;

/// The fixture records the server it started as `[127.0.0.1]:<port> <key>` in `known_hosts`.
fn fixture_port(dir: &Path) -> u16 {
    let known = fs::read_to_string(dir.join("known_hosts")).expect("fixture known_hosts");
    let (_, rest) = known.split_once("]:").expect("bracketed loopback entry");
    rest.split_whitespace()
        .next()
        .expect("port")
        .parse()
        .expect("numeric port")
}

#[tokio::test]
async fn s06_control_master_lifecycle_check_state_disconnect_and_drop_cleanup() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = LocalSshd::start(dir.path());
    let host = server.host();
    // Short directory name: the ControlMaster temp socket path must stay under the Unix limit.
    let sock_dir = dir.path().join("own");
    // A dedicated executor (not a clone of the fixture's) so dropping it runs the cleanup guard.
    let exec = SystemSshExecutor::new(
        "ssh",
        5,
        sock_dir.clone(),
        Some(dir.path().join("ssh_config")),
    );

    assert_eq!(
        exec.check_state(&host).await.expect("initial check_state"),
        SshHostState::Disconnected
    );

    assert_eq!(
        exec.connect(&host).await.expect("connect"),
        SshHostState::Connected
    );
    assert_eq!(
        exec.check_state(&host)
            .await
            .expect("connected check_state"),
        SshHostState::Connected
    );

    let out = exec
        .run_command(
            &host,
            "printf '%s' noexp-s06-over-master",
            Duration::from_secs(5),
            None,
        )
        .await
        .expect("run_command");
    assert_eq!(out.exit_code, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout, "noexp-s06-over-master");

    exec.disconnect(&host).await.expect("disconnect");
    assert_eq!(
        exec.check_state(&host)
            .await
            .expect("disconnected check_state"),
        SshHostState::Disconnected
    );

    exec.connect(&host).await.expect("reconnect");
    let socket = control_socket_path_for(&sock_dir, &host.alias);
    assert!(
        socket.exists(),
        "ControlMaster socket must exist while connected"
    );
    drop(exec);
    assert!(
        !socket.exists(),
        "S-06 Pitfall 3: dropping the executor must close its ControlMaster via ssh -O exit"
    );
    let check = Command::new("ssh")
        .args(["-F"])
        .arg(dir.path().join("ssh_config"))
        .args(["-O", "check", "-S"])
        .arg(&socket)
        .arg("--")
        .arg(&host.alias)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("run ssh -O check");
    assert!(
        !check.success(),
        "no master may answer after the executor was dropped"
    );
}

#[tokio::test]
async fn s07_scans_the_real_host_key_without_touching_known_hosts_and_appends_only_when_called() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _server = LocalSshd::start(dir.path());
    let port = fixture_port(dir.path());
    let known_hosts = dir.path().join("trust").join("known_hosts");

    let scanned = scan_host_key("127.0.0.1", port)
        .await
        .expect("scan loopback host key");

    let expected = Command::new("ssh-keygen")
        .args(["-l", "-E", "sha256", "-f"])
        .arg(dir.path().join("host_ed25519.pub"))
        .output()
        .expect("ssh-keygen -l on the server key");
    assert!(expected.status.success());
    let expected = String::from_utf8(expected.stdout).expect("utf8");
    let expected_fingerprint = expected
        .split_whitespace()
        .nth(1)
        .expect("fingerprint field");
    assert_eq!(scanned.key_type, "ssh-ed25519");
    assert_eq!(scanned.fingerprint, expected_fingerprint);
    assert!(
        !known_hosts.exists(),
        "S-07: scanning MUST NOT modify known_hosts"
    );

    append_trusted_host_key(&known_hosts, &scanned).expect("append trusted host key");
    append_trusted_host_key(&known_hosts, &scanned).expect("idempotent second append");
    let content = fs::read_to_string(&known_hosts).expect("read known_hosts");
    assert_eq!(content.lines().count(), 1, "append must be idempotent");
    let server_key = fs::read_to_string(dir.path().join("host_ed25519.pub")).expect("server key");
    let key_material = server_key.split_whitespace().nth(1).expect("key material");
    assert!(
        content.contains(key_material),
        "stored line must carry the server's key: {content}"
    );
    let mode = fs::metadata(&known_hosts)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "known_hosts must enforce 0600 permissions");
}

#[tokio::test]
async fn r03_cancelling_a_running_remote_sleep_returns_under_one_second() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = LocalSshd::start(dir.path());
    let exec = server.executor();
    let host = server.host();
    exec.connect(&host).await.expect("connect");
    let (cancel_tx, cancel_rx) = watch::channel(false);

    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        cancel_tx.send(true).expect("trigger cancel");
    });

    let started = Instant::now();
    let err = exec
        .run_command(&host, "sleep 30", Duration::from_secs(30), Some(cancel_rx))
        .await
        .expect_err("cancelled sleep command must return Err(Cancelled)");
    let elapsed = started.elapsed();

    assert!(
        matches!(err, AppError::Cancelled(_)),
        "expected AppError::Cancelled, got: {err:?}"
    );
    let err_text = err.to_string();
    assert!(
        err_text.contains("远端命令已停止") && err_text.contains("remote command was stopped"),
        "SSH-01: a cancel that stopped the remote process group must say so, got: {err_text}"
    );
    assert!(
        elapsed < Duration::from_millis(1_200),
        "R-03: cancelling a running SSH command took {elapsed:?} (cancel fired at 200ms, must return within 1s)"
    );
}

/// DRV-02: the master a command opens is closed when the executor drops even when that command
/// exited non-zero; tracking must not depend on the remote command's exit status.
#[tokio::test]
async fn a_master_opened_by_a_failing_command_is_closed_when_the_executor_drops() {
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

    let out = exec
        .run_command(&host, "exit 3", Duration::from_secs(5), None)
        .await
        .expect("run_command");
    assert_eq!(out.exit_code, 3, "stderr: {}", out.stderr);
    let socket = control_socket_path_for(&sock_dir, &host.alias);
    assert!(socket.exists(), "the command opened a persistent master");

    drop(exec);
    let check = Command::new("ssh")
        .args(["-F"])
        .arg(dir.path().join("ssh_config"))
        .args(["-O", "check", "-S"])
        .arg(&socket)
        .arg("--")
        .arg(&host.alias)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("run ssh -O check");
    if check.success() {
        // Leave nothing behind for the next test run before failing.
        let _ = Command::new("ssh")
            .args(["-O", "exit", "-S"])
            .arg(&socket)
            .arg("--")
            .arg(&host.alias)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    assert!(
        !check.success(),
        "the master opened by a failing command still answers after the executor dropped"
    );
    assert!(!socket.exists(), "the master's socket file stays behind");
}
