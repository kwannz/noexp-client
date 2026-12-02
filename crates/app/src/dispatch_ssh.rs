//! SSH host, trust, forward and command handlers (`crates/app/src/dispatch_ssh.rs`).

use core::guard::require_ssh_command_mode;
use core::tools::ssh_manager::SshExecResult;
use core::{assess_ssh_command, request_trust_host_and_persist, AskOutcome, HostKeyChallenge};
use kernel::{
    AppError, AppResult, BackgroundTaskStatus, Conversation, ErrorClass, EventSink, RunEvent,
    SshConfigAlias, SshExecRequest, SshHostConfig, SshHostSummary,
    DEFAULT_STORED_OUTPUT_INLINE_CHARS,
};

use crate::wiring::AppContext;

/// Why OpenSSH refused a host key, read from its error text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HostKeyRefusal {
    Unknown,
    Changed,
}

fn host_key_refusal(err: &AppError) -> Option<HostKeyRefusal> {
    let text = err.to_string();
    if drivers::ssh::is_changed_host_key_error(&text) {
        Some(HostKeyRefusal::Changed)
    } else if drivers::ssh::is_unknown_host_key_error(&text) {
        Some(HostKeyRefusal::Unknown)
    } else {
        None
    }
}

/// The remote command was stopped while it waited for confirmation; it never ran.
fn stopped_before_running() -> AppError {
    AppError::Cancelled("SSH command stopped before it was approved; it did not run".to_string())
}

/// Background task id of a remote terminal command, keyed by the terminal's exec id so Stop
/// reaches exactly that command (`cancel_terminal_command`).
pub(crate) fn remote_terminal_task_id(exec_id: &str) -> String {
    format!("ssh:{exec_id}")
}

impl AppContext {
    pub fn list_ssh_config_aliases(&self) -> AppResult<Vec<SshConfigAlias>> {
        self.ssh.list_config_aliases()
    }

    pub async fn list_ssh_profiles(&self) -> AppResult<Vec<SshHostSummary>> {
        self.ssh.list_profiles().await
    }

    pub async fn save_ssh_profile(
        &self,
        profile: &SshHostConfig,
        sink: &dyn EventSink,
    ) -> AppResult<SshHostSummary> {
        let saved = self.ssh.save_profile(profile).await?;
        sink.emit(RunEvent::SshStatusUpdated(saved.clone()));
        Ok(saved)
    }

    pub async fn set_ssh_remote_dir(
        &self,
        profile_id: &str,
        remote_dir: Option<&str>,
        sink: &dyn EventSink,
    ) -> AppResult<SshHostSummary> {
        let summary = self.ssh.set_remote_dir(profile_id, remote_dir).await?;
        sink.emit(RunEvent::SshStatusUpdated(summary.clone()));
        Ok(summary)
    }

    pub fn delete_ssh_profile(&self, profile_id: &str) -> AppResult<bool> {
        self.ssh.delete_profile(profile_id)
    }

    /// Stores which saved SSH server the conversation works on (`None` = local).
    pub async fn bind_conversation_ssh(
        &self,
        conversation_id: &str,
        profile_id: Option<&str>,
    ) -> AppResult<Conversation> {
        if let Some(id) = profile_id {
            self.ssh.get_profile(id).await?;
        }
        self.store
            .set_conversation_ssh_profile(conversation_id, profile_id)
    }

    /// Shows the scanned SSH host fingerprint through `AskGate(AskKind::TrustHost)` and runs
    /// `persist_fn` (writing `known_hosts`) only when the user approves (S-07, SSH-01).
    pub(crate) async fn try_trust_unknown_ssh_host_with_hooks<FScan, FPersist>(
        &self,
        alias: &str,
        conversation_id: &str,
        previous_fingerprint: Option<String>,
        sink: &dyn EventSink,
        scan_fn: FScan,
        persist_fn: FPersist,
    ) -> AppResult<bool>
    where
        FScan: std::future::Future<Output = AppResult<drivers::ssh::ScannedHostKey>>,
        FPersist: FnOnce(&HostKeyChallenge) -> AppResult<()>,
    {
        let scanned = scan_fn.await?;
        let challenge = HostKeyChallenge {
            alias: alias.to_string(),
            host: scanned.host,
            port: scanned.port,
            key_type: scanned.key_type,
            fingerprint: scanned.fingerprint,
            known_hosts_line: scanned.known_hosts_line,
            previous_fingerprint,
        };
        request_trust_host_and_persist(
            &self.approval_gate,
            None,
            conversation_id,
            &challenge,
            None,
            sink,
            persist_fn,
        )
        .await
    }

