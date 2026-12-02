//! The run turn (M12 #3): one prepared run's `CompilingPrompt` setup (history, base prompt,
//! pre-request context and compaction check, compiled prompt, tools), then the
//! `[Streaming -> ExecutingTool -> AwaitingApproval]* -> Completed | Cancelled | Failed` loop in
//! `agent_loop.rs`. The engine, its lifecycle guard and panic recovery live in `runner.rs`.

use std::sync::Arc;
use std::time::Instant;

use kernel::{AppError, AppResult, ErrorClass, EventSink, RunPhase};

use crate::context::{history_before_reply, RunHistory, UnsentRunItems};
use crate::prompt::compiler::{compile_prompt_with_base_system, compile_side_reference};
use crate::run::agent_loop::{AgentLoop, PromptSources};
use crate::run::browser_lifecycle::resume_handed_off_browser_if_needed;
use crate::run::compaction_notice::refuse_reply_while_compacting_by_hand;
use crate::run::context_gather::{
    gather_pre_request_context, GatherContextInput, PreRequestTimeouts,
};
use crate::run::events::{
    emit_app_error, emit_error, emit_phase, RunTraceRecorder, TerminalTrackingSink,
};
use crate::run::finalize::PartialOutputBuffer;
use crate::run::latency::PreRequestTimings;
use crate::run::limits::MAX_SELF_HEAL_RETRIES;
use crate::run::memory_recall::{
    init_run_untrusted_state, load_mounted_palace_context,
    maybe_auto_distill_level4_after_compaction,
};
use crate::run::protocol_helpers::response_input;
use crate::run::runner::{PreparedRun, RunEngine, RunOutcome};
use crate::run::workspace_hooks::{
    build_response_tools, build_runtime_info_for_run, maybe_create_turn_checkpoint,
};
use crate::tools::plugin_tool::load_run_plugin_context;

