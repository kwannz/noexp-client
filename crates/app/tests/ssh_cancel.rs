//! Manual SSH cancellation detaches the local client; remote completion remains unknown.
#![cfg(unix)]

#[path = "../../../tests/support/local_sshd.rs"]
mod local_sshd;

use std::{
    fs,
    path::Path,
    process::{self, Command},
    sync::Arc,
    time::{Duration, Instant},
};

use app::AppContext;
use drivers::EgoLiteDriver;
use kernel::{
    AppError, BackgroundTaskKind, BackgroundTaskStatus, EventSink, SshDriver, SshExecRequest,
    SshHostState, Store,
};
use local_sshd::LocalSshd;
use net::HttpModelClient;
use store::{SecretBackendMode, SqliteStore};

fn local_client_pid() -> Option<u32> {
    let output = Command::new("ps")
        .args(["-axo", "pid=,ppid=,comm="])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "ps must inspect real child processes"
    );
    let parent = process::id();
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .find_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields.next()?.parse().ok()?;
            let ppid: u32 = fields.next()?.parse().ok()?;
            let command = Path::new(fields.next()?).file_name()?.to_str()?;
            (ppid == parent && command == "ssh").then_some(pid)
        })
}

fn running(pid: u32) -> bool {
    let output = Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "stat="])
        .output()
        .unwrap();
    assert!(
        matches!(output.status.code(), Some(0 | 1)),
        "ps failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let state = String::from_utf8(output.stdout).unwrap();
    !state.trim().is_empty() && !state.trim_start().starts_with('Z')
}

#[test]
fn cancelling_manual_ssh_stops_the_local_client_and_records_that_remote_work_may_continue() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let server = LocalSshd::start(dir.path());
        let store: Arc<dyn Store> = Arc::new(SqliteStore::open_with_secret_mode(
            dir.path().join("ssh_cancel.db"), SecretBackendMode::File,
        ).unwrap());
        let ssh_driver = Arc::new(server.executor());
        let ctx = AppContext::with_ports_and_dirs(
            store, Arc::new(HttpModelClient::production().expect("HTTP transport")), Arc::new(EgoLiteDriver::default()),
            ssh_driver.clone(), dir.path().join("palaces"), dir.path(),
        ).unwrap();
        let sink: Arc<dyn EventSink> = Arc::new(|_| {});
        let mut host = server.host();
        host.read_only_mode = false;
        let saved = ctx.save_ssh_profile(&host, sink.as_ref()).await.unwrap();
        ctx.connect_ssh_profile(&saved.id, host.read_only_mode, sink.as_ref()).await.unwrap();

        // Only this bounded loopback workload writes the marker. It finishes independently
        // even when the remote shell keeps running after the client leaves.
        let marker = dir.path().join("remote.pid");
        let quoted_path = marker.to_string_lossy().replace('\'', "'\\''");
        let command = format!("printf '%s\\n' $$ > '{quoted_path}'; exec sleep 3");
        let ctx_bg = ctx.clone();
        let profile_id = saved.id.clone();
        let bg_sink = Arc::clone(&sink);
        let exec = tokio::spawn(async move {
            ctx_bg.execute_ssh_command(SshExecRequest {
                conversation_id: None, profile_id, command,
            }, bg_sink.as_ref()).await
        });
        let (task, remote_pid, ssh_pid) = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let remote_pid = fs::read_to_string(&marker).ok().and_then(|s| s.trim().parse::<u32>().ok());
                let active = ctx.list_background_tasks().unwrap().into_iter().find(|task|
                    task.kind == BackgroundTaskKind::Ssh && task.status == BackgroundTaskStatus::Running);
                if let (Some(task), Some(remote_pid)) = (active, remote_pid) {
                    if let Some(ssh_pid) = local_client_pid() { break (task, remote_pid, ssh_pid); }
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }).await.expect("real ssh client, authenticated remote command and Running background task");
        assert!(task.cancellable && running(remote_pid) && running(ssh_pid));

        let start = Instant::now();
        assert!(ctx.cancel_background_task(&task.task_id).await.unwrap());
        let response = tokio::time::timeout(Duration::from_secs(1), exec).await.unwrap().unwrap();
        assert!(matches!(response, Err(AppError::Cancelled(ref text)) if text.contains("may still be running")), "{response:?}");
        while running(ssh_pid) {
            assert!(start.elapsed() < Duration::from_secs(1), "local ssh child still running");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(start.elapsed() < Duration::from_secs(1));
        let detached = ctx.list_background_tasks().unwrap().into_iter().find(|item| item.task_id == task.task_id).unwrap();
        assert_eq!(detached.status, BackgroundTaskStatus::MayStillBeRunning);
        assert_eq!(detached.stage.as_deref(), Some("may_still_be_running"));
        assert!(!detached.cancellable);
        assert!(!ctx.cancel_background_task(&task.task_id).await.unwrap());

        ctx.disconnect_ssh_profile(&saved.id, sink.as_ref()).await.unwrap();
        assert_eq!(ssh_driver.check_state(&host).await.unwrap(), SshHostState::Disconnected);
        tokio::time::timeout(Duration::from_secs(5), async {
            while running(remote_pid) {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        }).await.expect("the bounded remote process must end before the fixture is removed");
    });
}
