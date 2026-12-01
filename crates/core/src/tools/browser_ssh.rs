#[path = "browser_review.rs"]
pub mod review;

use std::collections::HashSet;

use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::watch;
use uuid::Uuid;

use crate::context::store_large_output;
use crate::context::recall::DEFAULT_RECALL_BUDGET_TOKENS;
use kernel::{
    AppError, AppResult, BackgroundTaskInfo, BackgroundTaskKind, BackgroundTaskStatus,
    BrowserAction, BrowserDriver, BrowserHandOffInfo, CapabilityKind, Embedder, EventSink,
    MemoryStore, PluginHost, RunEvent, RunPhase, RunPhasePayload, Store, StoredOutput,
    ToolCallRequest, DEFAULT_STORED_OUTPUT_INLINE_CHARS,
};

use crate::guard::guardrails::{assess_ssh_command_with_policy, AskGate, AskOutcome};
use crate::guard::mode_policy::{evaluate_mode_policy, M5Action, ModePolicyContext, SubsystemAction};
use crate::guard::workspace_sandbox::{is_read_only_inspection_command, PermissionVerdict};
use crate::guard::rules::GuardPolicy;
use crate::guard::user_rules::load_guard_policy_for_target;
use crate::tools::plugin_tool::{
    execute_plugin_tool, PluginToolOutcome, PluginToolSnapshot, PLUGIN_TOOL_PREFIX,
};
use crate::tools::remember::{
    execute_remember_tool, has_untrusted_content_overlap, RememberToolContext, RememberToolInput,
};
use crate::tools::request_capability::{
    execute_request_capability_json, REQUEST_CAPABILITY_TOOL_NAME,
};
use crate::tools::retrieve::{execute_retrieve_tool, RetrieveToolContext, RetrieveToolInput};
use crate::tools::SshManager;

pub(crate) struct ToolExecContext<'a> {
    pub store: &'a dyn Store,
    pub browser: &'a dyn BrowserDriver,
    pub approvals: &'a AskGate,
    pub ssh: &'a SshManager,
    pub memory_store: Option<&'a dyn MemoryStore>,
    pub embedder: Option<&'a dyn Embedder>,
    pub plugin_host: Option<&'a dyn PluginHost>,
    pub plugin_snapshot: Option<&'a PluginToolSnapshot>,
    pub plugin_guard_policy: Option<&'a GuardPolicy>,
    pub mounted_palace_ids: &'a [String],
    pub keyword_only_palaces: &'a HashSet<String>,
    pub tainted_by_untrusted: bool,
    pub untrusted_sources: &'a [String],
    pub run_id: &'a str,
    pub conversation_id: &'a str,
    pub message_id: &'a str,
    pub browser_space_override: Option<&'a str>,
    pub browser_page_label: Option<&'a str>,
    pub cancel_rx: &'a mut watch::Receiver<bool>,
}

impl<'a> ToolExecContext<'a> {
    fn emit_phase(&self, sink: &dyn EventSink, phase: RunPhase, detail: Option<String>) {
        sink.emit(RunEvent::Phase(RunPhasePayload {
            run_id: self.run_id.to_string(),
            conversation_id: self.conversation_id.to_string(),
            message_id: self.message_id.to_string(),
            phase,
            detail,
            seq: None,
            terminal: phase.is_terminal(),
        }));
    }

    pub(crate) async fn execute_agent_tool(
        &mut self,
        tc: &ToolCallRequest,
        sink: &dyn EventSink,
    ) -> AppResult<ToolExecOutcome> {
        if *self.cancel_rx.borrow() {
            return Ok(ToolExecOutcome::Cancelled(None));
        }
        match tc.name.as_str() {
            "ego_browser_run" => self.run_browser_tool(tc, sink).await,
            "ssh_exec" => self.run_ssh_tool(tc, sink).await,
            "fetch_ref" => self.run_fetch_ref_tool(tc),
            REQUEST_CAPABILITY_TOOL_NAME => self.run_request_capability_tool(tc, sink).await,
            "retrieve" => self.run_retrieve_tool(tc).await,
            "remember" => self.run_remember_tool(tc, sink).await,
            name if name.starts_with(PLUGIN_TOOL_PREFIX) => self.run_plugin_tool(tc, sink).await,
            other => Ok(ToolExecOutcome::Output(format!(
                "Unknown tool '{other}'. Available tools: ego_browser_run, ssh_exec, fetch_ref, retrieve, remember, request_capability, plugin.*."
            ))),
        }
    }

