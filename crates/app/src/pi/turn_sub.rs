//! 职责：承载 `PiRuntime` 的短生命周期子代理/Fanout 回合（`run_ephemeral_turn`）与群聊成员持久会话回合（`run_group_member_turn`）。
//! 边界与依赖：位于 `crates/app/src/pi`，复用 `turn_exec` 原语、`PiProcessPool`、`PiGatewayProxy` 与共享 `drive_sub_rpc_loop`。
//! 核心不变量/约束：子回合与群聊成员一律禁用递归 `delegate`；`max_tool_steps` 硬上限直传桥接层；取消或超时时立即整树终止子进程。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use drivers::pi::{PiPoolLease, PiSessionTarget};
use kernel::pi::{PiBuiltinTool, PiProxyEvent, PiProxyTokenGrant, PiSessionEvent};
use kernel::{
    AppError, AppResult, ErrorClass, EventSink, GatewayReportedUsage, GroupBot, PermissionMode,
    RunPhase, TokenUsage,
};
use net::pi_gateway_proxy::{PiProxyRunLease, PiProxyRunSpec, WsLaneKind};
use serde_json::Value;
use tokio::sync::{mpsc, watch};

use super::bridge::{
    bridged_tool_names, DelegateSubRunCallback, PiTurnBridgeContext, SshExecCallback,
};
use super::config::{
    build_launch_spec, sync_managed_agent_profile, thinking_level_str, LaunchSpecParams,
};
use super::runtime::{ActiveRunDropGuard, PiRuntime};
use super::sequencer::PiRunSequencer;
use super::side_chat::persist_tail_run_items;
use super::turn_exec::{
    active_declared_tools, classify_proxy_error_code, drain_sideband, extract_agent_end_error,
    extract_bash_exit_code, prepare_warm_lease,
};

pub(crate) struct EphemeralTurnSpec {
    pub(crate) run_id: String,
    pub(crate) conversation_id: String,
    pub(crate) model_id: String,
    pub(crate) prompt: String,
    pub(crate) append_system_prompts: Vec<String>,
    pub(crate) workspace_cwd: PathBuf,
    pub(crate) workspace_root: Option<PathBuf>,
    pub(crate) mode_override: Option<PermissionMode>,
    pub(crate) exclude_tools: Vec<String>,
    pub(crate) max_tool_steps: Option<u32>,
    pub(crate) timeout: Duration,
    pub(crate) cancel_rx: watch::Receiver<bool>,
}

pub(crate) struct EphemeralTurnOutcome {
    pub(crate) content: String,
    pub(crate) cancelled: bool,
    pub(crate) bash_exit_codes: Vec<i32>,
    pub(crate) reported_usage: GatewayReportedUsage,
    pub(crate) duration_ms: u64,
}

pub(crate) struct GroupMemberTurnSpec {
    pub(crate) run_id: String,
    pub(crate) conversation_id: String,
    pub(crate) assistant_message_id: String,
    pub(crate) bot: GroupBot,
    pub(crate) session_path: PathBuf,
    pub(crate) prompt_text: String,
    pub(crate) recall_query: String,
    pub(crate) append_system_prompts: Vec<String>,
    pub(crate) workspace_cwd: PathBuf,
    pub(crate) has_bound_workspace: bool,
    pub(crate) mode_override: Option<PermissionMode>,
    pub(crate) exclude_tools: Vec<String>,
    pub(crate) cancel_rx: watch::Receiver<bool>,
}

pub(crate) fn combine_cancel_receivers(
    mut parent_rx: watch::Receiver<bool>,
    mut own_rx: watch::Receiver<bool>,
) -> watch::Receiver<bool> {
    let initial = *parent_rx.borrow() || *own_rx.borrow();
    let (tx, rx) = watch::channel(initial);
    if !initial {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                tokio::select! {
                    res = parent_rx.wait_for(|c| *c) => if res.is_ok() { tx.send_replace(true); },
                    res = own_rx.wait_for(|c| *c) => if res.is_ok() { tx.send_replace(true); },
                    () = tx.closed() => {}
                }
            });
        }
    }
    rx
}

