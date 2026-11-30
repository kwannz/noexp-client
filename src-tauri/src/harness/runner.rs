use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::watch;
use uuid::Uuid;

use crate::browser::BrowserDriver;
#[cfg(test)]
use crate::browser::MockBrowserDriver;
use crate::context::TreeEngine;
use crate::error::{AppError, AppResult};
use crate::harness::catalog::{compute_token_usage, derive_conversation_title, synthesize_model_spec};
pub use crate::harness::catalog::sync_gateway_models;
use crate::harness::events::{
    emit_error, emit_phase, emit_terminal_failure_if_missing, RunIdentity, TerminalTrackingSink,
};
pub use crate::harness::events::{
    EventSink, HarnessDeltaPayload, HarnessDonePayload, HarnessErrorPayload, HarnessEvent,
    HarnessPhasePayload, HitlApprovalResolvedPayload, EVENT_BROWSER_SPACE_UPDATED,
    EVENT_HARNESS_DELTA, EVENT_HARNESS_DONE, EVENT_HARNESS_ERROR, EVENT_HARNESS_PHASE,
    EVENT_HARNESS_REASONING, EVENT_HITL_APPROVAL_REQUIRED, EVENT_HITL_APPROVAL_RESOLVED,
};
use crate::harness::guardrails::ApprovalGate;
pub use crate::harness::loop_guard::{
    LoopGuard, DEFAULT_LOOP_MAX_REPEAT_SIGNATURE, DEFAULT_LOOP_MAX_STEPS,
};
use crate::harness::protocol::{
    build_claude_tools, build_initial_claude_messages, build_initial_openai_messages,
    build_openai_tools, is_browser_tool_enabled, should_use_native_claude_api,
    slice_history_before_assistant, GatewayReportedUsage,
};
pub use crate::harness::streaming::MAX_SELF_HEAL_RETRIES;
use crate::harness::think_tags::{combine_turn_text, ReasoningTimer};
pub use crate::harness::think_tags::{ParsedChunk, ThinkStreamParser};
use crate::harness::tools::ToolExecOutcome;
use crate::models::{
    find_model, HarnessPhase, MessageRole, ModelSpec, RetryMessageRequest, RunStartedResponse,
    SendMessageRequest, SshStatus, TokenUsage, DEFAULT_CONTEXT_WINDOW,
};
use crate::prompt::{compile_prompt_with_rag, CompiledPrompt};
#[cfg(test)]
use crate::ssh::MockSshExecutor;
use crate::ssh::SshManager;
use crate::storage::SqliteStore;

const AUTO_COMPACT_UTILIZATION_THRESHOLD: f64 = 75.0;
const SPAWN_START_DEFER_MS: u64 = 15;

#[derive(Debug, Clone)]
pub struct PreparedRun {
    pub run_id: String,
    pub conversation_id: String,
    pub assistant_message_id: String,
    pub model_id: String,
    pub preset_id: Option<String>,
    pub enable_thinking: bool,
    pub enable_browser: bool,
    pub(crate) cancel_rx: watch::Receiver<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunOutcome {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub content: String,
    pub reasoning: Option<String>,
    pub reasoning_duration_ms: Option<u64>,
    pub cancelled: bool,
    pub usage: Option<TokenUsage>,
    pub balance_usd: f64,
}

pub(crate) struct ActiveRunGuard {
    active_runs: Arc<Mutex<HashMap<String, watch::Sender<bool>>>>,
    run_id: String,
}

impl Drop for ActiveRunGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.active_runs.lock() {
            guard.remove(&self.run_id);
        }
    }
}

#[derive(Clone)]
pub struct HarnessRunner {
    pub(crate) client: reqwest::Client,
    pub(crate) store: Arc<SqliteStore>,
    pub(crate) tree: Arc<TreeEngine>,
    pub(crate) browser: Arc<dyn BrowserDriver>,
    pub(crate) approvals: Arc<ApprovalGate>,
    pub(crate) ssh: Arc<SshManager>,
    pub(crate) active_runs: Arc<Mutex<HashMap<String, watch::Sender<bool>>>>,
}