impl RunEngine {
    pub(super) async fn execute_run_inner(
        &self,
        mut prepared: PreparedRun,
        tracked_sink: Arc<TerminalTrackingSink>,
        raw_sink: Arc<dyn EventSink>,
        partial_buf: PartialOutputBuffer,
    ) -> AppResult<RunOutcome> {
        let _inject_guard = prepared.is_root_run().then(|| {
            self.injections.register_active_run(
                &prepared.conversation_id,
                &prepared.run_id,
                tracked_sink.clone(),
            )
        });
        // Registered first, then checked: a compaction by hand that claimed its slot after this
        // run was prepared finds no active reply, so the run must see the claim (CTX-UX-01).
        if prepared.is_root_run() {
            refuse_reply_while_compacting_by_hand(
                &self.compacting_conversations,
                &prepared.conversation_id,
            )?;
        }
        let sink: Arc<dyn EventSink> = tracked_sink.clone();
        let t_pre_start = Instant::now();
        let mut timings = PreRequestTimings {
            spawn_defer_ms: PreRequestTimings::elapsed_ms(prepared.enqueued_at),
            ..PreRequestTimings::default()
        };
        let trace = RunTraceRecorder::new(
            self.store.as_ref(),
            &prepared.run_id,
            &prepared.conversation_id,
        );
        trace.record(
            RunPhase::CompilingPrompt,
            0,
            0,
            0,
            "run_start",
            None,
            format!("model={}", prepared.model_id),
        );
        emit_phase(
            sink.as_ref(),
            &prepared,
            RunPhase::CompilingPrompt,
            Some("Compiling 4-layer prompt and context budget".to_string()),
        );

        let config = self.store.get_config()?;
        let preset = match prepared.skill_id.as_deref() {
            Some(pid) => self.store.get_skill(pid)?,
            None => None,
        };

        if *prepared.cancel_rx.borrow() {
            return self.finalize_cancelled(
                &prepared,
                "",
                "",
                None,
                None,
                &trace,
                tracked_sink.as_ref(),
            );
        }

        if config.api_key.trim().is_empty() {
            let err = AppError::Gateway(
                "Gateway API key is not configured. Please add your API key in Settings."
                    .to_string(),
            );
            trace.record(
                RunPhase::Failed,
                0,
                0,
                0,
                "config_error",
                Some(err.code()),
                err.to_string(),
            );
            emit_error(sink.as_ref(), &prepared, &err.to_string(), None, true);
            emit_phase(
                sink.as_ref(),
                &prepared,
                RunPhase::Failed,
                Some(err.to_string()),
            );
            return Err(err);
        }

        let t_hist = Instant::now();
        // Read before the history the prompt is compiled from (CTX-ACCT-01).
        let read_epoch = self.store.context_epoch(&prepared.conversation_id)?;
        let conversation = self.store.get_conversation(&prepared.conversation_id)?;
        let active_path = self.store.get_active_path(&prepared.conversation_id)?;
        resume_handed_off_browser_if_needed(
            self.store.as_ref(),
            self.browser.as_ref(),
            &prepared.conversation_id,
            conversation.browser_control_state,
            &trace,
            sink.as_ref(),
        )
        .await;
        let mounted_palace_ids = match &prepared.bot_turn {
            Some(turn) => turn.palaces(load_mounted_palace_context(
                self.store.as_ref(),
                &prepared.conversation_id,
            )),
            None => load_mounted_palace_context(self.store.as_ref(), &prepared.conversation_id),
        };
        let preceding = crate::run::group_turn::cut_history(
            history_before_reply(
                self.store.as_ref(),
                &active_path,
                &prepared.assistant_message_id,
            )?,
            prepared.bot_turn.as_ref(),
        );
        let history = RunHistory::for_active_path(
            self.store.as_ref(),
            conversation.context_end_message_id.as_deref(),
            &preceding,
        )?;
        let speaker_view =
            crate::run::group_turn::speaker_view(self.store.as_ref(), &prepared, history.current)?;
        // Recall, compaction and distillation read the true history; only the prompt sees the
        // speaker view, so a quoted member reply never counts as the user's words.
        let history_nodes = history.current;
        let prompt_nodes = speaker_view.as_deref().unwrap_or(history.current);
        // CTX-ITEMS-01: the history replies' function calls and tool outputs, sent again. Only
        // this speaker's own replies send theirs; other members' replies are quoted as text.
        let reply_ids: Vec<&str> = prompt_nodes
            .iter()
            .filter(|node| node.role == kernel::MessageRole::Assistant)
            .map(|node| node.id.as_str())
            .collect();
        let mut run_items = self.store.run_items(&reply_ids)?;
        let catalog_started = Instant::now();
        let mut catalog_cancel = prepared.cancel_rx.clone();
        let model_spec = tokio::select! {
            result = self.model_client.model_spec(&config, &prepared.model_id, false) => result?,
            Ok(_) = catalog_cancel.wait_for(|cancel| *cancel) => {
                return self.finalize_cancelled(&prepared, "", "", None, None, &trace, tracked_sink.as_ref());
            }
        };
        prepared.directory_wait = catalog_started.elapsed();
        let context_window = crate::context::model_context_window(&model_spec)?;
        let window_is_estimated = model_spec.is_estimated;
        let stored_outputs_count = self
            .store
            .count_stored_outputs_for_conversation(&prepared.conversation_id)?;
        timings.read_history_ms = PreRequestTimings::elapsed_ms(t_hist);

        let active_plan = self.store.get_workflow_state(&prepared.conversation_id)?;
        let runtime_info = build_runtime_info_for_run(
            &prepared.model_id,
            prepared.reasoning_effort,
            Some(&conversation),
        );
        if prepared.is_root_run() && !prepared.direct_delegations.is_empty() {
            return self
                .execute_direct_delegations_run(
                    &mut prepared,
                    &config,
                    context_window,
                    window_is_estimated,
                    &trace,
                    Arc::clone(&tracked_sink),
                )
                .await;
        }
        let preloaded_skills = crate::run::workspace_hooks::preload_run_skills_if_any(
            self,
            &conversation,
            &prepared,
            Arc::clone(&sink),
        )
        .await?;
        let t_compile_base = Instant::now();
        let mut base_system = crate::run::workspace_hooks::build_base_system_prompt_for_run(
            self,
            &config,
            preset.as_ref(),
            &conversation,
            prepared.enable_thinking,
            prepared.enable_browser,
            &runtime_info,
            active_plan.as_ref(),
            &preloaded_skills,
        );
        if let Some(turn) = &prepared.bot_turn {
            base_system
                .system_prompt
                .push_str(&turn.instructions(self.store.as_ref())?);
        }
        timings.prompt_compile_ms += PreRequestTimings::elapsed_ms(t_compile_base);

        let side_reference = compile_side_reference(history.reference);
        let local_window = match &side_reference {
            Some(reference) => {
                reference.local_window(context_window, &base_system.system_prompt)?
            }
            None => context_window,
        };
        let reference_reserve = context_window - local_window;
        let items_left_out = crate::context::leave_out_run_items_that_do_not_fit(
            prompt_nodes,
            &mut run_items,
            kernel::estimate_tokens(&base_system.system_prompt),
            local_window,
        );
        if !items_left_out.is_empty() {
            report_run_items_left_out(
                &prepared,
                &items_left_out,
                local_window,
                &trace,
                sink.as_ref(),
            );
        }
        let unsent = UnsentRunItems::new(
            items_left_out,
            crate::run::group_turn::quoted_reply_ids(&prepared, history_nodes),
            &prepared.assistant_message_id,
        );
        let (history_counted, prompt_counted);
        let (history_nodes, prompt_nodes) = if unsent.is_empty() {
            (history_nodes, prompt_nodes)
        } else {
            history_counted = unsent.text_only(history_nodes);
            prompt_counted = unsent.text_only(prompt_nodes);
            (history_counted.as_slice(), prompt_counted.as_slice())
        };

        let gathered = gather_pre_request_context(
            GatherContextInput {
                store: self.store.as_ref(),
                model_client: self.model_client.as_ref(),
                browser: self.browser.as_ref(),
                ssh: self.ssh.as_ref(),
                memory_store: self.memory_store.as_ref(),
                workspace_host: self.workspace_host.as_deref(),
                config: &config,
                preset: preset.as_ref(),
                conversation: &conversation,
                prepared: &prepared,
                base_system_prompt: &base_system.system_prompt,
                history_nodes,
                unsent: &unsent,
                mounted_palace_ids: &mounted_palace_ids,
                stored_outputs_count,
                context_window: local_window,
                window_is_estimated,
                cancel_rx: prepared.cancel_rx.clone(),
                trace: &trace,
                sink: sink.as_ref(),
            },
            PreRequestTimeouts::default(),
        )
        .await?;
        timings.compaction_check_ms = gathered.compaction_check_ms;
        timings.memory_recall_ms = gathered.memory_recall_ms;
        timings.workspace_context_ms = gathered.workspace_context_ms;
        timings.tool_probe_ms = gathered.tool_probe_ms;
        let compact_report = gathered.compact_report;
        let recalled_memories = gathered.recalled_memories;
        let has_bound_workspace = gathered.has_bound_workspace;
        let tool_flags = gathered.tool_flags;
        let _omission_count = gathered.omission_notices.len();

        if compact_report.cancelled {
            return self.finalize_cancelled(
                &prepared,
                "",
                "",
                None,
                None,
                &trace,
                tracked_sink.as_ref(),
            );
        }
        if !compact_report.segments_created.is_empty() {
            let saved: u32 = compact_report
                .segments_created
                .iter()
                .fold(0_u32, |acc, s| acc.saturating_add(s.saved_tokens));
            trace.record(
                RunPhase::CompilingPrompt,
                0,
                0,
                0,
                "context_compacted",
                None,
                format!(
                    "segments={} saved_tokens={saved}",
                    compact_report.segments_created.len()
                ),
            );
            maybe_auto_distill_level4_after_compaction(
                &mounted_palace_ids,
                self.memory_store.as_ref(),
                history_nodes,
                &compact_report.summarized_message_ids,
                &prepared,
                &trace,
                sink.as_ref(),
            )
            .await;
        }
        let compaction_failed = compact_report.warning.is_some();
        if let Some(warning) = compact_report.warning {
            trace.record(
                RunPhase::CompilingPrompt,
                0,
                0,
                0,
                "compaction_failed_continuing",
                Some("NET-001"),
                warning.clone(),
            );
            emit_error(sink.as_ref(), &prepared, &warning, None, false);
        }

        let t_compile = Instant::now();
        // Read after the pre-request compaction above, which makes earlier usage stale.
        let reported = unsent.anchors(
            self.store.reported_context(&prepared.conversation_id)?,
            prompt_nodes,
        );
        prepared.context_epoch = self.compiled_context_epoch(
            &prepared,
            read_epoch,
            compact_report.segments_created.len(),
        )?;
        let project_context_block = gathered.project_context_block;
        let compiled = compile_prompt_with_base_system(
            &base_system,
            side_reference,
            prompt_nodes,
            &gathered.segments,
            &recalled_memories,
            project_context_block.as_deref(),
            stored_outputs_count,
            context_window,
            window_is_estimated,
            &reported,
            &run_items,
        );
        if reference_reserve > 0 && compiled.budget.total_context_tokens >= context_window {
            return Err(AppError::coded("CTX-012", kernel::ErrorClass::UserFixable, format!(
                "Side chat reference and current input exceed the model context window ({context_window} tokens). Use an earlier fork point or shorten the current message."
            )));
        }
        let (mut untrusted_sources, mut tainted_by_untrusted) = init_run_untrusted_state(
            self.store.as_ref(),
            &self.untrusted_corpus,
            &prepared.conversation_id,
            project_context_block.as_deref(),
            history_nodes,
            history.reference,
        );
        crate::run::workspace_hooks::apply_workspace_skill_taint(
            &self.untrusted_corpus,
            &prepared.conversation_id,
            &preloaded_skills,
            &mut untrusted_sources,
            &mut tainted_by_untrusted,
        );
        timings.prompt_compile_ms += PreRequestTimings::elapsed_ms(t_compile);

        let max_retries = config.max_self_heal_retries.min(MAX_SELF_HEAL_RETRIES);
        let has_offloaded_refs = stored_outputs_count > 0;
        let allow_delegate = prepared.is_root_run()
            && prepared.bot_turn.is_none()
            && self.delegate_executor.is_some();
        let (plugin_snapshot, plugin_guard_policy) = load_run_plugin_context(self.store.as_ref())?;
        let mut tools = build_response_tools(
            tool_flags,
            allow_delegate,
            &conversation,
            active_plan.as_ref(),
            self.store.as_ref(),
            self.computer.as_deref(),
            self.plugin_host.is_some(),
            plugin_snapshot.as_ref(),
        )
        .await;
        if let Some(turn) = &prepared.bot_turn {
            turn.filter_tools(&mut tools);
        }

        let input = response_input(&compiled);

        let checkpoint_started = Instant::now();
        // Read-only members never write, and parallel members would race to checkpoint one workspace.
        if !prepared
            .bot_turn
            .as_ref()
            .is_some_and(|turn| turn.read_only)
        {
            maybe_create_turn_checkpoint(
                self,
                &conversation,
                &active_path,
                &prepared,
                has_bound_workspace,
                &trace,
                sink.as_ref(),
            )
            .await;
        }
        timings.checkpoint_ms = PreRequestTimings::elapsed_ms(checkpoint_started);
        timings.pre_request_total_ms = PreRequestTimings::elapsed_ms(t_pre_start);
        timings.record_trace(&trace);

        self.run_agent_loop(AgentLoop {
            prepared,
            tracked_sink,
            raw_sink,
            partial_buf,
            trace: &trace,
            config: &config,
            conversation: &conversation,
            preset: preset.as_ref(),
            mounted_palace_ids,
            model_context_window: model_spec.context_window,
            sources: PromptSources {
                base_system: &base_system,
                reference_nodes: history.reference,
                prompt_nodes,
                history_nodes,
                recalled_memories: &recalled_memories,
                project_context_block: project_context_block.as_deref(),
                stored_outputs_count,
                context_window,
                local_window,
                reference_reserve,
                window_is_estimated,
                run_items: &run_items,
                unsent: &unsent,
            },
            compiled,
            input,
            tools,
            max_retries,
            has_bound_workspace,
            has_offloaded_refs,
            allow_delegate,
            plugin_snapshot,
            plugin_guard_policy,
            tainted_by_untrusted,
            untrusted_sources,
            compaction_failed,
        })
        .await
    }
}