struct SubTurnSetupSpec {
    pool_key: String,
    run_id: String,
    conversation_id: String,
    message_id: String,
    parent_run_id: Option<String>,
    trace_role: Option<String>,
    model_id: String,
    thinking_level: &'static str,
    session: PiSessionTarget,
    mode: PermissionMode,
    mode_override: Option<PermissionMode>,
    workspace_cwd: PathBuf,
    workspace_root: Option<PathBuf>,
    append_system_prompts: Vec<String>,
    exclude_tools: Vec<String>,
    group_bot_palace_id: Option<String>,
    max_tool_steps: Option<u32>,
    recall_query_override: Option<String>,
    lane: WsLaneKind,
    parent_cancel: watch::Receiver<bool>,
    sink: Arc<dyn EventSink>,
}

struct AcquiredSubTurn {
    run_guard: ActiveRunDropGuard,
    proxy_lease: PiProxyRunLease,
    sideband_rx: mpsc::UnboundedReceiver<PiProxyEvent>,
    own_cancel_rx: watch::Receiver<bool>,
    sequencer: PiRunSequencer,
    bridge_ctx: PiTurnBridgeContext,
    lease: PiPoolLease,
}

async fn drive_sub_rpc_loop(
    lease: &PiPoolLease,
    sequencer: &PiRunSequencer,
    bridge_ctx: &PiTurnBridgeContext,
    sideband_rx: &mut mpsc::UnboundedReceiver<PiProxyEvent>,
    last_usage: &mut GatewayReportedUsage,
    mut parent_cancel: watch::Receiver<bool>,
    mut own_cancel: watch::Receiver<bool>,
    timeout: Option<Duration>,
    emit_streaming_reasoning: bool,
) -> AppResult<(bool, Option<String>)> {
    let deadline = timeout.map(|d| tokio::time::Instant::now() + d);
    let ev_wait = Duration::from_secs(if emit_streaming_reasoning { 180 } else { 60 });
    let (mut cancelled, mut end_err) = (false, None);

    loop {
        if *parent_cancel.borrow() || *own_cancel.borrow() {
            cancelled = true;
            break;
        }
        tokio::select! {
            biased;
            _ = parent_cancel.changed() => if *parent_cancel.borrow() { cancelled = true; break; },
            _ = own_cancel.changed() => if *own_cancel.borrow() { cancelled = true; break; },
            _ = async {
                match deadline {
                    Some(dl) => tokio::time::sleep_until(dl).await,
                    None => std::future::pending::<()>().await,
                }
            } => {
                end_err = timeout.map(|d| format!("Sub-run timed out after {}s", d.as_secs()));
                break;
            }
            maybe_p = sideband_rx.recv() => {
                if let Some(pev) = maybe_p {
                    let is_term = matches!(&pev, PiProxyEvent::TerminalError { upstream_accepted, .. } if !*upstream_accepted);
                    if let PiProxyEvent::Usage(ref u) = pev { *last_usage = u.clone(); }
                    sequencer.handle_proxy_event(pev);
                    if is_term { break; }
                }
            }
            ev_res = lease.process().next_event(ev_wait) => {
                drain_sideband(sideband_rx, sequencer, last_usage);
                let Some(rpc_ev) = ev_res? else { break; };
                if rpc_ev.record_type == "agent_end" {
                    if let Some(m) = extract_agent_end_error(&rpc_ev.raw) { end_err = Some(m); }
                }
                match rpc_ev.normalized {
                    Some(PiSessionEvent::ReasoningDelta { delta }) if emit_streaming_reasoning => {
                        sequencer.emit_phase(RunPhase::Streaming, None);
                        sequencer.emit_reasoning(&delta);
                    }
                    Some(PiSessionEvent::MessageDelta { delta }) => {
                        if emit_streaming_reasoning {
                            sequencer.emit_phase(RunPhase::Streaming, None);
                        }
                        sequencer.emit_delta(&delta);
                    }
                    Some(PiSessionEvent::ToolExecutionStart { tool_name, .. }) => {
                        if tool_name != bridged_tool_names().remember {
                            bridge_ctx.mark_tainted_by_untrusted();
                        }
                    }
                    Some(PiSessionEvent::ToolExecutionEnd { tool_name, is_error, result, .. }) => {
                        if tool_name != bridged_tool_names().remember {
                            bridge_ctx.mark_tainted_by_untrusted();
                        }
                        if tool_name == PiBuiltinTool::Bash.as_str() {
                            bridge_ctx.record_bash_exit(extract_bash_exit_code(is_error, &result));
                        }
                    }
                    Some(PiSessionEvent::AgentSettled) => break,
                    _ => {}
                }
            }
        }
    }
    Ok((cancelled, end_err))
}

