//! 职责：协调远端 SSH 命令登记、取消和进程组回收。
//! 边界与依赖：通过真实 OpenSSH 执行远端 /bin/sh，随机任务路径只保存生命周期状态。
//! 核心不变量：取消先于登记也不能迟发命令；只对完整有效的进程组记录报告停止成功。

use std::collections::HashMap;
use std::sync::Mutex;

/// Cancel notice when the remote process group was confirmed stopped.
pub(crate) const SSH_CANCELLED_REMOTE_STOPPED: &str =
    "Cancelled SSH command; the remote command was stopped (已取消，远端命令已停止)";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CleanupOutcome {
    Complete,
    FilesPending,
    Unconfirmed,
}

impl CleanupOutcome {
    pub(super) fn cancel_notice(self) -> &'static str {
        match self {
            Self::Complete => SSH_CANCELLED_REMOTE_STOPPED,
            Self::FilesPending => "Cancelled SSH command; the remote command was stopped, but its temporary files still need cleanup (已取消，远端命令已停止，但临时文件仍需清理)",
            Self::Unconfirmed => super::client::SSH_CANCELLED_REMOTE_WARNING,
        }
    }

    pub(super) fn stop_notice(self) -> &'static str {
        match self {
            Self::Complete => "the remote command was stopped",
            Self::FilesPending => {
                "the remote command was stopped, but its temporary files still need cleanup"
            }
            Self::Unconfirmed => "the remote command may still be running",
        }
    }
}

