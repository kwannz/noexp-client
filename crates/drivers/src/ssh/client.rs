//! 职责：执行真实 OpenSSH 命令、共享连接和端口转发。
//! 边界与依赖：所有子进程经过统一 process 入口，复用远端任务与主连接清理登记。
//! 核心不变量：断开必须确认本地主连接结束，失败保留可重试的控制能力。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use tokio::sync::watch;

use crate::process::{self, ProcessError, ProcessSpec, RunLimits};
use crate::ssh::binary::resolve_ssh_binary;
use crate::ssh::config::{default_ssh_config_path, parse_ssh_config_file, validate_ssh_alias};
use crate::ssh::forward::{format_local_forward_spec, pick_local_forward_port};
use crate::ssh::remote_job::{
    stop_remote_jobs_script, wrap_remote_command, RemoteJobs, SSH_CANCELLED_REMOTE_STOPPED,
};
use kernel::{
    AppError, AppResult, ErrorClass, SshConfigAlias, SshDriver, SshHostConfig, SshHostState,
    SshPortForward, SshRawOutput,
};

pub const DEFAULT_SSH_TIMEOUT_SECS: u64 = 30;
const SSH_PROBE_TIMEOUT_SECS: u64 = 10;
const CONTROL_PERSIST_SPEC: &str = "10m";
pub const SERVER_ALIVE_INTERVAL_SECS: u64 = 15;
pub const SERVER_ALIVE_COUNT_MAX: u32 = 3;
pub const DEFAULT_SSH_SOCKET_DIR: &str = "/tmp/noexp-ssh";
/// Honest cancellation notice (Section 6.8 Pitfall 6 / R-13): terminating local `ssh`
/// does not stop an already-launched remote process.
pub const SSH_CANCELLED_REMOTE_WARNING: &str =
    "Stopped waiting for SSH command; the remote command may still be running (已停止等待，远端命令可能仍在运行)";

/// Disconnect notice when running remote commands could not be confirmed stopped.
const SSH_DISCONNECT_REMOTE_WARNING: &str =
    "Disconnected, but could not confirm the remote commands stopped; they may still be running (已断开，但无法确认远端命令已停止，可能仍在运行)";