    async fn run_plugin_tool(
        &mut self,
        tc: &ToolCallRequest,
        sink: &dyn EventSink,
    ) -> AppResult<ToolExecOutcome> {
        let Some(host) = self.plugin_host else {
            return Err(AppError::InvalidInput(format!(
                "Plugin host is not configured for '{}'",
                tc.name
            )));
        };
        let empty = PluginToolSnapshot::default();
        let snapshot = match self.plugin_snapshot {
            Some(s) => s,
            None => &empty,
        };
        let owned_policy;
        let policy = match self.plugin_guard_policy {
            Some(p) => p,
            None => {
                owned_policy = load_guard_policy_for_target(self.store, "plugin");
                &owned_policy
            }
        };
        match execute_plugin_tool(
            self.store,
            host,
            self.approvals,
            policy,
            snapshot,
            self.run_id,
            self.conversation_id,
            &tc.name,
            &tc.arguments,
            self.cancel_rx,
            sink,
        )
        .await?
        {
            PluginToolOutcome::Output(out) => Ok(ToolExecOutcome::Output(out)),
            PluginToolOutcome::Cancelled => Ok(ToolExecOutcome::Cancelled(None)),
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
            #[serde(default)]
            actions: Vec<BrowserAction>,
            #[serde(default, alias = "captureScreenshot")]
            capture_screenshot: bool,
            #[serde(default, alias = "taskDoneCleanup")]
            task_done_cleanup: bool,
            #[serde(default, alias = "finishSpace")]
            finish_space: bool,
        }

        let args: BrowserToolArgs = serde_json::from_str(&tc.arguments).map_err(|e| {
            AppError::InvalidInput(format!("Invalid ego_browser_run arguments: {e}"))
        })?;
        let conv_mode = match self.store.get_conversation(self.conversation_id) {
            Ok(conv) => conv.permission_mode,
            Err(err) => {
                tracing::warn!(code = "BRW-038", conversation_id = %self.conversation_id, error = %err, "Failed to read conversation permission mode; defaulting to Plan");
                kernel::PermissionMode::Plan
            }
        };
        let has_browser_mutation = args
            .actions
            .iter()
            .any(|a| matches!(a, BrowserAction::Click { .. } | BrowserAction::Fill { .. }));
        let sub_act = if has_browser_mutation { SubsystemAction::BrowserMutating } else { SubsystemAction::BrowserReadOnly };
        let empty_cfg = kernel::GlobalConfig::default();
        if let PermissionVerdict::Deny { code, reason, .. } = evaluate_mode_policy(
            &ModePolicyContext { workspace_root: std::path::Path::new("."), mode: conv_mode, config: &empty_cfg, session_allowed_prefixes: &[], conversation_file_edits_granted: false },
            M5Action::Subsystem(sub_act),
        ) {
            return Err(AppError::coded(code, kernel::ErrorClass::UserFixable, reason));
        }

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
        let (preferred_profile, persisted_space_id) =
            match self.store.get_conversation(self.conversation_id) {
                Ok(conv) => (conv.browser_profile_id, conv.browser_space_id),
                Err(_) => (None, None),
            };
        let requested_id = self
            .browser_space_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| args.space_id.as_deref().map(str::trim).filter(|s| !s.is_empty()))
            .or_else(|| {
                persisted_space_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            });

        let matched_space = requested_id
            .and_then(|id| existing_spaces.iter().find(|s| s.space_id == id))
            .or_else(|| {
                existing_spaces
                    .iter()
                    .find(|s| s.conversation_id.as_deref() == Some(self.conversation_id))
            });

        // Sub-runs (which hold a dedicated page handle) MUST NEVER close the conversation's shared space (M14).
        let effective_finish_space = args.finish_space && self.browser_page_label.is_none();

