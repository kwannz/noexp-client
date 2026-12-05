//! 职责：SSH-CANCEL-SETTLE-01 验证取消与自然完成边界的真实 SSH 清理。
//! 边界与依赖：连接隔离本机 sshd，并记录真实服务端命令入场。
//! 核心不变量：已取消且尚未派生的命令没有远端副作用，后续断开仍可完成。
#![cfg(unix)]

#[path = "../../../tests/support/local_sshd.rs"]
mod local_sshd;

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use kernel::{AppError, SshDriver};
use local_sshd::{kill_matching, LocalSshd};
use tokio::sync::watch;

fn audited_server(dir: &Path) -> LocalSshd {
    let mut server = LocalSshd::start(dir);
    server.stop_server();
    let script = dir.join("audit.sh");
    fs::write(&script, format!(
        "printf '%s\\n' \"$SSH_ORIGINAL_COMMAND\" >> '{}/dispatches'\nexec /bin/sh -c \"$SSH_ORIGINAL_COMMAND\"\n",
        dir.display()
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
    server
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn already_cancelled_input_never_dispatches_or_leaves_a_remote_cleanup_job() {
    let dir = tempfile::tempdir().unwrap();
    let server = audited_server(dir.path());
    let exec = server.executor();
    let host = server.host();
    exec.connect(&host).await.unwrap();
    fs::remove_file(dir.path().join("dispatches")).unwrap();
    let marker = format!("6000.{}131", std::process::id());
    let command = format!("sleep {marker}; echo never");
    let (_cancel, receiver) = watch::channel(true);
    let result = exec
        .run_command(&host, &command, Duration::from_secs(60), Some(receiver))
        .await;
    let dispatches = match fs::read_to_string(dir.path().join("dispatches")) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => panic!("cannot read real sshd dispatches: {error}"),
    };
    let disconnect = exec.disconnect(&host).await;
    kill_matching(&marker);
    assert!(matches!(result, Err(AppError::Cancelled(_))), "{result:?}");
    assert!(dispatches.is_empty(), "an input cancelled before driver admission still dispatched a real remote command; disconnect={disconnect:?}");
    disconnect.expect("an unstarted command cannot leave an unconfirmed remote job");
    assert!(server.master_pid().is_none());
}

struct PausedLocalClient(u32);
impl Drop for PausedLocalClient {
    fn drop(&mut self) {
        if local_sshd::process_running(self.0) {
            let _ = Command::new("kill")
                .args(["-CONT", &self.0.to_string()])
                .status();
        }
    }
}

async fn wait_until(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !check() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn local_ssh_pid(marker: &str) -> u32 {
    let output = Command::new("ps")
        .args(["-axo", "pid=,ppid=,command="])
        .output()
        .unwrap();
    assert!(output.status.success());
    let pids: Vec<u32> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields.next()?.parse().ok()?;
            let parent: u32 = fields.next()?.parse().ok()?;
            (parent == std::process::id() && line.contains(marker)).then_some(pid)
        })
        .collect();
    assert_eq!(
        pids.len(),
        1,
        "one actual local SSH child with the unique command: {pids:?}"
    );
    pids[0]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CompletionFault {
    None,
    Directory,
    Symlink,
}

async fn cancel_after_natural_exit(fault: CompletionFault) {
    let dir = tempfile::tempdir().unwrap();
    let server = LocalSshd::start(dir.path());
    let exec = server.executor();
    let host = server.host();
    exec.connect(&host).await.unwrap();
    let marker = format!("natural-exit-{}-{fault:?}", std::process::id());
    let command = format!(
        "for f in /tmp/noexp-ssh-*.pid; do \
         if [ \"$(cat \"$f\")\" = \"$PPID\" ]; then \
         printf '%s\\n' \"$f\" > '{dir}/record'; break; fi; done; \
         : > '{dir}/ready'; \
         while [ ! -f '{dir}/{marker}' ]; do sleep 0.01; done; \
         printf 'natural stdout\\n'; printf 'natural stderr\\n' >&2; exit 7",
        dir = dir.path().display()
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
    wait_until("actual remote command admission", || {
        dir.path().join("ready").exists()
    })
    .await;
    let record = std::path::PathBuf::from(
        fs::read_to_string(dir.path().join("record"))
            .unwrap()
            .trim(),
    );
    let remote_pid: u32 = fs::read_to_string(&record).unwrap().trim().parse().unwrap();
    let client = local_ssh_pid(&marker);
    assert!(Command::new("kill")
        .args(["-STOP", &client.to_string()])
        .status()
        .unwrap()
        .success());
    let paused = PausedLocalClient(client);
    let completion = std::path::PathBuf::from(format!("{}.finished", record.display()));
    match fault {
        CompletionFault::None => {}
        CompletionFault::Directory => fs::create_dir(&completion).unwrap(),
        CompletionFault::Symlink => std::os::unix::fs::symlink(&record, &completion).unwrap(),
    }
    fs::write(dir.path().join(&marker), b"").unwrap();
    wait_until("the real remote wrapper to exit naturally", || {
        !local_sshd::process_running(remote_pid)
    })
    .await;
    assert!(
        !run.is_finished(),
        "only the actual local SSH receipt is held"
    );
    let signal_record_retained = record.exists();
    cancel.send(true).unwrap();
    let result = tokio::time::timeout(Duration::from_secs(3), run)
        .await
        .expect("original cancellation budget")
        .unwrap();
    drop(paused);
    let disconnect = exec.disconnect(&host).await;
    let remaining = local_sshd::pids_matching(&marker);
    // Failure evidence is captured before fixture teardown; only this test's resources are removed.
    drop(exec);
    drop(server);
    if fault == CompletionFault::Directory {
        fs::remove_dir_all(&completion).unwrap();
    }
    for suffix in ["", ".tmp", ".cancel", ".closed", ".finished"] {
        match fs::remove_file(format!("{}{suffix}", record.display())) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => panic!("cannot clean owned record: {error}"),
        }
    }
    assert!(remaining.is_empty(), "real processes remain: {remaining:?}");
    if fault == CompletionFault::None {
        assert!(
            matches!(result, Err(AppError::Cancelled(ref message)) if message.contains("remote command was stopped")),
            "{result:?}"
        );
        disconnect
            .expect("natural completion is recoverable from its positive completion evidence");
    } else {
        assert!(
            !signal_record_retained,
            "failed completion publication left a stale signal-capable PID"
        );
        assert!(
            matches!(result, Err(AppError::Cancelled(ref message)) if message.contains("may still be running")),
            "{result:?}"
        );
        assert_eq!(
            disconnect
                .expect_err("unknown completion remains explicit")
                .code(),
            "SSH-033"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancellation_after_remote_natural_exit_still_reclaims_the_completed_job() {
    cancel_after_natural_exit(CompletionFault::None).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_directory_completion_publication_cannot_leave_a_signal_record() {
    cancel_after_natural_exit(CompletionFault::Directory).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_symlink_completion_publication_cannot_leave_a_signal_record() {
    cancel_after_natural_exit(CompletionFault::Symlink).await;
}

fn observed_records(dir: &Path) -> std::collections::BTreeSet<std::path::PathBuf> {
    let audit = fs::read_to_string(dir.join("dispatches")).unwrap();
    audit
        .split("/tmp/noexp-ssh-")
        .skip(1)
        .filter_map(|part| {
            let (id, suffix) = part.split_at_checked(32)?;
            (id.chars().all(|character| character.is_ascii_hexdigit())
                && suffix.starts_with(".pid"))
            .then(|| std::path::PathBuf::from(format!("/tmp/noexp-ssh-{id}.pid")))
        })
        .collect()
}

fn assert_clean_records(dir: &Path) {
    let records = observed_records(dir);
    assert!(
        !records.is_empty(),
        "real SSH command records were observed"
    );
    for record in records {
        for suffix in ["", ".tmp", ".cancel", ".closed", ".finished"] {
            let path = format!("{}{suffix}", record.display());
            assert!(
                !Path::new(&path).exists(),
                "remote metadata remains after completion: {path}"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn received_success_and_nonzero_exits_preserve_output_and_clear_completion_records() {
    let dir = tempfile::tempdir().unwrap();
    let server = audited_server(dir.path());
    let exec = server.executor();
    let host = server.host();
    exec.connect(&host).await.unwrap();
    for code in [0, 7, 255] {
        let result = exec
            .run_command(
                &host,
                &format!("printf 'out-{code}'; printf 'err-{code}' >&2; exit {code}"),
                Duration::from_secs(5),
                None,
            )
            .await
            .unwrap();
        assert_eq!(
            (result.exit_code, result.stdout, result.stderr),
            (code, format!("out-{code}"), format!("err-{code}"))
        );
        assert_clean_records(dir.path());
    }
    exec.disconnect(&host).await.unwrap();
    exec.disconnect(&host).await.unwrap();
    assert_clean_records(dir.path());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn natural_result_survives_real_clear_failure_and_disconnect_retries_its_files() {
    let dir = tempfile::tempdir().unwrap();
    let server = audited_server(dir.path());
    let exec = server.executor();
    let host = server.host();
    exec.connect(&host).await.unwrap();
    fs::write(dir.path().join("dispatches"), b"").unwrap();
    let command = format!(
        ": > '{dir}/ready'; while [ ! -f '{dir}/release' ]; do sleep 0.01; done; \
         printf 'kept stdout'; printf 'kept stderr' >&2; exit 19",
        dir = dir.path().display()
    );
    let run = {
        let exec = exec.clone();
        let host = host.clone();
        tokio::spawn(async move {
            exec.run_command(&host, &command, Duration::from_secs(10), None)
                .await
        })
    };
    wait_until("the actual user command to start", || {
        dir.path().join("ready").exists()
    })
    .await;
    let records = observed_records(dir.path());
    assert_eq!(records.len(), 1);
    let record = records.first().unwrap();
    let obstruction = std::path::PathBuf::from(format!("{}.cancel", record.display()));
    fs::create_dir(&obstruction).unwrap();
    fs::write(
        obstruction.join("owned-blocker"),
        b"real directory cannot be removed by rm -f",
    )
    .unwrap();
    fs::write(dir.path().join("release"), b"").unwrap();
    let result = run.await.unwrap().unwrap();
    assert_eq!(
        (result.exit_code, result.stdout, result.stderr),
        (19, "kept stdout".into(), "kept stderr".into())
    );
    assert!(
        record.exists() && Path::new(&format!("{}.finished", record.display())).exists(),
        "the failed deletion really left metadata to retry"
    );
    fs::remove_dir_all(&obstruction).unwrap();
    exec.disconnect(&host)
        .await
        .expect("a received natural result keeps only retryable metadata cleanup");
    assert_clean_records(dir.path());
}

struct ReleaseOnDrop(std::path::PathBuf);
impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        if let Err(error) = fs::write(&self.0, b"") {
            eprintln!("could not release the owned SSH fixture: {error}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn natural_completion_receipt_still_waits_for_its_live_wrapper_group() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let server = audited_server(dir.path());
    let bin = dir.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let link = bin.join("ln");
    fs::write(
        &link,
        format!(
            "#!/bin/sh\n/bin/ln \"$@\"; s=$?\ncase \"$2\" in\n*.finished)\n\
         if [ -f '{dir}/hold-finished' ]; then\n\
           : > '{dir}/finished-published'\n\
           while [ ! -f '{dir}/finish-release' ]; do sleep 0.01; done\n\
         fi;;\n\
         esac\nexit \"$s\"\n",
            dir = dir.path().display()
        ),
    )
    .unwrap();
    fs::set_permissions(link, fs::Permissions::from_mode(0o700)).unwrap();
    let audit = dir.path().join("audit.sh");
    let original = fs::read_to_string(&audit).unwrap();
    fs::write(
        &audit,
        format!("PATH='{}':$PATH; export PATH\n{original}", bin.display()),
    )
    .unwrap();
    let release = dir.path().join("finish-release");
    let release_guard = ReleaseOnDrop(release.clone());
    let exec = server.executor();
    let host = server.host();
    exec.connect(&host).await.unwrap();
    fs::write(dir.path().join("hold-finished"), b"").unwrap();
    fs::write(dir.path().join("dispatches"), b"").unwrap();
    let (cancel, receiver) = watch::channel(false);
    let run = {
        let exec = exec.clone();
        let host = host.clone();
        tokio::spawn(async move {
            exec.run_command(
                &host,
                "printf completed",
                Duration::from_secs(10),
                Some(receiver),
            )
            .await
        })
    };
    wait_until("real completion hard link publication", || {
        dir.path().join("finished-published").exists()
    })
    .await;
    let record = observed_records(dir.path()).into_iter().next().unwrap();
    let pid: u32 = fs::read_to_string(&record).unwrap().trim().parse().unwrap();
    assert!(
        local_sshd::process_running(pid),
        "the actual wrapper is still alive"
    );
    cancel.send(true).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let finished_early = run.is_finished();
    let wrapper_alive = local_sshd::process_running(pid);
    fs::write(release, b"").unwrap();
    let result = tokio::time::timeout(Duration::from_secs(3), run)
        .await
        .unwrap()
        .unwrap();
    drop(release_guard);
    exec.disconnect(&host).await.unwrap();
    assert!(
        !finished_early && wrapper_alive,
        "a natural result is not proof that its whole group has exited"
    );
    assert!(
        matches!(result, Err(AppError::Cancelled(ref message)) if message.contains("remote command was stopped")),
        "{result:?}"
    );
    assert!(!local_sshd::process_running(pid));
    assert_clean_records(dir.path());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rejected_first_connection_can_be_trusted_and_disconnected_without_a_phantom_job() {
    let dir = tempfile::tempdir().unwrap();
    let server = audited_server(dir.path());
    fs::remove_file(server.known_hosts()).unwrap();
    let exec = server.executor();
    let host = server.host();
    let rejected = exec
        .connect(&host)
        .await
        .expect_err("the first real host key is not trusted");
    assert!(
        rejected
            .to_string()
            .contains("Host key verification failed"),
        "{rejected}"
    );
    let scanned = drivers::ssh::scan_host_key("127.0.0.1", server.port())
        .await
        .unwrap();
    drivers::ssh::append_trusted_host_key(&server.known_hosts(), &scanned).unwrap();
    assert_eq!(
        exec.connect(&host).await.unwrap(),
        kernel::SshHostState::Connected
    );
    let disconnected = exec.disconnect(&host).await;
    let records = observed_records(dir.path());
    drop(exec);
    drop(server);
    for record in records {
        for suffix in ["", ".tmp", ".cancel", ".closed", ".finished"] {
            match fs::remove_file(format!("{}{suffix}", record.display())) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => panic!("cannot clean owned connection record: {error}"),
            }
        }
    }
    disconnected.expect("an authentication rejection never created a remote command to stop");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_user_command_can_be_trusted_and_retried_without_an_unstarted_job() {
    let dir = tempfile::tempdir().unwrap();
    let server = audited_server(dir.path());
    fs::remove_file(server.known_hosts()).unwrap();
    let exec = server.executor();
    let host = server.host();
    let first = exec
        .run_command(&host, "printf user-result", Duration::from_secs(5), None)
        .await
        .unwrap();
    assert_eq!(first.exit_code, 255);
    assert!(
        first.stderr.contains("Host key verification failed"),
        "{}",
        first.stderr
    );
    let scanned = drivers::ssh::scan_host_key("127.0.0.1", server.port())
        .await
        .unwrap();
    drivers::ssh::append_trusted_host_key(&server.known_hosts(), &scanned).unwrap();
    let retried = exec
        .run_command(&host, "printf user-result", Duration::from_secs(5), None)
        .await
        .unwrap();
    assert_eq!(
        (retried.exit_code, retried.stdout),
        (0, "user-result".into())
    );
    let disconnected = exec.disconnect(&host).await;
    let records = observed_records(dir.path());
    drop(exec);
    drop(server);
    for record in records {
        for suffix in ["", ".tmp", ".cancel", ".closed", ".finished"] {
            match fs::remove_file(format!("{}{suffix}", record.display())) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => panic!("cannot clean owned first-command record: {error}"),
            }
        }
    }
    disconnected.expect("a rejected user-command authentication cannot leave an unstarted job");
}

fn authentication_gate(dir: &Path) -> LocalSshd {
    let server = audited_server(dir);
    let script = dir.join("audit.sh");
    let previous = fs::read_to_string(&script).unwrap();
    fs::write(
        &script,
        format!(
            "case \"$SSH_ORIGINAL_COMMAND\" in 'echo noexp_ssh_ok')\n\
         : > '{dir}/auth-ready'\n\
         while [ ! -e '{dir}/auth-release' ]; do sleep 0.01; done;; esac\n{previous}",
            dir = dir.display(),
        ),
    )
    .unwrap();
    server
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancellation_during_authentication_never_admits_the_user_command() {
    let dir = tempfile::tempdir().unwrap();
    let server = authentication_gate(dir.path());
    let exec = server.executor();
    let host = server.host();
    let command = format!(": > '{}'", dir.path().join("user-ran").display());
    let (cancel, receiver) = watch::channel(false);
    let run = {
        let exec = exec.clone();
        let host = host.clone();
        tokio::spawn(async move {
            exec.run_command(&host, &command, Duration::from_secs(10), Some(receiver))
                .await
        })
    };
    wait_until("real authentication entry", || {
        dir.path().join("auth-ready").exists()
    })
    .await;
    cancel.send(true).unwrap();
    fs::write(dir.path().join("auth-release"), b"").unwrap();
    let result = tokio::time::timeout(Duration::from_secs(3), run)
        .await
        .unwrap()
        .unwrap();
    exec.disconnect(&host).await.unwrap();
    assert!(
        matches!(result, Err(AppError::Cancelled(ref detail)) if detail.contains("before launch") && detail.contains("remote command was stopped")),
        "{result:?}"
    );
    assert!(
        !dir.path().join("user-ran").exists(),
        "the real user command must never be dispatched after authentication is cancelled"
    );
    assert!(server.master_pid().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn authentication_wait_uses_the_original_user_command_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let server = authentication_gate(dir.path());
    let exec = server.executor();
    let host = server.host();
    let marker = format!("budget-{}", std::process::id());
    let command = format!("sleep 1; printf {marker}");
    let started = Instant::now();
    let run = {
        let exec = exec.clone();
        let host = host.clone();
        tokio::spawn(async move {
            exec.run_command(&host, &command, Duration::from_secs(2), None)
                .await
        })
    };
    wait_until("real authentication entry", || {
        dir.path().join("auth-ready").exists()
    })
    .await;
    tokio::time::sleep_until(tokio::time::Instant::from_std(
        started + Duration::from_millis(1500),
    ))
    .await;
    fs::write(dir.path().join("auth-release"), b"").unwrap();
    let result = tokio::time::timeout(Duration::from_secs(4), run)
        .await
        .unwrap()
        .unwrap();
    exec.disconnect(&host).await.unwrap();
    assert!(
        matches!(result, Err(AppError::Ssh(ref detail)) if detail.contains("timed out") && detail.contains("the remote command was stopped")),
        "the authentication wait must not reset the two-second user deadline: {result:?}"
    );
    assert_clean_records(dir.path());
    assert!(server.master_pid().is_none());
}