#[cfg(test)]
impl HarnessRunner {
    pub fn new(store: Arc<SqliteStore>, tree: Arc<TreeEngine>) -> Self {
        let browser: Arc<dyn BrowserDriver> = Arc::new(MockBrowserDriver::default());
        let approvals = Arc::new(ApprovalGate::new());
        let ssh = Arc::new(SshManager::new(
            Arc::clone(&store),
            Arc::new(MockSshExecutor::new()),
        ));
        Self::with_tools(store, tree, browser, approvals, ssh)
    }

    pub fn with_client(
        client: reqwest::Client,
        store: Arc<SqliteStore>,
        tree: Arc<TreeEngine>,
    ) -> Self {
        let browser: Arc<dyn BrowserDriver> = Arc::new(MockBrowserDriver::default());
        let approvals = Arc::new(ApprovalGate::new());
        let ssh = Arc::new(SshManager::new(
            Arc::clone(&store),
            Arc::new(MockSshExecutor::new()),
        ));
        Self::with_client_and_tools(client, store, tree, browser, approvals, ssh)
    }
}

impl HarnessRunner {
    pub fn with_tools(
        store: Arc<SqliteStore>,
        tree: Arc<TreeEngine>,
        browser: Arc<dyn BrowserDriver>,
        approvals: Arc<ApprovalGate>,
        ssh: Arc<SshManager>,
    ) -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self::with_client_and_tools(client, store, tree, browser, approvals, ssh)
    }

    pub fn with_client_and_tools(
        client: reqwest::Client,
        store: Arc<SqliteStore>,
        tree: Arc<TreeEngine>,
        browser: Arc<dyn BrowserDriver>,
        approvals: Arc<ApprovalGate>,
        ssh: Arc<SshManager>,
    ) -> Self {
        Self {
            client,
            store,
            tree,
            browser,
            approvals,
            ssh,
            active_runs: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn client(&self) -> &reqwest::Client {
        &self.client
    }

    /// Signals immediate cancellation for an in-flight run.
    pub fn cancel_run(&self, run_id: &str) -> bool {
        let Ok(guard) = self.active_runs.lock() else {
            return false;
        };
        if let Some(tx) = guard.get(run_id) {
            let _ = tx.send(true);
            true
        } else {
            false
        }
    }

    fn register_run(&self, run_id: &str) -> AppResult<watch::Receiver<bool>> {
        let (tx, rx) = watch::channel(false);
        let mut guard = self
            .active_runs
            .lock()
            .map_err(|e| AppError::Internal(format!("Active runs mutex poisoned: {e}")))?;
        guard.insert(run_id.to_string(), tx);
        Ok(rx)
    }

    /// Persists the user message + placeholder assistant node and registers the run so the
    /// caller can return `RunStartedResponse` immediately and drive `execute_run` asynchronously.
    pub fn prepare_send_message(
        &self,
        req: &SendMessageRequest,
    ) -> AppResult<(RunStartedResponse, PreparedRun)> {
        if req.content.trim().is_empty() && req.attachments.is_empty() {
            return Err(AppError::InvalidInput(
                "Message content or attachments must be provided".to_string(),
            ));
        }

        let conv = self.store.get_conversation(&req.conversation_id)?;
        let resolved_model = req
            .model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| conv.active_model.clone());
        let resolved_preset = req.preset_id.clone().or_else(|| conv.preset_id.clone());

        let is_default_title = conv.title.trim().is_empty()
            || conv.title == "New Conversation"
            || conv.title == "New Chat";
        let auto_title = if conv.root_message_id.is_none() && is_default_title {
            derive_conversation_title(&req.content)
        } else {
            None
        };

        if auto_title.is_some()
            || resolved_model != conv.active_model
            || resolved_preset != conv.preset_id
        {
            let _ = self.store.update_conversation_meta(
                &req.conversation_id,
                auto_title.as_deref(),
                Some(&resolved_model),
                Some(resolved_preset.as_deref()),
                None,
            )?;
        }

        let effective_parent_id = match &req.parent_id {
            Some(pid) if !pid.trim().is_empty() => Some(pid.clone()),
            _ => {
                if conv.root_message_id.is_some() {
                    let active_path = self.tree.get_active_path(&req.conversation_id)?;
                    active_path.last().map(|node| node.id.clone())
                } else {
                    None
                }
            }
        };

        let user_node = self.tree.add_message_branch(
            &req.conversation_id,
            effective_parent_id,
            MessageRole::User,
            None,
            req.content.clone(),
            None,
            req.attachments.clone(),
            None,
        )?;

        let assistant_node = self.tree.add_message_branch(
            &req.conversation_id,
            Some(user_node.id.clone()),
            MessageRole::Assistant,
            Some(resolved_model.clone()),
            String::new(),
            None,
            Vec::new(),
            None,
        )?;

        let run_id = Uuid::new_v4().to_string();
        let cancel_rx = self.register_run(&run_id)?;

        let response = RunStartedResponse {
            run_id: run_id.clone(),
            user_message_id: Some(user_node.id),
            assistant_message_id: assistant_node.id.clone(),
        };
        let prepared = PreparedRun {
            run_id,
            conversation_id: req.conversation_id.clone(),
            assistant_message_id: assistant_node.id,
            model_id: resolved_model,
            preset_id: resolved_preset,
            enable_thinking: req.enable_thinking,
            enable_browser: req.enable_browser,
            cancel_rx,
        };
        Ok((response, prepared))
    }

    /// Creates a new sibling assistant branch under the target assistant message's parent
    /// (enabling `< 1/2 >` in-place model comparison) and registers the run.
    pub fn prepare_retry_message(
        &self,
        req: &RetryMessageRequest,
    ) -> AppResult<(RunStartedResponse, PreparedRun)> {
        let model_clean = req.model.trim();
        if model_clean.is_empty() {
            return Err(AppError::InvalidInput(
                "Retry model cannot be empty".to_string(),
            ));
        }

        let conv = self.store.get_conversation(&req.conversation_id)?;
        let target = self.store.get_message_node(&req.target_assistant_id)?;
        if target.conversation_id != req.conversation_id {
            return Err(AppError::InvalidInput(
                "Target assistant message does not belong to specified conversation".to_string(),
            ));
        }
        if target.role != MessageRole::Assistant {
            return Err(AppError::InvalidInput(
                "Target message for retry must be an assistant message".to_string(),
            ));
        }
        let parent_id = target.parent_id.ok_or_else(|| {
            AppError::InvalidInput("Target assistant message has no parent message".to_string())
        })?;

        if model_clean != conv.active_model {
            let _ = self.store.update_conversation_meta(
                &req.conversation_id,
                None,
                Some(model_clean),
                None,
                None,
            )?;
        }

        let sibling = self.tree.add_message_branch(
            &req.conversation_id,
            Some(parent_id),
            MessageRole::Assistant,
            Some(model_clean.to_string()),
            String::new(),
            None,
            Vec::new(),
            None,
        )?;

        let run_id = Uuid::new_v4().to_string();
        let cancel_rx = self.register_run(&run_id)?;

        let response = RunStartedResponse {
            run_id: run_id.clone(),
            user_message_id: None,
            assistant_message_id: sibling.id.clone(),
        };
        let prepared = PreparedRun {
            run_id,
            conversation_id: req.conversation_id.clone(),
            assistant_message_id: sibling.id,
            model_id: model_clean.to_string(),
            preset_id: conv.preset_id,
            enable_thinking: req.enable_thinking,
            enable_browser: req.enable_browser,
            cancel_rx,
        };
        Ok((response, prepared))
    }

    /// Spawns `send_message` execution on the Tokio runtime and returns `RunStartedResponse`
    /// immediately so Tauri IPC never blocks during streaming.
    pub fn spawn_send_message(
        &self,
        req: SendMessageRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RunStartedResponse> {
        let handle = tokio::runtime::Handle::try_current().map_err(|_| {
            AppError::Internal(
                "Tokio runtime is unavailable; spawn_send_message must be called inside an active Tokio runtime"
                    .to_string(),
            )
        })?;
        let (response, prepared) = self.prepare_send_message(&req)?;
        let runner = self.clone();
        handle.spawn(runner.run_spawned(prepared, sink));
        Ok(response)
    }

    /// Spawns `retry_message_with_model` execution on the Tokio runtime and returns immediately.
    pub fn spawn_retry_message(
        &self,
        req: RetryMessageRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RunStartedResponse> {
        let handle = tokio::runtime::Handle::try_current().map_err(|_| {
            AppError::Internal(
                "Tokio runtime is unavailable; spawn_retry_message must be called inside an active Tokio runtime"
                    .to_string(),
            )
        })?;
        let (response, prepared) = self.prepare_retry_message(&req)?;
        let runner = self.clone();
        handle.spawn(runner.run_spawned(prepared, sink));
        Ok(response)
    }

    async fn run_guarded_inner(
        &self,
        prepared: PreparedRun,
        sink: Arc<dyn EventSink>,
    ) -> (
        AppResult<RunOutcome>,
        Arc<TerminalTrackingSink>,
        RunIdentity,
        ActiveRunGuard,
    ) {
        let identity = RunIdentity {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            assistant_message_id: prepared.assistant_message_id.clone(),
        };
        let guard = ActiveRunGuard {
            active_runs: Arc::clone(&self.active_runs),
            run_id: identity.run_id.clone(),
        };
        let tracked_sink = Arc::new(TerminalTrackingSink::new(sink));
        let sink_trait: Arc<dyn EventSink> = tracked_sink.clone();
        let result = self.execute_run_inner(prepared, sink_trait).await;
        (result, tracked_sink, identity, guard)
    }

    /// Runs a background spawned execution whose outcome is delivered entirely through `sink`.
    /// Defers execution briefly so the IPC caller receives `RunStartedResponse` before any
    /// fast-fail error emits terminal events on another Tokio worker thread.
    async fn run_spawned(self, prepared: PreparedRun, sink: Arc<dyn EventSink>) {
        tokio::time::sleep(Duration::from_millis(SPAWN_START_DEFER_MS)).await;
        let (result, tracked_sink, identity, _guard) =
            self.run_guarded_inner(prepared, sink).await;
        if let Err(err) = result {
            emit_terminal_failure_if_missing(&tracked_sink, &identity, &err);
        }
    }

    /// Executes the full Harness state machine for a prepared run:
    /// `CompilingPrompt -> [Streaming -> ExecutingTool -> AwaitingApproval]* -> Completed | Cancelled | Failed`.
    ///
    /// Invariant (R-01 / H1): every error path is guaranteed to emit a terminal `Error` and
    /// `HarnessPhase::Failed` event if no terminal phase has been emitted yet, so callers never
    /// remain stuck in a generating state.
    pub async fn execute_run(
        &self,
        prepared: PreparedRun,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RunOutcome> {
        let (result, tracked_sink, identity, _guard) =
            self.run_guarded_inner(prepared, sink).await;
        if let Err(ref err) = result {
            emit_terminal_failure_if_missing(&tracked_sink, &identity, err);
        }
        result
    }

    async fn execute_run_inner(
        &self,
        mut prepared: PreparedRun,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RunOutcome> {
        emit_phase(
            sink.as_ref(),
            &prepared,
            HarnessPhase::CompilingPrompt,
            Some("Compiling 4-layer prompt and context budget".to_string()),
        );

        let config = self.store.get_config()?;
        let preset = match prepared.preset_id.as_deref() {
            Some(pid) => self.store.get_preset(pid)?,
            None => None,
        };

        // Auto-compact conversation history when active context utilization reaches >= 75%.
        let mut tree_view = self.tree.get_tree_view(&prepared.conversation_id)?;
        let initial_history =
            slice_history_before_assistant(&tree_view.active_path, &prepared.assistant_message_id);
        if tree_view.budget.utilization_pct >= AUTO_COMPACT_UTILIZATION_THRESHOLD
            && initial_history.iter().filter(|n| !n.muted_from_context).count() > 2
        {
            if let Ok(compacted) = self.tree.compact_conversation(&prepared.conversation_id) {
                tree_view = compacted;
            }
        }

        let conversation = self.store.get_conversation(&prepared.conversation_id)?;
        let history_nodes =
            slice_history_before_assistant(&tree_view.active_path, &prepared.assistant_message_id);
        let model_spec = find_model(&prepared.model_id)
            .unwrap_or_else(|| synthesize_model_spec(&prepared.model_id, None, None, None));
        let context_window = if model_spec.context_window > 0 {
            model_spec.context_window
        } else {
            DEFAULT_CONTEXT_WINDOW
        };
        let offloaded_refs_count = self.store.count_offloaded_refs().unwrap_or(0);

        let compiled = compile_prompt_with_rag(
            &config,
            preset.as_ref(),
            conversation.rolling_summary.as_deref(),
            &history_nodes,
            &[],
            offloaded_refs_count,
            context_window,
            prepared.enable_thinking,
            prepared.enable_browser,
        );

        if *prepared.cancel_rx.borrow() {
            return self.finalize_cancelled(&prepared, "", "", None, sink.as_ref());
        }

        if config.api_key.trim().is_empty() {
            let err = AppError::Gateway(
                "Gateway API key is not configured. Please add your API key in Settings."
                    .to_string(),
            );
            emit_error(sink.as_ref(), &prepared, &err.to_string(), None, true);
            emit_phase(
                sink.as_ref(),
                &prepared,
                HarnessPhase::Failed,
                Some(err.to_string()),
            );
            return Err(err);
        }

        let max_retries = config.max_self_heal_retries.min(MAX_SELF_HEAL_RETRIES);
        let is_claude = should_use_native_claude_api(
            &config.gateway_base_url,
            Some(&model_spec),
            &prepared.model_id,
        );
        let browser_tool_enabled = is_browser_tool_enabled(preset.as_ref(), prepared.enable_browser);
        let ssh_tool_enabled = self
            .ssh
            .list_profiles()
            .unwrap_or_default()
            .iter()
            .any(|p| matches!(p.status, SshStatus::Connected | SshStatus::Readonly));
        let has_offloaded_refs = offloaded_refs_count > 0;

        let openai_tools =
            build_openai_tools(browser_tool_enabled, ssh_tool_enabled, has_offloaded_refs);
        let claude_tools =
            build_claude_tools(browser_tool_enabled, ssh_tool_enabled, has_offloaded_refs);

        let mut openai_messages = build_initial_openai_messages(&compiled);
        let (claude_system, mut claude_messages) = build_initial_claude_messages(&compiled);

        let mut loop_guard = LoopGuard::default();
        let mut total_content = String::new();
        let mut total_reasoning = String::new();
        let mut total_reported_usage = GatewayReportedUsage::default();
        let mut reasoning_timer = ReasoningTimer::default();

        loop {
            let turn_output = self
                .stream_turn_with_retry(
                    is_claude,
                    &config,
                    &openai_messages,
                    &openai_tools,
                    &claude_system,
                    &claude_messages,
                    &claude_tools,
                    max_retries,
                    &mut prepared,
                    &mut reasoning_timer,
                    sink.as_ref(),
                )
                .await;

            let output = match turn_output {
                Ok(out) => out,
                Err((err, partial_content, partial_reasoning)) => {
                    let combined_content = combine_turn_text(&total_content, &partial_content);
                    let combined_reasoning =
                        combine_turn_text(&total_reasoning, &partial_reasoning);
                    if !combined_content.is_empty() || !combined_reasoning.is_empty() {
                        let reasoning_opt = (!combined_reasoning.is_empty())
                            .then_some(combined_reasoning.as_str());
                        let _ = self.store.update_message_content_and_usage(
                            &prepared.assistant_message_id,
                            &combined_content,
                            reasoning_opt,
                            None,
                        );
                    }
                    return Err(err);
                }
            };

            total_reported_usage.accumulate(output.reported_usage);
            if !output.reasoning.is_empty() {
                total_reasoning.push_str(&output.reasoning);
            }
            if !output.content.is_empty() {
                total_content.push_str(&output.content);
            }

            if output.cancelled {
                let dur = reasoning_timer.finish();
                return self.finalize_cancelled(
                    &prepared,
                    &total_content,
                    &total_reasoning,
                    dur,
                    sink.as_ref(),
                );
            }

            if output.tool_calls.is_empty() {
                let dur = reasoning_timer.finish();
                return self.finalize_completed(
                    &prepared,
                    &compiled,
                    Some(&model_spec),
                    total_content,
                    total_reasoning,
                    dur,
                    total_reported_usage,
                    sink.as_ref(),
                );
            }

            reasoning_timer.on_content_or_tool_after_reasoning();

            // Record assistant tool-call turn in provider message history.
            if is_claude {
                let mut assistant_blocks: Vec<Value> = Vec::new();
                if !output.content.is_empty() {
                    assistant_blocks.push(json!({
                        "type": "text",
                        "text": output.content,
                    }));
                }
                for tc in &output.tool_calls {
                    let input_val: Value =
                        serde_json::from_str(&tc.arguments).unwrap_or_else(|_| json!({}));
                    assistant_blocks.push(json!({
                        "type": "tool_use",
                        "id": tc.id,
                        "name": tc.name,
                        "input": input_val,
                    }));
                }
                claude_messages.push(json!({
                    "role": "assistant",
                    "content": assistant_blocks,
                }));
            } else {
                let tc_json: Vec<Value> = output
                    .tool_calls
                    .iter()
                    .map(|tc| {
                        json!({
                            "id": tc.id,
                            "type": "function",
                            "function": {
                                "name": tc.name,
                                "arguments": tc.arguments,
                            }
                        })
                    })
                    .collect();
                let content_val = if output.content.is_empty() {
                    Value::Null
                } else {
                    Value::String(output.content.clone())
                };
                openai_messages.push(json!({
                    "role": "assistant",
                    "content": content_val,
                    "tool_calls": tc_json,
                }));
            }

            let mut claude_tool_results: Vec<Value> = Vec::new();

            for tc in &output.tool_calls {
                if *prepared.cancel_rx.borrow() {
                    let dur = reasoning_timer.finish();
                    return self.finalize_cancelled(
                        &prepared,
                        &total_content,
                        &total_reasoning,
                        dur,
                        sink.as_ref(),
                    );
                }

                if let Err(loop_err) = loop_guard.record_step(&tc.name, &tc.arguments) {
                    emit_error(sink.as_ref(), &prepared, &loop_err.to_string(), None, true);
                    emit_phase(
                        sink.as_ref(),
                        &prepared,
                        HarnessPhase::Failed,
                        Some(loop_err.to_string()),
                    );
                    return Err(loop_err);
                }

                emit_phase(
                    sink.as_ref(),
                    &prepared,
                    HarnessPhase::ExecutingTool,
                    Some(format!("Executing tool {}", tc.name)),
                );

                let exec_res = self
                    .execute_agent_tool(tc, &mut prepared, sink.as_ref())
                    .await;

                let tool_text = match exec_res {
                    Ok(ToolExecOutcome::Cancelled) => {
                        let dur = reasoning_timer.finish();
                        return self.finalize_cancelled(
                            &prepared,
                            &total_content,
                            &total_reasoning,
                            dur,
                            sink.as_ref(),
                        );
                    }
                    Ok(ToolExecOutcome::Output(raw)) => {
                        self.maybe_offload_tool_output(&tc.name, raw)?
                    }
                    Err(err @ AppError::ApprovalRejected(_)) => {
                        emit_error(sink.as_ref(), &prepared, &err.to_string(), None, true);
                        emit_phase(
                            sink.as_ref(),
                            &prepared,
                            HarnessPhase::Failed,
                            Some(err.to_string()),
                        );
                        return Err(err);
                    }
                    Err(err) => {
                        format!("Tool '{}' failed: {}", tc.name, err)
                    }
                };

                if is_claude {
                    claude_tool_results.push(json!({
                        "type": "tool_result",
                        "tool_use_id": tc.id,
                        "content": tool_text,
                    }));
                } else {
                    openai_messages.push(json!({
                        "role": "tool",
                        "tool_call_id": tc.id,
                        "content": tool_text,
                    }));
                }
            }

            if is_claude {
                claude_messages.push(json!({
                    "role": "user",
                    "content": claude_tool_results,
                }));
            }
        }
    }

    fn finalize_cancelled(
        &self,
        prepared: &PreparedRun,
        partial_content: &str,
        partial_reasoning: &str,
        reasoning_duration_ms: Option<u64>,
        sink: &dyn EventSink,
    ) -> AppResult<RunOutcome> {
        let reasoning_opt = (!partial_reasoning.is_empty()).then_some(partial_reasoning);
        let _ = self.store.update_message_content_and_usage(
            &prepared.assistant_message_id,
            partial_content,
            reasoning_opt,
            None,
        )?;
        if reasoning_duration_ms.is_some() {
            let _ = self.store.update_message_reasoning_duration(
                &prepared.assistant_message_id,
                reasoning_duration_ms,
            )?;
        }
        let balance_usd = self.store.get_config()?.balance_usd;
        emit_phase(
            sink,
            prepared,
            HarnessPhase::Cancelled,
            Some("Generation cancelled by user".to_string()),
        );
        Ok(RunOutcome {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            content: partial_content.to_string(),
            reasoning: reasoning_opt.map(ToString::to_string),
            reasoning_duration_ms,
            cancelled: true,
            usage: None,
            balance_usd,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn finalize_completed(
        &self,
        prepared: &PreparedRun,
        compiled: &CompiledPrompt,
        model_spec: Option<&ModelSpec>,
        content: String,
        reasoning: String,
        reasoning_duration_ms: Option<u64>,
        reported_usage: GatewayReportedUsage,
        sink: &dyn EventSink,
    ) -> AppResult<RunOutcome> {
        let usage = compute_token_usage(
            compiled.budget.total_context_tokens,
            &content,
            &reasoning,
            reported_usage,
            model_spec,
        );
        let reasoning_opt = (!reasoning.is_empty()).then_some(reasoning.as_str());

        let _ = self.store.update_message_content_and_usage(
            &prepared.assistant_message_id,
            &content,
            reasoning_opt,
            Some(&usage),
        )?;
        if reasoning_duration_ms.is_some() {
            let _ = self.store.update_message_reasoning_duration(
                &prepared.assistant_message_id,
                reasoning_duration_ms,
            )?;
        }
        let balance_usd = self.store.deduct_balance(usage.cost_usd)?;
        let budget = self.tree.get_token_budget(&prepared.conversation_id)?;

        emit_phase(sink, prepared, HarnessPhase::Completed, None);
        sink.emit(HarnessEvent::Done(HarnessDonePayload {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            usage: usage.clone(),
            balance_usd,
            budget,
            reasoning_duration_ms,
        }));

        Ok(RunOutcome {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            content,
            reasoning: reasoning_opt.map(ToString::to_string),
            reasoning_duration_ms,
            cancelled: false,
            usage: Some(usage),
            balance_usd,
        })
    }

}
