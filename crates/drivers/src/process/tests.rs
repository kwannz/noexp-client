//! INFRA-06: the process boundary against real children (`/bin/sh`, `sleep`, `head`, `cat`).
#![cfg(unix)]

use std::path::Path;
use std::time::{Duration, Instant};

use tokio::sync::watch;

use super::*;

/// `sh -c` script that starts `sleep 60` in the background, records its pid, then waits.
fn forking_spec(pid_file: &Path) -> ProcessSpec {
    ProcessSpec::new("/bin/sh")
        .arg("-c")
        .arg("sleep 60 & echo $! > \"$1\"; wait")
        .arg("sh")
        .arg(pid_file)
}

fn pid(raw: i32) -> rustix::process::Pid {
    rustix::process::Pid::from_raw(raw).expect("positive pid")
}

fn alive(raw: i32) -> bool {
    rustix::process::test_kill_process(pid(raw)).is_ok()
}

fn read_pid(pid_file: &Path) -> i32 {
    let started = Instant::now();
    loop {
        if let Some(pid) = std::fs::read_to_string(pid_file)
            .ok()
            .and_then(|t| t.trim().parse().ok())
        {
            return pid;
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "no grandchild pid"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Waits for `raw` to disappear; kills it on failure so nothing outlives the test.
fn assert_gone(raw: i32, what: &str) {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(3) {
        if !alive(raw) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let cleanup = rustix::process::kill_process(pid(raw), rustix::process::Signal::KILL);
    panic!("grandchild {raw} survived {what} (cleanup: {cleanup:?})");
}

#[tokio::test]
async fn timeout_kills_the_grandchild_too() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pid_file = dir.path().join("pid");
    let err = run(
        forking_spec(&pid_file),
        RunLimits::new(Some(Duration::from_millis(300))),
    )
    .await
    .expect_err("must time out");
    assert_eq!(err.code(), "PRC-002", "{err}");
    assert_gone(read_pid(&pid_file), "a timeout");
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_kills_the_grandchild_too() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pid_file = dir.path().join("pid");
    let (tx, rx) = watch::channel(false);
    let task = tokio::spawn(run(
        forking_spec(&pid_file),
        RunLimits::new(None).cancel_on(Some(rx)),
    ));
    let grandchild = read_pid(&pid_file);
    tx.send(true).expect("send cancel");
    let err = task.await.expect("join").expect_err("must be cancelled");
    assert_eq!(err.code(), "PRC-003", "{err}");
    assert_gone(grandchild, "a cancel");
}

#[tokio::test]
async fn dropping_a_running_child_kills_its_tree() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pid_file = dir.path().join("pid");
    let child = spawn(forking_spec(&pid_file)).expect("spawn");
    let grandchild = read_pid(&pid_file);
    drop(child);
    assert_gone(grandchild, "dropping the handle");
}

#[test]
fn blocking_timeout_kills_the_grandchild_too() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pid_file = dir.path().join("pid");
    let err = run_blocking(forking_spec(&pid_file), Some(Duration::from_millis(300)))
        .expect_err("must time out");
    assert_eq!(err.code(), "PRC-002", "{err}");
    assert_gone(read_pid(&pid_file), "a blocking timeout");
}

#[tokio::test]
async fn oversized_output_is_capped_and_flagged() {
    let spec = ProcessSpec::new("/bin/sh")
        .arg("-c")
        .arg("head -c 200000 /dev/zero; printf small >&2");
    let out = run(
        spec,
        RunLimits::new(Some(Duration::from_secs(10))).max_output_bytes(1024),
    )
    .await
    .expect("run");
    assert!(out.status.success());
    assert_eq!(out.stdout.bytes.len(), 1024);
    assert_eq!(out.stdout.total_bytes, 200_000);
    assert!(out.stdout.truncated, "stdout went over the cap");
    assert_eq!(out.stderr.bytes, b"small");
    assert!(!out.stderr.truncated);
    let err = out
        .into_output()
        .expect_err("a capped output is not complete");
    assert_eq!(err.code(), "PRC-005", "{err}");
}

#[tokio::test]
async fn stdin_bytes_reach_the_child_and_a_normal_exit_keeps_background_work() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pid_file = dir.path().join("pid");
    let spec = ProcessSpec::new("/bin/sh")
        .arg("-c")
        .arg("sleep 60 >/dev/null 2>&1 & echo $! > \"$1\"; cat")
        .arg("sh")
        .arg(&pid_file)
        .stdin_bytes(b"hello".to_vec());
    let out = run(spec, RunLimits::new(Some(Duration::from_secs(10))))
        .await
        .expect("run")
        .into_output()
        .expect("complete");
    assert_eq!(out.stdout, b"hello");
    let background = read_pid(&pid_file);
    assert!(
        alive(background),
        "work the child left running on purpose survives a normal exit"
    );
    rustix::process::kill_process(pid(background), rustix::process::Signal::KILL).expect("cleanup");
}