/// Returns a per-user isolated socket directory:
/// - Unix: `/tmp/noexp-ssh-<hash8>` (keeps full ControlPath well under macOS 104-byte sun_path limit)
/// - Windows: `<temp_dir>/noexp-ssh-<hash8>`
pub fn default_ssh_socket_dir() -> PathBuf {
    let identity = std::env::var("USER")
        .ok()
        .or_else(|| std::env::var("LOGNAME").ok())
        .or_else(|| std::env::var("USERNAME").ok())
        .or_else(|| kernel::home_dir().map(|home| home.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "local".to_string());
    let hash = fnv1a_64(identity.trim().as_bytes());
    let short_hex = format!("{hash:016x}");
    #[cfg(windows)]
    {
        std::env::temp_dir().join(format!("noexp-ssh-{}", &short_hex[..8]))
    }
    #[cfg(not(windows))]
    {
        PathBuf::from(format!("{DEFAULT_SSH_SOCKET_DIR}-{}", &short_hex[..8]))
    }
}

/// Returns `true` on platforms where OpenSSH supports Unix domain socket ControlMaster multiplexing.
/// Windows OpenSSH does not support ControlMaster and runs direct per-command connections (6.8 Pitfall 1).
pub const fn platform_supports_control_master() -> bool {
    !cfg!(windows)
}

/// Computes a short deterministic ControlPath socket under `socket_dir` (`<hash12>.sock`)
/// so the path stays well below the OS Unix domain socket `sun_path` limit (~104 bytes on macOS)
/// regardless of alias length (Section 6.8 Pitfall 2).
pub fn control_socket_path_for(socket_dir: &Path, alias: &str) -> PathBuf {
    let hash = fnv1a_64(alias.as_bytes());
    let short_hex = format!("{hash:016x}");
    socket_dir.join(format!("{}.sock", &short_hex[..12]))
}

/// Expands a leading `~/` the way OpenSSH does for its file options.
fn expand_home(path: &str) -> String {
    match (path.strip_prefix("~/"), kernel::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest).to_string_lossy().into_owned(),
        _ => path.to_string(),
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Ensures every ControlMaster socket opened by this `SystemSshExecutor` instance is closed
/// cleanly via `ssh -O exit` when the executor drops on app exit (Section 6.8 Pitfall 3).
#[derive(Debug)]
struct MasterCleanupGuard {
    binary: String,
    socket_dir: PathBuf,
    config_path: Option<PathBuf>,
    active_aliases: Mutex<HashMap<String, Option<super::master::OwnedMaster>>>,
    jobs: RemoteJobs,
}

impl MasterCleanupGuard {
    /// `ssh` arguments that run the stop script for `job_ids` over the alias's existing master
    /// (`ControlMaster=no`: never becomes a new master; bounded by a short connect timeout).
    fn stop_jobs_args(&self, alias: &str, job_ids: &[String]) -> Vec<String> {
        let sock = control_socket_path_for(&self.socket_dir, alias);
        let mut args: Vec<String> = [
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "ConnectTimeout=3",
        ]
        .map(String::from)
        .to_vec();
        if let Some(cfg_path) = self.config_path.as_ref().filter(|p| p.exists()) {
            args.extend(["-F".to_string(), cfg_path.to_string_lossy().into_owned()]);
        }
        args.extend([
            "-o".to_string(),
            "ControlMaster=no".to_string(),
            "-o".to_string(),
            format!("ControlPath={}", sock.to_string_lossy()),
            "--".to_string(),
            alias.to_string(),
            stop_remote_jobs_script(job_ids),
        ]);
        args
    }

    /// Stops remote commands whose command future was dropped while they ran (task aborted or
    /// app closing), blocking for at most a few seconds.
    fn stop_jobs_blocking(&self, alias: &str, job_ids: &[String]) {
        let spec = ProcessSpec::new(&self.binary).args(self.stop_jobs_args(alias, job_ids));
        let stopped = process::run_blocking(spec, Some(Duration::from_secs(4)))
            .map(|out| out.status.success());
        if !matches!(stopped, Ok(true)) {
            tracing::warn!(
                module = "SSH",
                code = kernel::error::SSH_DISCONNECT_REMOTE_UNCONFIRMED,
                alias = %alias,
                jobs = job_ids.len(),
                "Could not confirm remote SSH commands stopped on app exit; they may still be running"
            );
        }
    }

    fn track(&self, alias: &str, owner: Option<super::master::OwnedMaster>) {
        let mut guard = self
            .active_aliases
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let entry = guard.entry(alias.to_string()).or_insert(None);
        if owner.is_some() {
            *entry = owner;
        }
    }

    fn untrack(&self, alias: &str) {
        let mut guard = self
            .active_aliases
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.remove(alias);
    }
}

impl Drop for MasterCleanupGuard {
    fn drop(&mut self) {
        if !platform_supports_control_master() {
            return;
        }
        let aliases: Vec<_> = {
            let mut guard = self
                .active_aliases
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.drain().collect()
        };
        for (alias, owner) in aliases {
            let sock = control_socket_path_for(&self.socket_dir, &alias);
            let Some(owner) = owner else {
                if sock.exists() {
                    tracing::error!(
                        module = "SSH",
                        code = "SSH-014",
                        alias = %alias,
                        "SSH master identity was not established; retained its control socket without signaling an unknown process"
                    );
                }
                continue;
            };
            match owner.is_current(&sock) {
                Ok(true) => {
                    let spec = ProcessSpec::new(&self.binary)
                        .args(["-O", "exit", "-S"])
                        .arg(&sock)
                        .arg("--")
                        .arg(&alias);
                    if let Err(err) = process::run_blocking(spec, Some(Duration::from_millis(500)))
                    {
                        tracing::debug!(
                            module = "SSH",
                            code = "SSH-014",
                            alias = %alias,
                            error = %err,
                            "Bounded ssh -O exit failed during executor drop"
                        );
                    }
                }
                Ok(false) => {}
                Err(error) => {
                    tracing::error!(
                        module = "SSH",
                        code = "SSH-014",
                        alias = %alias,
                        error = %error,
                        "Cannot inspect SSH master ownership during cleanup"
                    );
                    continue;
                }
            }
            match owner.finish_shutdown(&sock) {
                Ok(true) => {
                    tracing::warn!(
                        module = "SSH",
                        code = "SSH-014",
                        alias = %alias,
                        "Terminated the owned SSH master after its control exit did not finish"
                    )
                }
                Ok(false) => {}
                Err(error) => {
                    tracing::error!(
                        module = "SSH",
                        code = "SSH-014",
                        alias = %alias,
                        error = %error,
                        "Could not confirm owned SSH master cleanup"
                    )
                }
            }
        }
    }
}

/// Records one remote command as running on its alias until the command future ends. A future
/// dropped before its command settled (task aborted, app closing) stops the remote group.
struct RunningJob {
    cleanup: Arc<MasterCleanupGuard>,
    alias: String,
    job_id: String,
    settled: bool,
}

impl RunningJob {
    fn start(cleanup: &Arc<MasterCleanupGuard>, alias: &str, job_id: &str) -> Self {
        cleanup.jobs.start(alias, job_id);
        Self {
            cleanup: Arc::clone(cleanup),
            alias: alias.to_string(),
            job_id: job_id.to_string(),
            settled: false,
        }
    }
}

impl Drop for RunningJob {
    fn drop(&mut self) {
        if !self.settled {
            self.cleanup
                .stop_jobs_blocking(&self.alias, std::slice::from_ref(&self.job_id));
        }
        self.cleanup.jobs.finish(&self.alias, &self.job_id);
    }
}

#[derive(Debug, Clone)]
pub struct SystemSshExecutor {
    binary: String,
    connect_timeout_secs: u64,
    socket_dir: PathBuf,
    config_path: Option<PathBuf>,
    cleanup: Arc<MasterCleanupGuard>,
}

impl Default for SystemSshExecutor {
    fn default() -> Self {
        let binary = resolve_ssh_binary("ssh");
        let socket_dir = default_ssh_socket_dir();
        Self::new(binary, 8, socket_dir, default_ssh_config_path())
    }
}

impl SystemSshExecutor {
    pub fn new(
        binary: impl Into<String>,
        connect_timeout_secs: u64,
        socket_dir: PathBuf,
        config_path: Option<PathBuf>,
    ) -> Self {
        let bin = binary.into();
        let cleanup = Arc::new(MasterCleanupGuard {
            binary: bin.clone(),
            socket_dir: socket_dir.clone(),
            config_path: config_path.clone(),
            active_aliases: Mutex::new(HashMap::new()),
            jobs: RemoteJobs::default(),
        });
        Self {
            binary: bin,
            connect_timeout_secs,
            socket_dir,
            config_path,
            cleanup,
        }
    }

    pub fn socket_dir(&self) -> &Path {
        &self.socket_dir
    }

    async fn track_master(&self, alias: &str) -> AppResult<()> {
        let socket = control_socket_path_for(&self.socket_dir, alias);
        {
            let aliases = self
                .cleanup
                .active_aliases
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            if let Some(Some(owner)) = aliases.get(alias) {
                if owner.is_current(&socket)? {
                    return Ok(());
                }
            }
        }
        self.cleanup.track(alias, None);
        let owner = super::master::OwnedMaster::capture(
            &self.binary,
            &self.build_control_args("check", alias),
            &socket,
        )
        .await?;
        self.cleanup.track(alias, owner);
        Ok(())
    }

    /// Runs one short local `ssh` invocation (`-O forward|cancel`, `-G`) under the probe timeout.
    async fn probe_output(&self, args: &[String]) -> Result<std::process::Output, ProcessError> {
        let limits = RunLimits::new(Some(Duration::from_secs(SSH_PROBE_TIMEOUT_SECS)));
        process::output(ProcessSpec::new(&self.binary).args(args), limits).await
    }

    /// Stops the remote process groups of `job_ids` on `alias`; true only when confirmed gone.
    async fn stop_remote_jobs(&self, alias: &str, job_ids: &[String]) -> bool {
        let spec = ProcessSpec::new(&self.binary).args(self.cleanup.stop_jobs_args(alias, job_ids));
        let out = process::output(spec, RunLimits::new(Some(Duration::from_secs(3)))).await;
        let detail = match out {
            Ok(output) if output.status.success() => return true,
            Ok(output) => format!(
                "exit {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ),
            Err(err) => err.to_string(),
        };
        tracing::warn!(
            module = "SSH",
            code = kernel::error::SSH_DISCONNECT_REMOTE_UNCONFIRMED,
            alias = %alias,
            jobs = job_ids.len(),
            detail = %detail,
            "Could not confirm remote SSH commands stopped; they may still be running"
        );
        false
    }

    fn ensure_socket_dir(&self) -> AppResult<()> {
        if !platform_supports_control_master() {
            return Ok(());
        }
        match fs::symlink_metadata(&self.socket_dir) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(AppError::coded(
                        "SSH-004",
                        ErrorClass::UserFixable,
                        format!(
                            "Refusing to use symlink or non-directory SSH socket path '{}'",
                            self.socket_dir.display()
                        ),
                    ));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir_all(&self.socket_dir).map_err(|create_err| {
                    AppError::coded(
                        "SSH-004",
                        ErrorClass::UserFixable,
                        format!(
                            "Failed to create SSH socket directory '{}'",
                            self.socket_dir.display()
                        ),
                    )
                    .with_cause(create_err.to_string())
                })?;
                let created_meta = fs::symlink_metadata(&self.socket_dir).map_err(|meta_err| {
                    AppError::coded(
                        "SSH-004",
                        ErrorClass::UserFixable,
                        format!(
                            "Failed to inspect SSH socket directory '{}'",
                            self.socket_dir.display()
                        ),
                    )
                    .with_cause(meta_err.to_string())
                })?;
                if created_meta.file_type().is_symlink() || !created_meta.is_dir() {
                    return Err(AppError::coded(
                        "SSH-004",
                        ErrorClass::UserFixable,
                        format!(
                            "Refusing to use symlink or non-directory SSH socket path '{}'",
                            self.socket_dir.display()
                        ),
                    ));
                }
            }
            Err(err) => {
                return Err(AppError::coded(
                    "SSH-004",
                    ErrorClass::UserFixable,
                    format!(
                        "Failed to inspect SSH socket directory '{}'",
                        self.socket_dir.display()
                    ),
                )
                .with_cause(err.to_string()));
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = fs::Permissions::from_mode(0o700);
            fs::set_permissions(&self.socket_dir, perms).map_err(|err| {
                AppError::coded(
                    "SSH-004",
                    ErrorClass::UserFixable,
                    format!(
                        "Failed to tighten permissions (0700) on SSH socket directory '{}'",
                        self.socket_dir.display()
                    ),
                )
                .with_cause(err.to_string())
            })?;
        }
        Ok(())
    }

    /// Builds hardened non-interactive OpenSSH command arguments.
    /// Always enforces `BatchMode=yes`, `StrictHostKeyChecking=yes` (never `accept-new` or `no`),
    /// `--` option termination, and Unix `ControlMaster=auto` + short `ControlPath` when supported.
    pub fn build_command_args(
        &self,
        alias: &str,
        command: &str,
        use_control_master: bool,
    ) -> Vec<String> {
        let mut args = vec![
            "-o".to_string(),
            "BatchMode=yes".to_string(),
            "-o".to_string(),
            "StrictHostKeyChecking=yes".to_string(),
            "-o".to_string(),
            format!("ConnectTimeout={}", self.connect_timeout_secs),
        ];

        if let Some(ref cfg_path) = self.config_path {
            if cfg_path.exists() {
                args.push("-F".to_string());
                args.push(cfg_path.to_string_lossy().into_owned());
            }
        }

        if use_control_master {
            let sock = control_socket_path_for(&self.socket_dir, alias);
            args.push("-o".to_string());
            args.push("ControlMaster=auto".to_string());
            args.push("-o".to_string());
            args.push(format!("ControlPath={}", sock.to_string_lossy()));
            args.push("-o".to_string());
            args.push(format!("ControlPersist={CONTROL_PERSIST_SPEC}"));
            args.push("-o".to_string());
            args.push(format!("ServerAliveInterval={SERVER_ALIVE_INTERVAL_SECS}"));
            args.push("-o".to_string());
            args.push(format!("ServerAliveCountMax={SERVER_ALIVE_COUNT_MAX}"));
        }

        args.push("--".to_string());
        args.push(alias.to_string());
        args.push(command.to_string());
        args
    }

    pub fn build_control_args(&self, control_op: &str, alias: &str) -> Vec<String> {
        let sock = control_socket_path_for(&self.socket_dir, alias);
        let mut args = vec![
            "-O".to_string(),
            control_op.to_string(),
            "-S".to_string(),
            sock.to_string_lossy().into_owned(),
        ];
        if let Some(ref cfg_path) = self.config_path {
            if cfg_path.exists() {
                args.push("-F".to_string());
                args.push(cfg_path.to_string_lossy().into_owned());
            }
        }
        args.push("--".to_string());
        args.push(alias.to_string());
        args
    }

    /// Builds `ssh -O <forward|cancel> -L <local>:localhost:<remote> -S <sock> [--] <alias>`
    /// reusing the existing ControlMaster socket without opening a new connection (R12).
    pub fn build_forward_args(
        &self,
        control_op: &str,
        local_port: u16,
        remote_port: u16,
        alias: &str,
    ) -> Vec<String> {
        let sock = control_socket_path_for(&self.socket_dir, alias);
        let spec = format_local_forward_spec(local_port, remote_port);
        let mut args = vec![
            "-O".to_string(),
            control_op.to_string(),
            "-L".to_string(),
            spec,
            "-S".to_string(),
            sock.to_string_lossy().into_owned(),
        ];
        if let Some(ref cfg_path) = self.config_path {
            if cfg_path.exists() {
                args.push("-F".to_string());
                args.push(cfg_path.to_string_lossy().into_owned());
            }
        }
        args.push("--".to_string());
        args.push(alias.to_string());
        args
    }
}

#[async_trait]
impl SshDriver for SystemSshExecutor {
    fn list_config_aliases(&self) -> AppResult<Vec<SshConfigAlias>> {
        let Some(ref path) = self.config_path else {
            return Ok(Vec::new());
        };
        parse_ssh_config_file(path)
    }

    async fn check_state(&self, host: &SshHostConfig) -> AppResult<SshHostState> {
        validate_ssh_alias(&host.alias)?;
        if !platform_supports_control_master() {
            // Section 6.8 Pitfall 1: Windows OpenSSH lacks ControlMaster; report DirectAvailable.
            return Ok(SshHostState::DirectAvailable);
        }

        let sock = control_socket_path_for(&self.socket_dir, &host.alias);
        if !sock.exists() {
            return Ok(SshHostState::Disconnected);
        }

        let args = self.build_control_args("check", &host.alias);
        let output = process::run(
            ProcessSpec::new(&self.binary).args(&args),
            RunLimits::new(Some(Duration::from_secs(5))),
        )
        .await;

        match output {
            Ok(out) if out.status.success() => Ok(SshHostState::Connected),
            _ => Ok(SshHostState::Disconnected),
        }
    }

    async fn connect(&self, host: &SshHostConfig) -> AppResult<SshHostState> {
        validate_ssh_alias(&host.alias)?;
        self.ensure_socket_dir()?;

        let out = self
            .run_command(
                host,
                "echo noexp_ssh_ok",
                Duration::from_secs(SSH_PROBE_TIMEOUT_SECS),
                None,
            )
            .await?;

        if out.exit_code == 0 {
            if platform_supports_control_master() {
                Ok(SshHostState::Connected)
            } else {
                Ok(SshHostState::DirectAvailable)
            }
        } else {
            let detail = if !out.stderr.trim().is_empty() {
                out.stderr.trim().to_string()
            } else {
                format!("exit code {}", out.exit_code)
            };
            Err(AppError::Ssh(format!(
                "SSH connection test failed for {}: {detail}",
                host.alias
            )))
        }
    }

    async fn disconnect(&self, host: &SshHostConfig) -> AppResult<()> {
        validate_ssh_alias(&host.alias)?;
        if !platform_supports_control_master() {
            return Ok(());
        }

        // Stop remote commands still running on this host before their channels close.
        let running = self.cleanup.jobs.running(&host.alias);
        let remote_stopped =
            running.is_empty() || self.stop_remote_jobs(&host.alias, &running).await;

        let sock = control_socket_path_for(&self.socket_dir, &host.alias);
        #[cfg(unix)]
        let socket_identity = super::master::socket_identity(&sock)?;
        let master = super::master::running_pid(
            &self.binary,
            &self.build_control_args("check", &host.alias),
            &sock,
        )
        .await?;
        let args = self.build_control_args("exit", &host.alias);
        let res = process::output(
            ProcessSpec::new(&self.binary).args(&args),
            RunLimits::new(Some(Duration::from_secs(5))),
        )
        .await;

        match res {
            Ok(output) if !output.status.success() => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                tracing::debug!(
                    module = "SSH",
                    code = "SSH-015",
                    alias = %host.alias,
                    stderr = %stderr.trim(),
                    "ssh -O exit returned non-zero (master may already be stopped)"
                );
            }
            Err(err) => {
                tracing::warn!(
                    module = "SSH",
                    code = "SSH-015",
                    alias = %host.alias,
                    error = %err,
                    "ssh -O exit did not complete"
                );
            }
            Ok(_) => {}
        }

        if let Some(pid) = master {
            super::master::wait_for_exit(pid).await?;
        }
        #[cfg(unix)]
        if let Some(current) = super::master::socket_identity(&sock)? {
            if Some(current) != socket_identity {
                return Err(AppError::Ssh(
                    "SSH control socket changed during disconnect; retry closing the current connection".into(),
                ));
            }
            fs::remove_file(&sock).map_err(|error| {
                AppError::Ssh(format!("Cannot remove stopped SSH control socket: {error}"))
            })?;
        }
        self.cleanup.untrack(&host.alias);
        if !remote_stopped {
            // The connection is closed either way; the user must still learn that remote work
            // may outlive it (stop_remote_jobs already logged the detail).
            return Err(AppError::coded(
                kernel::error::SSH_DISCONNECT_REMOTE_UNCONFIRMED,
                ErrorClass::Transient,
                format!("{SSH_DISCONNECT_REMOTE_WARNING} [host: {}]", host.alias),
            ));
        }
        Ok(())
    }

    async fn run_command(
        &self,
        host: &SshHostConfig,
        command: &str,
        timeout: Duration,
        cancel_rx: Option<watch::Receiver<bool>>,
    ) -> AppResult<SshRawOutput> {
        validate_ssh_alias(&host.alias)?;
        self.ensure_socket_dir()?;

        let use_mux = platform_supports_control_master();
        let job_id = uuid::Uuid::new_v4().simple().to_string();
        let args =
            self.build_command_args(&host.alias, &wrap_remote_command(&job_id, command), use_mux);
        let mut job = RunningJob::start(&self.cleanup, &host.alias, &job_id);
        let started = Instant::now();

        // The whole local ssh tree is killed on timeout or cancel inside `process::run`.
        let limits = RunLimits::new(Some(timeout)).cancel_on(cancel_rx);
        let output = match process::output(ProcessSpec::new(&self.binary).args(&args), limits).await
        {
            Ok(output) => {
                job.settled = true;
                output
            }
            Err(err @ ProcessError::Spawn { .. }) => {
                job.settled = true;
                return Err(AppError::Ssh(format!(
                    "Failed to launch SSH binary '{}': {err}",
                    self.binary
                )));
            }
            Err(ProcessError::TimedOut { .. }) => {
                let stopped = self
                    .stop_remote_jobs(&host.alias, std::slice::from_ref(&job.job_id))
                    .await;
                job.settled = true;
                let remote = if stopped {
                    "the remote command was stopped"
                } else {
                    "the remote command may still be running"
                };
                return Err(AppError::Ssh(format!(
                    "SSH command timed out after {}ms on {}; {remote}",
                    timeout.as_millis(),
                    host.alias
                )));
            }
            Err(ProcessError::Cancelled { .. }) => {
                let stopped = self
                    .stop_remote_jobs(&host.alias, std::slice::from_ref(&job.job_id))
                    .await;
                job.settled = true;
                let notice = if stopped {
                    SSH_CANCELLED_REMOTE_STOPPED
                } else {
                    SSH_CANCELLED_REMOTE_WARNING
                };
                tracing::info!(module = "SSH", code = "SSH-013", alias = %host.alias, "{notice}");
                return Err(AppError::Cancelled(format!(
                    "{notice} [host: {}]",
                    host.alias
                )));
            }
            Err(err) => {
                job.settled = true;
                return Err(AppError::Ssh(format!("SSH process wait failed: {err}")));
            }
        };

        if use_mux && output.status.success() {
            self.track_master(&host.alias).await?;
        }

        let duration_ms = started.elapsed().as_millis() as u64;
        let exit_code = output.status.code().unwrap_or(-1);
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();

        Ok(SshRawOutput {
            exit_code,
            stdout,
            stderr,
            duration_ms,
        })
    }

    async fn forward_port(
        &self,
        host: &SshHostConfig,
        local_port: u16,
        remote_port: u16,
    ) -> AppResult<SshPortForward> {
        validate_ssh_alias(&host.alias)?;
        if remote_port == 0 {
            return Err(AppError::InvalidInput(
                "Remote forward port must be between 1 and 65535".to_string(),
            ));
        }
        if !platform_supports_control_master() {
            return Err(AppError::Ssh(
                "OpenSSH ControlMaster port forwarding is not supported on this platform"
                    .to_string(),
            ));
        }
        let (actual_local_port, notice) = pick_local_forward_port(local_port)?;
        let args = self.build_forward_args("forward", actual_local_port, remote_port, &host.alias);
        let output = self.probe_output(&args).await.map_err(|err| match err {
            ProcessError::TimedOut { .. } => AppError::Ssh(format!(
                "Timed out waiting for ssh -O forward on {}",
                host.alias
            )),
            err => AppError::Ssh(format!(
                "Failed to spawn ssh -O forward on {}: {err}",
                host.alias
            )),
        })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let detail = if stderr.is_empty() {
                format!("exit status {}", output.status)
            } else {
                stderr
            };
            return Err(AppError::Ssh(format!(
                "SSH port forward {} -> localhost:{} failed on {}: {detail}",
                actual_local_port, remote_port, host.alias
            )));
        }

        if let Some(ref conflict_notice) = notice {
            tracing::info!(
                module = "SSH",
                code = "SSH-029",
                alias = %host.alias,
                requested_local_port = local_port,
                actual_local_port,
                remote_port,
                "{conflict_notice}"
            );
        }

        Ok(SshPortForward {
            local_port: actual_local_port,
            remote_port,
            requested_local_port: local_port,
            notice,
        })
    }

    /// Resolves the address and user `known_hosts` file OpenSSH applies to `alias` (`ssh -G`),
    /// so host key trust reads and writes the same file the connection checks.
    async fn host_key_target(&self, alias: &str) -> AppResult<(String, u16, PathBuf)> {
        validate_ssh_alias(alias)?;
        let mut args = Vec::new();
        if let Some(ref cfg_path) = self.config_path {
            if cfg_path.exists() {
                args.push("-F".to_string());
                args.push(cfg_path.to_string_lossy().into_owned());
            }
        }
        args.extend(["-G".to_string(), "--".to_string(), alias.to_string()]);
        let out = self.probe_output(&args).await.map_err(|err| match err {
            ProcessError::TimedOut { .. } => {
                AppError::Ssh(format!("Timed out resolving SSH settings for {alias}"))
            }
            err => AppError::Ssh(format!("Failed to run ssh -G for {alias}: {err}")),
        })?;
        if !out.status.success() {
            return Err(AppError::Ssh(format!(
                "ssh -G failed for {alias}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let value = |key: &str| {
            text.lines().find_map(|line| {
                line.split_once(' ')
                    .filter(|(k, _)| *k == key)
                    .map(|(_, v)| v.trim().to_string())
            })
        };
        let host = value("hostname").unwrap_or_else(|| alias.to_string());
        let port = value("port").and_then(|p| p.parse().ok()).unwrap_or(22);
        let files = value("userknownhostsfile").ok_or_else(|| {
            AppError::Ssh(format!("ssh -G reported no UserKnownHostsFile for {alias}"))
        })?;
        // `ssh -G` joins several files with spaces without quoting; a single path may contain spaces.
        let first = if Path::new(&expand_home(&files)).exists() {
            files.clone()
        } else {
            files
                .split_whitespace()
                .next()
                .unwrap_or(&files)
                .to_string()
        };
        Ok((host, port, PathBuf::from(expand_home(&first))))
    }

    async fn cancel_forward(
        &self,
        host: &SshHostConfig,
        local_port: u16,
        remote_port: u16,
    ) -> AppResult<bool> {
        validate_ssh_alias(&host.alias)?;
        if !platform_supports_control_master() {
            return Ok(false);
        }
        let args = self.build_forward_args("cancel", local_port, remote_port, &host.alias);
        let output = self.probe_output(&args).await.map_err(|err| match err {
            ProcessError::TimedOut { .. } => AppError::Ssh(format!(
                "Timed out waiting for ssh -O cancel on {}",
                host.alias
            )),
            err => AppError::Ssh(format!(
                "Failed to spawn ssh -O cancel on {}: {err}",
                host.alias
            )),
        })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            tracing::warn!(
                module = "SSH",
                code = "SSH-030",
                alias = %host.alias,
                local_port,
                remote_port,
                stderr = %stderr,
                "ssh -O cancel returned non-zero"
            );
            return Ok(false);
        }
        Ok(true)
    }
}