        // Explicit finish_space without further actions closes the conversation's space cleanly (M14).
        if effective_finish_space && args.actions.is_empty() {
            let Some(target) = matched_space else {
                if let Err(err) = self.store.update_conversation_browser_state(
                    self.conversation_id,
                    None,
                    Some(kernel::BrowserControlState::Idle),
                    Some(None),
                ) {
                    tracing::warn!(
                        code = "BRW-037",
                        conversation_id = %self.conversation_id,
                        error = %err,
                        "Failed to clear persisted browser_space_id when space was already gone"
                    );
                }
                return Ok(ToolExecOutcome::Output(
                    json!({ "finished": false, "reason": "No active browsing space for this conversation." }).to_string(),
                ));
            };
            let finished = self.browser.finish_space(&target.space_id).await?;
            if let Err(err) = self.store.update_conversation_browser_state(
                self.conversation_id,
                None,
                Some(kernel::BrowserControlState::Idle),
                Some(None),
            ) {
                tracing::warn!(
                    code = "BRW-037",
                    conversation_id = %self.conversation_id,
                    space_id = %target.space_id,
                    error = %err,
                    "Failed to clear persisted browser_space_id after explicit finish_space"
                );
            }
            return Ok(ToolExecOutcome::Output(
                json!({ "spaceId": target.space_id, "finished": finished }).to_string(),
            ));
        }

        let (space_id, current_url, current_snapshot) = match matched_space {
            Some(found) => {
                if persisted_space_id.as_deref() != Some(found.space_id.as_str()) {
                    if let Err(err) = self.store.update_conversation_browser_state(
                        self.conversation_id,
                        None,
                        Some(kernel::BrowserControlState::Agent),
                        Some(Some(&found.space_id)),
                    ) {
                        tracing::warn!(
                            code = "BRW-034",
                            conversation_id = %self.conversation_id,
                            space_id = %found.space_id,
                            error = %err,
                            "Failed to persist active browser_space_id on conversation"
                        );
                    }
                }
                (
                    found.space_id.clone(),
                    Some(found.url.clone()),
                    found.last_snapshot_summary.clone(),
                )
            }
            None => {
                let allocated = self
                    .browser
                    .allocate_space_with_profile(
                        Some(self.conversation_id.to_string()),
                        preferred_profile,
                    )
                    .await?;
                if let Err(err) = self.store.update_conversation_browser_state(
                    self.conversation_id,
                    None,
                    Some(kernel::BrowserControlState::Agent),
                    Some(Some(&allocated.space_id)),
                ) {
                    tracing::warn!(
                        code = "BRW-034",
                        conversation_id = %self.conversation_id,
                        space_id = %allocated.space_id,
                        error = %err,
                        "Failed to persist newly allocated browser_space_id on conversation"
                    );
                }
                sink.emit(RunEvent::BrowserSpaceUpdated(allocated.clone()));
                (
                    allocated.space_id,
                    Some(allocated.url),
                    allocated.last_snapshot_summary,
                )
            }
        };

        let capture_screenshot = args.capture_screenshot
            || args
                .actions
                .iter()
                .any(|a| matches!(a, BrowserAction::Screenshot));

        let outcome = review::run_guarded_browser_actions_on_page(
            self.store,
            self.browser,
            self.approvals,
            self.run_id,
            self.conversation_id,
            self.message_id,
            &space_id,
            self.browser_page_label,
            current_url.as_deref(),
            current_snapshot.as_deref(),
            &args.actions,
            args.task_done_cleanup,
            capture_screenshot,
            true,
            self.cancel_rx,
            sink,
        )
        .await?;

