//! Verification test for manual SSH task cancellation (`docs/repair-plan.md` §4.5):
//! Manual SSH commands started through `AppContext::execute_ssh_command` must register as
//! cancellable `BackgroundTaskKind::Ssh` tasks and terminate the local `ssh` child process in < 1.5s
//! when cancelled via `AppContext::cancel_background_task`.

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use app::AppContext;
use drivers::{EgoLiteDriver, SystemSshExecutor};
use kernel::{
    AppError, BackgroundTaskKind, BackgroundTaskStatus, EventSink, SshExecRequest, SshHostConfig,
    Store,
};
use net::HttpModelClient;
use store::{MemorySecretStore, SqliteStore};

#[test]
fn manual_ssh_background_task_can_be_cancelled_within_one_second() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let ssh_bin = dir.path().join("test-ssh-bin.sh");
        let ssh_script = r#"#!/bin/sh
# Minimal real process simulating OpenSSH CLI invocations for cancellation verification:
# - ControlMaster `-O check` fails (not running)
# - `sleep 15` sleeps long enough to prove cancellation kills it fast
last=""
for arg in "$@"; do
  if [ "$arg" = "-O" ]; then
    exit 1
  fi
  last="$arg"
done
case "$last" in
  *sleep*)
    exec sleep 15
    ;;
  *)
    printf 'noexp_ssh_ok\n'
    exit 0
    ;;
esac
"#;
        std::fs::write(&ssh_bin, ssh_script).unwrap();
        let mut perms = std::fs::metadata(&ssh_bin).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&ssh_bin, perms).unwrap();

        let sqlite = SqliteStore::open_with_secret_backend(
            dir.path().join("ssh_cancel.db"),
            Arc::new(MemorySecretStore::default()),
        )
        .unwrap();
        let store: Arc<dyn Store> = Arc::new(sqlite);
        let sock_dir = dir.path().join("ssh-sock");
        let ssh_driver = Arc::new(SystemSshExecutor::new(
            ssh_bin.to_string_lossy().into_owned(),
            5,
            sock_dir,
            None,
        ));
        let ctx = AppContext::with_ports_and_dirs(
            store,
            Arc::new(HttpModelClient::default()),
            Arc::new(EgoLiteDriver::default()),
            ssh_driver,
            dir.path().join("palaces"),
            dir.path(),
        )
        .unwrap();

        let noop_sink: Arc<dyn EventSink> = Arc::new(|_| {});
        let saved = ctx
            .save_ssh_profile(
                &SshHostConfig {
                    id: "ssh_cancel_test".into(),
                    alias: "cancel-target".into(),
                    label: "Cancel Target".into(),
                    read_only_mode: true,
                    updated_at: String::new(),
                },
                noop_sink.as_ref(),
            )
            .await
            .unwrap();

        let ctx_bg = ctx.clone();
        let profile_id = saved.id.clone();
        let exec_handle = tokio::spawn(async move {
            let sink: Arc<dyn EventSink> = Arc::new(|_| {});
            ctx_bg
                .execute_ssh_command(
                    SshExecRequest {
                        conversation_id: None,
                        profile_id,
                        command: "sleep 15".into(),
                    },
                    sink.as_ref(),
                )
                .await
        });

        let task = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Some(found) = ctx
                    .list_background_tasks()
                    .unwrap()
                    .into_iter()
                    .find(|t| t.kind == BackgroundTaskKind::Ssh && t.status == BackgroundTaskStatus::Running)
                {
                    return found;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("SSH background task must appear as Running");

        assert!(
            task.cancellable,
            "Active manual SSH background task must be cancellable"
        );

        let started_cancel = Instant::now();
        let cancelled = ctx.cancel_background_task(&task.task_id).await.unwrap();
        assert!(cancelled, "cancel_background_task must accept active SSH task");

        let exec_res = tokio::time::timeout(Duration::from_millis(1500), exec_handle)
            .await
            .expect("Cancelled SSH command must abort within 1.5s")
            .unwrap();
        assert!(
            started_cancel.elapsed() < Duration::from_millis(1500),
            "Cancellation elapsed too long: {:?}",
            started_cancel.elapsed()
        );

        match exec_res {
            Err(AppError::Cancelled(msg)) => {
                assert!(
                    msg.contains("may still be running"),
                    "Expected remote-still-running notice, got: {msg}"
                );
            }
            other => panic!("Expected AppError::Cancelled, got: {other:?}"),
        }

        let after = ctx
            .list_background_tasks()
            .unwrap()
            .into_iter()
            .find(|t| t.task_id == task.task_id)
            .expect("SSH background task must remain listed after cancel");
        assert_eq!(after.status, BackgroundTaskStatus::Cancelled);
        assert!(!after.cancellable);
    });
}