pub(super) fn unconfirmed_remote_error(alias: &str, outcome: CleanupOutcome) -> kernel::AppError {
    let detail = if outcome == CleanupOutcome::FilesPending {
        "Disconnected; the remote commands stopped, but their temporary files could not be removed; retry disconnect (已断开，远端命令已停止，但临时文件尚未清理，请重试断开)"
    } else {
        "Disconnected, but could not confirm the remote commands stopped; they may still be running (已断开，但无法确认远端命令已停止，可能仍在运行)"
    };
    kernel::AppError::coded(
        kernel::error::SSH_DISCONNECT_REMOTE_UNCONFIRMED,
        kernel::ErrorClass::Transient,
        format!("{detail} [host: {alias}]"),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CleanupStage {
    Stop,
    Clear,
}

fn pid_file(job_id: &str) -> String {
    format!("/tmp/noexp-ssh-{job_id}.pid")
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// Publish a complete PID before admission; a prior cancellation prevents the user command.
/// The exclusive temporary file and hard link never expose a partially written PID record.
pub(crate) fn wrap_remote_command(job_id: &str, command: &str) -> String {
    let script = r#"u=$(umask)
umask 077
p=$1
c="$p.cancel"
t="$p.tmp"
if ! (set -C; printf '%s\n' "$$" > "$t") 2>/dev/null; then
    echo 'Cannot create remote SSH job record' >&2; exit 125
fi
if ! ln "$t" "$p" 2>/dev/null; then
    rm -f "$t"; echo 'Cannot publish remote SSH job record' >&2; exit 125
fi
rm -f "$t"
if [ -e "$c" ] || [ -L "$c" ]; then
    if [ -f "$c" ] && [ ! -L "$c" ] && [ -O "$c" ]; then
        printf 'stopped:%s\n' "$$" > "$c"
    fi
    rm -f "$p"; exit 130
fi
umask "$u"
/bin/sh -c "$2"
s=$?
if [ -f "$p" ] && [ ! -L "$p" ] && [ -O "$p" ] &&
   [ ! -e "$p.finished" ] && [ ! -L "$p.finished" ]; then
    ln "$p" "$p.finished" 2>/dev/null
fi
if [ ! -f "$p.finished" ] || [ -L "$p.finished" ] || ! [ "$p" -ef "$p.finished" ]; then
    rm -f "$p"
    echo 'Cannot publish remote SSH completion record; remote completion remains unconfirmed' >&2
fi
exit "$s""#;
    format!(
        "exec /bin/sh -c {} noexp {} {}",
        shell_quote(script),
        shell_quote(&pid_file(job_id)),
        shell_quote(command)
    )
}

/// Stops recorded groups (TERM, then KILL after 2s). A cancellation record also blocks
/// a session that reaches the wrapper after this bounded cleanup has already returned.
/// Missing or malformed PIDs remain unconfirmed until the wrapper acknowledges the stop.
pub(crate) fn stop_remote_jobs_script(job_ids: &[String]) -> String {
    let script = r#"umask 077
r=0
for p do
    c="$p.cancel"
    (set -C; : > "$c") 2>/dev/null
    if [ ! -f "$c" ] || [ -L "$c" ] || [ ! -O "$c" ]; then r=3; continue; fi
    if [ -f "$p.closed" ] && [ ! -L "$p.closed" ] && [ "$c" -ef "$p.closed" ]; then
        printf '%s\n' "$p"; continue
    fi
    g=; wait_only=0; i=0
    while [ "$i" -lt 50 ]; do
        if [ -e "$p.finished" ] || [ -L "$p.finished" ]; then
            if [ -f "$p" ] && [ ! -L "$p" ] && [ -O "$p" ] &&
               [ -f "$p.finished" ] && [ ! -L "$p.finished" ] && [ "$p" -ef "$p.finished" ]; then
                IFS= read -r g < "$p"; wait_only=1
            fi
            break
        fi
        if IFS= read -r ack < "$c"; then
            case "$ack" in stopped:*) g=${ack#stopped:}; wait_only=1; break;; esac
        fi
        if [ -f "$p" ] && [ ! -L "$p" ] && [ -O "$p" ]; then
            IFS= read -r g < "$p"; break
        fi
        sleep 0.01; i=$((i+1))
    done
    case "$g" in ''|*[!0-9]*) r=3; continue;; esac
    if ! [ "$g" -gt 1 ] 2>/dev/null; then r=3; continue; fi
    if [ "$wait_only" -eq 0 ]; then kill -s TERM -- "-$g" 2>/dev/null; fi
    i=0
    while kill -0 -- "-$g" 2>/dev/null && [ "$i" -lt 20 ]; do
        sleep 0.1; i=$((i+1))
    done
    if [ "$wait_only" -eq 0 ]; then kill -s KILL -- "-$g" 2>/dev/null; fi
    sleep 0.05
    if kill -0 -- "-$g" 2>/dev/null; then
        r=1
    else
        if ln "$c" "$p.closed" 2>/dev/null || [ "$c" -ef "$p.closed" ]; then
            printf '%s\n' "$p"
        else
            r=3
        fi
    fi
done
exit "$r""#;
    remote_script(script, job_ids)
}

/// Remove the source before its terminal hard link. A delayed older Stop can no longer
/// publish a terminal record after Clear revoked its source, even if its reply was lost.
pub(super) fn clear_remote_jobs_script(job_ids: &[String]) -> String {
    remote_script(
        r#"r=0
for p do
    if rm -f "$p.cancel" && rm -f "$p" "$p.tmp" "$p.closed" "$p.finished"; then
        printf '%s\n' "$p"
    else
        r=1
    fi
done
exit "$r""#,
        job_ids,
    )
}

fn remote_script(script: &str, job_ids: &[String]) -> String {
    let files = job_ids
        .iter()
        .map(|id| shell_quote(&pid_file(id)))
        .collect::<Vec<_>>()
        .join(" ");
    format!("exec /bin/sh -c {} noexp {files}", shell_quote(script))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JobState {
    Running,
    Stopping,
    Stopped,
}

impl JobState {
    fn stage(self) -> CleanupStage {
        match self {
            Self::Running | Self::Stopping => CleanupStage::Stop,
            Self::Stopped => CleanupStage::Clear,
        }
    }
}

/// Owns commands through remote stop confirmation and retryable temporary-file cleanup.
#[derive(Debug, Default)]
pub(crate) struct RemoteJobs {
    by_alias: Mutex<HashMap<String, HashMap<String, JobState>>>,
}

impl RemoteJobs {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, HashMap<String, JobState>>> {
        self.by_alias
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn start(&self, alias: &str, job_id: &str) {
        self.lock()
            .entry(alias.to_string())
            .or_default()
            .insert(job_id.to_string(), JobState::Running);
    }

    pub(crate) fn finish(&self, alias: &str, job_id: &str) {
        let mut jobs = self.lock();
        if let Some(set) = jobs.get_mut(alias) {
            if set.get(job_id) == Some(&JobState::Running) {
                set.remove(job_id);
            }
            if set.is_empty() {
                jobs.remove(alias);
            }
        }
    }

    /// A received remote exit permits normal metadata cleanup only while no Stop owns the
    /// job. SSH's ambiguous transport exit keeps the full group-verification requirement.
    pub(super) fn claim_returned(&self, alias: &str, job_id: &str, remote_finished: bool) -> bool {
        let mut all = self.lock();
        let Some(state) = all.get_mut(alias).and_then(|jobs| jobs.get_mut(job_id)) else {
            return false;
        };
        if *state != JobState::Running {
            return false;
        }
        *state = if remote_finished {
            JobState::Stopped
        } else {
            JobState::Stopping
        };
        true
    }

    pub(super) fn begin_stage(
        &self,
        alias: &str,
        requested: &[String],
        stage: CleanupStage,
    ) -> Vec<String> {
        let mut all = self.lock();
        let Some(jobs) = all.get_mut(alias) else {
            return Vec::new();
        };
        let mut selected = Vec::new();
        for id in requested {
            if let Some(state) = jobs.get_mut(id).filter(|state| state.stage() == stage) {
                if *state == JobState::Running {
                    *state = JobState::Stopping;
                }
                selected.push(id.clone());
            }
        }
        selected
    }

    /// Consume only complete acknowledgements for requested IDs. A Stop receipt is retained
    /// as Clear until pure metadata deletion has its own receipt, which can safely be replayed.
    pub(super) fn acknowledge(
        &self,
        alias: &str,
        requested: &[String],
        stage: CleanupStage,
        output: &[u8],
    ) {
        let output = String::from_utf8_lossy(output);
        let mut all = self.lock();
        let Some(jobs) = all.get_mut(alias) else {
            return;
        };
        for job_id in requested {
            let record = pid_file(job_id);
            if jobs.get(job_id).is_none_or(|state| state.stage() != stage)
                || !output.lines().any(|line| line == record)
            {
                continue;
            }
            match stage {
                CleanupStage::Stop => {
                    jobs.insert(job_id.clone(), JobState::Stopped);
                }
                CleanupStage::Clear => {
                    jobs.remove(job_id);
                }
            }
        }
        if jobs.is_empty() {
            all.remove(alias);
        }
    }

    pub(super) fn outcome(&self, alias: &str, requested: &[String]) -> CleanupOutcome {
        let all = self.lock();
        let Some(jobs) = all.get(alias) else {
            return CleanupOutcome::Complete;
        };
        let mut files_pending = false;
        for id in requested {
            match jobs.get(id) {
                Some(JobState::Running | JobState::Stopping) => return CleanupOutcome::Unconfirmed,
                Some(JobState::Stopped) => files_pending = true,
                None => {}
            }
        }
        if files_pending {
            CleanupOutcome::FilesPending
        } else {
            CleanupOutcome::Complete
        }
    }

    pub(crate) fn running(&self, alias: &str) -> Vec<String> {
        self.lock()
            .get(alias)
            .map_or_else(Vec::new, |set| set.keys().cloned().collect())
    }
}
