//! 职责：SSH-CANCEL-START-01 验证真实远端任务记录损坏时的停止确认与逐项重试。
//! 边界与依赖：连接隔离本机 sshd，直接损坏本测试真实命令的临时记录。
//! 核心不变量：无有效记录不误报停止，已确认任务不会拖累其他任务的后续回收。
#![cfg(unix)]

#[path = "../../../tests/support/local_sshd.rs"]
mod local_sshd;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use drivers::SystemSshExecutor;
use kernel::{AppError, AppResult, SshDriver, SshHostConfig, SshRawOutput};
use local_sshd::{kill_matching, pids_matching, LocalSshd};
use tokio::sync::watch;
use tokio::task::JoinHandle;

struct RemoteCommand {
    marker: String,
    record: PathBuf,
    original: Vec<u8>,
    cancel: watch::Sender<bool>,
    run: Option<JoinHandle<AppResult<SshRawOutput>>>,
}

impl RemoteCommand {
    async fn start(exec: &SystemSshExecutor, host: &SshHostConfig, dir: &Path, tag: u32) -> Self {
        let marker = format!("6000.{}{tag}", std::process::id());
        let receipt = dir.join(format!("record-{tag}"));
        let command = format!(
            "for f in /tmp/noexp-ssh-*.pid; do \
             if [ \"$(cat \"$f\")\" = \"$PPID\" ]; then \
             printf '%s\\n' \"$f\" > '{}'; break; fi; done; sleep {marker}; echo never",
            receipt.display()
        );
        let (cancel, receiver) = watch::channel(false);
        let run = {
            let exec = exec.clone();
            let host = host.clone();
            tokio::spawn(async move {
                exec.run_command(&host, &command, Duration::from_secs(60), Some(receiver))
                    .await
            })
        };
        let until = Instant::now() + Duration::from_secs(5);
        while !receipt.exists() || pids_matching(&marker).len() < 2 {
            assert!(Instant::now() < until, "remote command did not start");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let record = PathBuf::from(fs::read_to_string(receipt).unwrap().trim());
        assert!(record.starts_with("/tmp"));
        let original = fs::read(&record).unwrap();
        Self {
            marker,
            record,
            original,
            cancel,
            run: Some(run),
        }
    }

    async fn cancel(&mut self) -> AppResult<SshRawOutput> {
        self.cancel.send(true).unwrap();
        tokio::time::timeout(Duration::from_secs(5), self.run.take().unwrap())
            .await
            .expect("bounded cancel")
            .unwrap()
    }

    fn restore(&self) {
        fs::write(&self.record, &self.original).unwrap();
    }
}

impl Drop for RemoteCommand {
    fn drop(&mut self) {
        if let Some(run) = self.run.take() {
            run.abort();
        }
        kill_matching(&self.marker);
        for suffix in ["", ".tmp", ".cancel", ".closed", ".finished"] {
            let _ = fs::remove_file(format!("{}{suffix}", self.record.display()));
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn malformed_pid_never_confirms_a_live_group_stopped_and_keeps_retry_ownership() {
    let dir = tempfile::tempdir().unwrap();
    let server = LocalSshd::start(dir.path());
    let exec = server.executor();
    let host = server.host();
    for (offset, malformed) in ["", "0\n", "-1\n", "12x\n"].into_iter().enumerate() {
        exec.connect(&host).await.unwrap();
        let mut command = RemoteCommand::start(&exec, &host, dir.path(), 81 + offset as u32).await;
        fs::write(&command.record, malformed).unwrap();
        let result = command.cancel().await;
        let before_retry = pids_matching(&command.marker);
        command.restore();
        let retry = exec.disconnect(&host).await;
        let after_retry = pids_matching(&command.marker);
        assert!(
            matches!(result, Err(AppError::Cancelled(ref message)) if message.contains("may still be running")),
            "invalid PID {malformed:?} was treated as confirmed: {result:?}"
        );
        assert!(
            !before_retry.is_empty(),
            "the stopped claim must be tested against real live processes"
        );
        retry.expect("repairing the real record permits a cleanup retry");
        assert!(
            after_retry.is_empty(),
            "retry lost remote ownership: {after_retry:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn partial_batch_cleanup_forgets_only_confirmed_jobs_and_later_retry_finishes() {
    let dir = tempfile::tempdir().unwrap();
    let server = LocalSshd::start(dir.path());
    let exec = server.executor();
    let host = server.host();
    exec.connect(&host).await.unwrap();
    let mut first = RemoteCommand::start(&exec, &host, dir.path(), 91).await;
    let mut second = RemoteCommand::start(&exec, &host, dir.path(), 92).await;
    for command in [&mut first, &mut second] {
        fs::remove_file(&command.record).unwrap();
        let result = command.cancel().await;
        assert!(
            matches!(result, Err(AppError::Cancelled(ref message)) if message.contains("may still be running"))
        );
    }
    first.restore();
    let first_stop = exec
        .disconnect(&host)
        .await
        .expect_err("second job is still unconfirmed");
    assert_eq!(first_stop.code(), "SSH-033");
    assert!(
        pids_matching(&first.marker).is_empty(),
        "first job really stopped"
    );
    assert!(
        !pids_matching(&second.marker).is_empty(),
        "second job still needs recovery"
    );
    second.restore();
    let retry = exec.disconnect(&host).await;
    assert!(
        pids_matching(&second.marker).is_empty(),
        "retry stops the second real job"
    );
    retry.expect("already confirmed first job must not become an unconfirmed phantom");
    exec.disconnect(&host).await.expect("cleanup is idempotent");
}

struct ReplyGate {
    server: LocalSshd,
    dir: PathBuf,
}

impl ReplyGate {
    fn start(dir: &Path) -> Self {
        use std::io::Write;
        let mut server = LocalSshd::start(dir);
        server.stop_server();
        let bin = dir.join("pause-bin");
        fs::create_dir(&bin).unwrap();
        let sleep = bin.join("sleep");
        fs::write(
            &sleep,
            format!(
                "#!/bin/sh\nif [ \"$1\" = 0.05 ]; then\n\
             : > '{dir}/publish-paused'\n\
             while [ ! -f '{dir}/release-publish' ]; do /bin/sleep 0.01; done\n\
             fi\nexec /bin/sleep \"$@\"\n",
                dir = dir.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(sleep, fs::Permissions::from_mode(0o700)).unwrap();
        let script = dir.join("reply-gate.sh");
        fs::write(&script, format!(
            "case \"$SSH_ORIGINAL_COMMAND\" in\n\
             *'kill -s TERM'*) phase=stop;;\n\
             *'rm -f'*) phase=clear;;\n\
             *) exec /bin/sh -c \"$SSH_ORIGINAL_COMMAND\";;\n\
             esac\n\
             if [ \"$phase\" = stop ] && [ -f '{dir}/hold-publish' ] && mkdir '{dir}/claimed-publish' 2>/dev/null; then\n\
               PATH='{dir}/pause-bin':$PATH; export PATH\n\
               /bin/sh -c \"$SSH_ORIGINAL_COMMAND\"; s=$?\n\
               printf '%s\\n' \"$$\" > '{dir}/finished-publish'\n\
               exit \"$s\"\n\
             fi\n\
             if [ -f '{dir}/hold-'\"$phase\" ] && mkdir '{dir}/claimed-'\"$phase\" 2>/dev/null; then\n\
               /bin/sh -c \"$SSH_ORIGINAL_COMMAND\"; s=$?\n\
               printf '%s\\n' \"$$\" > '{dir}/finished-'\"$phase\"\n\
               while [ ! -f '{dir}/release-'\"$phase\" ]; do sleep 0.01; done\n\
               exit \"$s\"\n\
             fi\n\
             exec /bin/sh -c \"$SSH_ORIGINAL_COMMAND\"\n",
            dir = dir.display()
        )).unwrap();
        writeln!(
            fs::OpenOptions::new()
                .append(true)
                .open(dir.join("sshd_config"))
                .unwrap(),
            "ForceCommand exec /bin/sh {}",
            script.display()
        )
        .unwrap();
        server.start_server();
        Self {
            server,
            dir: dir.to_path_buf(),
        }
    }

    fn arm(&self, phase: &str) {
        fs::write(self.dir.join(format!("hold-{phase}")), b"").unwrap();
    }

    async fn release(&self, phase: &str) {
        let pid: u32 = fs::read_to_string(self.dir.join(format!("finished-{phase}")))
            .expect(
                "the actual remote script completed and wrote its output before the injected delay",
            )
            .trim()
            .parse()
            .unwrap();
        fs::write(self.dir.join(format!("release-{phase}")), b"").unwrap();
        let until = Instant::now() + Duration::from_secs(3);
        while local_sshd::process_running(pid) {
            assert!(Instant::now() < until, "the real reply gate did not exit");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

impl Drop for ReplyGate {
    fn drop(&mut self) {
        for phase in ["stop", "clear", "publish"] {
            let _ = fs::write(self.dir.join(format!("release-{phase}")), b"");
        }
    }
}

fn assert_records_removed(command: &RemoteCommand) {
    for suffix in ["", ".tmp", ".cancel", ".closed", ".finished"] {
        let path = format!("{}{suffix}", command.record.display());
        assert!(
            !Path::new(&path).exists(),
            "forgotten remote record: {path}"
        );
    }
}

async fn lost_stop_receipts_replay(blocking: bool) {
    let dir = tempfile::tempdir().unwrap();
    let gate = ReplyGate::start(dir.path());
    let exec = gate.server.executor();
    let host = gate.server.host();
    exec.connect(&host).await.unwrap();
    let mut first =
        RemoteCommand::start(&exec, &host, dir.path(), if blocking { 111 } else { 101 }).await;
    let mut second =
        RemoteCommand::start(&exec, &host, dir.path(), if blocking { 112 } else { 102 }).await;
    gate.arm("stop");
    let began = Instant::now();
    let initial = if blocking {
        let exec = exec.clone();
        tokio::task::spawn_blocking(move || exec.shutdown())
            .await
            .unwrap()
    } else {
        exec.disconnect(&host).await
    };
    assert!(
        began.elapsed() >= Duration::from_secs(if blocking { 4 } else { 3 }),
        "the original cleanup deadline must actually expire"
    );
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "the shared cleanup budget remains bounded"
    );
    gate.release("stop").await;
    for command in [&mut first, &mut second] {
        let _ = command.run.take().unwrap().await.unwrap();
        assert!(
            pids_matching(&command.marker).is_empty(),
            "the remote group really stopped before its receipt was lost"
        );
    }
    let retry = if blocking {
        exec.shutdown()
    } else {
        exec.disconnect(&host).await
    };
    retry.expect("stop receipts can be replayed after transport timeout");
    assert_records_removed(&first);
    assert_records_removed(&second);
    assert!(
        initial.is_err(),
        "without the stop receipt the first disconnect cannot claim complete cleanup"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lost_stop_receipts_replay_without_forgetting_jobs_when_their_local_channels_exit() {
    lost_stop_receipts_replay(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn blocking_shutdown_replays_stop_receipts_after_its_original_deadline() {
    lost_stop_receipts_replay(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lost_file_cleanup_receipt_preserves_known_stop_and_retries_only_file_removal() {
    let dir = tempfile::tempdir().unwrap();
    let gate = ReplyGate::start(dir.path());
    let exec = gate.server.executor();
    let host = gate.server.host();
    exec.connect(&host).await.unwrap();
    let mut command = RemoteCommand::start(&exec, &host, dir.path(), 103).await;
    gate.arm("clear");
    let began = Instant::now();
    let result = command.cancel().await;
    assert!(
        began.elapsed() >= Duration::from_secs(3),
        "the deletion reply actually timed out"
    );
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "both phases share the original deadline"
    );
    gate.release("clear").await;
    assert!(pids_matching(&command.marker).is_empty());
    assert_records_removed(&command);
    assert!(
        matches!(result, Err(AppError::Cancelled(ref message)) if message.contains("remote command was stopped") && message.contains("temporary files") && !message.contains("may still be running")),
        "{result:?}"
    );
    exec.disconnect(&host)
        .await
        .expect("known stop permits idempotent deletion with no PID file");
    exec.disconnect(&host)
        .await
        .expect("the acknowledged deletion is forgotten");
    assert_records_removed(&command);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn remote_job_metadata_permissions_do_not_change_the_user_commands_umask() {
    let dir = tempfile::tempdir().unwrap();
    let server = LocalSshd::start(dir.path());
    let exec = server.executor();
    let host = server.host();
    let direct = std::process::Command::new("ssh")
        .args(exec.build_command_args(&host.alias, "umask", false))
        .output()
        .unwrap();
    assert!(direct.status.success());
    let wrapped = exec
        .run_command(&host, "umask", Duration::from_secs(5), None)
        .await
        .unwrap();
    exec.disconnect(&host).await.unwrap();
    let wrapped_mask = u32::from_str_radix(wrapped.stdout.trim(), 8).unwrap();
    let direct_mask =
        u32::from_str_radix(std::str::from_utf8(&direct.stdout).unwrap().trim(), 8).unwrap();
    assert_eq!(
        wrapped_mask, direct_mask,
        "metadata privacy must not change user-created file permissions"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_old_stop_cannot_recreate_records_after_a_retry_has_cleared_them() {
    let dir = tempfile::tempdir().unwrap();
    let gate = ReplyGate::start(dir.path());
    let exec = gate.server.executor();
    let host = gate.server.host();
    exec.connect(&host).await.unwrap();
    let mut command = RemoteCommand::start(&exec, &host, dir.path(), 121).await;
    gate.arm("publish");
    let first = exec.disconnect(&host).await;
    assert!(
        gate.dir.join("publish-paused").exists(),
        "the actual Stop is paused before publishing its terminal record"
    );
    assert!(
        first.is_err(),
        "the paused real cleanup must reach its deadline"
    );
    let _ = command.run.take().unwrap().await.unwrap();
    assert!(pids_matching(&command.marker).is_empty());
    exec.disconnect(&host)
        .await
        .expect("a new attempt confirms the stopped group and clears its files");
    assert_records_removed(&command);
    fs::write(gate.dir.join("release-publish"), b"").unwrap();
    let until = Instant::now() + Duration::from_secs(3);
    while !gate.dir.join("finished-publish").exists() {
        assert!(Instant::now() < until, "old Stop did not finish");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    gate.release("publish").await;
    assert_records_removed(&command);
    exec.disconnect(&host)
        .await
        .expect("late completion creates no new cleanup responsibility");
}
