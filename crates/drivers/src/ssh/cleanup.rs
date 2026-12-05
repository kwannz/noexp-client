//! 职责：统一显式退出与 Drop 的受管 SSH 主连接和远端任务清理。
//! 边界与依赖：仅经 process 入口调用 OpenSSH，复用原生进程与 socket 身份。
//! 核心不变量：不能确认归属时保留登记并报错；清理不依赖最后一个 AppContext 引用释放。

use super::client::{control_socket_path_for, platform_supports_control_master};
use super::remote_job::{stop_remote_jobs_script, RemoteJobs};
use crate::process::{self, ProcessSpec};
use kernel::{AppError, AppResult};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Owns explicit and Drop cleanup for this executor's recorded ControlMasters.
#[derive(Debug)]
pub(super) struct MasterCleanupGuard {
    pub(super) binary: String,
    pub(super) socket_dir: PathBuf,
    pub(super) config_path: Option<PathBuf>,
    pub(super) active_aliases: Mutex<HashMap<String, Option<super::master::OwnedMaster>>>,
    pub(super) jobs: RemoteJobs,
}

impl MasterCleanupGuard {
    /// `ssh` arguments that run the stop script for `job_ids` over the alias's existing master
    /// (`ControlMaster=no`: never becomes a new master; bounded by a short connect timeout).
    pub(super) fn stop_jobs_args(&self, alias: &str, job_ids: &[String]) -> Vec<String> {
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

    pub(super) fn track(&self, alias: &str, owner: Option<super::master::OwnedMaster>) {
        let mut guard = self
            .active_aliases
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let entry = guard.entry(alias.to_string()).or_insert(None);
        if owner.is_some() {
            *entry = owner;
        }
    }

    pub(super) fn untrack(&self, alias: &str) {
        let mut guard = self
            .active_aliases
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.remove(alias);
    }
}

impl MasterCleanupGuard {
    pub(super) fn shutdown(&self) -> AppResult<()> {
        if !platform_supports_control_master() {
            return Ok(());
        }
        let aliases: Vec<_> = self
            .active_aliases
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .drain()
            .collect();
        let mut failure = None;
        for (alias, owner) in aliases {
            if let Err(error) = self.close_owned(&alias, owner.as_ref()) {
                tracing::error!(
                    module = "SSH",
                    code = "SSH-014",
                    alias = %alias,
                    error = %error,
                    "Could not confirm owned SSH master cleanup"
                );
                self.track(&alias, owner);
                failure.get_or_insert(error);
            }
        }
        failure.map_or(Ok(()), Err)
    }

    fn close_owned(
        &self,
        alias: &str,
        owner: Option<&super::master::OwnedMaster>,
    ) -> AppResult<()> {
        let socket = control_socket_path_for(&self.socket_dir, alias);
        let Some(owner) = owner else {
            return if socket.exists() {
                Err(AppError::Ssh("SSH master identity was not established; retained its control socket without signaling an unknown process".into()))
            } else {
                Ok(())
            };
        };
        if owner.is_current(&socket)? {
            let mut spec = ProcessSpec::new(&self.binary)
                .args(["-O", "exit", "-S"])
                .arg(&socket);
            if let Some(config) = &self.config_path {
                spec = spec.arg("-F").arg(config);
            }
            let spec = spec.arg("--").arg(alias);
            if let Err(error) = process::run_blocking(spec, Some(Duration::from_millis(500))) {
                tracing::debug!(
                    module = "SSH",
                    code = "SSH-014",
                    alias = %alias,
                    error = %error,
                    "Bounded ssh -O exit failed during owned connection cleanup"
                );
            }
        }
        if owner.finish_shutdown(&socket)? {
            tracing::warn!(
                module = "SSH",
                code = "SSH-014",
                alias = %alias,
                "Terminated the owned SSH master after its control exit did not finish"
            );
        }
        Ok(())
    }
}

impl Drop for MasterCleanupGuard {
    fn drop(&mut self) {
        if let Err(error) = self.shutdown() {
            tracing::error!(
                module = "SSH",
                code = "SSH-014",
                error = %error,
                "SSH cleanup remains unconfirmed at executor drop"
            );
        }
    }
}

/// Records one remote command as running on its alias until the command future ends. A future
/// dropped before its command settled (task aborted, app closing) stops the remote group.
pub(super) struct RunningJob {
    cleanup: Arc<MasterCleanupGuard>,
    alias: String,
    pub(super) job_id: String,
    pub(super) settled: bool,
}

impl RunningJob {
    pub(super) fn start(cleanup: &Arc<MasterCleanupGuard>, alias: &str, job_id: &str) -> Self {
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
