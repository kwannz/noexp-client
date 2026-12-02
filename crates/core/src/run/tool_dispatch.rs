//! The one tool dispatcher (CORE-02): the main run's turn batch and delegated sub-runs both resolve
//! a model's tool call through `tools::registry` and run it here. What differs between the two is
//! described by `RunScope`, not by a second chain of name comparisons.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::watch;

use serde_json::Value;

use kernel::{
    AppError, AppResult, ErrorClass, EventSink, PermissionMode, RunItem, ToolCallRequest,
};

use crate::guard::grounding::RunGroundingLedger;
use crate::guard::GuardPolicy;
use crate::run::delegate_port::DelegateExecutionRequest;
use crate::run::events::emit_app_error;
use crate::run::runner::{PreparedRun, RunEngine};
use crate::run::workspace_execution::execute_workspace_agent_tool_in;
use crate::run::workspace_hooks::{execute_plan_agent_tool, execute_skill_agent_tool};
use crate::tools::browser_ssh::{offload_tool_output, ToolExecContext, ToolExecOutcome};
use crate::tools::computer_control::ComputerCallContext;
use crate::tools::computer_tools::execute_computer_agent_tool;
use crate::tools::plugin_tool::{PluginToolSnapshot, PLUGIN_TOOL_PREFIX};
use crate::tools::registry::{self, ContextTool, ToolExecutor};

/// A run item that could not be saved with its reply (CTX-ITEMS-01).
const RUN_ITEM_NOT_SAVED_CODE: &str = "CTX-022";

/// What the main run passes to a `delegate` call.
pub(crate) struct DelegateCall {
    pub(crate) model_id: String,
    pub(crate) enable_thinking: bool,
    pub(crate) enable_browser: bool,
    pub(crate) remaining_steps: u32,
    pub(crate) remaining_duration: Duration,
}

/// Which run a tool call belongs to.
pub(crate) enum RunScope<'a> {
    /// The conversation's own run: it may delegate, load skills, keep the plan and use the desktop.
    Main {
        /// `None` when the conversation could not be read; desktop control then refuses.
        permission_mode: Option<PermissionMode>,
        delegate: &'a DelegateCall,
    },
    /// A delegated child run with its own browser page and, for writers, its own worktree.
    Sub {
        browser_space: Option<&'a str>,
        browser_page_label: Option<&'a str>,
        worktree: Option<&'a Path>,
    },
}

/// Everything one tool call needs beyond the engine itself.
pub(crate) struct ToolCallScope<'a> {
    pub(crate) run_id: &'a str,
    pub(crate) conversation_id: &'a str,
    pub(crate) message_id: &'a str,
    pub(crate) mounted_palace_ids: &'a [String],
    pub(crate) tainted_by_untrusted: bool,
    pub(crate) untrusted_sources: &'a [String],
    pub(crate) plugin_snapshot: &'a PluginToolSnapshot,
    pub(crate) plugin_guard_policy: &'a GuardPolicy,
    pub(crate) grounding_ledger: &'a Arc<Mutex<RunGroundingLedger>>,
    pub(crate) sink: Arc<dyn EventSink>,
    pub(crate) run: RunScope<'a>,
}

impl RunEngine {
    /// Runs one tool call through the registry. In the main run, outputs of context tools are
    /// offloaded here; a sub-run stores its evidence from the raw output first and offloads after.
    pub(crate) async fn dispatch_tool_call(
        &self,
        tc: &ToolCallRequest,
        scope: &ToolCallScope<'_>,
        mut cancel_rx: watch::Receiver<bool>,
    ) -> AppResult<ToolExecOutcome> {
        let exec = registry::lookup(&tc.name).map(|tool| tool.exec);
        match (exec, &scope.run) {
            (Some(ToolExecutor::Delegate), RunScope::Main { delegate, .. }) => {
                self.dispatch_delegate(tc, scope, delegate, cancel_rx).await
            }
            (Some(ToolExecutor::LoadSkill), RunScope::Main { .. }) => {
                execute_skill_agent_tool(
                    tc,
                    self,
                    scope.conversation_id,
                    scope.run_id,
                    Arc::clone(&scope.sink),
                    cancel_rx,
                )
                .await
            }
            (Some(ToolExecutor::Plan), RunScope::Main { .. }) => {
                if *cancel_rx.borrow() {
                    return Ok(ToolExecOutcome::Cancelled(None));
                }
                execute_plan_agent_tool(
                    tc,
                    self.store.as_ref(),
                    scope.conversation_id,
                    scope.sink.as_ref(),
                )
            }
            (
                Some(ToolExecutor::Computer),
                RunScope::Main {
                    permission_mode, ..
                },
            ) => {
                self.dispatch_computer(tc, scope, *permission_mode, &mut cancel_rx)
                    .await
            }
            (
                Some(
                    ToolExecutor::Delegate
                    | ToolExecutor::LoadSkill
                    | ToolExecutor::Plan
                    | ToolExecutor::Computer,
                ),
                RunScope::Sub { .. },
            ) => Err(AppError::InvalidInput(format!(
                "Tool '{}' runs only in the conversation's main run",
                tc.name
            ))),
            (Some(ToolExecutor::Workspace(op)), run) => {
                let worktree = match run {
                    RunScope::Main { .. } => None,
                    RunScope::Sub { worktree, .. } => *worktree,
                };
                execute_workspace_agent_tool_in(
                    tc,
                    op,
                    self,
                    worktree,
                    scope.grounding_ledger,
                    scope.conversation_id,
                    scope.run_id,
                    Arc::clone(&scope.sink),
                    cancel_rx,
                )
                .await
            }
            (Some(ToolExecutor::Context(tool)), _) => {
                self.dispatch_context_tool(Some(tool), tc, scope, cancel_rx)
                    .await
            }
            (None, _) => self.dispatch_context_tool(None, tc, scope, cancel_rx).await,
        }
    }

