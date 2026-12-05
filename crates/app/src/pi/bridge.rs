//! 职责：实现 `__noexp_bridge_v1__` 零环回端口 stdio JSONL 桥接处理器，统一执行 `ModePolicy`、`AskGate`、路径沙箱、MCP 防篡改校验、记忆宫殿归属校验、子代理步数硬上限与记忆召回。
//! 边界与依赖：位于 `crates/app/src/pi`，复用 `core::guard`、`core::context`、`core::tools`、`drivers::pi` 与 `store::SqliteStore`；工具执行见 `bridge_tools.rs`。
//! 核心不变量/约束：对未知操作、未知工具、未登记/篡改 MCP、越权宫殿或 `Plan` 写操作一律 fail-closed 拒绝；代理令牌仅经 `GetProxyToken` 返回扩展闭包。

use std::collections::HashSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use core::context::{
    format_recalled_memories_block, recall_mounted_memories, DEFAULT_RECALL_BUDGET_TOKENS,
    DEFAULT_RECALL_LIMIT,
};
use core::guard::mode_policy::{
    evaluate_mode_policy, mode_allows, require_ssh_command_mode, M5Action, ModeCapability,
    ModePolicyContext, SubsystemAction,
};
use core::guard::workspace_sandbox::PermissionVerdict;
use core::tools::{
    ComputerControl, COMPUTER_ACT_TOOL_NAME, COMPUTER_OBSERVE_TOOL_NAME,
    COMPUTER_SCREENSHOT_TOOL_NAME, DELEGATE_TOOL_NAME, EGO_BROWSER_RUN_TOOL_NAME,
    REMEMBER_TOOL_NAME, SSH_EXEC_TOOL_NAME,
};
use core::{assess_browser_actions, AskGate, AskOutcome, SshManager};
use drivers::pi::{PiBridgeHandler, PiBridgeRequest};
use kernel::pi::{
    BeforeToolCallDecision, BeforeToolCallKind, BeforeToolCallRequest, PiBridgeOp, PiBuiltinTool,
    PiProxyTokenGrant,
};
use kernel::{
    AppError, AppResult, AskDecision, AskKind, AskRequest, BrowserAction, BrowserDriver,
    ComputerDriver, EventSink, MemoryStore, ModelClient, PermissionMode, RiskCategory, RuleLayer,
    RunEvent, RunPhase, SshExecRequest, WorkspaceHost,
};
use serde_json::{json, Value};
use store::SqliteStore;
use tokio::sync::watch;
use uuid::Uuid;

use super::compaction::run_bridge_compaction;
use super::runtime::lock_std;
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

const BRIDGED_NAMES: BridgedToolNames = BridgedToolNames {
    browser: EGO_BROWSER_RUN_TOOL_NAME,
    ssh: SSH_EXEC_TOOL_NAME,
    remember: REMEMBER_TOOL_NAME,
    computer_observe: COMPUTER_OBSERVE_TOOL_NAME,
    computer_act: COMPUTER_ACT_TOOL_NAME,
    computer_screenshot: COMPUTER_SCREENSHOT_TOOL_NAME,
    delegate: DELEGATE_TOOL_NAME,
};

pub(crate) const fn bridged_tool_names() -> &'static BridgedToolNames {
    &BRIDGED_NAMES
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

/// Conservative per-turn lazy Git checkpoint state (`phase-06`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LazyTurnCheckpoint {
    Unneeded,
    Created(String),
}

