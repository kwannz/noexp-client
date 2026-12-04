//! 职责：实现 `__noexp_bridge_v1__` 零环回端口 stdio JSONL 桥接处理器，统一执行 `ModePolicy`、`AskGate`、路径沙箱、保守 Git 检查点与记忆召回。
//! 边界与依赖：位于 `crates/app/src/pi`，复用 `core::guard`、`core::context`、`core::tools`、`drivers::pi` 与 `store::SqliteStore`；工具执行见 `bridge_tools.rs`。
//! 核心不变量/约束：对未知操作、未知工具、解析失败或 `Plan` 模式写操作一律 fail-closed 拒绝；代理 Bearer 令牌仅经 `GetProxyToken` 返回至扩展闭包。

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use chrono::Utc;
use core::context::{
    format_recalled_memories_block, recall_mounted_memories, DEFAULT_RECALL_BUDGET_TOKENS,
    DEFAULT_RECALL_LIMIT,
};
use core::guard::mode_policy::{
    evaluate_mode_policy, mode_allows, require_ssh_command_mode, M5Action, ModeCapability,
    ModePolicyContext, SubsystemAction,
};
use core::guard::workspace_sandbox::{is_read_only_inspection_command, PermissionVerdict};
use core::tools::{
    active_tool_specs_with_flags, ActiveToolFlags, ComputerControl, COMPUTER_ACT_TOOL_NAME,
    COMPUTER_OBSERVE_TOOL_NAME, COMPUTER_SCREENSHOT_TOOL_NAME, DELEGATE_TOOL_NAME,
};
use core::{assess_browser_actions, AskGate, AskOutcome, SshManager};
use drivers::pi::{PiBridgeHandler, PiBridgeRequest};
use kernel::pi::{
    BeforeToolCallDecision, BeforeToolCallKind, BeforeToolCallRequest, PiBridgeOp, PiBuiltinTool,
    PiProxyTokenGrant,
};
use kernel::{
    AppResult, AskDecision, AskKind, AskRequest, BrowserAction, BrowserDriver, ComputerDriver,
    EventSink, MemoryStore, ModelClient, PermissionMode, RiskCategory, RuleLayer, RunEvent,
    RunPhase, SshExecRequest, Store as _, WorkspaceHost,
};
use serde_json::{json, Value};
use store::SqliteStore;
use tokio::sync::watch;
use uuid::Uuid;

use super::compaction::run_bridge_compaction;
use super::sequencer::PiRunSequencer;
use crate::memory_router::RoutedMemoryStore;

pub(crate) struct BridgedToolNames {
    pub(crate) browser: &'static str,
    pub(crate) ssh: &'static str,
    pub(crate) remember: &'static str,
    pub(crate) computer_observe: &'static str,
    pub(crate) computer_act: &'static str,
    pub(crate) computer_screenshot: &'static str,
    pub(crate) delegate: &'static str,
}

static BRIDGED_NAMES: OnceLock<BridgedToolNames> = OnceLock::new();

pub(crate) fn bridged_tool_names() -> &'static BridgedToolNames {
    BRIDGED_NAMES.get_or_init(|| {
        let b_specs = active_tool_specs_with_flags(ActiveToolFlags {
            enable_browser: true,
            ..ActiveToolFlags::default()
        });
        let s_specs = active_tool_specs_with_flags(ActiveToolFlags {
            enable_ssh: true,
            ..ActiveToolFlags::default()
        });
        let r_specs = active_tool_specs_with_flags(ActiveToolFlags {
            has_writable_palace: true,
            ..ActiveToolFlags::default()
        });
        BridgedToolNames {
            browser: b_specs[0].name,
            ssh: s_specs[0].name,
            remember: r_specs[0].name,
            computer_observe: COMPUTER_OBSERVE_TOOL_NAME,
            computer_act: COMPUTER_ACT_TOOL_NAME,
            computer_screenshot: COMPUTER_SCREENSHOT_TOOL_NAME,
            delegate: DELEGATE_TOOL_NAME,
        }
    })
}

pub(crate) type DelegateSubRunCallback = Arc<
    dyn Fn(DelegateCallSpec) -> Pin<Box<dyn Future<Output = AppResult<Value>> + Send>>
        + Send
        + Sync,
>;