impl PiRuntime {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn make_bridge_context(
        &self,
        ssh_exec_cb: Option<SshExecCallback>,
        delegate_cb: Option<DelegateSubRunCallback>,
        sequencer: PiRunSequencer,
        grant: PiProxyTokenGrant,
        conversation_id: String,
        workspace_cwd: PathBuf,
        has_bound_workspace: bool,
        mode_override: Option<PermissionMode>,
        group_bot_palace_id: Option<String>,
        allow_delegation: bool,
        cancel_rx: watch::Receiver<bool>,
    ) -> PiTurnBridgeContext {
        let mut ctx = PiTurnBridgeContext::new(
            Arc::clone(self.store()),
            self.model_client_arc(),
            Arc::clone(&self.inner.browser),
            self.computer_driver(),
            Arc::clone(&self.inner.computer_control),
            Arc::clone(&self.inner.approvals),
            Arc::clone(&self.inner.ssh),
            ssh_exec_cb,
            Arc::clone(self.memory_store()),
            self.workspace_host(),
            delegate_cb,
            sequencer,
            grant,
            conversation_id,
            workspace_cwd,
            has_bound_workspace,
            mode_override,
            group_bot_palace_id,
            allow_delegation,
            cancel_rx,
        );
        ctx.managed_skills_dir = Some(self.paths().skills_dir.clone());
        ctx
    }

    async fn acquire_sub_turn(&self, setup: SubTurnSetupSpec) -> AppResult<AcquiredSubTurn> {
        let (own_cancel_tx, own_cancel_rx) = watch::channel(false);
        let run_guard = self.register_ephemeral_run_guarded(
            &setup.run_id,
            &setup.conversation_id,
            own_cancel_tx,
        );
        let merged_cancel = combine_cancel_receivers(setup.parent_cancel, own_cancel_rx.clone());
        let proxy = self.ensure_proxy().await?;
        let cfg = self.store().get_config_without_secret()?;
        let joined = setup.append_system_prompts.join("\n\n");
        let profile = sync_managed_agent_profile(
            self.paths(),
            self.store(),
            &cfg,
            &proxy.base_url(),
            &[setup.model_id.as_str()],
            (!joined.trim().is_empty()).then_some(joined.as_str()),
        )?;
        let (grant, proxy_lease, sideband_rx) = proxy.issue_scoped_run_grant(
            PiProxyRunSpec {
                run_id: setup.run_id.clone(),
                conversation_id: setup.conversation_id.clone(),
                prompt_cache_key: Some(setup.conversation_id.clone()),
                declared_tools: active_declared_tools(
                    &profile.enabled_mcp_tools,
                    &setup.exclude_tools,
                ),
                cancel_rx: Some(merged_cancel.clone()),
            },
            setup.lane,
        )?;
        let switch_path = match &setup.session {
            PiSessionTarget::Persistent { session_file, .. } => Some(session_file.clone()),
            PiSessionTarget::Ephemeral => None,
        };
        let has_bound_ws = setup.workspace_root.is_some();
        let launch = build_launch_spec(LaunchSpecParams {
            paths: self.paths(),
            agent_dir_override: Some(profile.agent_dir),
            cwd: setup.workspace_cwd.clone(),
            workspace_root: setup.workspace_root,
            session: setup.session,
            mode: setup.mode,
            model_id: &setup.model_id,
            thinking_level: setup.thinking_level,
            tools: Vec::new(),
            exclude_tools: setup.exclude_tools,
            system_prompt: None,
            append_system_prompts: setup.append_system_prompts,
            skills: Vec::new(),
            enable_builtin_mcp: profile.has_enabled_mcp,
            proxy_port: Some(proxy.port()),
            proxy_uds_path: proxy.unix_socket_path().map(std::path::Path::to_path_buf),
        })?;
        let sequencer = PiRunSequencer::with_usage_tracker(
            setup.run_id,
            setup.parent_run_id,
            setup.conversation_id.clone(),
            setup.message_id,
            setup.trace_role,
            Arc::clone(self.store()),
            Some(Arc::clone(&self.inner.usage_tracker)),
            setup.sink,
        );
        let mut bridge_ctx = self.make_bridge_context(
            None,
            None,
            sequencer.clone(),
            grant,
            setup.conversation_id,
            setup.workspace_cwd,
            has_bound_ws,
            setup.mode_override,
            setup.group_bot_palace_id,
            false,
            merged_cancel,
        );
        bridge_ctx.max_tool_steps = setup.max_tool_steps;
        bridge_ctx.recall_query_override = setup.recall_query_override;
        let lease = self
            .inner
            .pool
            .acquire(
                &setup.pool_key,
                launch,
                Some(bridge_ctx.clone().into_handler()),
            )
            .await?;
        prepare_warm_lease(&lease, switch_path.as_deref()).await;
        Ok(AcquiredSubTurn {
            run_guard,
            proxy_lease,
            sideband_rx,
            own_cancel_rx,
            sequencer,
            bridge_ctx,
            lease,
        })
    }