        match outcome {
            review::BrowserGuardOutcome::Cancelled(reason) => Ok(ToolExecOutcome::Cancelled(reason)),
            review::BrowserGuardOutcome::HandedOff(info) => Ok(ToolExecOutcome::HandedOff(info)),
            review::BrowserGuardOutcome::Completed(exec_res) => {
                let mut finished = false;
                if effective_finish_space {
                    finished = self.browser.finish_space(&space_id).await?;
                    if let Err(err) = self.store.update_conversation_browser_state(
                        self.conversation_id,
                        None,
                        Some(kernel::BrowserControlState::Idle),
                        Some(None),
                    ) {
                        tracing::warn!(
                            code = "BRW-037",
                            conversation_id = %self.conversation_id,
                            space_id = %space_id,
                            error = %err,
                            "Failed to clear browser_space_id after finish_space"
                        );
                    }
                }
                let payload = json!({
                    "spaceId": exec_res.space_id,
                    "url": exec_res.url,
                    "title": exec_res.title,
                    "cleanedUp": exec_res.cleaned_up,
                    "finishedSpace": finished,
                    "stepLogs": exec_res.step_logs,
                    "semanticSnapshot": exec_res.semantic_snapshot,
                });
                Ok(ToolExecOutcome::Output(serde_json::to_string(&payload)?))
            }
        }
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
        let conv_mode = match self.store.get_conversation(self.conversation_id) {
            Ok(conv) => conv.permission_mode,
            Err(err) => {
                tracing::warn!(code = "BRW-038", conversation_id = %self.conversation_id, error = %err, "Failed to read conversation permission mode; defaulting to Plan");
                kernel::PermissionMode::Plan
            }
        };
        let sub_act = if is_read_only_inspection_command(&args.command) { SubsystemAction::SshReadOnly } else { SubsystemAction::SshMutating };
        let empty_cfg = kernel::GlobalConfig::default();
        if let PermissionVerdict::Deny { code, reason, .. } = evaluate_mode_policy(
            &ModePolicyContext { workspace_root: std::path::Path::new("."), mode: conv_mode, config: &empty_cfg, session_allowed_prefixes: &[], conversation_file_edits_granted: false },
            M5Action::Subsystem(sub_act),
        ) {
            return Err(AppError::coded(code, kernel::ErrorClass::UserFixable, reason));
        }

        let profile = self.ssh.get_profile(&args.profile_id).await?;
        let live_policy = load_guard_policy_for_target(self.store, "ssh");
        if let Some(finding) = assess_ssh_command_with_policy(
            &profile.alias,
            &args.command,
            profile.read_only_mode,
            &live_policy,
        ) {
            if finding.denied_by_policy {
                return Err(AppError::ApprovalRejected(finding.summary));
            }
            self.emit_phase(
                sink,
                RunPhase::AwaitingApproval,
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
                    return Ok(ToolExecOutcome::Cancelled(None));
                }
                AskOutcome::Approved { .. } => {}
                AskOutcome::Denied { error, .. } => {
                    return Err(error);
                }
            }