    async fn dispatch_delegate(
        &self,
        tc: &ToolCallRequest,
        scope: &ToolCallScope<'_>,
        delegate: &DelegateCall,
        cancel_rx: watch::Receiver<bool>,
    ) -> AppResult<ToolExecOutcome> {
        if *cancel_rx.borrow() {
            return Ok(ToolExecOutcome::Cancelled(None));
        }
        let Some(ref exec) = self.delegate_executor else {
            return Err(AppError::InvalidInput(
                "delegate executor is not configured for this runner".to_string(),
            ));
        };
        let req = DelegateExecutionRequest {
            parent_run_id: scope.run_id.to_owned(),
            conversation_id: scope.conversation_id.to_owned(),
            message_id: scope.message_id.to_owned(),
            model_id: delegate.model_id.clone(),
            enable_thinking: delegate.enable_thinking,
            enable_browser: delegate.enable_browser,
            parent_tainted_by_untrusted: scope.tainted_by_untrusted,
            raw_arguments: tc.arguments.clone(),
            parent_remaining_steps: delegate.remaining_steps,
            parent_remaining_duration: delegate.remaining_duration,
            cancel_rx,
        };
        match exec.execute_delegate(req, Arc::clone(&scope.sink)).await {
            Ok(json_out) => Ok(ToolExecOutcome::Output(json_out)),
            Err(AppError::Cancelled(msg)) => Ok(ToolExecOutcome::Cancelled(Some(msg))),
            Err(err) => Err(err),
        }
    }

    async fn dispatch_computer(
        &self,
        tc: &ToolCallRequest,
        scope: &ToolCallScope<'_>,
        permission_mode: Option<PermissionMode>,
        cancel_rx: &mut watch::Receiver<bool>,
    ) -> AppResult<ToolExecOutcome> {
        match (self.computer.as_deref(), permission_mode) {
            (None, _) => Err(AppError::coded(
                "CMP-052",
                kernel::ErrorClass::UserFixable,
                "Computer Use driver is not configured in this runtime",
            )),
            // Without the conversation's mode the Plan rule cannot be applied.
            (Some(_), None) => Err(AppError::coded(
                "RUN-027",
                kernel::ErrorClass::Transient,
                "Could not read the conversation's permission mode for desktop control",
            )),
            (Some(driver), Some(mode)) => {
                let ctx = ComputerCallContext {
                    driver,
                    approvals: self.approvals.as_ref(),
                    control: self.computer_control.as_ref(),
                    store: Some(self.store.as_ref()),
                    run_id: Some(scope.run_id),
                    conversation_id: scope.conversation_id,
                    message_id: Some(scope.message_id),
                    mode,
                    sink: scope.sink.as_ref(),
                };
                execute_computer_agent_tool(tc, &ctx, cancel_rx).await
            }
        }
    }