    pub(crate) async fn run_ephemeral_turn(
        &self,
        spec: EphemeralTurnSpec,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<EphemeralTurnOutcome> {
        let started = Instant::now();
        let parent_cancel = spec.cancel_rx.clone();
        let mut acq = self
            .acquire_sub_turn(SubTurnSetupSpec {
                pool_key: format!("eph-{}", spec.run_id),
                run_id: spec.run_id.clone(),
                conversation_id: spec.conversation_id,
                message_id: format!("eph-msg-{}", spec.run_id),
                parent_run_id: Some("ephemeral".to_string()),
                trace_role: Some("sub_run".to_string()),
                model_id: spec.model_id,
                thinking_level: "off",
                session: PiSessionTarget::Ephemeral,
                mode: spec.mode_override.unwrap_or(PermissionMode::Yolo),
                mode_override: spec.mode_override,
                workspace_cwd: spec.workspace_cwd,
                workspace_root: spec.workspace_root,
                append_system_prompts: spec.append_system_prompts,
                exclude_tools: spec.exclude_tools,
                group_bot_palace_id: None,
                max_tool_steps: spec.max_tool_steps,
                recall_query_override: None,
                lane: WsLaneKind::Side(format!("sub:{}", spec.run_id)),
                parent_cancel: spec.cancel_rx,
                sink,
            })
            .await?;
        acq.lease
            .process()
            .prompt(&spec.prompt, &[], None, Duration::from_secs(15))
            .await?;

        let mut last_usage = GatewayReportedUsage::default();
        let (cancelled, end_err) = drive_sub_rpc_loop(
            &acq.lease,
            &acq.sequencer,
            &acq.bridge_ctx,
            &mut acq.sideband_rx,
            &mut last_usage,
            parent_cancel,
            acq.own_cancel_rx,
            Some(spec.timeout),
            false,
        )
        .await?;

        drop(acq.run_guard);
        drop(acq.proxy_lease);
        drain_sideband(&mut acq.sideband_rx, &acq.sequencer, &mut last_usage);
        if cancelled || end_err.is_some() {
            acq.lease
                .process()
                .cancel_and_kill_tree(Duration::from_millis(150))
                .await;
        }
        drop(acq.lease);

        if !cancelled {
            if let Some((code, detail, _)) = acq.sequencer.terminal_proxy_error() {
                let (norm_code, class) = classify_proxy_error_code(&code, &detail);
                return Err(AppError::coded(norm_code, class, detail));
            }
            if let Some(msg) = end_err {
                return Err(AppError::Gateway(msg));
            }
        }
        let (content, _) = acq.sequencer.streamed_snapshot();
        Ok(EphemeralTurnOutcome {
            content,
            cancelled,
            bash_exit_codes: acq.bridge_ctx.recorded_bash_exits(),
            reported_usage: acq.sequencer.aggregated_reported_usage(),
            duration_ms: started.elapsed().as_millis() as u64,
        })
    }

    pub(crate) async fn run_group_member_turn(
        &self,
        spec: GroupMemberTurnSpec,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<(bool, Option<TokenUsage>)> {
        let conv_mode = self
            .store()
            .get_conversation(&spec.conversation_id)
            .map(|c| c.permission_mode)
            .unwrap_or(PermissionMode::Yolo);
        let parent_cancel = spec.cancel_rx.clone();
        let session_path = spec.session_path.clone();
        let mut acq = self
            .acquire_sub_turn(SubTurnSetupSpec {
                pool_key: format!("grp-{}-{}", spec.conversation_id, spec.bot.id),
                run_id: spec.run_id.clone(),
                conversation_id: spec.conversation_id.clone(),
                message_id: spec.assistant_message_id.clone(),
                parent_run_id: None,
                trace_role: None,
                model_id: spec.bot.model_id.clone(),
                thinking_level: thinking_level_str(spec.bot.reasoning_effort, false),
                session: PiSessionTarget::Persistent {
                    session_file: session_path.clone(),
                    session_dir: session_path.parent().map(std::path::Path::to_path_buf),
                },
                mode: spec.mode_override.unwrap_or(conv_mode),
                mode_override: spec.mode_override,
                workspace_cwd: spec.workspace_cwd.clone(),
                workspace_root: spec.has_bound_workspace.then_some(spec.workspace_cwd),
                append_system_prompts: spec.append_system_prompts,
                exclude_tools: spec.exclude_tools,
                group_bot_palace_id: spec.bot.palace_id,
                max_tool_steps: None,
                recall_query_override: Some(spec.recall_query),
                lane: WsLaneKind::Side(format!("bot:{}", spec.bot.id)),
                parent_cancel: spec.cancel_rx,
                sink,
            })
            .await?;

        let offset_before_turn = std::fs::metadata(&session_path)
            .map(|m| m.len())
            .unwrap_or(0);
        acq.sequencer.emit_phase(RunPhase::Streaming, None);
        acq.lease
            .process()
            .prompt(&spec.prompt_text, &[], None, Duration::from_secs(15))
            .await?;

        let mut last_usage = GatewayReportedUsage::default();
        let (cancelled, end_err) = drive_sub_rpc_loop(
            &acq.lease,
            &acq.sequencer,
            &acq.bridge_ctx,
            &mut acq.sideband_rx,
            &mut last_usage,
            parent_cancel,
            acq.own_cancel_rx,
            None,
            true,
        )
        .await?;

        drop(acq.run_guard);
        drop(acq.proxy_lease);
        drain_sideband(&mut acq.sideband_rx, &acq.sequencer, &mut last_usage);

        let (content, reasoning) = acq.sequencer.streamed_snapshot();
        let usage = acq.sequencer.aggregated_token_usage();
        let flush_msg = || {
            self.store().update_message_content_and_usage(
                &spec.assistant_message_id,
                &content,
                (!reasoning.is_empty()).then_some(reasoning.as_str()),
                usage.as_ref(),
            )
        };

        if cancelled {
            acq.lease
                .process()
                .cancel_and_kill_tree(Duration::from_millis(150))
                .await;
            drop(acq.lease);
            let _updated = flush_msg();
            acq.sequencer
                .finish_cancelled(Some("Group round cancelled".to_string()));
            return Ok((true, usage));
        }
        if let Some((code, detail, _)) = acq.sequencer.terminal_proxy_error() {
            drop(acq.lease);
            let _flushed = flush_msg();
            let (norm_code, class) = classify_proxy_error_code(&code, &detail);
            acq.sequencer
                .finish_failed(&norm_code, class, detail.clone(), None, None);
            return Err(AppError::coded(norm_code, class, detail));
        }
        if let Some(msg) = end_err {
            drop(acq.lease);
            let _flushed = flush_msg();
            acq.sequencer
                .finish_failed("NET-001", ErrorClass::Transient, msg.clone(), None, None);
            return Err(AppError::Gateway(msg));
        }

        acq.lease.release().await;
        if let Ok(full_bytes) = std::fs::read(&session_path) {
            let start = usize::try_from(offset_before_turn)
                .unwrap_or(full_bytes.len())
                .min(full_bytes.len());
            if start < full_bytes.len() {
                let parsed_tail: Vec<Value> = full_bytes[start..]
                    .split(|&b| b == b'\n')
                    .filter(|l| !l.is_empty())
                    .filter_map(|l| serde_json::from_slice(l).ok())
                    .collect();
                persist_tail_run_items(
                    self.store(),
                    &spec.assistant_message_id,
                    &spec.run_id,
                    &parsed_tail,
                );
            }
        }
        flush_msg()?;
        let budget = self.store().get_token_budget(&spec.conversation_id)?;
        acq.sequencer.finish_completed(usage.clone(), budget, None);
        Ok((false, usage))
    }
}
