//! INFRA-06: a driver child that started its own children is stopped with its whole tree.
//!
//! The agent-desktop peer here is a real shell executable that starts a long-running
//! grandchild, records the grandchild's pid, and then waits. Before INFRA-06 only the direct
//! child was killed on timeout or cancel and the grandchild kept running.
#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use drivers::{AgentDesktopConfig, AgentDesktopDriver};
use kernel::{ComputerAction, ComputerActionRequest, ComputerDriver, ComputerSnapshotRequest};
use tempfile::tempdir;

/// A peer that forks `sleep 60`, writes its pid to `pid_file`, and waits for it.
fn write_forking_peer(dir: &Path, pid_file: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("agent-desktop-forking.sh");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\nsleep 60 &\necho $! > '{}'\nwait\n",
            pid_file.display()
        ),
    )
    .expect("write peer");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod");
    script
}

fn alive(pid: i32) -> bool {
    // Signal 0 checks existence; ESRCH means the process is gone.
    let status = std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .expect("run kill -0");
    status.success()
}

async fn read_pid(pid_file: &Path) -> i32 {
    let started = Instant::now();
    loop {
        if let Ok(text) = fs::read_to_string(pid_file) {
            if let Ok(pid) = text.trim().parse() {
                return pid;
            }
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "peer never wrote the grandchild pid"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Polls until `pid` is gone; on failure kills it so the test leaves nothing behind.
async fn assert_gone(pid: i32, what: &str) {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(3) {
        if !alive(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let cleanup = std::process::Command::new("kill")
        .args(["-9", &pid.to_string()])
        .status();
    panic!("grandchild {pid} survived {what} (cleanup: {cleanup:?})");
}

fn driver_for(script: PathBuf) -> AgentDesktopDriver {
    AgentDesktopDriver::new(AgentDesktopConfig {
        binary_path: Some(script),
        session_id: None,
        timeout_ms: 30_000,
        disable_auto_discovery: true,
    })
}

#[tokio::test]
async fn timed_out_driver_child_leaves_no_grandchild() {
    let dir = tempdir().expect("tempdir");
    let pid_file = dir.path().join("grandchild.pid");
    let driver = driver_for(write_forking_peer(dir.path(), &pid_file));

    let err = driver
        .snapshot(&ComputerSnapshotRequest {
            timeout_ms: Some(500),
            ..ComputerSnapshotRequest::default()
        })
        .await
        .expect_err("a peer that never answers must time out");
    assert_eq!(err.code(), "CMP-057", "{err}");

    let pid = read_pid(&pid_file).await;
    assert_gone(pid, "the timeout").await;
}

#[tokio::test]
async fn cancelled_driver_child_leaves_no_grandchild() {
    let dir = tempdir().expect("tempdir");
    let pid_file = dir.path().join("grandchild.pid");
    let driver = Arc::new(driver_for(write_forking_peer(dir.path(), &pid_file)));

    let running = {
        let driver = Arc::clone(&driver);
        tokio::spawn(async move { driver.snapshot(&ComputerSnapshotRequest::default()).await })
    };
    let pid = read_pid(&pid_file).await;
    assert!(
        driver.cancel_active().await.expect("cancel"),
        "a call was active"
    );
    let err = running
        .await
        .expect("join")
        .expect_err("a cancelled call must fail");
    assert!(err.to_string().contains("cancelled"), "{err}");
    assert_gone(pid, "the cancellation").await;
}

/// agent-desktop may answer `type --stdin` and exit 0 without reading all of its stdin; the
/// broken pipe left behind is logged, the call succeeds (as before INFRA-06).
#[tokio::test]
async fn a_peer_that_exits_without_reading_stdin_still_succeeds() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempdir().expect("tempdir");
    let script = dir.path().join("agent-desktop-no-stdin.sh");
    fs::write(
        &script,
        "#!/bin/sh\nprintf '%s\\n' '{\"version\":\"2.6\",\"ok\":true,\"command\":\"type\",\"data\":{}}'\nexit 0\n",
    )
    .expect("write peer");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod");
    let driver = driver_for(script);

    let result = driver
        .execute_action(&ComputerActionRequest {
            action: ComputerAction::Type {
                target_ref: "@s1:e1".to_string(),
                // Far beyond a pipe buffer: the write must hit the closed pipe.
                text: "x".repeat(1024 * 1024),
            },
            app: None,
            window_id: None,
            window_title: None,
            target_label: None,
            headed: false,
            verify_effect: false,
            timeout_ms: Some(10_000),
        })
        .await
        .expect("a peer that exits 0 without reading stdin is not a failure");
    assert!(result.ok);
}
