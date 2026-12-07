//! 职责：承载 `PiRuntime` 的短生命周期子代理/Fanout 回合（`run_ephemeral_turn`）与群聊成员持久会话回合（`run_group_member_turn`）。
//! 边界与依赖：位于 `crates/app/src/pi`，复用 `turn_exec` 原语、`runner` 启动器、`PiProcessPool` 与 `PiGatewayProxy`。
//! 核心不变量/约束：子回合与群聊成员一律禁用递归 `delegate`；`max_tool_steps` 硬上限直传桥接层；取消或超时时立即整树终止子进程。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use core::combine_cancel_receivers;
use drivers::pi::{PiPoolLease, PiSessionTarget};
use kernel::pi::{PiProxyEvent, PiSessionEvent};
use kernel::{
    AppError, AppResult, ErrorClass, EventSink, GatewayReportedUsage, GroupBot, PermissionMode,
    RunPhase, TokenUsage,
};
use net::pi_gateway_proxy::{PiProxyRunLease, PiProxyRunSpec, WsLaneKind};
use serde_json::Value;
use tokio::sync::{mpsc, watch};

use super::bridge::PiTurnBridgeContext;
use super::config::thinking_level_str;
use super::runner::PiLaunchOpts;
use super::runtime::{ActiveRunDropGuard, PiRuntime};
use super::sequencer::PiRunSequencer;
use super::side_chat::persist_tail_run_items;
use super::turn_exec::{
    active_declared_tools, apply_common_rpc_event, classify_proxy_error_code, drain_sideband,
    extract_agent_end_error, prepare_warm_lease,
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
    pub(crate) prompt_images: Vec<Value>,
    pub(crate) recall_query: String,
    pub(crate) append_system_prompts: Vec<String>,
    pub(crate) workspace_cwd: PathBuf,
    pub(crate) has_bound_workspace: bool,
    pub(crate) mode_override: Option<PermissionMode>,
    pub(crate) exclude_tools: Vec<String>,
    pub(crate) allow_mcp: bool,
    pub(crate) cancel_rx: watch::Receiver<bool>,
}

enum SubTurnMode<'a> {
    Ephemeral(&'a EphemeralTurnSpec),
    Group(&'a GroupMemberTurnSpec, PermissionMode),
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

impl AcquiredSubTurn {
    async fn drive_loop(
        &mut self,
        mut parent_cancel: watch::Receiver<bool>,
        timeout: Option<Duration>,
        emit_reasoning: bool,
    ) -> AppResult<(bool, Option<String>)> {
        let deadline = timeout.map(|d| tokio::time::Instant::now() + d);
        let ev_wait = Duration::from_secs(if emit_reasoning { 180 } else { 60 });
        let (mut cancelled, mut end_err) = (false, None);
        let mut last_usage = GatewayReportedUsage::default();
        let mut own_cancel = self.own_cancel_rx.clone();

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
                maybe_p = self.sideband_rx.recv() => if let Some(pev) = maybe_p {
                    let is_term = matches!(&pev, PiProxyEvent::TerminalError { upstream_accepted, .. } if !*upstream_accepted);
                    if let PiProxyEvent::Usage(ref u) = pev { last_usage = *u; }
                    self.sequencer.handle_proxy_event(pev);
                    if is_term { break; }
                },
                ev_res = self.lease.process().next_event(ev_wait) => {
                    drain_sideband(&mut self.sideband_rx, &self.sequencer, &mut last_usage);
                    let Some(rpc_ev) = ev_res? else { break; };
                    if rpc_ev.record_type == "agent_end" {
                        if let Some(m) = extract_agent_end_error(&rpc_ev.raw) { end_err = Some(m); }
                    }
                    match rpc_ev.normalized {
                        Some(PiSessionEvent::AgentSettled) => break,
                        Some(ref ev) => apply_common_rpc_event(ev, &self.sequencer, &self.bridge_ctx, emit_reasoning, false),
                        None => {}
                    }
                }
            }
        }
        drain_sideband(&mut self.sideband_rx, &self.sequencer, &mut last_usage);
        Ok((cancelled, end_err))
    }
}

