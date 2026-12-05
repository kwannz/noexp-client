//! 职责：SSH-CANCEL-START-01 用真实本机 sshd 重现远端命令登记前的取消交错。
//! 边界与依赖：仅暂停隔离 sshd 的真实会话入场，不替换 SSH 执行器。
//! 核心不变量：Stop 返回后不能迟发用户命令，也不能遗留远端进程组。
#![cfg(unix)]

#[path = "../../../tests/support/local_sshd.rs"]
mod local_sshd;

use std::cell::Cell;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use kernel::{AppError, SshDriver};
use local_sshd::{kill_matching, pids_matching, LocalSshd};
use tokio::sync::watch;

struct AdmissionGate {
    server: LocalSshd,
    dir: PathBuf,
    marker: String,
    paused_cleanup: Cell<Option<u32>>,
}

impl AdmissionGate {
    fn start(dir: &Path, tag: u32) -> Self {
        let marker = format!("6000.{}{tag}", std::process::id());
        let mut server = LocalSshd::start(dir);
        server.stop_server();
        let script = dir.join("admission.sh");
        fs::write(
            &script,
            format!(
                "case \"$SSH_ORIGINAL_COMMAND\" in\n\
                 *'sleep {marker}'*)\n\
                   printf '%s\\n' \"$SSH_ORIGINAL_COMMAND\" > '{dir}/original'\n\
                   : > '{dir}/ready'\n\
                   while [ ! -e '{dir}/release' ]; do sleep 0.01; done\n\
                   : > '{dir}/released';;\n\
                 *'noexp-ssh-'*) printf '%s\\n' \"$$\" > '{dir}/stop-pid'; : > '{dir}/stop-arrived';;\n\
                 esac\n\
                 exec /bin/sh -c \"$SSH_ORIGINAL_COMMAND\"\n",
                dir = dir.display(),
            ),
        )
        .unwrap();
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
            marker,
            paused_cleanup: Cell::new(None),
        }
    }

    fn pause_wrapper_cleanup(&self) {
        let bin = self.dir.join("gate-bin");
        fs::create_dir(&bin).unwrap();
        let remove = bin.join("rm");
        fs::write(
            &remove,
            format!(
                "#!/bin/sh\ncase \"$*\" in\n*.pid)\n\
             : > '{dir}/cleanup-paused'\n\
             while [ ! -e '{dir}/cleanup-release' ]; do sleep 0.01; done;;\n\
             esac\nexec /bin/rm \"$@\"\n",
                dir = self.dir.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&remove, fs::Permissions::from_mode(0o700)).unwrap();
        let script = self.dir.join("admission.sh");
        let source = fs::read_to_string(&script).unwrap();
        let source = source.replacen(
            "printf '%s",
            &format!("PATH='{}':$PATH; export PATH\nprintf '%s", bin.display()),
            1,
        );
        fs::write(script, source).unwrap();
    }

    async fn pause_cleanup_session(&self) {
        self.wait_for("stop-arrived").await;
        let until = Instant::now() + Duration::from_secs(3);
        while !Path::new(&format!("{}.cancel", self.record().display())).exists() {
            assert!(
                Instant::now() < until,
                "cleanup did not record cancellation"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let pid: u32 = fs::read_to_string(self.dir.join("stop-pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(Command::new("kill")
            .args(["-STOP", &pid.to_string()])
            .status()
            .unwrap()
            .success());
        self.paused_cleanup.set(Some(pid));
    }

    fn resume_cleanup_session(&self) {
        if let Some(pid) = self.paused_cleanup.take() {
            assert!(Command::new("kill")
                .args(["-CONT", &pid.to_string()])
                .status()
                .unwrap()
                .success());
        }
    }

    async fn wait_for(&self, name: &str) {
        let until = Instant::now() + Duration::from_secs(5);
        while !self.dir.join(name).exists() {
            assert!(Instant::now() < until, "missing real sshd gate {name}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn record(&self) -> PathBuf {
        let original = fs::read_to_string(self.dir.join("original")).unwrap();
        let id = original
            .split("/tmp/noexp-ssh-")
            .nth(1)
            .unwrap()
            .split(".pid")
            .next()
            .unwrap();
        assert_eq!(id.len(), 32);
        assert!(id.chars().all(|character| character.is_ascii_hexdigit()));
        PathBuf::from(format!("/tmp/noexp-ssh-{id}.pid"))
    }

    fn release(&self) {
        fs::write(self.dir.join("release"), b"").unwrap();
    }
}

impl Drop for AdmissionGate {
    fn drop(&mut self) {
        self.resume_cleanup_session();
        self.release();
        fs::write(self.dir.join("cleanup-release"), b"").unwrap();
        kill_matching(&self.marker);
        if self.dir.join("original").exists() {
            let record = self.record();
            for suffix in ["", ".tmp", ".cancel", ".closed", ".finished"] {
                let _ = fs::remove_file(format!("{}{suffix}", record.display()));
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_before_remote_registration_cannot_launch_the_command_later() {
    let dir = tempfile::tempdir().unwrap();
    let gate = AdmissionGate::start(dir.path(), 71);
    let exec = gate.server.executor();
    let host = gate.server.host();
    exec.connect(&host).await.unwrap();
    let command = format!("sleep {}; echo never", gate.marker);
    let (cancel_tx, cancel_rx) = watch::channel(false);
    let run = {
        let exec = exec.clone();
        let host = host.clone();
        tokio::spawn(async move {
            exec.run_command(&host, &command, Duration::from_secs(60), Some(cancel_rx))
                .await
        })
    };
    gate.wait_for("ready").await;
    cancel_tx.send(true).unwrap();
    gate.wait_for("stop-arrived").await;
    // The real cleanup session has entered while the command session has no PID record.
    tokio::time::sleep(Duration::from_millis(200)).await;
    gate.release();
    gate.wait_for("released").await;
    let result = tokio::time::timeout(Duration::from_secs(5), run)
        .await
        .expect("bounded cancellation")
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let remaining = pids_matching(&gate.marker);
    // Always clean this fixture's remote processes before asserting a RED outcome.
    kill_matching(&gate.marker);
    let disconnected = exec.disconnect(&host).await;
    assert!(
        remaining.is_empty(),
        "cancelled command was dispatched after Stop: {remaining:?}; result={result:?}"
    );
    assert!(
        matches!(result, Err(AppError::Cancelled(ref text)) if text.contains("remote command was stopped")),
        "{result:?}"
    );
    disconnected.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unconfirmed_cancel_keeps_late_admission_blocked_and_cleanup_retryable() {
    let dir = tempfile::tempdir().unwrap();
    let gate = AdmissionGate::start(dir.path(), 72);
    let exec = gate.server.executor();
    let host = gate.server.host();
    exec.connect(&host).await.unwrap();
    let launched = dir.path().join("user-command-ran");
    let command = format!(
        "printf launched > '{}'; sleep {}; echo never",
        launched.display(),
        gate.marker
    );
    let (cancel_tx, cancel_rx) = watch::channel(false);
    let run = {
        let exec = exec.clone();
        let host = host.clone();
        tokio::spawn(async move {
            exec.run_command(&host, &command, Duration::from_secs(60), Some(cancel_rx))
                .await
        })
    };
    gate.wait_for("ready").await;
    cancel_tx.send(true).unwrap();
    let result = tokio::time::timeout(Duration::from_secs(5), run)
        .await
        .expect("bounded cancellation while remote admission is paused")
        .unwrap();
    assert!(
        matches!(result, Err(AppError::Cancelled(ref text)) if text.contains("may still be running")),
        "an unobserved remote session must remain unconfirmed: {result:?}"
    );
    gate.release();
    gate.wait_for("released").await;
    let until = Instant::now() + Duration::from_secs(3);
    while !pids_matching(&gate.marker).is_empty() && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let remaining = pids_matching(&gate.marker);
    kill_matching(&gate.marker);
    assert!(
        !launched.exists(),
        "the cancelled user command ran after Stop"
    );
    assert!(
        remaining.is_empty(),
        "late remote processes remain: {remaining:?}"
    );
    exec.disconnect(&host)
        .await
        .expect("retry confirms the late wrapper stopped");
    exec.disconnect(&host)
        .await
        .expect("confirmed jobs are forgotten");
    exec.connect(&host).await.unwrap();
    assert_eq!(
        exec.run_command(&host, "printf next", Duration::from_secs(5), None)
            .await
            .unwrap()
            .stdout,
        "next"
    );
    exec.disconnect(&host)
        .await
        .expect("the next connection has no old jobs");
    for suffix in ["", ".tmp", ".cancel", ".closed", ".finished"] {
        let path = format!("{}{suffix}", gate.record().display());
        assert!(
            !Path::new(&path).exists(),
            "forgotten remote cleanup record: {path}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pre_admission_confirmation_waits_for_the_actual_wrapper_process_group() {
    let dir = tempfile::tempdir().unwrap();
    let gate = AdmissionGate::start(dir.path(), 73);
    gate.pause_wrapper_cleanup();
    let exec = gate.server.executor();
    let host = gate.server.host();
    exec.connect(&host).await.unwrap();
    let command = format!("sleep {}; echo never", gate.marker);
    let (cancel_tx, cancel_rx) = watch::channel(false);
    let run = {
        let exec = exec.clone();
        let host = host.clone();
        tokio::spawn(async move {
            exec.run_command(&host, &command, Duration::from_secs(60), Some(cancel_rx))
                .await
        })
    };
    gate.wait_for("ready").await;
    cancel_tx.send(true).unwrap();
    gate.pause_cleanup_session().await;
    gate.release();
    gate.wait_for("cleanup-paused").await;
    gate.resume_cleanup_session();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let finished_while_alive = run.is_finished();
    let alive = pids_matching(&gate.marker);
    fs::write(gate.dir.join("cleanup-release"), b"").unwrap();
    let result = tokio::time::timeout(Duration::from_secs(5), run)
        .await
        .expect("bounded cleanup")
        .unwrap();
    let remaining = pids_matching(&gate.marker);
    kill_matching(&gate.marker);
    exec.disconnect(&host).await.unwrap();
    assert!(
        !alive.is_empty(),
        "the actual wrapper must be alive at the observation"
    );
    assert!(!finished_while_alive, "Stop completed while its actual remote wrapper group was still alive: {alive:?}; result={result:?}");
    assert!(
        matches!(result, Err(AppError::Cancelled(ref message)) if message.contains("remote command was stopped"))
    );
    assert!(
        remaining.is_empty(),
        "Stop left wrapper processes: {remaining:?}"
    );
}
