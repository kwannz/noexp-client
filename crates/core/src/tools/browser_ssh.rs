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

        let exec_res = self
            .browser
            .execute_compound_actions(&space_id, &args.actions, args.task_done_cleanup)
            .await?;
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

        let exec_res = self
            .ssh
            .execute_command_for_conversation(
                Some(self.conversation_id),
                &profile.id,
                &args.command,
                DEFAULT_OFFLOAD_INLINE_CHARS,
                Some(self.cancel_rx.clone()),
            )
            .await?;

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
