//! Remote process groups for SSH commands (SSH-01).
//!
//! sshd starts every session's command as a new session and process group leader. Each command
//! is wrapped so that leader becomes `/bin/sh`, which records its group id in a remote pid file
//! and removes it when the command ends. Cancel, disconnect and app close then stop the whole
//! remote group through the master instead of only detaching the local `ssh` client.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

/// Cancel notice when the remote process group was confirmed stopped.
pub(crate) const SSH_CANCELLED_REMOTE_STOPPED: &str =
    "Cancelled SSH command; the remote command was stopped (已取消，远端命令已停止)";

fn pid_file(job_id: &str) -> String {
    format!("/tmp/noexp-ssh-{job_id}.pid")
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// Wraps `command` so its remote process group id is recorded for the life of the command.
/// The exit status of `command` is preserved.
pub(crate) fn wrap_remote_command(job_id: &str, command: &str) -> String {
    format!(
        "exec /bin/sh -c '{{ echo $$ > \"$1\"; }} 2>/dev/null; /bin/sh -c \"$2\"; s=$?; rm -f \"$1\"; exit $s' noexp {} {}",
        shell_quote(&pid_file(job_id)),
        shell_quote(command)
    )
}

/// Remote script that stops the recorded process groups (TERM, then KILL after 2s).
/// Exits 0 only when every listed job had a record and no process of its group remains.
pub(crate) fn stop_remote_jobs_script(job_ids: &[String]) -> String {
    let files = job_ids
        .iter()
        .map(|id| pid_file(id))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "exec /bin/sh -c 'r=0; for p in {files}; do \
         if [ ! -f \"$p\" ]; then r=3; continue; fi; g=$(cat \"$p\"); \
         kill -s TERM -- \"-$g\" 2>/dev/null; i=0; \
         while kill -0 -- \"-$g\" 2>/dev/null && [ $i -lt 20 ]; do sleep 0.1; i=$((i+1)); done; \
         kill -s KILL -- \"-$g\" 2>/dev/null; sleep 0.05; \
         if kill -0 -- \"-$g\" 2>/dev/null; then r=1; else rm -f \"$p\"; fi; \
         done; exit $r'"
    )
}

/// Commands currently running on each alias, by job id.
#[derive(Debug, Default)]
pub(crate) struct RemoteJobs {
    by_alias: Mutex<HashMap<String, HashSet<String>>>,
}

impl RemoteJobs {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, HashSet<String>>> {
        self.by_alias
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn start(&self, alias: &str, job_id: &str) {
        self.lock()
            .entry(alias.to_string())
            .or_default()
            .insert(job_id.to_string());
    }

    pub(crate) fn finish(&self, alias: &str, job_id: &str) {
        let mut jobs = self.lock();
        if let Some(set) = jobs.get_mut(alias) {
            set.remove(job_id);
            if set.is_empty() {
                jobs.remove(alias);
            }
        }
    }

    pub(crate) fn running(&self, alias: &str) -> Vec<String> {
        self.lock()
            .get(alias)
            .map_or_else(Vec::new, |set| set.iter().cloned().collect())
    }
}