    /// Asks the user to trust the host key OpenSSH refused. An unknown key is appended to the
    /// alias's `known_hosts`; a changed key replaces the stored one only after re-confirmation,
    /// and a refusal of a changed key is reported as `SSH-032`.
    async fn confirm_ssh_host_key(
        &self,
        alias: &str,
        conversation_id: &str,
        refusal: HostKeyRefusal,
        sink: &dyn EventSink,
    ) -> AppResult<bool> {
        let (host, port, known_hosts_path) = self.ssh.host_key_target(alias).await?;
        let previous_fingerprint = match refusal {
            HostKeyRefusal::Unknown => None,
            HostKeyRefusal::Changed => Some(
                drivers::ssh::known_host_fingerprint(&known_hosts_path, &host, port)?
                    .unwrap_or_else(|| format!("not readable from {}", known_hosts_path.display())),
            ),
        };
        let result = self
            .try_trust_unknown_ssh_host_with_hooks(
                alias,
                conversation_id,
                previous_fingerprint.clone(),
                sink,
                drivers::ssh::scan_host_key(&host, port),
                |challenge| {
                    let entry = drivers::ssh::ScannedHostKey {
                        host: challenge.host.clone(),
                        port: challenge.port,
                        key_type: challenge.key_type.clone(),
                        fingerprint: challenge.fingerprint.clone(),
                        known_hosts_line: challenge.known_hosts_line.clone(),
                    };
                    match refusal {
                        HostKeyRefusal::Unknown => {
                            drivers::ssh::append_trusted_host_key(&known_hosts_path, &entry)
                        }
                        HostKeyRefusal::Changed => {
                            drivers::ssh::replace_trusted_host_key(&known_hosts_path, &entry)
                        }
                    }
                },
            )
            .await;
        match (previous_fingerprint, result) {
            (Some(stored), Err(AppError::ApprovalRejected(reason))) => {
                tracing::warn!(module = "SSH", code = "SSH-032", alias = %alias, "Changed SSH host key was not re-confirmed");
                Err(AppError::coded(
                    "SSH-032",
                    ErrorClass::UserFixable,
                    format!(
                        "The host key of '{alias}' changed (stored: {stored}); the new key was not trusted ({reason})"
                    ),
                ))
            }
            (_, other) => other,
        }
    }

    pub async fn connect_ssh_profile(
        &self,
        profile_id: &str,
        read_only_mode: bool,
        sink: &dyn EventSink,
    ) -> AppResult<SshHostSummary> {
        let first_attempt = self.ssh.connect_profile(profile_id, read_only_mode).await;
        let final_attempt = match first_attempt {
            Ok(profile) => Ok(profile),
            Err(err) => match host_key_refusal(&err) {
                Some(refusal) => {
                    let profile = self.ssh.get_profile(profile_id).await?;
                    match self
                        .confirm_ssh_host_key(&profile.alias, "", refusal, sink)
                        .await
                    {
                        Ok(true) => self.ssh.connect_profile(profile_id, read_only_mode).await,
                        Ok(false) => Err(AppError::Cancelled(
                            "SSH host key verification cancelled".to_string(),
                        )),
                        Err(trust_err) => Err(trust_err),
                    }
                }
                None => Err(err),
            },
        };
        match final_attempt {
            Ok(profile) => {
                sink.emit(RunEvent::SshStatusUpdated(profile.clone()));
                Ok(profile)
            }
            Err(err) => {
                if let Ok(mut updated) = self.ssh.get_profile(profile_id).await {
                    updated.last_error = Some(err.to_string());
                    sink.emit(RunEvent::SshStatusUpdated(updated));
                }
                Err(err)
            }
        }
    }

    pub async fn disconnect_ssh_profile(
        &self,
        profile_id: &str,
        sink: &dyn EventSink,
    ) -> AppResult<SshHostSummary> {
        let profile = self.ssh.disconnect_profile(profile_id).await?;
        sink.emit(RunEvent::SshStatusUpdated(profile.clone()));
        Ok(profile)
    }

    pub async fn add_ssh_port_forward(
        &self,
        profile_id: &str,
        local_port: u16,
        remote_port: u16,
        sink: &dyn EventSink,
    ) -> AppResult<SshHostSummary> {
        let profile = self
            .ssh
            .add_port_forward(profile_id, local_port, remote_port)
            .await?;
        sink.emit(RunEvent::SshStatusUpdated(profile.clone()));
        Ok(profile)
    }

    pub async fn cancel_ssh_port_forward(
        &self,
        profile_id: &str,
        local_port: u16,
        remote_port: u16,
        sink: &dyn EventSink,
    ) -> AppResult<SshHostSummary> {
        let profile = self
            .ssh
            .cancel_port_forward(profile_id, local_port, remote_port)
            .await?;
        sink.emit(RunEvent::SshStatusUpdated(profile.clone()));
        Ok(profile)
    }

