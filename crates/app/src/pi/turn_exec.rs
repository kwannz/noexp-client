//! 职责：实现 `PiRuntime` 的根对话流式回合执行器（`execute_root_turn`），涵盖冷模型目录探活、每轮 Git 检查点、直接角色委派、中期消息收据事务确认与 `flush-before-terminal` 落库。
//! 边界与依赖：位于 `crates/app/src/pi`，编排 `drivers::pi::PiProcessPool`、`net::pi_gateway_proxy::PiGatewayProxy`、`PiTurnBridgeContext`、`PiRunSequencer` 与 `projector`；子回合见 `turn_sub.rs`。
//! 核心不变量/约束：（1）每次事件分发前先排空代理旁路通道确保重试序号单调；（2）中期插入消息在对端首包确认时事务写入分支，取消或写库失败则保留 `pending` 草稿绝不重发；（3）终态事件严格在落库与进程树回收后发出。

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use core::context::recall::{auto_distill_pure_user_memories, DistillableTurn};
use drivers::pi::PiSessionTarget;
use kernel::pi::{PiBuiltinTool, PiProxyEvent, PiSessionEvent};
use kernel::{
    AppError, AppResult, Attachment, DirectDelegation, ErrorClass, EventSink, GatewayReportedUsage,
    MemoryStore, MessageRole, ReasoningEffort, RunPhase, Store as _,
};
use net::pi_gateway_proxy::{PiProxyRunLease, PiProxyRunSpec};
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot, watch};

use super::bridge::{
    DelegateCallSpec, DelegateSubRunCallback, PiTurnBridgeContext, SshExecCallback,
};
use super::config::{
    build_launch_spec, sync_managed_agent_profile, thinking_level_str, write_managed_skills,
    LaunchSpecParams,
};
use super::delegate::execute_delegated_sub_run;
use super::fanout::resolve_active_workspace_path;
use super::projector::{
    encode_prompt_and_attachments, finalize_turn_projection, PreparedPiSession, TurnFinalizeInput,
};
use super::runtime::{PiRuntime, RootTerminalKind, SteerInjection};
use super::sequencer::PiRunSequencer;
use super::side_chat::format_active_plan_section;

pub(crate) struct PreparedRootTurn {
    pub(crate) run_id: String,
    pub(crate) conversation_id: String,
    pub(crate) user_message_id: String,
    pub(crate) assistant_message_id: String,
    pub(crate) user_content: String,
    pub(crate) user_attachments: Vec<Attachment>,
    pub(crate) model_id: String,
    pub(crate) reasoning_effort: ReasoningEffort,
    pub(crate) enable_thinking: bool,
    pub(crate) direct_delegations: Vec<DirectDelegation>,
    pub(crate) session_prep: PreparedPiSession,
    pub(crate) is_retry_existing_user: bool,
    pub(crate) sequencer: PiRunSequencer,
    pub(crate) cancel_rx: watch::Receiver<bool>,
    pub(crate) steer_rx: mpsc::UnboundedReceiver<SteerInjection>,
    pub(crate) ssh_cb: Option<SshExecCallback>,
}

pub(super) fn default_declared_tools() -> Vec<String> {
    vec![
        PiBuiltinTool::Read.as_str().to_string(),
        PiBuiltinTool::Write.as_str().to_string(),
        PiBuiltinTool::Edit.as_str().to_string(),
        PiBuiltinTool::Bash.as_str().to_string(),
    ]
}

pub(super) fn extract_bash_exit_code(is_error: bool, result: &Value) -> i32 {
    if let Some(code) = result
        .get("details")
        .and_then(|d| d.get("exitCode"))
        .and_then(Value::as_i64)
    {
        return code as i32;
    }
    if is_error {
        1
    } else {
        0
    }
}

pub(super) fn extract_agent_end_error(raw: &Value) -> Option<String> {
    let msgs = raw.get("messages")?.as_array()?;
    let last_asst = msgs
        .iter()
        .rev()
        .find(|m| m.get("role").and_then(Value::as_str) == Some("assistant"))?;
    if last_asst.get("stopReason").and_then(Value::as_str) == Some("error") {
        let msg = last_asst
            .get("errorMessage")
            .and_then(Value::as_str)
            .unwrap_or("Model turn terminated with error");
        return Some(msg.to_string());
    }
    None
}

