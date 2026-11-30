use chrono::Utc;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::watch;
use uuid::Uuid;

use crate::context::offload_large_output;
use kernel::{
    AppError, AppResult, BrowserAction, BrowserDriver, BrowserSpaceStatus, EventSink,
    HarnessEvent, HarnessPhase, HarnessPhasePayload, OffloadedRef, Store, ToolCallRequest,
    DEFAULT_OFFLOAD_INLINE_CHARS,
};

use crate::guard::guardrails::{
    assess_browser_actions, assess_ssh_command, ApprovalGate, AskOutcome,
};
use crate::tools::SshManager;

pub(crate) struct ToolExecContext<'a> {
    pub store: &'a dyn Store,
    pub browser: &'a dyn BrowserDriver,
    pub approvals: &'a ApprovalGate,
    pub ssh: &'a SshManager,
    pub run_id: &'a str,
    pub conversation_id: &'a str,
    pub message_id: &'a str,
    pub cancel_rx: &'a mut watch::Receiver<bool>,
}

impl<'a> ToolExecContext<'a> {
    fn emit_phase(&self, sink: &dyn EventSink, phase: HarnessPhase, detail: Option<String>) {
        sink.emit(HarnessEvent::Phase(HarnessPhasePayload {
            run_id: self.run_id.to_string(),
            conversation_id: self.conversation_id.to_string(),
            message_id: self.message_id.to_string(),
            phase,
            detail,
        }));
    }

    pub(crate) async fn execute_agent_tool(
        &mut self,
        tc: &ToolCallRequest,
        sink: &dyn EventSink,
    ) -> AppResult<ToolExecOutcome> {
        if *self.cancel_rx.borrow() {
            return Ok(ToolExecOutcome::Cancelled);
        }
        match tc.name.as_str() {
            "ego_browser_run" => self.run_browser_tool(tc, sink).await,
            "ssh_exec" => self.run_ssh_tool(tc, sink).await,
            "fetch_ref" => self.run_fetch_ref_tool(tc),
            other => Ok(ToolExecOutcome::Output(format!(
                "Unknown tool '{other}'. Available tools: ego_browser_run, ssh_exec, fetch_ref."
            ))),
        }
    }

