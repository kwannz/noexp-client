//! 职责：承载 `PiRuntime` 的短生命周期子代理/Fanout 回合（`run_ephemeral_turn`）与群聊成员持久会话回合（`run_group_member_turn`）。
//! 边界与依赖：位于 `crates/app/src/pi`，复用 `turn_exec` 的旁路排空与错误提取辅助函数、`PiProcessPool` 与 `PiGatewayProxy`。
//! 核心不变量/约束：子回合与群聊成员一律禁用递归 `delegate`；取消或超时时立即整树终止子进程并释放池许可。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use drivers::pi::PiSessionTarget;
use kernel::pi::{PiBuiltinTool, PiProxyEvent, PiSessionEvent};
use kernel::{
    AppError, AppResult, ErrorClass, EventSink, GatewayReportedUsage, GroupBot, PermissionMode,
    RunPhase, Store as _, TokenUsage,
};
use net::pi_gateway_proxy::PiProxyRunSpec;
use tokio::sync::watch;

use super::bridge::PiTurnBridgeContext;
use super::config::{
    build_launch_spec, sync_managed_agent_profile, thinking_level_str, LaunchSpecParams,
};
use super::runtime::PiRuntime;
use super::sequencer::PiRunSequencer;
use super::side_chat::persist_tail_run_items;
use super::turn_exec::{
    classify_proxy_error_code, default_declared_tools, drain_sideband, extract_agent_end_error,
    extract_bash_exit_code,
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

impl PiRuntime {
    pub(crate) async fn run_ephemeral_turn(
        &self,
        spec: EphemeralTurnSpec,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<EphemeralTurnOutcome> {
        let started = Instant::now();
        let proxy = self.ensure_proxy().await?;
        let (grant, proxy_lease, mut sideband_rx) = proxy.issue_run_grant(PiProxyRunSpec {
            run_id: spec.run_id.clone(),
            conversation_id: spec.conversation_id.clone(),
            prompt_cache_key: Some(spec.conversation_id.clone()),
            declared_tools: default_declared_tools(),
            cancel_rx: Some(spec.cancel_rx.clone()),
        })?;

        let (own_cancel_tx, mut direct_cancel) = watch::channel(false);
        self.register_ephemeral_run(&spec.run_id, &spec.conversation_id, own_cancel_tx);

        let cfg = self.store().get_config_without_secret()?;
        let joined_instr = spec.append_system_prompts.join("\n\n");
        let profile = sync_managed_agent_profile(
            self.paths(),
            self.store(),
            &cfg,
            &proxy.base_url(),
            &[spec.model_id.as_str()],
            (!joined_instr.trim().is_empty()).then_some(joined_instr.as_str()),
        )?;
        let eff_mode = spec.mode_override.unwrap_or(PermissionMode::Collaborate);

        let launch = build_launch_spec(LaunchSpecParams {
            paths: self.paths(),
            agent_dir_override: Some(profile.agent_dir),
            cwd: spec.workspace_cwd.clone(),
            workspace_root: spec.workspace_root.clone(),
            session: PiSessionTarget::Ephemeral,
            mode: eff_mode,
            model_id: &spec.model_id,
            thinking_level: "off",
            tools: Vec::new(),
            exclude_tools: spec.exclude_tools.clone(),
            system_prompt: None,
            append_system_prompts: spec.append_system_prompts,
            skills: Vec::new(),
            enable_builtin_mcp: profile.has_enabled_mcp,
            proxy_port: proxy.port(),
        })?;

        let sequencer = PiRunSequencer::with_usage_tracker(
            spec.run_id.clone(),
            Some("ephemeral".to_string()),
            spec.conversation_id.clone(),
            format!("eph-msg-{}", spec.run_id),
            Some("sub_run".to_string()),
            Arc::clone(self.store()),
            Some(Arc::clone(&self.inner.usage_tracker)),
            sink,
        );
        let bridge_ctx = PiTurnBridgeContext::new(
            Arc::clone(self.store()),
            self.model_client_arc(),
            Arc::clone(&self.inner.browser),
            self.computer_driver(),
            Arc::clone(&self.inner.computer_control),
            Arc::clone(&self.inner.approvals),
            Arc::clone(&self.inner.ssh),
            None,
            Arc::clone(self.memory_store()),
            self.workspace_host(),
            None,
            sequencer.clone(),
            grant,
            spec.conversation_id.clone(),
            spec.workspace_cwd,
            spec.workspace_root.is_some(),
            spec.mode_override,
            None,
            false,
            spec.cancel_rx.clone(),
        );

        let session_key = format!("eph-{}", spec.run_id);
        let lease = match self
            .inner
            .pool
            .acquire(
                &session_key,
                launch,
                Some(bridge_ctx.clone().into_handler()),
            )
            .await
        {
            Ok(l) => l,
            Err(err) => {
                self.unregister_active_run(&spec.run_id);
                return Err(err);
            }
        };

        if lease.reused_warm() {
            let _r1 = lease
                .process()
                .set_auto_retry(false, Duration::from_secs(5))
                .await;
            let _r2 = lease
                .process()
                .set_auto_compaction(false, Duration::from_secs(5))
                .await;
        }
        if let Err(err) = lease
            .process()
            .prompt(&spec.prompt, &[], None, Duration::from_secs(15))
            .await
        {
            self.unregister_active_run(&spec.run_id);
            return Err(err);
        }

        let mut last_usage = GatewayReportedUsage::default();
        let mut parent_cancel = spec.cancel_rx.clone();
        let deadline = tokio::time::Instant::now() + spec.timeout;
        let mut cancelled = false;
        let mut end_err: Option<String> = None;

        loop {
            if *parent_cancel.borrow() || *direct_cancel.borrow() {
                cancelled = true;
                break;
            }
            tokio::select! {
                biased;
                _ = parent_cancel.changed() => {
                    if *parent_cancel.borrow() {
                        cancelled = true;
                        break;
                    }
                }
                _ = direct_cancel.changed() => {
                    if *direct_cancel.borrow() {
                        cancelled = true;
                        break;
                    }
                }
                _ = tokio::time::sleep_until(deadline) => {
                    end_err = Some(format!("Sub-run timed out after {}s", spec.timeout.as_secs()));
                    break;
                }
                maybe_p = sideband_rx.recv() => {
                    if let Some(pev) = maybe_p {
                        let is_term = matches!(
                            &pev,
                            PiProxyEvent::TerminalError { upstream_accepted, .. } if !*upstream_accepted
                        );
                        if let PiProxyEvent::Usage(ref u) = pev {
                            last_usage = u.clone();
                        }
                        sequencer.handle_proxy_event(pev);
                        if is_term {
                            break;
                        }
                    }
                }
                ev_res = lease.process().next_event(Duration::from_secs(60)) => {
                    drain_sideband(&mut sideband_rx, &sequencer, &mut last_usage);
                    let Some(rpc_ev) = ev_res? else { break; };
                    if rpc_ev.record_type == "agent_end" {
                        if let Some(m) = extract_agent_end_error(&rpc_ev.raw) {
                            end_err = Some(m);
                        }
                    }
                    match rpc_ev.normalized {
                        Some(PiSessionEvent::MessageDelta { delta }) => sequencer.emit_delta(&delta),
                        Some(PiSessionEvent::ToolExecutionEnd { tool_name, is_error, result, .. }) => {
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

        self.unregister_active_run(&spec.run_id);
        drop(proxy_lease);
        drain_sideband(&mut sideband_rx, &sequencer, &mut last_usage);
        if cancelled || end_err.is_some() {
            lease
                .process()
                .cancel_and_kill_tree(Duration::from_millis(150))
                .await;
        }
        drop(lease);

        if !cancelled {
            if let Some((code, detail, _)) = sequencer.terminal_proxy_error() {
                let (norm_code, class) = classify_proxy_error_code(&code, &detail);
                return Err(AppError::coded(norm_code, class, detail));
            }
            if let Some(msg) = end_err {
                return Err(AppError::Gateway(msg));
            }
        }

        let (content, _) = sequencer.streamed_snapshot();
        let reported_usage = sequencer.aggregated_reported_usage();
        Ok(EphemeralTurnOutcome {
            content,
            cancelled,
            bash_exit_codes: bridge_ctx.recorded_bash_exits(),
            reported_usage,
            duration_ms: started.elapsed().as_millis() as u64,
        })
    }

    pub(crate) async fn run_group_member_turn(
        &self,
        spec: GroupMemberTurnSpec,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<(bool, Option<TokenUsage>)> {
        let proxy = self.ensure_proxy().await?;
        let (grant, proxy_lease, mut sideband_rx) = proxy.issue_run_grant(PiProxyRunSpec {
            run_id: spec.run_id.clone(),
            conversation_id: spec.conversation_id.clone(),
            prompt_cache_key: Some(spec.conversation_id.clone()),
            declared_tools: default_declared_tools(),
            cancel_rx: Some(spec.cancel_rx.clone()),
        })?;

        let (own_cancel_tx, mut own_cancel_rx) = watch::channel(false);
        self.register_ephemeral_run(&spec.run_id, &spec.conversation_id, own_cancel_tx);

        let cfg = self.store().get_config_without_secret()?;
        let joined_instr = spec.append_system_prompts.join("\n\n");
        let profile = sync_managed_agent_profile(
            self.paths(),
            self.store(),
            &cfg,
            &proxy.base_url(),
            &[spec.bot.model_id.as_str()],
            (!joined_instr.trim().is_empty()).then_some(joined_instr.as_str()),
        )?;

        let conv_mode = self
            .store()
            .get_conversation(&spec.conversation_id)
            .map(|c| c.permission_mode)
            .unwrap_or(PermissionMode::Yolo);
        let eff_mode = spec.mode_override.unwrap_or(conv_mode);
        let thinking = thinking_level_str(spec.bot.reasoning_effort, false);
        let launch = build_launch_spec(LaunchSpecParams {
            paths: self.paths(),
            agent_dir_override: Some(profile.agent_dir),
            cwd: spec.workspace_cwd.clone(),
            workspace_root: spec.has_bound_workspace.then(|| spec.workspace_cwd.clone()),
            session: PiSessionTarget::Persistent {
                session_file: spec.session_path.clone(),
                session_dir: Some(self.paths().sessions_dir.clone()),
            },
            mode: eff_mode,
            model_id: &spec.bot.model_id,
            thinking_level: thinking,
            tools: Vec::new(),
            exclude_tools: spec.exclude_tools,
            system_prompt: None,
            append_system_prompts: spec.append_system_prompts,
            skills: Vec::new(),
            enable_builtin_mcp: profile.has_enabled_mcp,
            proxy_port: proxy.port(),
        })?;

        let sequencer = PiRunSequencer::with_usage_tracker(
            spec.run_id.clone(),
            None,
            spec.conversation_id.clone(),
            spec.assistant_message_id.clone(),
            None,
            Arc::clone(self.store()),
            Some(Arc::clone(&self.inner.usage_tracker)),
            sink,
        );
        let mut bridge_ctx = PiTurnBridgeContext::new(
            Arc::clone(self.store()),
            self.model_client_arc(),
            Arc::clone(&self.inner.browser),
            self.computer_driver(),
            Arc::clone(&self.inner.computer_control),
            Arc::clone(&self.inner.approvals),
            Arc::clone(&self.inner.ssh),
            None,
            Arc::clone(self.memory_store()),
            self.workspace_host(),
            None,
            sequencer.clone(),
            grant,
            spec.conversation_id.clone(),
            spec.workspace_cwd,
            spec.has_bound_workspace,
            spec.mode_override,
            spec.bot.palace_id.clone(),
            false,
            spec.cancel_rx.clone(),
        );
        bridge_ctx.recall_query_override = Some(spec.recall_query);

        let session_key = format!(
            "grp-{}-{}-{}",
            spec.conversation_id, spec.bot.id, profile.fingerprint
        );
        let lease = match self
            .inner
            .pool
            .acquire(&session_key, launch, Some(bridge_ctx.into_handler()))
            .await
        {
            Ok(l) => l,
            Err(err) => {
                self.unregister_active_run(&spec.run_id);
                return Err(err);
            }
        };
        if lease.reused_warm() {
            let _switched = lease
                .process()
                .switch_session(&spec.session_path, Duration::from_secs(5))
                .await;
            let _r1 = lease
                .process()
                .set_auto_retry(false, Duration::from_secs(5))
                .await;
            let _r2 = lease
                .process()
                .set_auto_compaction(false, Duration::from_secs(5))
                .await;
        }

        let offset_before_turn = std::fs::metadata(&spec.session_path)
            .map(|m| m.len())
            .unwrap_or(0);
        sequencer.emit_phase(RunPhase::Streaming, None);
        if let Err(err) = lease
            .process()
            .prompt(&spec.prompt_text, &[], None, Duration::from_secs(15))
            .await
        {
            self.unregister_active_run(&spec.run_id);
            return Err(err);
        }

        let mut last_usage = GatewayReportedUsage::default();
        let mut round_cancel = spec.cancel_rx.clone();
        let mut cancelled = false;
        let mut end_err: Option<String> = None;

        loop {
            if *round_cancel.borrow() || *own_cancel_rx.borrow() {
                cancelled = true;
                break;
            }
            tokio::select! {
                biased;
                _ = round_cancel.changed() => {
                    if *round_cancel.borrow() {
                        cancelled = true;
                        break;
                    }
                }
                _ = own_cancel_rx.changed() => {
                    if *own_cancel_rx.borrow() {
                        cancelled = true;
                        break;
                    }
                }
                maybe_p = sideband_rx.recv() => {
                    if let Some(pev) = maybe_p {
                        let is_term = matches!(
                            &pev,
                            PiProxyEvent::TerminalError { upstream_accepted, .. } if !*upstream_accepted
                        );
                        if let PiProxyEvent::Usage(ref u) = pev {
                            last_usage = u.clone();
                        }
                        sequencer.handle_proxy_event(pev);
                        if is_term {
                            break;
                        }
                    }
                }
                ev_res = lease.process().next_event(Duration::from_secs(180)) => {
                    drain_sideband(&mut sideband_rx, &sequencer, &mut last_usage);
                    let Some(rpc_ev) = ev_res? else { break; };
                    if rpc_ev.record_type == "agent_end" {
                        if let Some(m) = extract_agent_end_error(&rpc_ev.raw) {
                            end_err = Some(m);
                        }
                    }
                    match rpc_ev.normalized {
                        Some(PiSessionEvent::ReasoningDelta { delta }) => {
                            sequencer.emit_phase(RunPhase::Streaming, None);
                            sequencer.emit_reasoning(&delta);
                        }
                        Some(PiSessionEvent::MessageDelta { delta }) => {
                            sequencer.emit_phase(RunPhase::Streaming, None);
                            sequencer.emit_delta(&delta);
                        }
                        Some(PiSessionEvent::AgentSettled) => break,
                        _ => {}
                    }
                }
            }
        }

        self.unregister_active_run(&spec.run_id);
        drop(proxy_lease);
        drain_sideband(&mut sideband_rx, &sequencer, &mut last_usage);

        let (content, reasoning) = sequencer.streamed_snapshot();
        let usage = sequencer.aggregated_token_usage();

        if cancelled {
            lease
                .process()
                .cancel_and_kill_tree(Duration::from_millis(150))
                .await;
            drop(lease);
            let _updated = self.store().update_message_content_and_usage(
                &spec.assistant_message_id,
                &content,
                (!reasoning.is_empty()).then_some(reasoning.as_str()),
                usage.as_ref(),
            );
            sequencer.finish_cancelled(Some("Group round cancelled".to_string()));
            return Ok((true, usage));
        }

        if let Some((code, detail, _)) = sequencer.terminal_proxy_error() {
            drop(lease);
            let (norm_code, class) = classify_proxy_error_code(&code, &detail);
            sequencer.finish_failed(&norm_code, class, detail.clone(), None, None);
            return Err(AppError::coded(norm_code, class, detail));
        }
        if let Some(msg) = end_err {
            drop(lease);
            sequencer.finish_failed("NET-001", ErrorClass::Transient, msg.clone(), None, None);
            return Err(AppError::Gateway(msg));
        }

        lease.release().await;
        if let Ok(full_bytes) = std::fs::read(&spec.session_path) {
            let start = usize::try_from(offset_before_turn)
                .unwrap_or(full_bytes.len())
                .min(full_bytes.len());
            if start < full_bytes.len() {
                let parsed_tail: Vec<serde_json::Value> = full_bytes[start..]
                    .split(|&b| b == b'\n')
                    .filter(|l| !l.is_empty())
                    .filter_map(|l| serde_json::from_slice(l).ok())
                    .collect();
                persist_tail_run_items(
                    self.store(),
                    &spec.run_id,
                    &spec.assistant_message_id,
                    &parsed_tail,
                );
            }
        }
        self.store().update_message_content_and_usage(
            &spec.assistant_message_id,
            &content,
            (!reasoning.is_empty()).then_some(reasoning.as_str()),
            usage.as_ref(),
        )?;
        let budget = self.store().get_token_budget(&spec.conversation_id)?;
        sequencer.finish_completed(usage.clone(), budget, None);
        Ok((false, usage))
    }
}