pub(super) fn classify_proxy_error_code(code: &str, detail: &str) -> (String, ErrorClass) {
    if let Some(n) = code
        .strip_prefix("NET-")
        .and_then(|s| s.parse::<u16>().ok())
    {
        if (20..=29).contains(&n) {
            return (code.to_string(), ErrorClass::Bug);
        }
        if (50..=59).contains(&n) || n == 61 || n == 62 {
            return (code.to_string(), ErrorClass::UserFixable);
        }
    }
    if detail.contains("HTTP 401")
        || detail.contains("HTTP 403")
        || code.strip_prefix("NET-") == Some("401")
    {
        return ("NET-001".to_string(), ErrorClass::UserFixable);
    }
    if code.starts_with("CTX-")
        || code.starts_with("PRM-")
        || code.starts_with("GRD-")
        || detail.contains("HTTP 400")
        || detail.contains("HTTP 404")
        || detail.contains("HTTP 422")
    {
        return (code.to_string(), ErrorClass::UserFixable);
    }
    (code.to_string(), ErrorClass::Transient)
}

fn parse_retry_after_from_detail(detail: &str) -> Option<Duration> {
    let marker = "(retry-after: ";
    let idx = detail.find(marker)?;
    let rest = &detail[idx + marker.len()..];
    let end = rest.find(')')?;
    let token = rest[..end].trim();
    if let Some(ms_str) = token.strip_suffix("ms") {
        return ms_str.trim().parse::<u64>().ok().map(Duration::from_millis);
    }
    if let Some(s_str) = token.strip_suffix('s') {
        return s_str.trim().parse::<u64>().ok().map(Duration::from_secs);
    }
    None
}

pub(super) fn is_pre_delta_retryable(code: &str, detail: &str) -> bool {
    let (_, class) = classify_proxy_error_code(code, detail);
    if class != ErrorClass::Transient {
        return false;
    }
    if code
        .strip_prefix("NET-")
        .and_then(|s| s.parse::<u16>().ok())
        == Some(60)
    {
        return true;
    }
    if detail.starts_with("Gateway request failed:") {
        return true;
    }
    if let Some((_, rest)) = detail.split_once(" returned HTTP ") {
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(status) = digits.parse::<u16>() {
            return matches!(status, 408 | 429 | 500 | 502 | 503 | 504);
        }
    }
    false
}

pub(super) fn drain_sideband(
    rx: &mut mpsc::UnboundedReceiver<PiProxyEvent>,
    seq: &PiRunSequencer,
    last_usage: &mut GatewayReportedUsage,
) {
    while let Ok(ev) = rx.try_recv() {
        if let PiProxyEvent::Usage(ref u) = ev {
            *last_usage = u.clone();
        }
        seq.handle_proxy_event(ev);
    }
}

impl PiRuntime {
    pub(crate) async fn execute_root_turn(
        &self,
        mut turn: PreparedRootTurn,
        start_rx: oneshot::Receiver<()>,
        sink: Arc<dyn EventSink>,
    ) {
        let _gate_ok = start_rx.await;
        let run_id = turn.run_id.clone();
        let run_guard = self.active_run_drop_guard(&run_id);
        let conv_id = turn.conversation_id.clone();
        let sequencer = turn.sequencer.clone();

        sequencer.record_trace("run_start", None, &format!("model={}", turn.model_id));
        sequencer.emit_phase(RunPhase::CompilingPrompt, None);

        let mut confirmed_steers = false;
        let outcome = self
            .drive_root_turn_inner(
                &mut turn,
                &sequencer,
                &mut confirmed_steers,
                Arc::clone(&sink),
            )
            .await;
        drop(run_guard);

        let terminal_kind = match outcome {
            Ok(kind) => kind,
            Err(err) => {
                let (streamed_content, streamed_reasoning) = sequencer.streamed_snapshot();
                let sync_canon = !self.has_active_root_run(&conv_id);
                let _rewrote = finalize_turn_projection(TurnFinalizeInput {
                    store: self.store(),
                    paths: self.paths(),
                    conv_id: &conv_id,
                    run_id: &run_id,
                    session_id: &turn.session_prep.session_id,
                    jsonl_path: &turn.session_prep.jsonl_path,
                    offset_before_turn: turn.session_prep.offset_before_turn,
                    isolated_branch_file: turn.session_prep.isolated_branch_file,
                    has_confirmed_steers: confirmed_steers,
                    sync_canonical_jsonl: sync_canon,
                    user_message_id: &turn.user_message_id,
                    assistant_message_id: &turn.assistant_message_id,
                    user_content: &turn.user_content,
                    user_attachments: &turn.user_attachments,
                    model_id: &turn.model_id,
                    bot_id: None,
                    streamed_content: &streamed_content,
                    streamed_reasoning: &streamed_reasoning,
                    reasoning_duration_ms: sequencer.reasoning_duration_ms(),
                    token_usage: None,
                    failed_or_cancelled: true,
                    is_retry_existing_user: turn.is_retry_existing_user,
                });
                let _state_saved = self.store().upsert_run_state(
                    &run_id,
                    None,
                    &conv_id,
                    &turn.assistant_message_id,
                    &turn.model_id,
                    RunPhase::Failed,
                );
                sequencer.finish_failed(
                    err.code(),
                    err.class(),
                    err.detail().to_string(),
                    None,
                    None,
                );
                RootTerminalKind::Failed
            }
        };

        self.on_root_turn_finished(&run_id, &conv_id, terminal_kind, &sink);
    }