            self.emit_phase(
                sink,
                RunPhase::ExecutingTool,
                Some(format!("Approval granted; executing ssh_exec on {}", profile.alias)),
            );
        }

        let ssh_bg_id = format!("ssh:{}:{}", profile.id, Uuid::new_v4().simple());
        let ssh_started_at = Utc::now().to_rfc3339();
        let cmd_preview: String = args.command.trim().chars().take(60).collect();
        let emit_ssh_bg = |status: BackgroundTaskStatus, stage: &str, summary: String| {
            sink.emit(RunEvent::BackgroundTaskUpdated(BackgroundTaskInfo {
                task_id: ssh_bg_id.clone(),
                kind: BackgroundTaskKind::Ssh,
                title: format!("SSH {}: {cmd_preview}", profile.alias),
                status,
                conversation_id: Some(self.conversation_id.to_string()),
                run_id: Some(self.run_id.to_string()),
                progress_pct: if status == BackgroundTaskStatus::Completed {
                    Some(100)
                } else {
                    None
                },
                stage: Some(stage.to_string()),
                log_summary: summary,
                started_at: ssh_started_at.clone(),
                updated_at: Utc::now().to_rfc3339(),
                cancellable: false,
            }));
        };
        emit_ssh_bg(
            BackgroundTaskStatus::Running,
            "running",
            format!("Executing on {}", profile.alias),
        );

        let exec_res = match self
            .ssh
            .execute_command_for_conversation(
                Some(self.conversation_id),
                &profile.id,
                &args.command,
                DEFAULT_STORED_OUTPUT_INLINE_CHARS,
                Some(self.cancel_rx.clone()),
            )
            .await
        {
            Ok(res) => {
                let (st, stage) = if res.exit_code == 0 {
                    (BackgroundTaskStatus::Completed, "completed")
                } else {
                    (BackgroundTaskStatus::Failed, "failed")
                };
                emit_ssh_bg(st, stage, format!("exit={}", res.exit_code));
                res
            }
            Err(AppError::Cancelled(msg)) => {
                emit_ssh_bg(
                    BackgroundTaskStatus::MayStillBeRunning,
                    "may_still_be_running",
                    "SSH remote command cannot be aborted mid-flight; may still be running"
                        .to_string(),
                );
                return Ok(ToolExecOutcome::Cancelled(Some(msg)));
            }
            Err(err) => {
                emit_ssh_bg(BackgroundTaskStatus::Failed, "failed", err.to_string());
                return Err(err);
            }
        };

        let payload = json!({
            "profileId": exec_res.profile_id,
            "host": exec_res.host,
            "command": exec_res.command,
            "exitCode": exec_res.exit_code,
            "stdout": exec_res.stdout,
            "stderr": exec_res.stderr,
            "storedOutputId": exec_res.stored_output_id,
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

        let entry = self
            .store
            .get_stored_output_for_conversation(self.conversation_id, args.ref_id.trim())?;
        let payload = json!({
            "refId": entry.ref_id,
            "source": entry.source,
            "totalChars": entry.total_chars,
            "content": entry.content,
        });
        Ok(ToolExecOutcome::Output(serde_json::to_string(&payload)?))
    }

    async fn run_request_capability_tool(
        &mut self,
        tc: &ToolCallRequest,
        sink: &dyn EventSink,
    ) -> AppResult<ToolExecOutcome> {
        let raw_args: Value = serde_json::from_str(&tc.arguments).map_err(|e| {
            AppError::InvalidInput(format!("Invalid request_capability arguments: {e}"))
        })?;
        self.emit_phase(
            sink,
            RunPhase::AwaitingApproval,
            Some("Waiting for user confirmation to enable capability".to_string()),
        );
        match execute_request_capability_json(
            self.store,
            self.approvals,
            Some(self.run_id),
            self.conversation_id,
            raw_args,
            Some(self.cancel_rx),
            sink,
        )
        .await
        {
            Ok((outcome, payload)) => Ok(ToolExecOutcome::CapabilityGranted {
                capability: outcome.capability,
                reason: outcome.reason,
                payload,
            }),
            Err(AppError::Cancelled(msg)) => Ok(ToolExecOutcome::Cancelled(Some(msg))),
            Err(err) => Err(err),
        }
    }

    async fn run_retrieve_tool(&self, tc: &ToolCallRequest) -> AppResult<ToolExecOutcome> {
        let Some(mem_store) = self.memory_store else {
            return Err(AppError::InvalidInput(
                "Memory store is not available for retrieve".to_string(),
            ));
        };
        let input: RetrieveToolInput = serde_json::from_str(&tc.arguments)
            .map_err(|e| AppError::InvalidInput(format!("Invalid retrieve arguments: {e}")))?;
        let ctx = RetrieveToolContext {
            mounted_palace_ids: self.mounted_palace_ids,
            keyword_only_palaces: self.keyword_only_palaces,
            store: mem_store,
            embedder: self.embedder,
            budget_tokens: DEFAULT_RECALL_BUDGET_TOKENS,
        };
        let out = execute_retrieve_tool(&input, &ctx).await?;
        Ok(ToolExecOutcome::Output(out.formatted))
    }

    async fn run_remember_tool(
        &mut self,
        tc: &ToolCallRequest,
        sink: &dyn EventSink,
    ) -> AppResult<ToolExecOutcome> {
        let Some(mem_store) = self.memory_store else {
            return Err(AppError::InvalidInput(
                "Memory store is not available for remember".to_string(),
            ));
        };
        let input: RememberToolInput = serde_json::from_str(&tc.arguments)
            .map_err(|e| AppError::InvalidInput(format!("Invalid remember arguments: {e}")))?;
        let writable_keyword_only = self
            .mounted_palace_ids
            .first()
            .is_some_and(|pid| self.keyword_only_palaces.contains(pid));
        let requires_confirm = self.tainted_by_untrusted
            || has_untrusted_content_overlap(&input.content, self.untrusted_sources);
        if requires_confirm {
            self.emit_phase(
                sink,
                RunPhase::AwaitingApproval,
                Some("Confirm saving memory from a turn with untrusted context or tool output".to_string()),
            );
        }
        let ctx = RememberToolContext {
            conversation_id: self.conversation_id,
            message_id: Some(self.message_id),
            run_id: Some(self.run_id),
            mounted_palace_ids: self.mounted_palace_ids,
            tainted_by_untrusted: self.tainted_by_untrusted,
            untrusted_sources: self.untrusted_sources,
            keyword_only: writable_keyword_only,
            store: mem_store,
            embedder: self.embedder,
            ask_gate: self.approvals,
            cancel_rx: Some(self.cancel_rx),
            sink,
        };
        match execute_remember_tool(&input, ctx).await {
            Ok(out) => {
                let payload = json!({
                    "id": out.entry.id,
                    "palaceId": out.entry.palace_id,
                    "room": out.entry.room,
                    "requiredConfirmation": out.required_confirmation,
                });
                Ok(ToolExecOutcome::Output(serde_json::to_string(&payload)?))
            }
            Err(AppError::Cancelled(msg)) => Ok(ToolExecOutcome::Cancelled(Some(msg))),
            Err(err) => Err(err),
        }
    }

    pub(crate) fn maybe_offload_tool_output(&self, tool_name: &str, raw: String) -> AppResult<String> {
        // Do not re-offload fetch_ref results (caller explicitly asked for full content).
        if tool_name == "fetch_ref" {
            return Ok(raw);
        }
        let short_id: String = Uuid::new_v4().to_string().chars().take(8).collect();
        let ref_id = format!("ref_tool_{short_id}");
        let (inline_text, was_offloaded) =
            store_large_output(&ref_id, &raw, DEFAULT_STORED_OUTPUT_INLINE_CHARS);
        if !was_offloaded {
            return Ok(raw);
        }

        let preview: String = inline_text.chars().take(240).collect();
        let entry = StoredOutput {
            ref_id,
            source: format!("tool:{tool_name}"),
            preview,
            content: raw.clone(),
            total_chars: raw.chars().count(),
            created_at: Utc::now().to_rfc3339(),
        };
        self.store
            .save_stored_output_for_conversation(Some(self.conversation_id), &entry)?;
        Ok(inline_text)
    }
}