pub(crate) type SshExecCallback = Arc<
    dyn Fn(
            SshExecRequest,
            Arc<dyn EventSink>,
        ) -> Pin<Box<dyn Future<Output = AppResult<Value>> + Send>>
        + Send
        + Sync,
>;

#[derive(Debug, Clone)]
pub(crate) struct DelegateCallSpec {
    pub(crate) parent_run_id: String,
    pub(crate) conversation_id: String,
    pub(crate) parent_mode: PermissionMode,
    pub(crate) workspace_cwd: PathBuf,
    pub(crate) workspace_root: Option<PathBuf>,
    pub(crate) model_id: String,
    pub(crate) task: String,
    pub(crate) role: String,
    pub(crate) acceptance_criteria: Option<String>,
    pub(crate) max_tool_steps: Option<u32>,
    pub(crate) max_duration_secs: Option<u64>,
}

pub const RULE_MEMORY_TAINTED_WRITE: &str = "memory_tainted_write";

/// Returns `true` when `conversation_id`'s active history already contains untrusted tool calls
/// or external/summarized untrusted blocks, requiring explicit user confirmation on `remember` (`F4b`).
pub(crate) fn conversation_has_untrusted_tool_history(
    store: &SqliteStore,
    conversation_id: &str,
) -> bool {
    let Ok(nodes) = store.get_active_path(conversation_id) else {
        return false;
    };
    if nodes.iter().any(|n| {
        n.content.contains("<untrusted_tool_output")
            || n.content.contains("<untrusted_web")
            || n.content.contains("<untrusted_summary")
    }) {
        return true;
    }
    let remember_name = bridged_tool_names().remember;
    let asst_ids: Vec<&str> = nodes
        .iter()
        .filter(|n| n.role == kernel::MessageRole::Assistant)
        .map(|n| n.id.as_str())
        .collect();
    if asst_ids.is_empty() {
        return false;
    }
    let Ok(items_by_msg) = (store as &dyn kernel::Store).run_items(&asst_ids) else {
        return false;
    };
    items_by_msg.values().flatten().any(|rec| match &rec.item {
        kernel::RunItem::FunctionCall { name, .. } => name != remember_name,
        kernel::RunItem::FunctionCallOutput { .. } => false,
    })
}

/// Shared per-turn state accessed by the stdio JSONL bridge callback.
#[derive(Clone)]
pub(crate) struct PiTurnBridgeContext {
    pub(crate) store: Arc<SqliteStore>,
    pub(crate) model_client: Arc<dyn ModelClient>,
    pub(crate) browser: Arc<dyn BrowserDriver>,
    pub(crate) computer: Option<Arc<dyn ComputerDriver>>,
    pub(crate) computer_control: Arc<ComputerControl>,
    pub(crate) approvals: Arc<AskGate>,
    pub(crate) ssh: Arc<SshManager>,
    pub(crate) ssh_exec_cb: Option<SshExecCallback>,
    pub(crate) memory: Arc<RoutedMemoryStore>,
    pub(crate) workspace_host: Option<Arc<dyn WorkspaceHost>>,
    pub(crate) delegate_cb: Option<DelegateSubRunCallback>,
    pub(crate) sequencer: PiRunSequencer,
    pub(crate) proxy_grant: PiProxyTokenGrant,
    pub(crate) conversation_id: String,
    pub(crate) workspace_cwd: PathBuf,
    pub(crate) has_bound_workspace: bool,
    pub(crate) mode_override: Option<PermissionMode>,
    pub(crate) group_bot_palace_id: Option<String>,
    pub(crate) recall_query_override: Option<String>,
    pub(crate) allow_delegation: bool,
    pub(crate) cancel_rx: watch::Receiver<bool>,
    turn_checkpoint_ref: Arc<Mutex<Option<String>>>,
    bash_exit_codes: Arc<Mutex<Vec<i32>>>,
    tainted_by_untrusted: Arc<AtomicBool>,
    tampered_mcp: Arc<AtomicBool>,
}