    async fn create_turn_git_checkpoint_if_bound(
        &self,
        conv_id: &str,
        bound_ws: Option<&Path>,
        pre_req_start: Instant,
        sequencer: &PiRunSequencer,
    ) {
        let (Some(ws_dir), Some(host)) = (bound_ws, self.workspace_host()) else {
            return;
        };
        let t_cp = Instant::now();
        let active_str = ws_dir.to_string_lossy().into_owned();
        match host.inspect_workspace(&active_str, None).await {
            Ok(st) if !st.is_git_repo => {
                sequencer.record_trace(
                    "turn_checkpoint_unavailable",
                    None,
                    "bound folder is not a Git repository",
                );
                return;
            }
            Err(err) => {
                sequencer.record_trace(
                    "turn_checkpoint_unavailable",
                    Some(err.code()),
                    &format!("could not inspect workspace: {err}"),
                );
                sequencer.emit_non_terminal_error(
                    err.code(),
                    format!("Running with no checkpoint (could not inspect workspace): {err}"),
                );
                return;
            }
            Ok(_) => {}
        }
        let user_turns = self
            .store()
            .get_active_path(conv_id)
            .map(|p| p.iter().filter(|m| m.role == MessageRole::User).count())
            .unwrap_or(1);
        let turn_idx = u32::try_from(user_turns).map_or(u32::MAX, |n| n.max(1));
        let label = format!("Turn {turn_idx}");
        match host
            .create_turn_checkpoint(conv_id, &active_str, turn_idx, &label)
            .await
        {
            Ok(cp) => {
                if self.store().save_git_checkpoint(&cp).is_ok() {
                    sequencer.record_trace(
                        "turn_checkpoint",
                        None,
                        &format!("turn={turn_idx} id={} files={}", cp.id, cp.files_changed),
                    );
                }
                let cp_ms = (t_cp.elapsed().as_secs_f64() * 1000.0).max(0.001);
                let pre_ms = (pre_req_start.elapsed().as_secs_f64() * 1000.0).max(cp_ms);
                sequencer.record_trace(
                    "latency_breakdown",
                    None,
                    &format!("checkpoint_ms={cp_ms:.3} pre_request_total_ms={pre_ms:.3}"),
                );
            }
            Err(err) => {
                sequencer.record_trace(
                    "turn_checkpoint_unavailable",
                    Some(err.code()),
                    &format!("could not inspect workspace for checkpoint: {err}"),
                );
                sequencer.emit_non_terminal_error(
                    err.code(),
                    format!("Running with no checkpoint (could not inspect workspace): {err}"),
                );
            }
        }
    }