#[tokio::test]
async fn a_missing_program_fails_with_the_spawn_code() {
    let err = run(
        ProcessSpec::new("/nonexistent/noexp-infra-06"),
        RunLimits::new(None),
    )
    .await
    .expect_err("no such program");
    assert_eq!(err.code(), "PRC-001", "{err}");
    assert_eq!(AppError::from(err).code(), "PRC-001");
}

/// 1 MiB is far beyond any pipe buffer, so a child that never reads makes the write fail.
const UNREAD_STDIN_BYTES: usize = 1024 * 1024;

/// A real child that exits 0 at once without reading stdin, after printing `done`.
fn exits_without_reading_stdin() -> ProcessSpec {
    ProcessSpec::new("/bin/sh")
        .args(["-c", "printf done; exit 0"])
        .stdin_bytes(vec![b'x'; UNREAD_STDIN_BYTES])
}

#[tokio::test]
async fn a_successful_child_that_stops_reading_stdin_is_not_a_failure() {
    let out = output(
        exits_without_reading_stdin(),
        RunLimits::new(Some(Duration::from_secs(10))),
    )
    .await
    .expect("a broken pipe after a successful exit is only logged");
    assert!(out.status.success());
    assert_eq!(out.stdout, b"done");
}

#[test]
fn a_successful_child_that_stops_reading_stdin_is_not_a_failure_blocking() {
    let out = run_blocking(exits_without_reading_stdin(), Some(Duration::from_secs(10)))
        .expect("a broken pipe after a successful exit is only logged")
        .into_output()
        .expect("complete");
    assert!(out.status.success());
    assert_eq!(out.stdout, b"done");
}

#[test]
fn a_stdin_writer_still_blocked_after_exit_is_reported_not_dropped() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pid_file = dir.path().join("pid");
    // The child exits 0 at once, but a background process keeps the stdin read end open
    // without reading, so the 1 MiB write stays blocked past the drain grace.
    let spec = ProcessSpec::new("/bin/sh")
        .arg("-c")
        // dash redirects fd 0 for asynchronous commands before applying their redirections.
        // Preserve the actual input pipe on fd 3 so both dash and bash keep it open.
        .arg("exec 3<&0; sleep 5 <&3 >/dev/null 2>&1 & echo $! > \"$1\"; exit 0")
        .arg("sh")
        .arg(&pid_file)
        .stdin_bytes(vec![b'x'; UNREAD_STDIN_BYTES]);
    let result = run_blocking(spec, Some(Duration::from_secs(10)));
    let holder = read_pid(&pid_file);
    let cleanup = rustix::process::kill_process(pid(holder), rustix::process::Signal::KILL);
    let err = result.expect_err("a blocked stdin write is reported");
    assert_eq!(err.code(), "PRC-004", "{err}");
    assert!(err.to_string().contains("writing stdin"), "{err}");
    cleanup.expect("stop the process holding stdin");
}