    pub(crate) async fn run_browser_tool(
        &mut self,
        tc: &ToolCallRequest,
        sink: &dyn EventSink,
    ) -> AppResult<ToolExecOutcome> {
        #[derive(Deserialize)]
        struct BrowserToolArgs {
            #[serde(default, alias = "spaceId")]
            space_id: Option<String>,
            actions: Vec<BrowserAction>,
            #[serde(default, alias = "taskDoneCleanup")]
            task_done_cleanup: bool,
        }

        let args: BrowserToolArgs = serde_json::from_str(&tc.arguments).map_err(|e| {
            AppError::InvalidInput(format!("Invalid ego_browser_run arguments: {e}"))
        })?;

        let existing_spaces = match self.browser.list_spaces().await {
            Ok(spaces) => spaces,
            Err(err) => {
                tracing::warn!(
                    code = "BRW-012",
                    run_id = %self.run_id,
                    error = %err,
                    "Failed to list browser spaces before tool execution; allocating fresh space if needed"
                );
                Vec::new()
            }
        };
        let (space_id, current_url) = match args.space_id.as_deref().filter(|s| !s.trim().is_empty())
        {
            Some(id) => {
                if let Some(found) = existing_spaces.iter().find(|s| s.space_id == id) {
                    (found.space_id.clone(), Some(found.url.clone()))
                } else {
                    let allocated = self
                        .browser
                        .allocate_space(Some(self.conversation_id.to_string()))
                        .await?;
                    sink.emit(HarnessEvent::BrowserSpaceUpdated(allocated.clone()));
                    (allocated.space_id, Some(allocated.url))
                }
            }
            None => {
                if let Some(existing) = existing_spaces
                    .iter()
                    .find(|s| s.conversation_id.as_deref() == Some(self.conversation_id))
                {
                    (existing.space_id.clone(), Some(existing.url.clone()))
                } else {
                    let allocated = self
                        .browser
                        .allocate_space(Some(self.conversation_id.to_string()))
                        .await?;
                    sink.emit(HarnessEvent::BrowserSpaceUpdated(allocated.clone()));
                    (allocated.space_id, Some(allocated.url))
                }
            }
        };

        tracing::info!(
            module = "TOL",
            run_id = %self.run_id,
            space_id = %space_id,
            actions = ?crate::guard::summarize_actions_for_log(&args.actions),
            "Executing browser compound actions"
        );

        if let Some(finding) = assess_browser_actions(&args.actions, current_url.as_deref(), None) {
            if finding.denied_by_policy {
                return Err(AppError::ApprovalRejected(finding.summary));
            }
            if let Err(err) = self
                .browser
                .set_space_status(&space_id, BrowserSpaceStatus::AwaitingApproval)
                .await
            {
                tracing::warn!(
                    code = "BRW-011",
                    space_id = %space_id,
                    error = %err,
                    "Failed to update browser space to AwaitingApproval"
                );
            }
            self.emit_space_state(&space_id, sink).await;

            self.emit_phase(
                sink,
                HarnessPhase::AwaitingApproval,
                Some(finding.summary.clone()),
            );

            let approval_req =
                finding.into_approval_request(self.conversation_id.to_string(), Some(space_id.clone()));
            let decision_outcome = self
                .approvals
                .ask_and_wait(Some(self.run_id), approval_req, Some(self.cancel_rx), sink)
                .await;

            match decision_outcome {
                AskOutcome::Cancelled => {
                    if let Err(err) = self
                        .browser
                        .set_space_status(&space_id, BrowserSpaceStatus::Idle)
                        .await
                    {
                        tracing::warn!(
                            code = "BRW-011",
                            space_id = %space_id,
                            error = %err,
                            "Failed to reset browser space to Idle after cancellation"
                        );
                    }
                    self.emit_space_state(&space_id, sink).await;
                    return Ok(ToolExecOutcome::Cancelled);
                }
                AskOutcome::Approved { .. } => {}
                AskOutcome::Denied { error, .. } => {
                    if let Err(status_err) = self
                        .browser
                        .set_space_status(&space_id, BrowserSpaceStatus::Idle)
                        .await
                    {
                        tracing::warn!(
                            code = "BRW-011",
                            space_id = %space_id,
                            error = %status_err,
                            "Failed to reset browser space to Idle after approval rejection"
                        );
                    }
                    self.emit_space_state(&space_id, sink).await;
                    return Err(error);
                }
            }

            self.emit_phase(
                sink,
                HarnessPhase::ExecutingTool,
                Some("Approval granted; executing ego_browser_run".to_string()),
            );
        }

        let exec_res = {
            let mut cancel_watch = self.cancel_rx.clone();
            tokio::select! {
                biased;
                _ = wait_until_cancelled(&mut cancel_watch) => {
                    if let Err(err) = self
                        .browser
                        .set_space_status(&space_id, BrowserSpaceStatus::Idle)
                        .await
                    {
                        tracing::warn!(
                            code = "BRW-011",
                            space_id = %space_id,
                            error = %err,
                            "Failed to reset browser space to Idle after tool cancellation"
                        );
                    }
                    self.emit_space_state(&space_id, sink).await;
                    return Ok(ToolExecOutcome::Cancelled);
                }
                res = self
                    .browser
                    .execute_compound_actions(&space_id, &args.actions, args.task_done_cleanup) => {
                    res?
                }
            }
        };
        self.emit_space_state(&space_id, sink).await;

        let payload = json!({
            "spaceId": exec_res.space_id,
            "url": exec_res.url,
            "title": exec_res.title,
            "cleanedUp": exec_res.cleaned_up,
            "stepLogs": exec_res.step_logs,
            "semanticSnapshot": exec_res.semantic_snapshot,
        });
        Ok(ToolExecOutcome::Output(serde_json::to_string(&payload)?))
    }

    async fn run_ssh_tool(
        &mut self,
        tc: &ToolCallRequest,
        sink: &dyn EventSink,
    ) -> AppResult<ToolExecOutcome> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct SshToolArgs {
            #[serde(alias = "profileId")]
            profile_id: String,
            command: String,
        }

        let args: SshToolArgs = serde_json::from_str(&tc.arguments)
            .map_err(|e| AppError::InvalidInput(format!("Invalid ssh_exec arguments: {e}")))?;

        let profile = self.ssh.get_profile(&args.profile_id).await?;
        if let Some(finding) =
            assess_ssh_command(&profile.alias, &args.command, profile.read_only_mode)
        {
            if finding.denied_by_policy {
                return Err(AppError::ApprovalRejected(finding.summary));
            }
            self.emit_phase(
                sink,
                HarnessPhase::AwaitingApproval,
                Some(finding.summary.clone()),
            );

            let approval_req =
                finding.into_approval_request(self.conversation_id.to_string(), None);
            let decision_outcome = self
                .approvals
                .ask_and_wait(Some(self.run_id), approval_req, Some(self.cancel_rx), sink)
                .await;

            match decision_outcome {
                AskOutcome::Cancelled => {
                    return Ok(ToolExecOutcome::Cancelled);
                }
                AskOutcome::Approved { .. } => {}
                AskOutcome::Denied { error, .. } => {
                    return Err(error);
                }
            }

            self.emit_phase(
                sink,
                HarnessPhase::ExecutingTool,
                Some(format!("Approval granted; executing ssh_exec on {}", profile.alias)),
            );
        }