impl PiRuntime {
    async fn acquire_sub_turn(
        &self,
        mode: SubTurnMode<'_>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<AcquiredSubTurn> {
        let (
            run_id,
            conv_id,
            model_id,
            cwd,
            ws_root,
            prompts,
            exclude,
            mode_ov,
            parent_cancel,
            pool_key,
            msg_id,
            parent_run,
            role_tag,
            think,
            session,
            eff_mode,
            lane,
        ) = match mode {
            SubTurnMode::Ephemeral(s) => (
                &s.run_id,
                &s.conversation_id,
                &s.model_id,
                &s.workspace_cwd,
                s.workspace_root.clone(),
                &s.append_system_prompts,
                &s.exclude_tools,
                s.mode_override,
                s.cancel_rx.clone(),
                format!("eph-{}", s.run_id),
                format!("eph-msg-{}", s.run_id),
                Some("ephemeral".to_string()),
                Some("sub_run".to_string()),
                "off",
                PiSessionTarget::Ephemeral,
                s.mode_override.unwrap_or(PermissionMode::Yolo),
                WsLaneKind::Side(format!("sub:{}", s.run_id)),
            ),
            SubTurnMode::Group(g, conv_mode) => (
                &g.run_id,
                &g.conversation_id,
                &g.bot.model_id,
                &g.workspace_cwd,
                g.has_bound_workspace.then(|| g.workspace_cwd.clone()),
                &g.append_system_prompts,
                &g.exclude_tools,
                g.mode_override,
                g.cancel_rx.clone(),
                format!("grp-{}-{}", g.conversation_id, g.bot.id),
                g.assistant_message_id.clone(),
                None,
                None,
                thinking_level_str(g.bot.reasoning_effort, false),
                PiSessionTarget::Persistent {
                    session_dir: g.session_path.parent().map(PathBuf::from),
                    session_file: g.session_path.clone(),
                },
                g.mode_override.unwrap_or(conv_mode),
                WsLaneKind::Side(format!("bot:{}", g.bot.id)),
            ),
        };

        let (own_cancel_tx, own_cancel_rx) = watch::channel(false);
        let run_guard = self.register_ephemeral_run_guarded(run_id, conv_id, own_cancel_tx)?;
        let merged_cancel = combine_cancel_receivers(parent_cancel, own_cancel_rx.clone());
        let proxy = self.ensure_proxy().await?;
        let cfg = self.store().get_config_without_secret()?;
        let switch_path = match &session {
            PiSessionTarget::Persistent { session_file, .. } => Some(session_file.clone()),
            PiSessionTarget::Ephemeral => None,
        };
        let has_bound_ws = ws_root.is_some();
        let (allow_mcp, sys_read_access) = match mode {
            SubTurnMode::Ephemeral(_) => {
                (true, self.inner.system_skills.read_only_access_if_ready()?)
            }
            SubTurnMode::Group(g, _) => (g.allow_mcp, None),
        };
        let extra_read_only_paths = sys_read_access
            .as_ref()
            .map(|(root, _)| root.clone())
            .into_iter()
            .collect();
        let (profile, launch) = self.build_pi_launch(PiLaunchOpts {
            cfg: &cfg,
            proxy,
            model_id,
            thinking_level: think,
            session,
            mode: eff_mode,
            cwd: cwd.clone(),
            workspace_root: ws_root,
            append_system_prompts: prompts.clone(),
            exclude_tools: exclude.clone(),
            skills: Vec::new(),
            extra_read_only_paths,
            allow_mcp,
        })?;

        let enabled_mcp = if allow_mcp {
            profile.enabled_mcp_tools.as_slice()
        } else {
            &[]
        };
        let (provider_id, allowed_models) = super::runner::proxy_binding(&cfg, model_id);
        let (grant, proxy_lease, sideband_rx) = proxy.issue_scoped_run_grant(
            PiProxyRunSpec {
                run_id: run_id.clone(),
                conversation_id: conv_id.clone(),
                provider_id,
                allowed_models,
                prompt_cache_key: Some(conv_id.clone()),
                declared_tools: active_declared_tools(enabled_mcp, exclude),
                cancel_rx: Some(merged_cancel.clone()),
            },
            lane,
        )?;
        let sequencer = PiRunSequencer::with_usage_tracker(
            run_id.clone(),
            parent_run,
            conv_id.clone(),
            msg_id,
            role_tag,
            Arc::clone(self.store()),
            Some(Arc::clone(&self.inner.usage_tracker)),
            sink,
        );
        let mut bridge_ctx = self.base_bridge_context(
            sequencer.clone(),
            grant,
            conv_id.clone(),
            cwd.clone(),
            has_bound_ws,
            merged_cancel,
        );
        bridge_ctx.mode_override = mode_ov;
        match mode {
            SubTurnMode::Ephemeral(s) => {
                bridge_ctx.max_tool_steps = s.max_tool_steps;
                if let Some((sys_root, denied)) = sys_read_access {
                    bridge_ctx.allowed_skill_roots.push(sys_root);
                    bridge_ctx.denied_skill_dirs = denied;
                }
            }
            SubTurnMode::Group(g, _) => {
                bridge_ctx.group_bot_palace_id = g.bot.palace_id.clone();
                bridge_ctx.recall_query_override = Some(g.recall_query.clone());
            }
        }
        let lease = self
            .inner
            .pool
            .acquire(&pool_key, launch, Some(bridge_ctx.clone().into_handler()))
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
        let mut acq = self
            .acquire_sub_turn(SubTurnMode::Ephemeral(&spec), sink)
            .await?;
        acq.lease
            .process()
            .prompt(&spec.prompt, &[], None, Duration::from_secs(15))
            .await?;

        let (cancelled, end_err) = acq
            .drive_loop(spec.cancel_rx, Some(spec.timeout), false)
            .await?;
        drop((acq.run_guard, acq.proxy_lease));
        let mut last_usage = GatewayReportedUsage::default();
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
        Ok(EphemeralTurnOutcome {
            content: acq.sequencer.streamed_snapshot().0,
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
            .map_or(PermissionMode::Yolo, |c| c.permission_mode);
        let mut acq = self
            .acquire_sub_turn(SubTurnMode::Group(&spec, conv_mode), sink)
            .await?;
        let offset_before_turn = std::fs::metadata(&spec.session_path).map_or(0, |m| m.len());
        acq.sequencer.emit_phase(RunPhase::Streaming, None);
        acq.lease
            .process()
            .prompt(
                &spec.prompt_text,
                &spec.prompt_images,
                None,
                Duration::from_secs(15),
            )
            .await?;

        let (cancelled, end_err) = acq.drive_loop(spec.cancel_rx, None, true).await?;
        drop((acq.run_guard, acq.proxy_lease));
        let mut last_usage = GatewayReportedUsage::default();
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
        let fail_err = acq
            .sequencer
            .terminal_proxy_error()
            .map(|(code, detail, _)| {
                let (norm, class) = classify_proxy_error_code(&code, &detail);
                (
                    norm.clone(),
                    class,
                    detail.clone(),
                    AppError::coded(norm, class, detail),
                )
            })
            .or_else(|| {
                end_err.map(|msg| {
                    (
                        "NET-001".to_string(),
                        ErrorClass::Transient,
                        msg.clone(),
                        AppError::Gateway(msg),
                    )
                })
            });
        if let Some((code, class, detail, err)) = fail_err {
            drop(acq.lease);
            let _flushed = flush_msg();
            acq.sequencer
                .finish_failed(&code, class, detail, None, None);
            return Err(err);
        }

        acq.lease.release().await;
        if let Ok(full_bytes) = std::fs::read(&spec.session_path) {
            let start = usize::try_from(offset_before_turn)
                .unwrap_or(full_bytes.len())
                .min(full_bytes.len());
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
        flush_msg()?;
        let budget = self.store().get_token_budget(&spec.conversation_id)?;
        acq.sequencer.finish_completed(usage.clone(), budget, None);
        Ok((false, usage))
    }
}