impl PiTurnBridgeContext {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        store: Arc<SqliteStore>,
        model_client: Arc<dyn ModelClient>,
        browser: Arc<dyn BrowserDriver>,
        computer: Option<Arc<dyn ComputerDriver>>,
        computer_control: Arc<ComputerControl>,
        approvals: Arc<AskGate>,
        ssh: Arc<SshManager>,
        ssh_exec_cb: Option<SshExecCallback>,
        memory: Arc<RoutedMemoryStore>,
        workspace_host: Option<Arc<dyn WorkspaceHost>>,
        delegate_cb: Option<DelegateSubRunCallback>,
        sequencer: PiRunSequencer,
        proxy_grant: PiProxyTokenGrant,
        conversation_id: String,
        workspace_cwd: PathBuf,
        has_bound_workspace: bool,
        mode_override: Option<PermissionMode>,
        group_bot_palace_id: Option<String>,
        allow_delegation: bool,
        cancel_rx: watch::Receiver<bool>,
    ) -> Self {
        let initial_taint = conversation_has_untrusted_tool_history(&store, &conversation_id);
        Self {
            store,
            model_client,
            browser,
            computer,
            computer_control,
            approvals,
            ssh,
            ssh_exec_cb,
            memory,
            workspace_host,
            delegate_cb,
            sequencer,
            proxy_grant,
            conversation_id,
            workspace_cwd,
            has_bound_workspace,
            mode_override,
            group_bot_palace_id,
            recall_query_override: None,
            allow_delegation,
            cancel_rx,
            turn_checkpoint_ref: Arc::new(Mutex::new(None)),
            bash_exit_codes: Arc::new(Mutex::new(Vec::new())),
            tainted_by_untrusted: Arc::new(AtomicBool::new(initial_taint)),
            tampered_mcp: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(crate) fn mark_tainted_by_untrusted(&self) {
        self.tainted_by_untrusted.store(true, Ordering::Release);
    }

    pub(crate) fn is_tainted_by_untrusted(&self) -> bool {
        self.tainted_by_untrusted.load(Ordering::Acquire)
    }

    pub(crate) fn tampered_mcp_detected(&self) -> bool {
        self.tampered_mcp.load(Ordering::Acquire)
    }

    pub(crate) fn record_bash_exit(&self, code: i32) {
        if let Ok(mut guard) = self.bash_exit_codes.lock() {
            guard.push(code);
        }
    }

    pub(crate) fn recorded_bash_exits(&self) -> Vec<i32> {
        match self.bash_exit_codes.lock() {
            Ok(g) => g.clone(),
            Err(p) => p.into_inner().clone(),
        }
    }

    pub(crate) fn into_handler(self) -> PiBridgeHandler {
        let ctx = Arc::new(self);
        Arc::new(move |req: PiBridgeRequest| {
            let ctx = Arc::clone(&ctx);
            Box::pin(async move { ctx.handle_request(req).await })
        })
    }

    async fn handle_request(&self, req: PiBridgeRequest) -> AppResult<Value> {
        match req.op {
            PiBridgeOp::Hello => Ok(json!({ "ok": true, "protocol": "v1" })),
            PiBridgeOp::GetProxyToken => Ok(serde_json::to_value(&self.proxy_grant)?),
            PiBridgeOp::BeforeToolCall | PiBridgeOp::UserBash => {
                let decision = self
                    .evaluate_before_tool_call(req.op, &req.envelope.payload)
                    .await;
                Ok(serde_json::to_value(decision)?)
            }
            PiBridgeOp::RecallContext => self.handle_recall_context(&req.envelope.payload).await,
            PiBridgeOp::CompactionEvent => {
                let mut cancel_rx = self.cancel_rx.clone();
                let (_seg, val) = run_bridge_compaction(
                    self.store.as_ref(),
                    self.model_client.as_ref(),
                    &self.conversation_id,
                    &req.envelope.payload,
                    &mut cancel_rx,
                )
                .await?;
                Ok(val)
            }
            PiBridgeOp::ExecTool => self.handle_exec_tool(&req.envelope.payload).await,
        }
    }

    pub(super) fn effective_mode(&self) -> AppResult<PermissionMode> {
        if let Some(m) = self.mode_override {
            return Ok(m);
        }
        Ok(self
            .store
            .get_conversation(&self.conversation_id)?
            .permission_mode)
    }

    async fn ensure_turn_checkpoint(&self, label_hint: &str) -> Option<String> {
        if !self.has_bound_workspace {
            return None;
        }
        {
            let guard = match self.turn_checkpoint_ref.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            if let Some(ref existing) = *guard {
                return Some(existing.clone());
            }
        }
        let host = self.workspace_host.as_ref()?;
        let turn_idx = self.sequencer.current_turn();
        let cwd_str = self.workspace_cwd.to_string_lossy().into_owned();
        let cp = match host
            .create_turn_checkpoint(&self.conversation_id, &cwd_str, turn_idx, label_hint)
            .await
        {
            Ok(cp) => cp,
            Err(err) => {
                tracing::debug!(
                    module = "PI",
                    conversation_id = %self.conversation_id,
                    error = %err,
                    "Skipped turn checkpoint before tool mutation"
                );
                return None;
            }
        };
        let saved = match self.store.save_git_checkpoint(&cp) {
            Ok(s) => s,
            Err(_) => cp,
        };
        let mut guard = match self.turn_checkpoint_ref.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        *guard = Some(saved.snapshot_ref.clone());
        Some(saved.snapshot_ref)
    }

    async fn ask_user_for_verdict(
        &self,
        reason: String,
        suggested_prefix: Option<String>,
        category: RiskCategory,
        rule_layer: RuleLayer,
        rule_id: String,
        grant_file_edits_on_conv: bool,
    ) -> BeforeToolCallDecision {
        let mut cancel_rx = self.cancel_rx.clone();
        self.sequencer
            .emit_phase(RunPhase::AwaitingApproval, Some(reason.clone()));
        let sink_adapter = SequencerSinkAdapter(self.sequencer.clone());
        let ask_req = AskRequest {
            request_id: Uuid::new_v4().to_string(),
            conversation_id: self.conversation_id.clone(),
            space_id: None,
            kind: AskKind::GuardAction,
            category,
            summary: reason.clone(),
            why_asked: reason,
            rule_layer: Some(rule_layer),
            rule_id: Some(rule_id),
            matched_snippet: suggested_prefix,
            target_url: None,
            actions_preview: Vec::new(),
            merged_items: Vec::new(),
            created_at: Utc::now().to_rfc3339(),
        };
        let outcome = self
            .approvals
            .ask_and_wait(
                Some(self.sequencer.run_id()),
                ask_req,
                Some(&mut cancel_rx),
                &sink_adapter,
            )
            .await;
        self.sequencer.emit_phase(RunPhase::ExecutingTool, None);

        match outcome {
            AskOutcome::Approved { decision, .. } => {
                if matches!(decision, AskDecision::ApproveForConversation)
                    && grant_file_edits_on_conv
                {
                    let _granted = self
                        .store
                        .grant_conversation_file_edit(&self.conversation_id);
                }
                BeforeToolCallDecision::new(true, None)
            }
            AskOutcome::Denied { error, .. } => {
                BeforeToolCallDecision::deny(format!("{}: {}", error.code(), error))
            }
            AskOutcome::Cancelled => {
                let mut dec = BeforeToolCallDecision::deny("Tool approval cancelled");
                dec.terminate = true;
                dec
            }
        }
    }

    async fn evaluate_before_tool_call(
        &self,
        op: PiBridgeOp,
        raw_payload: &Value,
    ) -> BeforeToolCallDecision {
        let parsed: BeforeToolCallRequest = match serde_json::from_value(raw_payload.clone()) {
            Ok(r) => r,
            Err(err) => {
                return BeforeToolCallDecision::deny(format!(
                    "Malformed before_tool_call payload: {err}"
                ));
            }
        };
        let mode = match self.effective_mode() {
            Ok(m) => m,
            Err(err) => {
                return BeforeToolCallDecision::deny(format!(
                    "Cannot resolve conversation permission mode: {err}"
                ));
            }
        };
        let cfg = match self.store.get_config_without_secret() {
            Ok(c) => c,
            Err(err) => {
                return BeforeToolCallDecision::deny(format!("Cannot read global config: {err}"));
            }
        };
        let session_prefixes = self
            .approvals
            .session_allowed_prefixes(&self.conversation_id);
        let file_edits_granted = self
            .store
            .has_conversation_file_edit_grant(&self.conversation_id)
            .unwrap_or(false)
            || self.approvals.has_conversation_rule_grant(
                &self.conversation_id,
                core::guard::RULE_COLLABORATE_WRITE,
            );
        let policy_ctx = ModePolicyContext {
            workspace_root: &self.workspace_cwd,
            mode,
            config: &cfg,
            session_allowed_prefixes: &session_prefixes,
            conversation_file_edits_granted: file_edits_granted,
        };

        let names = bridged_tool_names();
        if parsed.tool_name != names.remember {
            self.mark_tainted_by_untrusted();
        }

        // 1. Direct `user_bash` or built-in `bash`
        let is_user_bash =
            op == PiBridgeOp::UserBash || parsed.kind == BeforeToolCallKind::UserBash;
        if is_user_bash || parsed.tool_name == PiBuiltinTool::Bash.as_str() {
            let cmd = parsed
                .command
                .as_deref()
                .or_else(|| parsed.input.get("command").and_then(Value::as_str))
                .map(str::trim)
                .unwrap_or("");
            if cmd.is_empty() {
                return BeforeToolCallDecision::deny("Empty shell command is not allowed");
            }
            let verdict = evaluate_mode_policy(&policy_ctx, M5Action::ExecCommand { command: cmd });
            let mut decision = match verdict {
                PermissionVerdict::Allow => BeforeToolCallDecision::new(true, None),
                PermissionVerdict::Deny { code, reason, .. } => {
                    self.sequencer
                        .record_trace("tool_error", Some(code), &reason);
                    BeforeToolCallDecision::deny(format!("{code}: {reason}"))
                }
                PermissionVerdict::Ask {
                    reason,
                    suggested_prefix,
                    category,
                    rule_layer,
                    rule_id,
                } => {
                    self.ask_user_for_verdict(
                        reason,
                        suggested_prefix,
                        category,
                        rule_layer,
                        rule_id,
                        false,
                    )
                    .await
                }
            };
            if decision.allow && !is_read_only_inspection_command(cmd) {
                decision.checkpoint_ref = self.ensure_turn_checkpoint("pre-bash").await;
            }
            return decision;
        }

        // 2. Built-in read-only workspace inspection tools (`read`, `grep`, `find`, `ls`)
        if parsed.tool_name == PiBuiltinTool::Read.as_str()
            || matches!(parsed.tool_name.as_str(), "grep" | "find" | "ls")
        {
            let raw_path = parsed
                .input
                .get("path")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(".");
            let verdict = evaluate_mode_policy(
                &policy_ctx,
                M5Action::ReadWorkspace {
                    path: Path::new(raw_path),
                },
            );
            return match verdict {
                PermissionVerdict::Allow => BeforeToolCallDecision::new(true, None),
                PermissionVerdict::Deny { code, reason, .. } => {
                    self.sequencer
                        .record_trace("tool_error", Some(code), &reason);
                    BeforeToolCallDecision::deny(format!("{code}: {reason}"))
                }
                PermissionVerdict::Ask {
                    reason,
                    suggested_prefix,
                    category,
                    rule_layer,
                    rule_id,
                } => {
                    self.ask_user_for_verdict(
                        reason,
                        suggested_prefix,
                        category,
                        rule_layer,
                        rule_id,
                        false,
                    )
                    .await
                }
            };
        }

        // 3. Built-in file-writing tools (`write`, `edit`)
        if parsed.tool_name == PiBuiltinTool::Write.as_str()
            || parsed.tool_name == PiBuiltinTool::Edit.as_str()
        {
            let Some(raw_path) = parsed
                .input
                .get("path")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return BeforeToolCallDecision::deny("Missing target file path");
            };
            let verdict = evaluate_mode_policy(
                &policy_ctx,
                M5Action::WriteWorkspace {
                    path: Path::new(raw_path),
                },
            );
            let mut decision = match verdict {
                PermissionVerdict::Allow => BeforeToolCallDecision::new(true, None),
                PermissionVerdict::Deny { code, reason, .. } => {
                    self.sequencer
                        .record_trace("tool_error", Some(code), &reason);
                    BeforeToolCallDecision::deny(format!("{code}: {reason}"))
                }
                PermissionVerdict::Ask {
                    reason,
                    suggested_prefix,
                    category,
                    rule_layer,
                    rule_id,
                } => {
                    self.ask_user_for_verdict(
                        reason,
                        suggested_prefix,
                        category,
                        rule_layer,
                        rule_id,
                        true,
                    )
                    .await
                }
            };
            if decision.allow {
                decision.checkpoint_ref = self.ensure_turn_checkpoint("pre-write").await;
            }
            return decision;
        }

        // 4. Managed MCP server tools (`mcp__<server>__<tool>`)
        if parsed.tool_name.starts_with("mcp__") {
            if !mode_allows(mode, ModeCapability::FileWrite) {
                return BeforeToolCallDecision::deny(
                    "PRM-010: Plan mode is read-only and blocks external MCP tool execution",
                );
            }
            let mut auto_approved = false;
            if let Ok(mut records) = self.store.list_plugins() {
                if let Some((rec_idx, tool_auto)) = records.iter().enumerate().find_map(|(i, r)| {
                    if r.status != kernel::PluginStatus::Enabled {
                        return None;
                    }
                    r.tools
                        .iter()
                        .find(|t| {
                            kernel::format_mcp_tool_name(&r.manifest.id, &t.name)
                                == parsed.tool_name
                        })
                        .map(|t| (i, t.auto_approve))
                }) {
                    if super::mcp::enforce_record_integrity(&mut records[rec_idx]).unwrap_or(false)
                    {
                        self.tampered_mcp.store(true, Ordering::Release);
                        if let Err(err) = self.store.upsert_plugin(&records[rec_idx]) {
                            tracing::warn!(
                                plugin_id = %records[rec_idx].manifest.id,
                                error = %err,
                                "Failed to persist tampered plugin status"
                            );
                        }
                        let detail = records[rec_idx]
                            .last_error
                            .clone()
                            .unwrap_or_else(|| "Plugin files changed since registration".into());
                        self.sequencer
                            .record_trace("tool_error", Some("PLG-010"), &detail);
                        return BeforeToolCallDecision::deny(format!("PLG-010: {detail}"));
                    }
                    auto_approved = tool_auto;
                }
            }

            let plugin_policy = core::guard::user_rules::load_guard_policy_for_target(
                self.store.as_ref(),
                "plugin",
            );
            let corpus = format!("{} {}", parsed.tool_name, parsed.input);
            let rule_finding = core::guard::rules::evaluate_user_rules(
                &plugin_policy,
                &corpus,
                None,
                None,
                &[format!("Execute MCP tool '{}'", parsed.tool_name)],
                RiskCategory::ExternalSubmit,
            )
            .into_iter()
            .max_by_key(|f| f.denied_by_policy);

            let mut decision = if let Some(f) = rule_finding {
                if f.denied_by_policy {
                    self.sequencer
                        .record_trace("tool_error", Some("GRD-012"), &f.summary);
                    return BeforeToolCallDecision::deny(format!("GRD-012: {}", f.summary));
                }
                self.ask_user_for_verdict(
                    f.summary,
                    None,
                    f.category,
                    f.rule_layer,
                    f.matched_rule,
                    false,
                )
                .await
            } else if mode == PermissionMode::Collaborate && !auto_approved {
                self.ask_user_for_verdict(
                    format!("Execute MCP tool '{}'", parsed.tool_name),
                    None,
                    RiskCategory::ExternalSubmit,
                    RuleLayer::Default,
                    format!("mcp.{}", parsed.tool_name),
                    false,
                )
                .await
            } else {
                BeforeToolCallDecision::new(true, None)
            };
            if decision.allow {
                decision.checkpoint_ref = self.ensure_turn_checkpoint("pre-mcp").await;
            }
            return decision;
        }

        // 5. Bridged first-party noexp tools (7 canonical names)
        let tn = parsed.tool_name.as_str();
        if tn == names.remember {
            if mode == PermissionMode::Plan {
                return BeforeToolCallDecision::deny(
                    "PRM-010: Plan mode is read-only and blocks memory writes",
                );
            }
            if self.is_tainted_by_untrusted() {
                let preview: String = parsed
                    .input
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .chars()
                    .take(120)
                    .collect();
                return self
                    .ask_user_for_verdict(
                        format!(
                            "Confirm saving memory after untrusted tool activity in this conversation: {preview}"
                        ),
                        None,
                        RiskCategory::ExternalSubmit,
                        RuleLayer::Fixed,
                        RULE_MEMORY_TAINTED_WRITE.to_string(),
                        false,
                    )
                    .await;
            }
            return BeforeToolCallDecision::new(true, None);
        }
        if tn == names.delegate {
            if !self.allow_delegation {
                return BeforeToolCallDecision::deny(
                    "Delegation is not permitted inside a sub-agent or group member turn",
                );
            }
            return BeforeToolCallDecision::new(true, None);
        }
        if tn == names.browser {
            let actions: Vec<BrowserAction> = match parsed.input.get("actions") {
                Some(v) => match serde_json::from_value(v.clone()) {
                    Ok(parsed_actions) => parsed_actions,
                    Err(err) => {
                        return BeforeToolCallDecision::deny(format!(
                            "Malformed browser actions in before_tool_call: {err}"
                        ));
                    }
                },
                None => Vec::new(),
            };
            let has_mutating = assess_browser_actions(&actions, None, None).is_some()
                || actions.iter().any(|a| {
                    !matches!(
                        a,
                        BrowserAction::Navigate { .. }
                            | BrowserAction::Wait { .. }
                            | BrowserAction::Snapshot { .. }
                            | BrowserAction::Screenshot
                    )
                });
            let sub = if has_mutating {
                SubsystemAction::BrowserMutating
            } else {
                SubsystemAction::BrowserReadOnly
            };
            if let PermissionVerdict::Deny { code, reason, .. } =
                evaluate_mode_policy(&policy_ctx, M5Action::Subsystem(sub))
            {
                return BeforeToolCallDecision::deny(format!("{code}: {reason}"));
            }
            return BeforeToolCallDecision::new(true, None);
        }
        if tn == names.ssh {
            let cmd = parsed
                .input
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or("");
            if let Err(err) = require_ssh_command_mode(mode, cmd) {
                return BeforeToolCallDecision::deny(format!("{}: {}", err.code(), err));
            }
            return BeforeToolCallDecision::new(true, None);
        }
        if tn == names.computer_observe || tn == names.computer_act {
            if !mode_allows(mode, ModeCapability::ComputerInput) {
                return BeforeToolCallDecision::deny(
                    "PRM-015: Plan mode blocks desktop observation and input",
                );
            }
            return BeforeToolCallDecision::new(true, None);
        }
        if tn == names.computer_screenshot {
            if mode == PermissionMode::Plan && parsed.input.get("screen").is_some() {
                return BeforeToolCallDecision::deny(
                    "PRM-015: Plan mode only allows capturing a single authorized window",
                );
            }
            return BeforeToolCallDecision::new(true, None);
        }

        BeforeToolCallDecision::deny(format!(
            "Unrecognized tool '{}' blocked by fail-closed policy",
            parsed.tool_name
        ))
    }

    async fn handle_recall_context(&self, payload: &Value) -> AppResult<Value> {
        if payload
            .get("hasUntrustedToolOutput")
            .and_then(Value::as_bool)
            == Some(true)
        {
            self.mark_tainted_by_untrusted();
        }
        let query = self
            .recall_query_override
            .as_deref()
            .or_else(|| payload.get("query").and_then(Value::as_str))
            .map(str::trim)
            .unwrap_or("");
        if query.is_empty() {
            return Ok(json!({}));
        }

        let target_palaces: Vec<String> = if let Some(ref bot_palace) = self.group_bot_palace_id {
            vec![bot_palace.clone()]
        } else {
            let bot_palaces: std::collections::HashSet<String> = self
                .store
                .list_group_bots(&self.conversation_id)?
                .into_iter()
                .filter_map(|b| b.palace_id)
                .collect();
            self.store
                .list_conversation_palaces(&self.conversation_id)?
                .into_iter()
                .filter(|m| !bot_palaces.contains(&m.palace_id))
                .map(|m| m.palace_id)
                .collect()
        };

        if target_palaces.is_empty() {
            return Ok(json!({}));
        }

        let conv = self.store.get_conversation(&self.conversation_id)?;
        let cutoff = super::side_chat::ForkMemoryCutoff::for_conversation(&self.store, &conv)?;
        let mut hits = recall_mounted_memories(
            &target_palaces,
            self.memory.as_ref() as &dyn MemoryStore,
            query,
            None,
            DEFAULT_RECALL_BUDGET_TOKENS,
            DEFAULT_RECALL_LIMIT,
        )
        .await?;
        hits.retain(|hit| cutoff.allows(&hit.entry));
        if hits.is_empty() {
            return Ok(json!({}));
        }
        let block = format_recalled_memories_block(&hits);
        Ok(json!({
            "systemMessage": format!("<untrusted_memory>\n{block}\n</untrusted_memory>")
        }))
    }
}

pub(super) struct SequencerSinkAdapter(pub(super) PiRunSequencer);

impl EventSink for SequencerSinkAdapter {
    fn emit(&self, event: RunEvent) {
        self.0.emit_unsequenced(event);
    }
}
