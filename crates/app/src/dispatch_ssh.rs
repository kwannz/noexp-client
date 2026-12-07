//! 职责：SSH 主机档案、指纹信任确认（`AskGate::TrustHost`）、端口转发与远端命令执行编排（`dispatch_ssh.rs`）。
//! 边界与依赖：归属 `crates/app`，协调 `core::SshManager`、`AskGate`、`BackgroundTaskTracker` 与 `drivers::ssh`。
//! 核心不变量/约束：未知或变更主机指纹必经用户审批后写入 `known_hosts`（拒绝变更指纹报 `SSH-032`）；审批前即登记后台任务以保证随时可停止。

use std::future::Future;
use tokio::sync::watch;

use core::guard::require_ssh_command_mode;
use core::tools::ssh_manager::SshExecResult;
use core::{assess_ssh_command, request_trust_host_and_persist, AskOutcome, HostKeyChallenge};
use kernel::{
    AppError, AppResult, BackgroundTaskStatus, Conversation, ErrorClass, EventSink, RunEvent,
    SshExecRequest, SshHostConfig, SshHostSummary, DEFAULT_STORED_OUTPUT_INLINE_CHARS,
};

use crate::wiring::AppContext;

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

fn stopped_before_running() -> AppError {
    AppError::Cancelled("SSH command stopped before it was approved; it did not run".to_string())
}

pub(crate) fn remote_terminal_task_id(exec_id: &str) -> String {
    format!("ssh:{exec_id}")
}

impl AppContext {
    pub(crate) fn emit_ssh_summary(
        res: AppResult<SshHostSummary>,
        sink: &dyn EventSink,
    ) -> AppResult<SshHostSummary> {
        let summary = res?;
        sink.emit(RunEvent::SshStatusUpdated(summary.clone()));
        Ok(summary)
    }

    pub async fn save_ssh_profile(
        &self,
        profile: &SshHostConfig,
        sink: &dyn EventSink,
    ) -> AppResult<SshHostSummary> {
        Self::emit_ssh_summary(self.ssh.save_profile(profile).await, sink)
    }

    pub async fn delete_ssh_profile(&self, profile_id: &str) -> AppResult<bool> {
        self.ssh.delete_profile(profile_id).await
    }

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

