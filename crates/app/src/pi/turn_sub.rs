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

fn combine_cancel_receivers(
    mut parent_rx: watch::Receiver<bool>,
    mut own_rx: watch::Receiver<bool>,
) -> watch::Receiver<bool> {
    let initial = *parent_rx.borrow() || *own_rx.borrow();
    let (tx, rx) = watch::channel(initial);
    if !initial {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                tokio::select! {
                    res = parent_rx.wait_for(|c| *c) => {
                        if res.is_ok() {
                            tx.send_replace(true);
                        }
                    }
                    res = own_rx.wait_for(|c| *c) => {
                        if res.is_ok() {
                            tx.send_replace(true);
                        }
                    }
                    () = tx.closed() => {}
                }
            });
        }
    }
    rx
}

impl PiRuntime {
    pub(crate) async fn run_ephemeral_turn(
        &self,
        spec: EphemeralTurnSpec,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<EphemeralTurnOutcome> {
        let started = Instant::now();
        let (own_cancel_tx, mut direct_cancel) = watch::channel(false);
        let run_guard =
            self.register_ephemeral_run_guarded(&spec.run_id, &spec.conversation_id, own_cancel_tx);
        let merged_cancel = combine_cancel_receivers(spec.cancel_rx.clone(), direct_cancel.clone());

        let proxy = self.ensure_proxy().await?;
        let (grant, proxy_lease, mut sideband_rx) = proxy.issue_run_grant(PiProxyRunSpec {
            run_id: spec.run_id.clone(),
            conversation_id: spec.conversation_id.clone(),
            prompt_cache_key: Some(spec.conversation_id.clone()),
            declared_tools: default_declared_tools(),
            cancel_rx: Some(merged_cancel.clone()),
        })?;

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
        let eff_mode = spec.mode_override.unwrap_or(PermissionMode::Yolo);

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
            merged_cancel,
        );

        let session_key = format!("eph-{}", spec.run_id);
        let lease = self
            .inner
            .pool
            .acquire(
                &session_key,
                launch,
                Some(bridge_ctx.clone().into_handler()),
            )
            .await?;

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
        lease
            .process()
            .prompt(&spec.prompt, &[], None, Duration::from_secs(15))
            .await?;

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
                        Some(PiSessionEvent::ToolExecutionStart { tool_name, .. }) => {
                            if tool_name != super::bridge::bridged_tool_names().remember {
                                bridge_ctx.mark_tainted_by_untrusted();
                            }
                        }
                        Some(PiSessionEvent::ToolExecutionEnd { tool_name, is_error, result, .. }) => {
                            if tool_name != super::bridge::bridged_tool_names().remember {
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

        drop(run_guard);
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
        let (own_cancel_tx, mut own_cancel_rx) = watch::channel(false);
        let run_guard =
            self.register_ephemeral_run_guarded(&spec.run_id, &spec.conversation_id, own_cancel_tx);
        let merged_cancel = combine_cancel_receivers(spec.cancel_rx.clone(), own_cancel_rx.clone());

        let proxy = self.ensure_proxy().await?;
        let (grant, proxy_lease, mut sideband_rx) = proxy.issue_run_grant(PiProxyRunSpec {
            run_id: spec.run_id.clone(),
            conversation_id: spec.conversation_id.clone(),
            prompt_cache_key: Some(spec.conversation_id.clone()),
            declared_tools: default_declared_tools(),
            cancel_rx: Some(merged_cancel.clone()),
        })?;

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
            merged_cancel,
        );
        bridge_ctx.recall_query_override = Some(spec.recall_query);

        let session_key = format!("grp-{}-{}", spec.conversation_id, spec.bot.id);
        let lease = self
            .inner
            .pool
            .acquire(
                &session_key,
                launch,
                Some(bridge_ctx.clone().into_handler()),
            )
            .await?;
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
        lease
            .process()
            .prompt(&spec.prompt_text, &[], None, Duration::from_secs(15))
            .await?;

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
                        Some(PiSessionEvent::ToolExecutionStart { tool_name, .. }) => {
                            if tool_name != super::bridge::bridged_tool_names().remember {
                                bridge_ctx.mark_tainted_by_untrusted();
                            }
                        }
                        Some(PiSessionEvent::AgentSettled) => break,
                        _ => {}
                    }
                }
            }
        }

        drop(run_guard);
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
                    &spec.assistant_message_id,
                    &spec.run_id,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wiring::AppContext;
    use kernel::RunEvent;
    use store::SecretBackendMode;

    #[test]
    fn combine_cancel_receivers_propagates_either_parent_or_direct_cancel() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        rt.block_on(async {
            let (_parent_tx, parent_rx) = watch::channel(false);
            let (own_tx, own_rx) = watch::channel(false);
            let mut merged = combine_cancel_receivers(parent_rx, own_rx);
            assert!(!*merged.borrow());
            own_tx.send_replace(true);
            tokio::time::timeout(Duration::from_secs(1), merged.wait_for(|c| *c))
                .await
                .expect("direct cancel propagates")
                .expect("watch open");
            assert!(*merged.borrow());

            let (parent_tx2, parent_rx2) = watch::channel(false);
            let (_own_tx2, own_rx2) = watch::channel(false);
            let mut merged2 = combine_cancel_receivers(parent_rx2, own_rx2);
            parent_tx2.send_replace(true);
            tokio::time::timeout(Duration::from_secs(1), merged2.wait_for(|c| *c))
                .await
                .expect("parent cancel propagates")
                .expect("watch open");
            assert!(*merged2.borrow());
        });
    }

    #[test]
    fn raii_drop_guards_clear_active_compactions_and_ephemeral_runs() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        rt.block_on(async {
            let tmp = tempfile::tempdir().expect("tempdir");
            let ctx = AppContext::open_with_secret_mode(
                &tmp.path().join("guard.db"),
                SecretBackendMode::File,
            )
            .expect("ctx");
            let conv = ctx
                .create_conversation(Some("Drop Guard".into()), None, None)
                .expect("conv");

            // 1. Ephemeral run guard cleans up active_runs on drop & fires direct cancel_run
            let (own_tx, mut own_rx) = watch::channel(false);
            {
                let _guard = ctx
                    .pi
                    .register_ephemeral_run_guarded("sub-drop-1", &conv.id, own_tx);
                assert!(ctx.pi.cancel_run("sub-drop-1"));
                assert!(*own_rx.borrow_and_update());
            }
            assert!(!ctx.pi.cancel_run("sub-drop-1"));

            // 2. Dropping an in-flight compact_conversation future releases active_compactions
            let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
            {
                let fut = ctx.pi.compact_conversation(&conv.id, None, sink);
                tokio::pin!(fut);
                let _ = futures_poll_once(fut.as_mut());
            }
            assert!(!ctx.pi.is_compacting(&conv.id));
        });
    }

    fn futures_poll_once<F: std::future::Future>(mut fut: std::pin::Pin<&mut F>) -> bool {
        let waker = std::task::Waker::noop();
        let mut cx = std::task::Context::from_waker(waker);
        fut.as_mut().poll(&mut cx).is_ready()
    }
}