pub(crate) enum ToolExecOutcome {
    Output(String),
    Cancelled(Option<String>),
    HandedOff(BrowserHandOffInfo),
    PlanSubmitted(String),
    CapabilityGranted {
        capability: CapabilityKind,
        reason: String,
        payload: String,
    },
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use async_trait::async_trait;
    use kernel::{
        AppError, BrowserAction, BrowserDriver, BrowserExecResult, BrowserSpaceState,
        BrowserSpaceStatus, EventSink, RunEvent, SshDriver, SshHostConfig, SshHostState,
        SshRawOutput, ToolCallRequest,
    };
    use store::SqliteStore;
    use tokio::sync::watch;

    use crate::guard::AskGate;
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
                notice: None,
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
        let conv = store
            .create_conversation(Some("Cancel Test".to_string()), Some("gpt-4.1".to_string()), None)
            .expect("create conv");
        store
            .grant_site_permission(&conv.id, "https://example.com")
            .expect("grant site perm");
        let browser = SlowBrowserDriver;
        let approvals = AskGate::new();
        let ssh = SshManager::new(store.clone(), Arc::new(IdleSshDriver));
        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(40)).await;
            cancel_tx.send(true).expect("send cancel");
        });

        let started = Instant::now();
        let empty_palaces: Vec<String> = Vec::new();
        let empty_kw: HashSet<String> = HashSet::new();
        let mut ctx = ToolExecContext {
            store: store.as_ref(),
            browser: &browser,
            approvals: &approvals,
            ssh: &ssh,
            memory_store: None,
            embedder: None,
            plugin_host: None,
            plugin_snapshot: None,
            plugin_guard_policy: None,
            mounted_palace_ids: &empty_palaces,
            keyword_only_palaces: &empty_kw,
            tainted_by_untrusted: false,
            untrusted_sources: &[],
            run_id: "run-cancel-tool",
            conversation_id: &conv.id,
            message_id: "msg-1",
            browser_space_override: None,
            browser_page_label: None,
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
        assert!(matches!(outcome, ToolExecOutcome::Cancelled(_)));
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
        let approvals = AskGate::new();
        let ssh = SshManager::new(store.clone(), Arc::new(IdleSshDriver));
        let (_cancel_tx, mut cancel_rx) = watch::channel(false);
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

        let empty_palaces: Vec<String> = Vec::new();
        let empty_kw: HashSet<String> = HashSet::new();
        let mut ctx = ToolExecContext {
            store: store.as_ref(),
            browser: &browser,
            approvals: &approvals,
            ssh: &ssh,
            memory_store: None,
            embedder: None,
            plugin_host: None,
            plugin_snapshot: None,
            plugin_guard_policy: None,
            mounted_palace_ids: &empty_palaces,
            keyword_only_palaces: &empty_kw,
            tainted_by_untrusted: false,
            untrusted_sources: &[],
            run_id: "run-ssh-guard",
            conversation_id: "conv-1",
            message_id: "msg-1",
            browser_space_override: None,
            browser_page_label: None,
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

    #[tokio::test]
    async fn p1_fetch_ref_rejects_cross_conversation_read_with_sto_404() {
        let store = Arc::new(SqliteStore::open_in_memory().expect("in-memory store"));
        let conv_a = store
            .create_conversation(Some("Owner A".to_string()), None, None)
            .expect("conv A");
        let conv_b = store
            .create_conversation(Some("Intruder B".to_string()), None, None)
            .expect("conv B");
        store
            .save_stored_output_for_conversation(
                Some(&conv_a.id),
                &StoredOutput {
                    ref_id: "ref_secret_owner_a".to_string(),
                    source: "workspace_terminal_exec".to_string(),
                    preview: "secret preview".to_string(),
                    content: "OWNER-A-SECRET-5512".to_string(),
                    total_chars: 19,
                    created_at: "2026-12-01T00:00:00Z".to_string(),
                },
            )
            .expect("seed owner A stored output");

        let browser = SlowBrowserDriver;
        let approvals = AskGate::new();
        let ssh = SshManager::new(store.clone(), Arc::new(IdleSshDriver));
        let (_cancel_tx, mut cancel_rx) = watch::channel(false);
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});
        let empty_palaces: Vec<String> = Vec::new();
        let empty_kw: HashSet<String> = HashSet::new();

        let tc = ToolCallRequest {
            id: "tc-p1".to_string(),
            name: "fetch_ref".to_string(),
            arguments: r#"{"ref_id":"ref_secret_owner_a"}"#.to_string(),
        };

        // 1. Conversation B MUST be rejected with STO-404 (NotFound) and zero content leak
        let mut ctx_b = ToolExecContext {
            store: store.as_ref(),
            browser: &browser,
            approvals: &approvals,
            ssh: &ssh,
            memory_store: None,
            embedder: None,
            plugin_host: None,
            plugin_snapshot: None,
            plugin_guard_policy: None,
            mounted_palace_ids: &empty_palaces,
            keyword_only_palaces: &empty_kw,
            tainted_by_untrusted: false,
            untrusted_sources: &[],
            run_id: "run-b",
            conversation_id: &conv_b.id,
            message_id: "msg-b",
            browser_space_override: None,
            browser_page_label: None,
            cancel_rx: &mut cancel_rx,
        };
        let err_b = match ctx_b.execute_agent_tool(&tc, sink.as_ref()).await {
            Ok(_) => panic!("cross-conversation fetch_ref must be rejected"),
            Err(err) => err,
        };
        assert_eq!(err_b.code(), "STO-404");
        assert!(!err_b.to_string().contains("OWNER-A-SECRET"));

        // 2. Owner conversation A MUST succeed
        let mut ctx_a = ToolExecContext {
            store: store.as_ref(),
            browser: &browser,
            approvals: &approvals,
            ssh: &ssh,
            memory_store: None,
            embedder: None,
            plugin_host: None,
            plugin_snapshot: None,
            plugin_guard_policy: None,
            mounted_palace_ids: &empty_palaces,
            keyword_only_palaces: &empty_kw,
            tainted_by_untrusted: false,
            untrusted_sources: &[],
            run_id: "run-a",
            conversation_id: &conv_a.id,
            message_id: "msg-a",
            browser_space_override: None,
            browser_page_label: None,
            cancel_rx: &mut cancel_rx,
        };
        let out_a = ctx_a
            .execute_agent_tool(&tc, sink.as_ref())
            .await
            .expect("owner fetch_ref must succeed");
        match out_a {
            ToolExecOutcome::Output(json_str) => assert!(json_str.contains("OWNER-A-SECRET-5512")),
            ToolExecOutcome::Cancelled(_)
            | ToolExecOutcome::HandedOff(_)
            | ToolExecOutcome::PlanSubmitted(_)
            | ToolExecOutcome::CapabilityGranted { .. } => {
                panic!("expected ToolExecOutcome::Output for owner fetch_ref")
            }
        }
    }
}