    pub async fn execute_ssh_command(
        &self,
        req: SshExecRequest,
        sink: &dyn EventSink,
    ) -> AppResult<SshExecResult> {
        let profile = self.ssh.get_profile(&req.profile_id).await?;
        let conv_id = match req.conversation_id.as_deref() {
            Some(id) => id.to_string(),
            None => String::new(),
        };
        // The conversation's permission mode applies on a server as it does locally.
        let mode = match req
            .conversation_id
            .as_deref()
            .filter(|id| !id.trim().is_empty())
        {
            Some(id) => self.store.get_conversation(id)?.permission_mode,
            None => self.store.get_config()?.default_permission_mode,
        };
        require_ssh_command_mode(mode, &req.command)?;
        let exec_id = match req
            .exec_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            Some(id) => id.to_string(),
            None => format!("ssh-{}", uuid::Uuid::new_v4().simple()),
        };
        let task_id = remote_terminal_task_id(&exec_id);
        if self
            .background_tracker
            .list_tasks()
            .iter()
            .any(|task| task.task_id == task_id && task.cancellable)
        {
            return Err(AppError::InvalidInput(format!(
                "Terminal command {exec_id} is already running"
            )));
        }

        let finding = assess_ssh_command(&profile.alias, &req.command, profile.read_only_mode);
        if let Some(finding) = finding.as_ref().filter(|f| f.denied_by_policy) {
            return Err(AppError::ApprovalRejected(finding.summary.clone()));
        }
        // Tracked before any confirmation so Stop reaches a command still waiting for approval.
        let (ssh_task_id, mut cancel_rx) = self.track_ssh_start(
            task_id,
            &req.profile_id,
            &profile.alias,
            &req.command,
            req.conversation_id.clone(),
            sink,
        );
        if let Some(finding) = finding {
            self.background_tracker.update_task(
                &ssh_task_id,
                None,
                None,
                Some(Some("awaiting_approval".to_string())),
                Some(format!("Waiting for approval to run on {}", profile.alias)),
                None,
                sink,
            );
            let approval = finding.into_approval_request(conv_id.clone(), None);
            let refused = match self
                .approval_gate
                .ask_and_wait(None, approval, Some(&mut cancel_rx), sink)
                .await
            {
                AskOutcome::Approved { .. } if *cancel_rx.borrow() => {
                    Some(stopped_before_running())
                }
                AskOutcome::Approved { .. } => None,
                AskOutcome::Denied { error, .. } => Some(error),
                AskOutcome::Cancelled => Some(stopped_before_running()),
            };
            if let Some(err) = refused {
                let result = Err(err);
                match &result {
                    // Nothing reached the host, so the task is plainly cancelled (not "may still run").
                    Err(AppError::Cancelled(msg)) => {
                        self.background_tracker.update_task(
                            &ssh_task_id,
                            Some(BackgroundTaskStatus::Cancelled),
                            None,
                            Some(Some("cancelled".to_string())),
                            Some(msg.clone()),
                            None,
                            sink,
                        );
                    }
                    _ => self.track_ssh_finish(&ssh_task_id, &result, sink),
                }
                return result;
            }
            self.background_tracker.update_task(
                &ssh_task_id,
                None,
                None,
                Some(Some("running".to_string())),
                Some(format!("Executing on {}", profile.alias)),
                None,
                sink,
            );
        }

        let exec_res = self
            .ssh
            .execute_command_for_conversation(
                req.conversation_id.as_deref(),
                &req.profile_id,
                &req.command,
                DEFAULT_STORED_OUTPUT_INLINE_CHARS,
                Some(cancel_rx.clone()),
            )
            .await;

        let final_res = match exec_res {
            Ok(res) => Ok(res),
            Err(err) => match host_key_refusal(&err) {
                Some(refusal) => match self
                    .confirm_ssh_host_key(&profile.alias, &conv_id, refusal, sink)
                    .await
                {
                    Ok(true) => {
                        self.ssh
                            .execute_command_for_conversation(
                                req.conversation_id.as_deref(),
                                &req.profile_id,
                                &req.command,
                                DEFAULT_STORED_OUTPUT_INLINE_CHARS,
                                Some(cancel_rx),
                            )
                            .await
                    }
                    Ok(false) => Err(AppError::Cancelled(
                        "SSH host key verification cancelled".to_string(),
                    )),
                    Err(trust_err) => Err(trust_err),
                },
                None => Err(err),
            },
        };
        self.track_ssh_finish(&ssh_task_id, &final_res, sink);
        final_res
    }
}