    /// Browser, SSH, stored outputs, memory, capability requests and plugin tools; `None` is a
    /// plugin or an unknown name.
    async fn dispatch_context_tool(
        &self,
        tool: Option<ContextTool>,
        tc: &ToolCallRequest,
        scope: &ToolCallScope<'_>,
        mut cancel_rx: watch::Receiver<bool>,
    ) -> AppResult<ToolExecOutcome> {
        let (computer, browser_space, browser_page_label, offload) = match scope.run {
            RunScope::Main { .. } => (self.computer_driver(), None, None, true),
            RunScope::Sub {
                browser_space,
                browser_page_label,
                ..
            } => (None, browser_space, browser_page_label, false),
        };
        let mut ctx = ToolExecContext {
            store: self.store.as_ref(),
            browser: self.browser.as_ref(),
            computer,
            approvals: self.approvals.as_ref(),
            ssh: self.ssh.as_ref(),
            memory_store: self.memory_store.as_deref(),
            plugin_host: self.plugin_host.as_deref(),
            plugin_snapshot: Some(scope.plugin_snapshot),
            plugin_guard_policy: Some(scope.plugin_guard_policy),
            mounted_palace_ids: scope.mounted_palace_ids,
            tainted_by_untrusted: scope.tainted_by_untrusted,
            untrusted_sources: scope.untrusted_sources,
            run_id: scope.run_id,
            conversation_id: scope.conversation_id,
            message_id: scope.message_id,
            browser_space_override: browser_space,
            browser_page_label,
            cancel_rx: &mut cancel_rx,
        };
        if *ctx.cancel_rx.borrow() {
            return Ok(ToolExecOutcome::Cancelled(None));
        }
        let sink = scope.sink.as_ref();
        let outcome = match tool {
            Some(ContextTool::Browser) => ctx.run_browser_tool(tc, sink).await,
            Some(ContextTool::Ssh) => ctx.run_ssh_tool(tc, sink).await,
            Some(ContextTool::FetchRef) => ctx.run_fetch_ref_tool(tc),
            Some(ContextTool::RequestCapability) => ctx.run_request_capability_tool(tc, sink).await,
            Some(ContextTool::Retrieve) => ctx.run_retrieve_tool(tc).await,
            Some(ContextTool::Remember) => ctx.run_remember_tool(tc, sink).await,
            None if tc.name.starts_with(PLUGIN_TOOL_PREFIX) => ctx.run_plugin_tool(tc, sink).await,
            None => Ok(ToolExecOutcome::Output(format!(
                "Unknown tool '{}'. Available tools: ego_browser_run, ssh_exec, fetch_ref, retrieve, remember, request_capability, plugin.*.",
                tc.name
            ))),
        };
        match outcome {
            Ok(ToolExecOutcome::Output(raw)) if offload => {
                offload_tool_output(self.store.as_ref(), scope.conversation_id, &tc.name, raw)
                    .map(ToolExecOutcome::Output)
            }
            other => other,
        }
    }
}

impl RunEngine {
    /// Stores the function calls of request `turn` with the reply (CTX-ITEMS-01). The run's own
    /// input keeps the gateway's output items as they came; the stored calls are what later
    /// requests send again.
    pub(crate) fn record_tool_calls(
        &self,
        prepared: &PreparedRun,
        turn: u32,
        calls: &[ToolCallRequest],
        sink: &dyn EventSink,
    ) {
        for call in calls {
            let item = RunItem::FunctionCall {
                call_id: call.id.clone(),
                name: call.name.clone(),
                arguments: call.arguments.clone(),
            };
            self.record_run_item(prepared, turn, &item, sink);
        }
    }

    /// Adds a tool's output for `call_id` to this run's input and stores it with the reply
    /// (CTX-ITEMS-01), so later requests send it again.
    pub(crate) fn push_tool_output(
        &self,
        prepared: &PreparedRun,
        turn: u32,
        call_id: &str,
        output: String,
        input: &mut Vec<Value>,
        sink: &dyn EventSink,
    ) {
        let item = RunItem::FunctionCallOutput {
            call_id: call_id.to_owned(),
            output,
        };
        input.push(item.response_item());
        self.record_run_item(prepared, turn, &item, sink);
    }

    /// Only a run that sends the conversation's context writes a stored reply: a sub-run starts
    /// from its brief and a direct-delegation run's request sends cards. A failed write is logged
    /// and told to the user; the reply then sends its other items, and a call left without its
    /// output is answered with "No result provided".
    fn record_run_item(
        &self,
        prepared: &PreparedRun,
        turn: u32,
        item: &RunItem,
        sink: &dyn EventSink,
    ) {
        if !prepared.sends_conversation_context() {
            return;
        }
        if let Err(err) =
            self.store
                .append_run_item(&prepared.assistant_message_id, &prepared.run_id, turn, item)
        {
            tracing::warn!(
                code = RUN_ITEM_NOT_SAVED_CODE,
                run_id = %prepared.run_id,
                call_id = %item.call_id(),
                error = %err,
                "Saving a tool call or tool output with the reply failed; later requests will not send it"
            );
            // Coded, so the app shows it in the user's language (error.runItemNotSaved.*).
            let notice = AppError::coded(
                RUN_ITEM_NOT_SAVED_CODE,
                ErrorClass::Transient,
                format!(
                    "Could not save a tool call or its result with this reply ({err}); later replies will not see it."
                ),
            )
            .with_module(module_path!());
            emit_app_error(sink, prepared, &notice, notice.class(), None, false);
        }
    }
}