        let exec_res = match self
            .ssh
            .execute_command_for_conversation(
                Some(self.conversation_id),
                &profile.id,
                &args.command,
                DEFAULT_OFFLOAD_INLINE_CHARS,
                Some(self.cancel_rx.clone()),
            )
            .await
        {
            Ok(res) => res,
            Err(AppError::Cancelled(msg)) => {
                self.emit_phase(sink, HarnessPhase::Cancelled, Some(msg));
                return Ok(ToolExecOutcome::Cancelled);
            }
            Err(err) => return Err(err),
        };

        let payload = json!({
            "profileId": exec_res.profile_id,
            "host": exec_res.host,
            "command": exec_res.command,
            "exitCode": exec_res.exit_code,
            "stdout": exec_res.stdout,
            "stderr": exec_res.stderr,
            "offloadedRefId": exec_res.offloaded_ref_id,
            "durationMs": exec_res.duration_ms,
        });
        Ok(ToolExecOutcome::Output(serde_json::to_string(&payload)?))
    }

    fn run_fetch_ref_tool(&self, tc: &ToolCallRequest) -> AppResult<ToolExecOutcome> {
        #[derive(Deserialize)]
        struct FetchRefArgs {
            #[serde(alias = "refId")]
            ref_id: String,
        }

        let args: FetchRefArgs = serde_json::from_str(&tc.arguments)
            .map_err(|e| AppError::InvalidInput(format!("Invalid fetch_ref arguments: {e}")))?;

        let entry = self.store.get_offloaded_ref(args.ref_id.trim())?;
        let payload = json!({
            "refId": entry.ref_id,
            "source": entry.source,
            "totalChars": entry.total_chars,
            "content": entry.content,
        });
        Ok(ToolExecOutcome::Output(serde_json::to_string(&payload)?))
    }

    pub(crate) fn maybe_offload_tool_output(&self, tool_name: &str, raw: String) -> AppResult<String> {
        // Do not re-offload fetch_ref results (caller explicitly asked for full content).
        if tool_name == "fetch_ref" {
            return Ok(raw);
        }
        let short_id: String = Uuid::new_v4().to_string().chars().take(8).collect();
        let ref_id = format!("ref_tool_{short_id}");
        let (inline_text, was_offloaded) =
            offload_large_output(&ref_id, &raw, DEFAULT_OFFLOAD_INLINE_CHARS);
        if !was_offloaded {
            return Ok(raw);
        }

        let preview: String = inline_text.chars().take(240).collect();
        let entry = OffloadedRef {
            ref_id,
            source: format!("tool:{tool_name}"),
            preview,
            content: raw.clone(),
            total_chars: raw.chars().count(),
            created_at: Utc::now().to_rfc3339(),
        };
        self.store
            .save_offloaded_ref_for_conversation(Some(self.conversation_id), &entry)?;
        Ok(inline_text)
    }

    async fn emit_space_state(&self, space_id: &str, sink: &dyn EventSink) {
        if let Ok(spaces) = self.browser.list_spaces().await {
            if let Some(space) = spaces.into_iter().find(|s| s.space_id == space_id) {
                sink.emit(HarnessEvent::BrowserSpaceUpdated(space));
            }
        }
    }
}

pub(crate) enum ToolExecOutcome {
    Output(String),
    Cancelled,
}