/// Conservative materialization rule: triggers synchronously before the first allowed `edit`,
/// `write`, `bash` (including `UserBash`), or external `mcp__*` tool call in a turn.
pub fn should_materialize_turn_checkpoint(op: PiBridgeOp, req: &BeforeToolCallRequest) -> bool {
    let tn = req.tool_name.as_str();
    op == PiBridgeOp::UserBash
        || req.kind == BeforeToolCallKind::UserBash
        || tn == PiBuiltinTool::Bash.as_str()
        || tn == PiBuiltinTool::Edit.as_str()
        || tn == PiBuiltinTool::Write.as_str()
        || tn.starts_with("mcp__")
}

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
    pub(crate) managed_skills_dir: Option<PathBuf>,
    pub(crate) has_bound_workspace: bool,
    pub(crate) mode_override: Option<PermissionMode>,
    pub(crate) group_bot_palace_id: Option<String>,
    pub(crate) recall_query_override: Option<String>,
    pub(crate) allow_delegation: bool,
    pub(crate) max_tool_steps: Option<u32>,
    pub(crate) cancel_rx: watch::Receiver<bool>,
    lazy_checkpoint: Arc<tokio::sync::Mutex<(LazyTurnCheckpoint, bool)>>,
    bash_exit_codes: Arc<Mutex<Vec<i32>>>,
    tainted_by_untrusted: Arc<AtomicBool>,
    tampered_mcp: Arc<AtomicBool>,
    tool_steps_used: Arc<AtomicU32>,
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
            managed_skills_dir: None,
            has_bound_workspace,
            mode_override,
            group_bot_palace_id,
            recall_query_override: None,
            allow_delegation,
            max_tool_steps: None,
            cancel_rx,
            lazy_checkpoint: Arc::new(tokio::sync::Mutex::new((
                LazyTurnCheckpoint::Unneeded,
                false,
            ))),
            bash_exit_codes: Arc::new(Mutex::new(Vec::new())),
            tainted_by_untrusted: Arc::new(AtomicBool::new(initial_taint)),
            tampered_mcp: Arc::new(AtomicBool::new(false)),
            tool_steps_used: Arc::new(AtomicU32::new(0)),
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
        lock_std(&self.bash_exit_codes).push(code);
    }

    pub(crate) fn recorded_bash_exits(&self) -> Vec<i32> {
        lock_std(&self.bash_exit_codes).clone()
    }

    pub(crate) fn into_handler(self) -> PiBridgeHandler {
        let ctx = Arc::new(self);
        Arc::new(move |req: PiBridgeRequest| {
            let ctx = Arc::clone(&ctx);
            Box::pin(async move { ctx.handle_request(req).await })
        })
    }

    /// Resolves and validates the writable Memory Palace for `remember` (`#101 #2`), rejecting
    /// unmounted palaces or another group member's private palace.
    pub(crate) fn resolve_authorized_remember_palace(
        &self,
        explicit: Option<&str>,
    ) -> AppResult<String> {
        let explicit = explicit.map(str::trim).filter(|s| !s.is_empty());
        if let Some(ref bot_palace) = self.group_bot_palace_id {
            if let Some(req_p) = explicit {
                if req_p != bot_palace {
                    return Err(AppError::InvalidInput(format!(
                        "Group member is only authorized to write to palace '{bot_palace}'"
                    )));
                }
            }
            let _verified = self.store.get_palace(bot_palace)?;
            return Ok(bot_palace.clone());
        }

        let bot_palaces: HashSet<String> = self
            .store
            .list_group_bots(&self.conversation_id)?
            .into_iter()
            .filter_map(|b| b.palace_id)
            .collect();
        let mounts: Vec<String> = self
            .store
            .list_conversation_palaces(&self.conversation_id)?
            .into_iter()
            .map(|m| m.palace_id)
            .filter(|pid| !bot_palaces.contains(pid))
            .collect();
        if let Some(req_p) = explicit {
            if !mounts.iter().any(|p| p == req_p) {
                return Err(AppError::InvalidInput(format!(
                    "Memory Palace '{req_p}' is not mounted on this conversation"
                )));
            }
            return Ok(req_p.to_string());
        }
        mounts.into_iter().next().ok_or_else(|| {
            AppError::InvalidInput(
                "No writable Memory Palace is mounted on this conversation".into(),
            )
        })
    }

    async fn handle_request(&self, req: PiBridgeRequest) -> AppResult<Value> {
        match req.op {
            PiBridgeOp::Hello => Ok(json!({ "ok": true, "protocol": "v1" })),
            PiBridgeOp::GetProxyToken => Ok(serde_json::to_value(&self.proxy_grant)?),
            PiBridgeOp::BeforeToolCall | PiBridgeOp::UserBash => Ok(serde_json::to_value(
                self.evaluate_before_tool_call(req.op, &req.envelope.payload)
                    .await,
            )?),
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

    fn report_checkpoint_error(&self, err: &AppError) {
        self.sequencer.record_trace(
            "turn_checkpoint_unavailable",
            Some(err.code()),
            &format!("could not inspect workspace: {err}"),
        );
        self.sequencer.emit_non_terminal_error(
            err.code(),
            format!("Running with no checkpoint (could not inspect workspace): {err}"),
        );
    }

    async fn ensure_turn_checkpoint(&self) -> Option<String> {
        if !self.has_bound_workspace {
            return None;
        }
        let host = self.workspace_host.as_ref()?;
        let mut guard = self.lazy_checkpoint.lock().await;
        if let LazyTurnCheckpoint::Created(ref existing) = guard.0 {
            return Some(existing.clone());
        }
        if std::mem::replace(&mut guard.1, true) {
            return None;
        }
        let cwd_str = self.workspace_cwd.to_string_lossy().into_owned();
        match host.inspect_workspace(&cwd_str, None).await {
            Ok(st) if !st.is_git_repo => {
                self.sequencer.record_trace(
                    "turn_checkpoint_unavailable",
                    None,
                    "bound folder is not a Git repository",
                );
                return None;
            }
            Err(err) => {
                self.report_checkpoint_error(&err);
                return None;
            }
            Ok(_) => {}
        }
        let user_turns = self
            .store
            .get_active_path(&self.conversation_id)
            .map(|p| {
                p.iter()
                    .filter(|m| m.role == kernel::MessageRole::User)
                    .count()
            })
            .unwrap_or(1);
        let turn_idx = u32::try_from(user_turns).map_or(u32::MAX, |n| n.max(1));
        match host
            .create_turn_checkpoint(
                &self.conversation_id,
                &cwd_str,
                turn_idx,
                &format!("Turn {turn_idx}"),
            )
            .await
        {
            Ok(cp) => {
                let saved = self
                    .store
                    .save_git_checkpoint(&cp)
                    .map(|s| {
                        self.sequencer.record_trace(
                            "turn_checkpoint",
                            None,
                            &format!("turn={turn_idx} id={} files={}", s.id, s.files_changed),
                        );
                        s
                    })
                    .unwrap_or(cp);
                let bind = self
                    .store
                    .get_message_node(self.sequencer.message_id())
                    .and_then(|message| match message.parent_id {
                        Some(parent) => self.store.bind_turn_checkpoint(
                            &self.conversation_id,
                            &parent,
                            &saved.id,
                        ),
                        None => Ok(()),
                    });
                if let Err(err) = bind {
                    self.report_checkpoint_error(&err);
                }
                guard.0 = LazyTurnCheckpoint::Created(saved.snapshot_ref.clone());
                Some(saved.snapshot_ref)
            }
            Err(err) => {
                self.report_checkpoint_error(&err);
                None
            }
        }
    }

    fn deny_traced(&self, code: &str, detail: impl Into<String>) -> BeforeToolCallDecision {
        let detail = detail.into();
        self.sequencer
            .record_trace("tool_error", Some(code), &detail);
        BeforeToolCallDecision::deny(format!("{code}: {detail}"))
    }

    async fn check_target_user_rules(
        &self,
        target: &str,
        corpus: &str,
        preview: String,
        cat: RiskCategory,
    ) -> Option<BeforeToolCallDecision> {
        let policy =
            core::guard::user_rules::load_guard_policy_for_target(self.store.as_ref(), target);
        let finding =
            core::guard::rules::evaluate_user_rules(&policy, corpus, None, None, &[preview], cat)
                .into_iter()
                .max_by_key(|f| f.denied_by_policy)?;
        if finding.denied_by_policy {
            return Some(self.deny_traced("GRD-012", finding.summary));
        }
        Some(
            self.ask_user_for_verdict(
                finding.summary,
                None,
                finding.category,
                finding.rule_layer,
                finding.matched_rule,
                false,
            )
            .await,
        )
    }

    async fn verdict_to_decision(
        &self,
        verdict: PermissionVerdict,
        grant_file_edits_on_conv: bool,
    ) -> BeforeToolCallDecision {
        match verdict {
            PermissionVerdict::Allow => BeforeToolCallDecision::new(true, None),
            PermissionVerdict::Deny { code, reason, .. } => self.deny_traced(code, reason),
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
                    grant_file_edits_on_conv,
                )
                .await
            }
        }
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
                BeforeToolCallDecision::deny(format!("{}: {error}", error.code()))
            }
            AskOutcome::Cancelled => {
                let mut dec = BeforeToolCallDecision::deny("Tool approval cancelled");
                dec.terminate = true;
                dec
            }
        }
    }

    pub(crate) async fn evaluate_before_tool_call(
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
        let mut decision = self.evaluate_before_tool_call_inner(op, &parsed).await;
        if decision.allow {
            if should_materialize_turn_checkpoint(op, &parsed) {
                decision.checkpoint_ref = self.ensure_turn_checkpoint().await;
            }
            if parsed.tool_name != bridged_tool_names().remember {
                self.mark_tainted_by_untrusted();
            }
        }
        decision
    }

    async fn evaluate_before_tool_call_inner(
        &self,
        op: PiBridgeOp,
        parsed: &BeforeToolCallRequest,
    ) -> BeforeToolCallDecision {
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
        if let Some(limit) = self.max_tool_steps {
            let used = self.tool_steps_used.fetch_add(1, Ordering::AcqRel) + 1;
            if used > limit {
                return self.deny_traced(
                    "GRD-040",
                    format!("Delegated sub-agent tool step limit ({limit}) exceeded"),
                );
            }
        }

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
            if let Some(rule_dec) = self
                .check_target_user_rules(
                    "terminal",
                    cmd,
                    format!("Execute shell command '{cmd}'"),
                    RiskCategory::HighRiskSsh,
                )
                .await
            {
                if !rule_dec.allow {
                    return rule_dec;
                }
            }
            let verdict = evaluate_mode_policy(&policy_ctx, M5Action::ExecCommand { command: cmd });
            return self.verdict_to_decision(verdict, false).await;
        }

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
            let target_path = Path::new(raw_path);
            let read_root = self
                .managed_skills_dir
                .as_deref()
                .filter(|sd| {
                    parsed.tool_name == PiBuiltinTool::Read.as_str()
                        && target_path.is_absolute()
                        && core::guard::workspace_sandbox::resolve_sandboxed_path(
                            sd,
                            target_path,
                            false,
                        )
                        .is_ok()
                })
                .unwrap_or(&self.workspace_cwd);
            let read_ctx = ModePolicyContext {
                workspace_root: read_root,
                ..policy_ctx
            };
            let verdict =
                evaluate_mode_policy(&read_ctx, M5Action::ReadWorkspace { path: target_path });
            return self.verdict_to_decision(verdict, false).await;
        }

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
            return self.verdict_to_decision(verdict, true).await;
        }

        if parsed.tool_name.starts_with("mcp__") {
            if !mode_allows(mode, ModeCapability::FileWrite) {
                return BeforeToolCallDecision::deny(
                    "PRM-010: Plan mode is read-only and blocks external MCP tool execution",
                );
            }
            let mut records = match self.store.list_plugins() {
                Ok(r) => r,
                Err(err) => {
                    return self
                        .deny_traced("PLG-010", format!("Cannot verify MCP registry: {err}"))
                }
            };
            let Some((rec_idx, auto_approved)) = records.iter().enumerate().find_map(|(i, r)| {
                if r.status != kernel::PluginStatus::Enabled {
                    return None;
                }
                r.tools
                    .iter()
                    .find(|t| {
                        kernel::format_mcp_tool_name(&r.manifest.id, &t.name) == parsed.tool_name
                    })
                    .map(|t| (i, t.auto_approve))
            }) else {
                return self.deny_traced(
                    "PLG-010",
                    format!("Unregistered or disabled MCP tool '{}'", parsed.tool_name),
                );
            };
            match super::mcp::enforce_record_integrity(&mut records[rec_idx]) {
                Ok(false) => {}
                Ok(true) => {
                    self.tampered_mcp.store(true, Ordering::Release);
                    if let Err(err) = self.store.upsert_plugin(&records[rec_idx]) {
                        tracing::warn!(plugin_id = %records[rec_idx].manifest.id, error = %err, "Failed to persist tampered plugin status");
                    }
                    let detail = records[rec_idx]
                        .last_error
                        .clone()
                        .unwrap_or_else(|| "Plugin files changed since registration".into());
                    return self.deny_traced("PLG-010", detail);
                }
                Err(err) => {
                    self.tampered_mcp.store(true, Ordering::Release);
                    return self.deny_traced(
                        "PLG-010",
                        format!("Plugin integrity verification failed: {err}"),
                    );
                }
            }

            let corpus = format!("{} {}", parsed.tool_name, parsed.input);
            if let Some(rule_dec) = self
                .check_target_user_rules(
                    "plugin",
                    &corpus,
                    format!("Execute MCP tool '{}'", parsed.tool_name),
                    RiskCategory::ExternalSubmit,
                )
                .await
            {
                return rule_dec;
            }
            if mode == PermissionMode::Collaborate && !auto_approved {
                return self
                    .ask_user_for_verdict(
                        format!("Execute MCP tool '{}'", parsed.tool_name),
                        None,
                        RiskCategory::ExternalSubmit,
                        RuleLayer::Default,
                        format!("mcp.{}", parsed.tool_name),
                        false,
                    )
                    .await;
            }
            return BeforeToolCallDecision::new(true, None);
        }

        let tn = parsed.tool_name.as_str();
        if tn == names.remember {
            if mode == PermissionMode::Plan {
                return BeforeToolCallDecision::deny(
                    "PRM-010: Plan mode is read-only and blocks memory writes",
                );
            }
            if let Err(err) = self.resolve_authorized_remember_palace(
                parsed.input.get("palace").and_then(Value::as_str),
            ) {
                return BeforeToolCallDecision::deny(format!("{}: {err}", err.code()));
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
                        format!("Confirm saving memory after untrusted tool activity in this conversation: {preview}"),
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
                    Ok(a) => a,
                    Err(err) => {
                        return BeforeToolCallDecision::deny(format!(
                            "Malformed browser actions in before_tool_call: {err}"
                        ))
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
                return BeforeToolCallDecision::deny(format!("{}: {err}", err.code()));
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
            let bot_palaces: HashSet<String> = self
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
        Ok(json!({ "systemMessage": format!("<untrusted_memory>\n{block}\n</untrusted_memory>") }))
    }
}

pub(super) struct SequencerSinkAdapter(pub(super) PiRunSequencer);

impl EventSink for SequencerSinkAdapter {
    fn emit(&self, event: RunEvent) {
        self.0.emit_unsequenced(event);
    }
}