/// A history reply sent without its stored run items because they alone no longer fit the
/// window (CTX-ITEMS-01, see `leave_out_run_items_that_do_not_fit`).
const RUN_ITEMS_LEFT_OUT_CODE: &str = "CTX-023";

/// Tells the user and the log which replies are sent without their tool calls and results.
fn report_run_items_left_out(
    prepared: &PreparedRun,
    replies: &[String],
    window: u32,
    trace: &RunTraceRecorder<'_>,
    sink: &dyn EventSink,
) {
    let notice = AppError::coded(
        RUN_ITEMS_LEFT_OUT_CODE,
        ErrorClass::Transient,
        format!(
            "{} earlier repl{} with tool calls and results larger than the model's window of {window} tokens {} sent without them; only the reply text is sent.",
            replies.len(),
            if replies.len() == 1 { "y" } else { "ies" },
            if replies.len() == 1 { "is" } else { "are" },
        ),
    )
    .with_module(module_path!());
    tracing::warn!(
        code = RUN_ITEMS_LEFT_OUT_CODE,
        run_id = %prepared.run_id,
        replies = ?replies,
        window,
        "Sending replies without run items that alone exceed the context window"
    );
    trace.record(
        RunPhase::CompilingPrompt,
        0,
        0,
        0,
        "run_items_left_out",
        Some(RUN_ITEMS_LEFT_OUT_CODE),
        format!("replies={}", replies.join(",")),
    );
    emit_app_error(sink, prepared, &notice, notice.class(), None, false);
}