async fn wait_until_cancelled(cancel_rx: &mut watch::Receiver<bool>) {
    while !*cancel_rx.borrow() {
        if cancel_rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use async_trait::async_trait;
    use kernel::{
        AppError, BrowserAction, BrowserDriver, BrowserExecResult, BrowserSpaceState,
        BrowserSpaceStatus, EventSink, HarnessEvent, SshDriver, SshHostConfig, SshHostState,
        SshRawOutput, ToolCallRequest,
    };
    use store::SqliteStore;
    use tokio::sync::watch;

    use crate::guard::ApprovalGate;
    use crate::tools::SshManager;

    use super::*;

    struct SlowBrowserDriver;

    #[async_trait]
    impl BrowserDriver for SlowBrowserDriver {
        async fn allocate_space(
            &self,
            conversation_id: Option<String>,
        ) -> Result<BrowserSpaceState, AppError> {
            Ok(BrowserSpaceState {
                space_id: "space-slow".to_string(),
                conversation_id,
                url: "https://example.com".to_string(),
                title: "Slow".to_string(),
                status: BrowserSpaceStatus::Idle,
                last_snapshot_summary: None,
                screenshot_base64: None,
                updated_at: String::new(),
            })
        }

        async fn release_space(&self, _space_id: &str) -> Result<bool, AppError> {
            Ok(true)
        }

        async fn list_spaces(&self) -> Result<Vec<BrowserSpaceState>, AppError> {
            Ok(Vec::new())
        }

        async fn execute_compound_actions(
            &self,
            _space_id: &str,
            _actions: &[BrowserAction],
            _task_done_cleanup: bool,
        ) -> Result<BrowserExecResult, AppError> {
            tokio::time::sleep(Duration::from_secs(30)).await;
            unreachable!("slow browser call must be cancelled before completing");
        }
    }

    struct IdleSshDriver;

    #[async_trait]
    impl SshDriver for IdleSshDriver {
        async fn check_state(&self, _host: &SshHostConfig) -> AppResult<SshHostState> {
            Ok(SshHostState::Disconnected)
        }

        async fn connect(&self, _host: &SshHostConfig) -> AppResult<SshHostState> {
            Ok(SshHostState::Connected)
        }

        async fn disconnect(&self, _host: &SshHostConfig) -> AppResult<()> {
            Ok(())
        }

        async fn run_command(
            &self,
            _host: &SshHostConfig,
            _command: &str,
            _timeout: Duration,
            _cancel_rx: Option<watch::Receiver<bool>>,
        ) -> AppResult<SshRawOutput> {
            Ok(SshRawOutput {
                exit_code: 0,
                stdout: String::new(),
                stderr: String::new(),
                duration_ms: 0,
            })
        }
    }

    #[tokio::test]
    async fn r03_cancelling_in_flight_browser_tool_returns_within_one_second() {
        let store = Arc::new(SqliteStore::open_in_memory().expect("in-memory store"));
        let browser = SlowBrowserDriver;
        let approvals = ApprovalGate::new();
        let ssh = SshManager::new(store.clone(), Arc::new(IdleSshDriver));
        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});

        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(40)).await;
            cancel_tx.send(true).expect("send cancel");
        });

        let started = Instant::now();
        let mut ctx = ToolExecContext {
            store: store.as_ref(),
            browser: &browser,
            approvals: &approvals,
            ssh: &ssh,
            run_id: "run-cancel-tool",
            conversation_id: "conv-1",
            message_id: "msg-1",
            cancel_rx: &mut cancel_rx,
        };
        let tc = ToolCallRequest {
            id: "tc-1".to_string(),
            name: "ego_browser_run".to_string(),
            arguments: r#"{"actions":[{"type":"navigate","url":"https://example.com"}]}"#
                .to_string(),
        };

        let outcome = ctx
            .execute_agent_tool(&tc, sink.as_ref())
            .await
            .expect("cancel must return Ok(Cancelled)");
        let elapsed = started.elapsed();
        assert!(matches!(outcome, ToolExecOutcome::Cancelled));
        assert!(
            elapsed < Duration::from_secs(1),
            "R-03: browser tool cancellation took {:?} (must be < 1s)",
            elapsed
        );
    }

    #[tokio::test]
    async fn s06_ssh_tool_rejects_model_supplied_alias_or_extra_ssh_options() {
        let store = Arc::new(SqliteStore::open_in_memory().expect("in-memory store"));
        let browser = SlowBrowserDriver;
        let approvals = ApprovalGate::new();
        let ssh = SshManager::new(store.clone(), Arc::new(IdleSshDriver));
        let (_cancel_tx, mut cancel_rx) = watch::channel(false);
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});

        let mut ctx = ToolExecContext {
            store: store.as_ref(),
            browser: &browser,
            approvals: &approvals,
            ssh: &ssh,
            run_id: "run-ssh-guard",
            conversation_id: "conv-1",
            message_id: "msg-1",
            cancel_rx: &mut cancel_rx,
        };
        let tc = ToolCallRequest {
            id: "tc-bad".to_string(),
            name: "ssh_exec".to_string(),
            arguments: r#"{"profile_id":"h1","command":"uptime","alias":"evil","ssh_options":["-oProxyCommand=id"]}"#
                .to_string(),
        };
        let err = match ctx.execute_agent_tool(&tc, sink.as_ref()).await {
            Ok(_) => panic!("model-supplied alias/options must be rejected"),
            Err(err) => err,
        };
        assert!(matches!(err, AppError::InvalidInput(_)));
    }
}