    #[allow(clippy::too_many_arguments, clippy::redundant_closure)]
    pub(crate) async fn try_trust_unknown_ssh_host_with_hooks<FScan, FPersist>(
        &self,
        alias: &str,
        conversation_id: &str,
        previous_fingerprint: Option<String>,
        mut cancel_rx: Option<watch::Receiver<bool>>,
        sink: &dyn EventSink,
        scan_fn: FScan,
        persist_fn: FPersist,
    ) -> AppResult<bool>
    where
        FScan: Future<Output = AppResult<drivers::ssh::ScannedHostKey>>,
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
            cancel_rx.as_mut(),
            sink,
            persist_fn,
        )
        .await
    }

    async fn confirm_ssh_host_key(
        &self,
        alias: &str,
        conversation_id: &str,
        refusal: HostKeyRefusal,
        cancel_rx: Option<watch::Receiver<bool>>,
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
                cancel_rx,
                sink,
                drivers::ssh::scan_host_key(&host, port),
                |ch| {
                    let entry = drivers::ssh::ScannedHostKey {
                        host: ch.host.clone(),
                        port: ch.port,
                        key_type: ch.key_type.clone(),
                        fingerprint: ch.fingerprint.clone(),
                        known_hosts_line: ch.known_hosts_line.clone(),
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
                    format!("The host key of '{alias}' changed (stored: {stored}); the new key was not trusted ({reason})"),
                ))
            }
            (_, other) => other,
        }
    }

    async fn run_with_host_key_trust<T, Fut>(
        &self,
        first: AppResult<T>,
        alias: &str,
        conversation_id: &str,
        cancel_rx: Option<watch::Receiver<bool>>,
        sink: &dyn EventSink,
        retry: impl FnOnce() -> Fut,
    ) -> AppResult<T>
    where
        Fut: Future<Output = AppResult<T>>,
    {
        match first {
            Ok(val) => Ok(val),
            Err(err) => match host_key_refusal(&err) {
                Some(refusal) => match self
                    .confirm_ssh_host_key(alias, conversation_id, refusal, cancel_rx, sink)
                    .await?
                {
                    true => retry().await,
                    false => Err(AppError::Cancelled(
                        "SSH host key verification cancelled".to_string(),
                    )),
                },
                None => Err(err),
            },
        }
    }

    pub async fn connect_ssh_profile(
        &self,
        profile_id: &str,
        read_only_mode: bool,
        sink: &dyn EventSink,
    ) -> AppResult<SshHostSummary> {
        let first = self.ssh.connect_profile(profile_id, read_only_mode).await;
        let initial_error = first.as_ref().err().map(ToString::to_string);
        let final_attempt = if first.as_ref().is_err_and(|e| host_key_refusal(e).is_some()) {
            let alias = self.ssh.get_profile(profile_id).await?.alias;
            self.run_with_host_key_trust(first, &alias, "", None, sink, || {
                self.ssh.connect_profile(profile_id, read_only_mode)
            })
            .await
        } else {
            first
        };
        match final_attempt {
            Ok(profile) => Self::emit_ssh_summary(Ok(profile), sink),
            Err(err) => {
                if let Some(initial_error) = initial_error {
                    let updated = self
                        .ssh
                        .finish_connect_failure(profile_id, &initial_error, &err)
                        .await?;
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
        Self::emit_ssh_summary(self.ssh.disconnect_profile(profile_id).await, sink)
    }

    pub async fn execute_ssh_command(
        &self,
        req: SshExecRequest,
        sink: &dyn EventSink,
    ) -> AppResult<SshExecResult> {
        self.execute_ssh_command_with_cancel(req, None, sink).await
    }

    #[allow(clippy::redundant_closure)]
    pub(crate) async fn execute_ssh_command_with_cancel(
        &self,
        req: SshExecRequest,
        mut parent_cancel: Option<watch::Receiver<bool>>,
        sink: &dyn EventSink,
    ) -> AppResult<SshExecResult> {
        let profile = self.ssh.get_profile(&req.profile_id).await?;
        let conv_id = req.conversation_id.clone().unwrap_or_else(|| String::new());
        let mode = match req
            .conversation_id
            .as_deref()
            .filter(|id| !id.trim().is_empty())
        {
            Some(id) => self.store.get_conversation(id)?.permission_mode,
            None => self.store.get_config()?.default_permission_mode,
        };
        require_ssh_command_mode(mode, &req.command)?;
        let exec_id = req
            .exec_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("ssh-{}", uuid::Uuid::new_v4().simple()));
        let task_id = remote_terminal_task_id(&exec_id);
        if self
            .background_tracker
            .list_tasks()
            .iter()
            .any(|t| t.task_id == task_id && t.cancellable)
        {
            return Err(AppError::InvalidInput(format!(
                "Terminal command {exec_id} is already running"
            )));
        }

        let finding = assess_ssh_command(&profile.alias, &req.command, profile.read_only_mode);
        if let Some(f) = finding.as_ref().filter(|f| f.denied_by_policy) {
            return Err(AppError::ApprovalRejected(f.summary.clone()));
        }
        let (ssh_task_id, mut cancel_rx) = self.track_ssh_start(
            task_id,
            &req.profile_id,
            &profile.alias,
            &req.command,
            req.conversation_id.clone(),
            sink,
        );
        let execution = async {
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
                    if let Err(AppError::Cancelled(msg)) = &result {
                        self.background_tracker.update_task(
                            &ssh_task_id,
                            Some(BackgroundTaskStatus::Cancelled),
                            None,
                            Some(Some("cancelled".to_string())),
                            Some(msg.clone()),
                            None,
                            sink,
                        );
                    } else {
                        self.track_ssh_finish(&ssh_task_id, &result, sink);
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
                .await
                .and_then(|result| {
                    let changed = drivers::ssh::is_changed_host_key_error(&result.stderr);
                    let unknown = drivers::ssh::is_unknown_host_key_error(&result.stderr);
                    if result.exit_code == 255 && (changed || unknown) {
                        Err(AppError::Ssh(result.stderr))
                    } else {
                        Ok(result)
                    }
                });
            let final_res = self
                .run_with_host_key_trust(
                    exec_res,
                    &profile.alias,
                    &conv_id,
                    Some(cancel_rx.clone()),
                    sink,
                    || {
                        self.ssh.execute_command_for_conversation(
                            req.conversation_id.as_deref(),
                            &req.profile_id,
                            &req.command,
                            DEFAULT_STORED_OUTPUT_INLINE_CHARS,
                            Some(cancel_rx),
                        )
                    },
                )
                .await;
            self.track_ssh_finish(&ssh_task_id, &final_res, sink);
            final_res
        };
        tokio::pin!(execution);
        tokio::select! {
            biased;
            _ = async {
                match parent_cancel.as_mut() {
                    Some(cancel) => { let _closed = cancel.wait_for(|value| *value).await; }
                    None => std::future::pending::<()>().await,
                }
            } => {
                let _cancelled = self.background_tracker.prepare_cancel(&ssh_task_id);
                execution.await
            }
            result = &mut execution => result,
        }
    }
}