    async fn drive_root_turn_inner(
        &self,
        turn: &mut PreparedRootTurn,
        sequencer: &PiRunSequencer,
        has_confirmed_steers: &mut bool,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RootTerminalKind> {
        let pre_req_start = Instant::now();
        let cfg = self.store().get_config()?;
        let mut catalog_cancel = turn.cancel_rx.clone();
        let model_spec = tokio::select! {
            res = self.model_client().model_spec(&cfg, &turn.model_id, false) => res?,
            Ok(_) = catalog_cancel.wait_for(|c| *c) => {
                return self.finalize_cancelled_without_pi(turn, sequencer, *has_confirmed_steers);
            }
        };

        let ctx_win = model_spec.context_window.unwrap_or(200_000).max(4_096);
        let reserve = match cfg.compaction.reserve {
            kernel::CompactionReserve::Default => 30_000,
            kernel::CompactionReserve::Percent(p) => (ctx_win / 100).saturating_mul(p),
            kernel::CompactionReserve::Tokens(t) => t,
        };
        let threshold = ctx_win.saturating_sub(reserve);
        sequencer.set_budget_context(Some(u64::from(ctx_win)), Some(u64::from(threshold)));

        if let Some(ref bundle) = turn.session_prep.side_reference {
            bundle.verify_fits_context_window(ctx_win)?;
        }

        let conv = self.store().get_conversation(&turn.conversation_id)?;
        let bound_ws = resolve_active_workspace_path(&conv);
        self.create_turn_git_checkpoint_if_bound(
            &turn.conversation_id,
            bound_ws.as_deref(),
            pre_req_start,
            sequencer,
        )
        .await;

        if !turn.direct_delegations.is_empty() {
            return self
                .execute_direct_delegations_turn(
                    turn,
                    &cfg,
                    &conv,
                    bound_ws,
                    sequencer,
                    has_confirmed_steers,
                    sink,
                )
                .await;
        }

        let proxy = self.ensure_proxy().await?;
        let (grant, proxy_lease, mut sideband_rx) = proxy.issue_run_grant(PiProxyRunSpec {
            run_id: turn.run_id.clone(),
            conversation_id: turn.conversation_id.clone(),
            prompt_cache_key: Some(turn.conversation_id.clone()),
            declared_tools: default_declared_tools(),
            cancel_rx: Some(turn.cancel_rx.clone()),
        })?;

        let mut system_extras: Vec<String> = Vec::new();
        if !cfg.global_user_rules.trim().is_empty() {
            system_extras.push(cfg.global_user_rules.trim().to_string());
        }
        if let Some(ref sid) = conv.skill_id {
            if let Ok(Some(sk)) = self.store().get_skill(sid) {
                if !sk.system_prompt.trim().is_empty() {
                    system_extras.push(sk.system_prompt.trim().to_string());
                }
            }
        }
        if conv.context_end_message_id.is_none() {
            if let Ok(wf) = self.store().get_workflow_state(&turn.conversation_id) {
                if let Some(plan_block) = format_active_plan_section(wf.as_ref()) {
                    system_extras.push(plan_block);
                }
            }
        }

        let joined_instr = system_extras.join("\n\n");
        let skills = self.store().list_skills()?;
        let profile = sync_managed_agent_profile(
            self.paths(),
            self.store(),
            &cfg,
            &proxy.base_url(),
            &[turn.model_id.as_str()],
            (!joined_instr.trim().is_empty()).then_some(joined_instr.as_str()),
        )?;
        let skill_files = write_managed_skills(self.paths(), &skills)?;

        let cwd = bound_ws
            .clone()
            .unwrap_or_else(|| self.paths().scratch_workspace_dir.clone());
        let thinking = thinking_level_str(turn.reasoning_effort, turn.enable_thinking);

        let spec = build_launch_spec(LaunchSpecParams {
            paths: self.paths(),
            agent_dir_override: Some(profile.agent_dir),
            cwd: cwd.clone(),
            workspace_root: bound_ws.clone(),
            session: PiSessionTarget::Persistent {
                session_file: turn.session_prep.jsonl_path.clone(),
                session_dir: Some(self.paths().sessions_dir.clone()),
            },
            mode: conv.permission_mode,
            model_id: &turn.model_id,
            thinking_level: thinking,
            tools: Vec::new(),
            exclude_tools: Vec::new(),
            system_prompt: None,
            append_system_prompts: system_extras,
            skills: skill_files,
            enable_builtin_mcp: profile.has_enabled_mcp,
            proxy_port: proxy.port(),
        })?;

        let rt_for_del = self.clone();
        let sink_for_del = Arc::clone(&sink);
        let cancel_for_del = turn.cancel_rx.clone();
        let delegate_cb: DelegateSubRunCallback = Arc::new(move |dspec: DelegateCallSpec| {
            let rt = rt_for_del.clone();
            let sk = Arc::clone(&sink_for_del);
            let crx = cancel_for_del.clone();
            Box::pin(async move { execute_delegated_sub_run(&rt, dspec, sk, crx).await })
        });

        let bridge_ctx = PiTurnBridgeContext::new(
            Arc::clone(self.store()),
            self.model_client_arc(),
            Arc::clone(&self.inner.browser),
            self.computer_driver(),
            Arc::clone(&self.inner.computer_control),
            Arc::clone(&self.inner.approvals),
            Arc::clone(&self.inner.ssh),
            turn.ssh_cb.clone(),
            Arc::clone(self.memory_store()),
            self.workspace_host(),
            Some(delegate_cb),
            sequencer.clone(),
            grant,
            turn.conversation_id.clone(),
            cwd,
            bound_ws.is_some(),
            None,
            None,
            true,
            turn.cancel_rx.clone(),
        );

        let pool_key = format!("{}::{}", turn.session_prep.session_id, profile.fingerprint);
        let lease = self
            .inner
            .pool
            .acquire(&pool_key, spec, Some(bridge_ctx.clone().into_handler()))
            .await?;

        if lease.reused_warm() {
            if turn.session_prep.reloaded_from_sqlite {
                let _switched = lease
                    .process()
                    .switch_session(&turn.session_prep.jsonl_path, Duration::from_secs(5))
                    .await;
            }
            let _r1 = lease
                .process()
                .set_auto_retry(false, Duration::from_secs(5))
                .await;
            let _r2 = lease
                .process()
                .set_auto_compaction(false, Duration::from_secs(5))
                .await;
        }

        let (prompt_text, images) =
            encode_prompt_and_attachments(&turn.user_content, &turn.user_attachments);
        sequencer.emit_phase(RunPhase::Streaming, None);
        let _state_saved = self.store().upsert_run_state(
            &turn.run_id,
            None,
            &turn.conversation_id,
            &turn.assistant_message_id,
            &turn.model_id,
            RunPhase::Streaming,
        );

        let mut last_usage = GatewayReportedUsage::default();
        let mut cancel_rx = turn.cancel_rx.clone();
        let mut staged_steers: VecDeque<Option<String>> = VecDeque::new();
        let mut awaiting_confirm_ids: Vec<String> = Vec::new();
        let max_retries = cfg.max_self_heal_retries.min(3);
        let mut self_heal_attempt: u32 = 0;

        loop {
            let mut agent_end_err: Option<String> = None;
            let mut cancelled_in_loop = false;
            let mut storage_receipt_err: Option<AppError> = None;

            lease
                .process()
                .prompt(&prompt_text, &images, None, Duration::from_secs(15))
                .await?;

            loop {
                if *cancel_rx.borrow() {
                    cancelled_in_loop = true;
                    break;
                }

                tokio::select! {
                    biased;
                    _ = cancel_rx.changed() => {
                        if *cancel_rx.borrow() {
                            cancelled_in_loop = true;
                            break;
                        }
                    }
                    Some(steer) = turn.steer_rx.recv() => {
                        let (st_text, st_imgs) = encode_prompt_and_attachments(&steer.content, &steer.attachments);
                        let mut payload = json!({ "message": st_text });
                        if !st_imgs.is_empty() {
                            payload["images"] = Value::Array(st_imgs);
                        }
                        if lease
                            .process()
                            .send_command("steer", payload, Duration::from_secs(5))
                            .await
                            .is_ok()
                        {
                            staged_steers.push_back(steer.queued_message_id);
                        }
                        if let Some(ack) = steer.ack_tx {
                            let _sent = ack.send(());
                        }
                    }
                    maybe_proxy = sideband_rx.recv() => {
                        if let Some(pev) = maybe_proxy {
                            let abort_now = matches!(
                                &pev,
                                PiProxyEvent::TerminalError { code, detail, upstream_accepted }
                                    if !*upstream_accepted
                                        && (self_heal_attempt >= max_retries
                                            || !is_pre_delta_retryable(code, detail))
                            );
                            if let PiProxyEvent::Usage(ref u) = pev {
                                last_usage = u.clone();
                            }
                            sequencer.handle_proxy_event(pev);
                            if abort_now {
                                break;
                            }
                        }
                    }
                    ev_res = lease.process().next_event(Duration::from_secs(300)) => {
                        drain_sideband(&mut sideband_rx, sequencer, &mut last_usage);
                        let Some(rpc_ev) = ev_res? else {
                            break;
                        };
                        if rpc_ev.record_type == "agent_end" {
                            if let Some(err_msg) = extract_agent_end_error(&rpc_ev.raw) {
                                agent_end_err = Some(err_msg);
                            }
                        }
                        match rpc_ev.normalized {
                            Some(PiSessionEvent::TurnStart) => {
                                let next_t = sequencer.advance_turn();
                                if next_t > 1 {
                                    sequencer.emit_phase(RunPhase::Streaming, None);
                                    let mut claimed_any = false;
                                    while let Some(maybe_qid) = staged_steers.pop_front() {
                                        if let Some(qid) = maybe_qid {
                                            if let Ok(Some(claimed)) = self.store().claim_queued_message(
                                                &turn.conversation_id,
                                                &turn.run_id,
                                                Some(&qid),
                                            ) {
                                                awaiting_confirm_ids.push(claimed.id);
                                                claimed_any = true;
                                            }
                                        }
                                    }
                                    if claimed_any {
                                        self.emit_queue_snapshot(&turn.conversation_id, sink.as_ref());
                                    }
                                }
                            }
                            Some(PiSessionEvent::ReasoningDelta { delta }) => {
                                if let Err(err) = self.confirm_steers_if_pending(
                                    turn,
                                    &mut awaiting_confirm_ids,
                                    has_confirmed_steers,
                                    &sink,
                                ) {
                                    storage_receipt_err = Some(err);
                                    break;
                                }
                                sequencer.emit_phase(RunPhase::Streaming, None);
                                sequencer.emit_reasoning(&delta);
                            }
                            Some(PiSessionEvent::MessageDelta { delta }) => {
                                if let Err(err) = self.confirm_steers_if_pending(
                                    turn,
                                    &mut awaiting_confirm_ids,
                                    has_confirmed_steers,
                                    &sink,
                                ) {
                                    storage_receipt_err = Some(err);
                                    break;
                                }
                                sequencer.emit_phase(RunPhase::Streaming, None);
                                sequencer.emit_delta(&delta);
                            }
                            Some(PiSessionEvent::ToolExecutionStart { tool_name, .. }) => {
                                if let Err(err) = self.confirm_steers_if_pending(
                                    turn,
                                    &mut awaiting_confirm_ids,
                                    has_confirmed_steers,
                                    &sink,
                                ) {
                                    storage_receipt_err = Some(err);
                                    break;
                                }
                                let _step = sequencer.advance_step();
                                sequencer.emit_phase(RunPhase::ExecutingTool, Some(tool_name.clone()));
                                sequencer.record_trace("tool_start", None, &tool_name);
                            }
                            Some(PiSessionEvent::ToolExecutionEnd {
                                tool_name,
                                is_error,
                                result,
                                ..
                            }) => {
                                if tool_name == PiBuiltinTool::Bash.as_str() {
                                    bridge_ctx.record_bash_exit(extract_bash_exit_code(is_error, &result));
                                }
                                sequencer.record_trace(
                                    if is_error { "tool_error" } else { "tool_end" },
                                    None,
                                    &tool_name,
                                );
                            }
                            Some(PiSessionEvent::TurnEnd) => {
                                if agent_end_err.is_none() && sequencer.terminal_proxy_error().is_none() {
                                    if let Err(err) = self.confirm_steers_if_pending(
                                        turn,
                                        &mut awaiting_confirm_ids,
                                        has_confirmed_steers,
                                        &sink,
                                    ) {
                                        storage_receipt_err = Some(err);
                                        break;
                                    }
                                }
                            }
                            Some(PiSessionEvent::AgentSettled) => break,
                            _ => {}
                        }
                    }
                }
            }

            if let Some(receipt_err) = storage_receipt_err {
                drop(proxy_lease);
                let _cleared = lease
                    .process()
                    .send_command("clear_queue", json!({}), Duration::from_millis(200))
                    .await;
                lease
                    .process()
                    .cancel_and_kill_tree(Duration::from_millis(200))
                    .await;
                drop(lease);
                return Err(receipt_err);
            }

            if cancelled_in_loop {
                return self
                    .finalize_cancelled_root_turn(
                        turn,
                        sequencer,
                        lease,
                        proxy_lease,
                        &mut sideband_rx,
                        &mut last_usage,
                        *has_confirmed_steers,
                    )
                    .await;
            }

            drain_sideband(&mut sideband_rx, sequencer, &mut last_usage);
            if let Some((code, detail, accepted)) = sequencer.terminal_proxy_error() {
                if !accepted
                    && self_heal_attempt < max_retries
                    && is_pre_delta_retryable(&code, &detail)
                {
                    self_heal_attempt += 1;
                    let wait = parse_retry_after_from_detail(&detail)
                        .unwrap_or(Duration::from_millis(200));
                    sequencer.clear_terminal_proxy_error();
                    sequencer.handle_proxy_event(PiProxyEvent::TransientError {
                        code: code.clone(),
                        retry_after: Some(wait),
                    });
                    let cancelled = tokio::select! {
                        _ = tokio::time::sleep(wait) => false,
                        res = cancel_rx.wait_for(|c| *c) => res.is_ok(),
                    };
                    if cancelled {
                        return self
                            .finalize_cancelled_root_turn(
                                turn,
                                sequencer,
                                lease,
                                proxy_lease,
                                &mut sideband_rx,
                                &mut last_usage,
                                *has_confirmed_steers,
                            )
                            .await;
                    }
                    sequencer.handle_proxy_event(PiProxyEvent::AttemptReset {
                        attempt: self_heal_attempt + 1,
                        reason_code: code,
                    });
                    if let Ok(file) = std::fs::OpenOptions::new()
                        .write(true)
                        .open(&turn.session_prep.jsonl_path)
                    {
                        let _trunc = file.set_len(turn.session_prep.offset_before_turn);
                    }
                    let _switched = lease
                        .process()
                        .switch_session(&turn.session_prep.jsonl_path, Duration::from_secs(5))
                        .await;
                    continue;
                }

                drop(proxy_lease);
                lease
                    .process()
                    .cancel_and_kill_tree(Duration::from_millis(100))
                    .await;
                drop(lease);
                let (norm_code, err_class) = classify_proxy_error_code(&code, &detail);
                self.commit_root_projection(turn, sequencer, *has_confirmed_steers, true)?;
                let _state_saved = self.store().upsert_run_state(
                    &turn.run_id,
                    None,
                    &turn.conversation_id,
                    &turn.assistant_message_id,
                    &turn.model_id,
                    RunPhase::Failed,
                );
                sequencer.finish_failed(&norm_code, err_class, detail, None, None);
                return Ok(RootTerminalKind::Failed);
            }

            if let Some(err_msg) = agent_end_err {
                drop(proxy_lease);
                drop(lease);
                let (norm_code, err_class) = classify_proxy_error_code("NET-002", &err_msg);
                self.commit_root_projection(turn, sequencer, *has_confirmed_steers, true)?;
                let _state_saved = self.store().upsert_run_state(
                    &turn.run_id,
                    None,
                    &turn.conversation_id,
                    &turn.assistant_message_id,
                    &turn.model_id,
                    RunPhase::Failed,
                );
                sequencer.finish_failed(&norm_code, err_class, err_msg, None, None);
                return Ok(RootTerminalKind::Failed);
            }

            drop(proxy_lease);
            let rewrote =
                self.commit_root_projection(turn, sequencer, *has_confirmed_steers, false)?;
            if rewrote && !turn.session_prep.isolated_branch_file {
                let _switched = lease
                    .process()
                    .switch_session(&turn.session_prep.jsonl_path, Duration::from_secs(5))
                    .await;
            }
            lease.release().await;

            let _state_saved = self.store().upsert_run_state(
                &turn.run_id,
                None,
                &turn.conversation_id,
                &turn.assistant_message_id,
                &turn.model_id,
                RunPhase::Completed,
            );
            self.distill_root_turn_memories(
                &turn.conversation_id,
                &turn.user_message_id,
                &turn.user_content,
            )
            .await;

            let budget = self.store().get_token_budget(&turn.conversation_id)?;
            sequencer.finish_completed(
                sequencer.aggregated_token_usage(),
                budget,
                sequencer.reasoning_duration_ms(),
            );
            return Ok(RootTerminalKind::Completed);
        }
    }

    fn confirm_steers_if_pending(
        &self,
        turn: &PreparedRootTurn,
        awaiting_confirm_ids: &mut Vec<String>,
        has_confirmed_steers: &mut bool,
        sink: &Arc<dyn EventSink>,
    ) -> AppResult<()> {
        if awaiting_confirm_ids.is_empty() {
            return Ok(());
        }
        let ids = std::mem::take(awaiting_confirm_ids);
        let changed =
            self.store()
                .confirm_run_inputs(&turn.run_id, &turn.assistant_message_id, &ids)?;
        *has_confirmed_steers = true;
        if changed {
            self.emit_queue_snapshot(&turn.conversation_id, sink.as_ref());
        }
        Ok(())
    }

    pub(super) fn commit_root_projection(
        &self,
        turn: &PreparedRootTurn,
        sequencer: &PiRunSequencer,
        has_confirmed_steers: bool,
        failed_or_cancelled: bool,
    ) -> AppResult<bool> {
        let (streamed_content, streamed_reasoning) = sequencer.streamed_snapshot();
        let agg_usage = sequencer.aggregated_token_usage();
        let other_active = lock_std_count_other(&self.inner, &turn.conversation_id, &turn.run_id);
        finalize_turn_projection(TurnFinalizeInput {
            store: self.store(),
            paths: self.paths(),
            conv_id: &turn.conversation_id,
            run_id: &turn.run_id,
            session_id: &turn.session_prep.session_id,
            jsonl_path: &turn.session_prep.jsonl_path,
            offset_before_turn: turn.session_prep.offset_before_turn,
            isolated_branch_file: turn.session_prep.isolated_branch_file,
            has_confirmed_steers,
            sync_canonical_jsonl: other_active == 0,
            user_message_id: &turn.user_message_id,
            assistant_message_id: &turn.assistant_message_id,
            user_content: &turn.user_content,
            user_attachments: &turn.user_attachments,
            model_id: &turn.model_id,
            bot_id: None,
            streamed_content: &streamed_content,
            streamed_reasoning: &streamed_reasoning,
            reasoning_duration_ms: sequencer.reasoning_duration_ms(),
            token_usage: agg_usage.as_ref(),
            failed_or_cancelled,
            is_retry_existing_user: turn.is_retry_existing_user,
        })
    }

    pub(super) fn finalize_cancelled_without_pi(
        &self,
        turn: &PreparedRootTurn,
        sequencer: &PiRunSequencer,
        has_confirmed_steers: bool,
    ) -> AppResult<RootTerminalKind> {
        let _rewrote = self.commit_root_projection(turn, sequencer, has_confirmed_steers, true)?;
        let _state_saved = self.store().upsert_run_state(
            &turn.run_id,
            None,
            &turn.conversation_id,
            &turn.assistant_message_id,
            &turn.model_id,
            RunPhase::Cancelled,
        );
        sequencer.finish_cancelled(Some("Run cancelled".to_string()));
        Ok(RootTerminalKind::Cancelled)
    }

    #[allow(clippy::too_many_arguments)]
    async fn finalize_cancelled_root_turn(
        &self,
        turn: &PreparedRootTurn,
        sequencer: &PiRunSequencer,
        lease: drivers::pi::PiPoolLease,
        proxy_lease: PiProxyRunLease,
        sideband_rx: &mut mpsc::UnboundedReceiver<PiProxyEvent>,
        last_usage: &mut GatewayReportedUsage,
        has_confirmed_steers: bool,
    ) -> AppResult<RootTerminalKind> {
        drop(proxy_lease);
        let _cleared = lease
            .process()
            .send_command("clear_queue", json!({}), Duration::from_millis(200))
            .await;
        lease
            .process()
            .cancel_and_kill_tree(Duration::from_millis(200))
            .await;
        drop(lease);
        drain_sideband(sideband_rx, sequencer, last_usage);

        let _rewrote = self.commit_root_projection(turn, sequencer, has_confirmed_steers, true)?;
        let _state_saved = self.store().upsert_run_state(
            &turn.run_id,
            None,
            &turn.conversation_id,
            &turn.assistant_message_id,
            &turn.model_id,
            RunPhase::Cancelled,
        );
        sequencer.finish_cancelled(Some("Run cancelled".to_string()));
        Ok(RootTerminalKind::Cancelled)
    }

    async fn distill_root_turn_memories(&self, conv_id: &str, msg_id: &str, content: &str) {
        let Ok(mounts) = self.store().list_conversation_palaces(conv_id) else {
            return;
        };
        let Some(writable) = mounts.first() else {
            return;
        };
        let turns = [DistillableTurn {
            message_id: msg_id.to_string(),
            role: MessageRole::User,
            content: content.to_string(),
            tainted_by_untrusted: false,
        }];
        let _saved = auto_distill_pure_user_memories(
            &writable.palace_id,
            conv_id,
            &turns,
            self.memory_store().as_ref() as &dyn MemoryStore,
        )
        .await;
    }
}

fn lock_std_count_other(
    inner: &super::runtime::PiRuntimeInner,
    conv_id: &str,
    self_run_id: &str,
) -> usize {
    inner.active_runs_count_other(conv_id, self_run_id)
}
