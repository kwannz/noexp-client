//! Main run path (M12 #3): `dispatch.rs` -> `prepare.rs` -> `runner.rs` turn loop
//! (`browser_lifecycle.rs`, `memory_recall.rs`, `workspace_hooks.rs`, `context::compactor`,
//! `prompt::compiler`, `streaming.rs`, `tool_batch.rs`, `finalize.rs`, `events.rs`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use tokio::sync::watch;
use tracing::Instrument;

use kernel::{
    run_span, turn_span, AppError, AppResult, BrowserDriver, ComputerDriver, EventSink,
    GatewayReportedUsage, MemoryStore, ModelClient, PluginHost, ReasoningEffort, RunPhase, Store,
    TokenUsage, WorkspaceHost,
};

use crate::context::{history_before_reply, RunHistory};
use crate::guard::grounding::RunGroundingLedger;
use crate::guard::AskGate;
use crate::prompt::compiler::{compile_prompt_with_base_system, compile_side_reference};
use crate::run::background_cmd::BackgroundCommandManager;
use crate::run::browser_lifecycle::resume_handed_off_browser_if_needed;
use crate::run::concurrency::{
    AdaptiveConcurrency, KeyedResourceLocks, DEFAULT_SUB_RUN_CONCURRENCY,
};
use crate::run::context_gather::{
    gather_pre_request_context, maybe_schedule_post_turn_compaction, CompactionInFlightRegistry,
    GatherContextInput, PostTurnCompactionJob, PreRequestTimeouts,
};
use crate::run::delegate_port::DelegateExecutor;
use crate::run::events::{
    combine_turn_text, emit_error, emit_phase, emit_terminal_failure_if_missing, log_app_error,
    record_run_tool_state, ReasoningTimer, RunIdentity, RunTraceRecorder, TerminalTrackingSink,
};
use crate::run::finalize::{CatchUnwindFuture, PartialOutputBuffer};
use crate::run::inject::InjectRegistry;
use crate::run::latency::PreRequestTimings;
use crate::run::limits::{
    DEFAULT_LOOP_MAX_REPEAT_SIGNATURE, DEFAULT_LOOP_MAX_STEPS, DEFAULT_RETRY_BASE_BACKOFF,
    DEFAULT_RUN_MAX_DURATION, MAX_SELF_HEAL_RETRIES,
};
use crate::run::loop_guard::LoopGuard;
use crate::run::memory_recall::{
    clear_untrusted_snippets, init_run_untrusted_state, load_mounted_palace_context,
    maybe_auto_distill_level4_after_compaction, record_tool_untrusted_if_needed,
    UntrustedCorpusRegistry,
};
use crate::run::protocol_helpers::response_input;
use crate::run::queue_dispatcher::drain_injected_into_messages;
use crate::run::sub_run_resources::RunResourceRegistry;
use crate::run::tool_batch::TurnBatchSchedule;
use crate::run::usage_tracker::ConversationUsageTracker;
use crate::run::workspace_hooks::{
    append_plan_markdown, build_response_tools, build_runtime_info_for_run,
    finish_or_retry_grounding, maybe_create_turn_checkpoint, maybe_run_post_turn_hooks,
    refresh_response_tools, register_run_ledger, RunLedgerRegistry,
};
use crate::tools::browser_ssh::ToolExecOutcome;
use crate::tools::computer_control::ComputerControl;
use crate::tools::plugin_tool::load_run_plugin_context;
use crate::tools::SshManager;

#[derive(Debug, Clone)]
pub struct PreparedRun {
    pub run_id: String,
    pub parent_run_id: Option<String>,
    pub role: Option<String>,
    pub conversation_id: String,
    pub assistant_message_id: String,
    pub model_id: String,
    pub skill_id: Option<String>,
    pub enable_thinking: bool,
    pub reasoning_effort: ReasoningEffort,
    pub enable_browser: bool,
    pub direct_delegations: Vec<kernel::DirectDelegation>,
    pub preload_skills: Vec<String>,
    pub(crate) should_refine_title: bool,
    pub(crate) cancel_rx: watch::Receiver<bool>,
    pub(crate) enqueued_at: Instant,
    pub(crate) directory_wait: std::time::Duration,
    pub(crate) pending_user_inputs: Vec<String>,
    pub(crate) bot_turn: Option<crate::run::group_turn::BotTurn>,
}

impl PreparedRun {
    /// Returns true for top-level user runs (`parent_run_id.is_none()`).
    /// Sub-runs MUST NOT call `finish_space` on parent conversation browser spaces (Section 6.7 L494).
    pub fn is_root_run(&self) -> bool {
        self.parent_run_id.is_none()
    }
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
    pub(crate) active_runs: Arc<Mutex<HashMap<String, watch::Sender<bool>>>>,
    pub(crate) run_id: String,
}

impl Drop for ActiveRunGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.active_runs.lock() {
            guard.remove(&self.run_id);
        }
    }
}

#[derive(Clone)]
pub struct RunEngine {
    pub(crate) model_client: Arc<dyn ModelClient>,
    pub(crate) store: Arc<dyn Store>,
    pub(crate) browser: Arc<dyn BrowserDriver>,
    pub(crate) approvals: Arc<AskGate>,
    pub(crate) ssh: Arc<SshManager>,
    pub(crate) memory_store: Option<Arc<dyn MemoryStore>>,
    pub(crate) plugin_host: Option<Arc<dyn PluginHost>>,
    pub(crate) workspace_documents: Option<std::path::PathBuf>,
    pub(crate) workspace_host: Option<Arc<dyn WorkspaceHost>>,
    pub(crate) data_dir: Option<std::path::PathBuf>,
    pub(crate) computer: Option<Arc<dyn ComputerDriver>>,
    pub(crate) computer_control: Arc<ComputerControl>,
    pub(crate) concurrency: Arc<AdaptiveConcurrency>,
    pub(crate) sub_run_slots: Arc<tokio::sync::Semaphore>,
    pub(crate) resource_locks: Arc<KeyedResourceLocks>,
    pub(crate) resources: RunResourceRegistry,
    pub(crate) delegate_executor: Option<Arc<dyn DelegateExecutor>>,
    pub(crate) active_runs: Arc<Mutex<HashMap<String, watch::Sender<bool>>>>,
    pub(crate) run_ledgers: RunLedgerRegistry,
    pub(crate) untrusted_corpus: UntrustedCorpusRegistry,
    pub(crate) compacting_conversations: CompactionInFlightRegistry,
    pub(crate) injections: Arc<InjectRegistry>,
    pub(crate) usage_tracker: Arc<ConversationUsageTracker>,
    pub(crate) background_cmds: Arc<BackgroundCommandManager>,
    pub(crate) wakeup_sink: Option<Arc<dyn EventSink>>,
    pub(crate) retry_base_backoff: Duration,
    pub(crate) max_run_duration: Duration,
}

impl RunEngine {
    pub fn new(
        model_client: Arc<dyn ModelClient>,
        store: Arc<dyn Store>,
        browser: Arc<dyn BrowserDriver>,
        approvals: Arc<AskGate>,
        ssh: Arc<SshManager>,
    ) -> Self {
        let resource_locks = Arc::new(KeyedResourceLocks::new());
        let lock_counter: Arc<dyn crate::guard::ask_gate::HeldLockCounter> = resource_locks.clone();
        approvals.attach_held_lock_counter(lock_counter);
        Self {
            model_client,
            store,
            browser,
            approvals,
            ssh,
            memory_store: None,
            plugin_host: None,
            workspace_documents: None,
            workspace_host: None,
            data_dir: None,
            computer: None,
            computer_control: Arc::new(ComputerControl::default()),
            concurrency: Arc::new(AdaptiveConcurrency::default()),
            sub_run_slots: Arc::new(tokio::sync::Semaphore::new(DEFAULT_SUB_RUN_CONCURRENCY)),
            resource_locks,
            resources: RunResourceRegistry::new(),
            delegate_executor: None,
            active_runs: Arc::new(Mutex::new(HashMap::new())),
            run_ledgers: Arc::new(Mutex::new(HashMap::new())),
            untrusted_corpus: Arc::new(Mutex::new(HashMap::new())),
            compacting_conversations: Arc::new(Mutex::new(HashMap::new())),
            injections: Arc::new(InjectRegistry::new()),
            usage_tracker: Arc::new(ConversationUsageTracker::new()),
            background_cmds: Arc::new(BackgroundCommandManager::new()),
            wakeup_sink: None,
            retry_base_backoff: DEFAULT_RETRY_BASE_BACKOFF,
            max_run_duration: DEFAULT_RUN_MAX_DURATION,
        }
    }

    pub fn with_memory_store(mut self, memory_store: Arc<dyn MemoryStore>) -> Self {
        self.memory_store = Some(memory_store);
        self
    }

    pub fn with_plugin_host(mut self, plugin_host: Arc<dyn PluginHost>) -> Self {
        self.plugin_host = Some(plugin_host);
        self
    }
    pub fn with_workspace_documents(mut self, documents: Option<std::path::PathBuf>) -> Self {
        self.workspace_documents = documents;
        self
    }
    pub fn with_workspace_host(mut self, workspace_host: Arc<dyn WorkspaceHost>) -> Self {
        self.workspace_host = Some(workspace_host);
        self
    }
    pub fn with_data_dir(mut self, data_dir: std::path::PathBuf) -> Self {
        self.data_dir = Some(data_dir);
        self
    }

    pub fn with_delegate_executor(mut self, executor: Arc<dyn DelegateExecutor>) -> Self {
        self.delegate_executor = Some(executor);
        self
    }
    pub fn with_computer_driver(mut self, computer: Arc<dyn ComputerDriver>) -> Self {
        self.computer = Some(computer);
        self
    }

    pub fn computer_driver(&self) -> Option<&dyn ComputerDriver> {
        self.computer.as_deref()
    }

    /// Window grants and in-flight desktop operations shared by model tools and desktop IPC.
    pub fn computer_control(&self) -> &ComputerControl {
        &self.computer_control
    }

    /// Global stop (M7): cancels every run that used desktop control, every in-flight desktop
    /// operation (including approval waits) and the driver's active process.
    /// Returns how many runs or operations were stopped.
    pub async fn stop_computer_control(&self) -> AppResult<usize> {
        let runs = self.computer_control.stop_all();
        let cancelled_runs = runs.iter().filter(|run_id| self.cancel_run(run_id)).count();
        let driver_stopped = match self.computer.as_deref() {
            Some(driver) => driver.cancel_active().await?,
            None => false,
        };
        Ok(cancelled_runs + usize::from(driver_stopped))
    }

    pub fn with_wakeup_sink(mut self, sink: Arc<dyn EventSink>) -> Self {
        self.wakeup_sink = Some(sink);
        self
    }

    pub fn background_commands(&self) -> &Arc<BackgroundCommandManager> {
        &self.background_cmds
    }

    // integration-test-hook: crates/core/tests/concurrency_recovery.rs
    pub fn current_tool_concurrency(&self) -> usize {
        self.concurrency.current_cap()
    }

    // integration-test-hook: crates/core/tests/concurrency_recovery.rs
    pub fn with_retry_base_backoff(mut self, base: Duration) -> Self {
        self.retry_base_backoff = base;
        self
    }

    pub fn model_client(&self) -> &Arc<dyn ModelClient> {
        &self.model_client
    }
    pub fn fork_conversation(
        &self,
        conversation_id: &str,
        from_message_id: Option<&str>,
    ) -> AppResult<kernel::Conversation> {
        let sinks = self.injections.live_sinks(conversation_id);
        self.store
            .fork_conversation(conversation_id, from_message_id, &|| {
                sinks
                    .iter()
                    .filter_map(|sink| sink.live_message())
                    .collect()
            })
    }

    pub fn is_conversation_active(&self, conversation_id: &str) -> bool {
        self.injections
            .active_run_for_conversation(conversation_id)
            .is_some()
    }
    pub fn resources(&self) -> &RunResourceRegistry {
        &self.resources
    }
    pub fn resource_locks(&self) -> &Arc<KeyedResourceLocks> {
        &self.resource_locks
    }
    pub fn clear_untrusted_corpus(&self, conversation_id: &str) {
        clear_untrusted_snippets(&self.untrusted_corpus, conversation_id);
        self.usage_tracker.clear_conversation(conversation_id);
    }

    /// Signals immediate cancellation for an in-flight run.
    pub fn cancel_run(&self, run_id: &str) -> bool {
        let Ok(guard) = self.active_runs.lock() else {
            return false;
        };
        if let Some(tx) = guard.get(run_id) {
            if let Err(err) = tx.send(true) {
                tracing::debug!(
                    code = "RUN-011",
                    run_id = %run_id,
                    error = %err,
                    "Cancel receiver was already dropped"
                );
            }
            true
        } else {
            false
        }
    }

    pub(crate) fn register_run(&self, run_id: &str) -> AppResult<watch::Receiver<bool>> {
        let (tx, rx) = watch::channel(false);
        let mut guard = self
            .active_runs
            .lock()
            .map_err(|e| AppError::Internal(format!("Active runs mutex poisoned: {e}")))?;
        guard.insert(run_id.to_string(), tx);
        Ok(rx)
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
        let raw_sink = Arc::clone(&sink);
        let tracked_sink = Arc::new(TerminalTrackingSink::with_persistence(
            sink,
            &prepared,
            Arc::clone(&self.store),
        ));
        let partial_buf = PartialOutputBuffer::default();
        let span = run_span(&identity.run_id, None, &identity.conversation_id);
        let started_at = Instant::now();
        let guarded = CatchUnwindFuture::new(
            self.execute_run_inner(
                prepared,
                tracked_sink.clone(),
                raw_sink,
                partial_buf.clone(),
            )
            .instrument(span.clone()),
        )
        .await;
        tracked_sink.flush();
        let result = match guarded {
            Ok(inner_res) => inner_res,
            Err(panic_msg) => {
                let (saved_content, saved_reasoning) = partial_buf.snapshot();
                self.persist_partial_output(
                    &identity.run_id,
                    &identity.assistant_message_id,
                    &saved_content,
                    &saved_reasoning,
                    "panic_recovery",
                );
                let bug_err = AppError::bug(
                    "RUN-900",
                    format!("Unexpected panic during run execution: {panic_msg}"),
                    file!(),
                    line!(),
                )
                .with_run_id(&identity.run_id);
                let trace = RunTraceRecorder::new(
                    self.store.as_ref(),
                    &identity.run_id,
                    &identity.conversation_id,
                );
                trace.record(
                    RunPhase::Failed,
                    0,
                    0,
                    0,
                    "run_panic_recovered",
                    Some(bug_err.code()),
                    bug_err.to_string(),
                );
                Err(bug_err)
            }
        };
        span.record("duration_ms", started_at.elapsed().as_millis() as u64);
        if let Err(ref err) = result {
            let (saved_content, saved_reasoning) = partial_buf.snapshot();
            self.cleanup_empty_assistant_if_needed(
                &identity.run_id,
                &identity.assistant_message_id,
                &saved_content,
                &saved_reasoning,
                "run_failed",
            );
            span.record("error_code", err.code());
            log_app_error(
                &identity.run_id,
                &identity.conversation_id,
                "run_failed",
                err,
            );
        }
        (result, tracked_sink, identity, guard)
    }

    /// Runs a background spawned execution whose outcome is delivered entirely through `sink`.
    /// Waits on an explicit oneshot `start_gate` (zero artificial sleep; Card 3 / M13 #6) so the
    /// caller can finish binding response metadata before any run events are emitted.
    pub(crate) async fn run_spawned(
        self,
        prepared: PreparedRun,
        sink: Arc<dyn EventSink>,
        start_gate: tokio::sync::oneshot::Receiver<()>,
    ) {
        match start_gate.await {
            Ok(()) | Err(_) => {}
        }
        if let Err(err) = self.execute_run(prepared, sink).await {
            tracing::debug!(error = %err, "Spawned run terminated with error (terminal event emitted)");
        }
    }

    /// Executes the full Harness state machine for a prepared run:
    /// `CompilingPrompt -> [Streaming -> ExecutingTool -> AwaitingApproval]* -> Completed | Cancelled | Failed`.
    ///
    /// Invariant (R-01 / H1): every error path is guaranteed to emit a terminal `Error` and
    /// `RunPhase::Failed` event if no terminal phase has been emitted yet, so callers never
    /// remain stuck in a generating state.
    pub async fn execute_run(
        &self,
        prepared: PreparedRun,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RunOutcome> {
        let is_root = prepared.is_root_run();
        let should_refine_title = prepared.should_refine_title;
        let title_sink = Arc::clone(&sink);
        let (result, tracked_sink, identity, guard) =
            self.run_guarded_inner(prepared, Arc::clone(&sink)).await;
        if let Err(ref err) = result {
            emit_terminal_failure_if_missing(&tracked_sink, &identity, err);
        } else if let Ok(ref outcome) = result {
            if !outcome.cancelled && should_refine_title {
                self.maybe_spawn_title_refinement(&outcome.conversation_id, title_sink);
            }
        }
        drop(guard);
        if is_root {
            self.on_root_run_terminal(&identity, &result, &sink);
        }
        result
    }

    async fn execute_run_inner(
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
        let calibration_factor = match self.store.get_model_calibration(&prepared.model_id)? {
            Some(c) => c.factor,
            None => 1.0,
        };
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
                    calibration_factor,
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
            Some(reference) => reference.local_window(
                context_window,
                &base_system.system_prompt,
                calibration_factor,
            )?,
            None => context_window,
        };
        let reference_reserve = context_window - local_window;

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
                mounted_palace_ids: &mounted_palace_ids,
                stored_outputs_count,
                context_window: local_window,
                calibration_factor,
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
        let defer_compaction_after_turn = gathered.defer_compaction_after_turn;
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
                &compact_report.segments_created,
                &prepared,
                &trace,
                sink.as_ref(),
            )
            .await;
        }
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
        let project_context_block = gathered.project_context_block;
        let compiled = compile_prompt_with_base_system(
            &base_system,
            conversation.rolling_summary.as_deref(),
            side_reference,
            prompt_nodes,
            &gathered.segments,
            &recalled_memories,
            project_context_block.as_deref(),
            stored_outputs_count,
            context_window,
            calibration_factor,
            window_is_estimated,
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

        let mut input = response_input(&compiled);
        timings.pre_request_total_ms = PreRequestTimings::elapsed_ms(t_pre_start);
        timings.record_trace(&trace);

        let mut loop_guard = LoopGuard::with_duration(
            DEFAULT_LOOP_MAX_STEPS,
            DEFAULT_LOOP_MAX_REPEAT_SIGNATURE,
            self.max_run_duration,
        );
        let mut total_content = String::new();
        let mut total_reasoning = String::new();
        let mut total_reported_usage = GatewayReportedUsage::ZERO;
        let mut reasoning_timer = ReasoningTimer::default();
        let mut turn: u32 = 0;
        let grounding_ledger = Arc::new(Mutex::new(RunGroundingLedger::new()));
        let _ledger_guard =
            register_run_ledger(&self.run_ledgers, &prepared.run_id, &grounding_ledger);
        let mut strict_grounding_retried = false;
        // Desktop screenshots are single-use model input: replaced after the turn that saw them.
        let mut shown_images: Vec<usize> = Vec::new();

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

        loop {
            turn = turn.saturating_add(1);
            let t_span = turn_span(&prepared.run_id, turn);
            let turn_started_at = Instant::now();
            let turn_output = self
                .stream_turn_with_retry(
                    turn,
                    &config,
                    model_spec.context_window,
                    &compiled.system_prompt,
                    &input,
                    &tools,
                    max_retries,
                    &mut prepared,
                    &mut reasoning_timer,
                    &trace,
                    sink.as_ref(),
                )
                .instrument(t_span.clone())
                .await;
            t_span.record("duration_ms", turn_started_at.elapsed().as_millis() as u64);
            for idx in shown_images.drain(..) {
                input[idx] = json!({"role": "user", "content": [{"type": "input_text",
                    "text": "[A desktop screenshot was shown for one turn here and then discarded.]"}]});
            }

            let output = match turn_output {
                Ok(out) => out,
                Err((err, partial_content, partial_reasoning)) => {
                    t_span.record("error_code", err.code());
                    let combined_content = combine_turn_text(&total_content, &partial_content);
                    let combined_reasoning =
                        combine_turn_text(&total_reasoning, &partial_reasoning);
                    partial_buf.set(&combined_content, &combined_reasoning);
                    self.persist_partial_output(
                        &prepared.run_id,
                        &prepared.assistant_message_id,
                        &combined_content,
                        &combined_reasoning,
                        "streaming_error",
                    );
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
            partial_buf.set(&total_content, &total_reasoning);

            if output.cancelled {
                let dur = reasoning_timer.finish();
                return self.finalize_cancelled(
                    &prepared,
                    &total_content,
                    &total_reasoning,
                    dur,
                    None,
                    &trace,
                    tracked_sink.as_ref(),
                );
            }

            if output.tool_calls.is_empty() {
                if drain_injected_into_messages(
                    self,
                    sink.as_ref(),
                    &mut prepared,
                    turn,
                    Some(&output.content),
                    &mut input,
                    &mut tainted_by_untrusted,
                    &mut untrusted_sources,
                    &trace,
                )? {
                    continue;
                }
                let Some(grounding_warnings) = finish_or_retry_grounding(
                    self.store.as_ref(),
                    &prepared,
                    has_bound_workspace,
                    turn,
                    &grounding_ledger,
                    config.strict_grounding,
                    &mut strict_grounding_retried,
                    &mut input,
                    &mut total_content,
                    &total_reasoning,
                    &partial_buf,
                    &trace,
                    sink.as_ref(),
                ) else {
                    continue;
                };
                if prepared.is_root_run() {
                    // M14 (Card 4.1): browsing space persists across replies; do NOT close on normal end.
                    maybe_run_post_turn_hooks(
                        self,
                        &conversation,
                        &config,
                        &prepared,
                        has_bound_workspace,
                        &sink,
                    )
                    .await;
                }
                let dur = reasoning_timer.finish();
                let outcome = self.finalize_completed_with_grounding(
                    &prepared,
                    &compiled,
                    total_content,
                    total_reasoning,
                    dur,
                    total_reported_usage,
                    grounding_warnings,
                    &trace,
                    tracked_sink.as_ref(),
                )?;
                maybe_schedule_post_turn_compaction(
                    defer_compaction_after_turn,
                    compiled
                        .budget
                        .total_context_tokens
                        .saturating_sub(reference_reserve),
                    &outcome.content,
                    PostTurnCompactionJob {
                        store: Arc::clone(&self.store),
                        model_client: Arc::clone(&self.model_client),
                        memory_store: self.memory_store.clone(),
                        registry: Arc::clone(&self.compacting_conversations),
                        config: config.clone(),
                        base_system_prompt: base_system.system_prompt.clone(),
                        prepared: prepared.clone(),
                        rolling_summary: conversation.rolling_summary.clone(),
                        reference_end_id: conversation.context_end_message_id.clone(),
                        mounted_palace_ids,
                        stored_outputs_count,
                        context_window: local_window,
                        calibration_factor,
                        window_is_estimated,
                        notice_sink: raw_sink,
                    },
                );
                return Ok(outcome);
            }

            reasoning_timer.on_content_or_tool_after_reasoning();

            // Record assistant tool-call turn in provider message history.
            input.extend(output.responses_output);

            if *prepared.cancel_rx.borrow() {
                let dur = reasoning_timer.finish();
                return self.finalize_cancelled(
                    &prepared,
                    &total_content,
                    &total_reasoning,
                    dur,
                    None,
                    &trace,
                    tracked_sink.as_ref(),
                );
            }

            let batch = self
                .execute_turn_tool_batch(
                    turn,
                    &output.tool_calls,
                    &mut loop_guard,
                    &prepared,
                    &mounted_palace_ids,
                    Arc::clone(&plugin_snapshot),
                    Arc::clone(&plugin_guard_policy),
                    Arc::clone(&grounding_ledger),
                    tainted_by_untrusted,
                    &untrusted_sources,
                    &trace,
                    Arc::clone(&sink),
                )
                .await;

            let (executed_calls, mut loop_limit_tail) = match batch {
                TurnBatchSchedule::Executed {
                    results,
                    batch_tainted,
                } => {
                    if batch_tainted {
                        tainted_by_untrusted = true;
                    }
                    (results, None)
                }
                TurnBatchSchedule::LoopLimit {
                    err,
                    exceeded_idx,
                    executed_prefix,
                } => (executed_prefix, Some((err, exceeded_idx))),
            };

            let mut need_tool_refresh = false;
            let mut screenshots: Vec<String> = Vec::new();
            for executed in executed_calls {
                let tc = executed.tc;
                let step = executed.step;
                let tool_elapsed_ms = executed.elapsed_ms;
                let tool_text = match executed.outcome {
                    Ok(ToolExecOutcome::Cancelled(cancel_detail)) => {
                        record_run_tool_state(
                            self.store.as_ref(),
                            &prepared.run_id,
                            &tc.name,
                            "cancelled",
                        );
                        let dur = reasoning_timer.finish();
                        return self.finalize_cancelled(
                            &prepared,
                            &total_content,
                            &total_reasoning,
                            dur,
                            cancel_detail.as_deref(),
                            &trace,
                            tracked_sink.as_ref(),
                        );
                    }
                    Ok(ToolExecOutcome::HandedOff(info)) => {
                        trace.record(
                            RunPhase::Completed,
                            turn,
                            0,
                            step,
                            "browser_handed_off",
                            None,
                            format!("space_id={} reason={}", info.space_id, info.reason),
                        );
                        if total_content.trim().is_empty() {
                            total_content = info.instructions;
                        } else {
                            total_content.push_str("\n\n");
                            total_content.push_str(&info.instructions);
                        }
                        let dur = reasoning_timer.finish();
                        return self.finalize_completed(
                            &prepared,
                            &compiled,
                            total_content,
                            total_reasoning,
                            dur,
                            total_reported_usage,
                            &trace,
                            tracked_sink.as_ref(),
                        );
                    }
                    Ok(ToolExecOutcome::PlanSubmitted(plan_md)) => {
                        record_run_tool_state(
                            self.store.as_ref(),
                            &prepared.run_id,
                            &tc.name,
                            "completed",
                        );
                        trace.record(
                            RunPhase::Completed,
                            turn,
                            0,
                            step,
                            "plan_submitted",
                            None,
                            format!("tool={}", tc.name),
                        );
                        append_plan_markdown(&mut total_content, plan_md);
                        let dur = reasoning_timer.finish();
                        return self.finalize_completed(
                            &prepared,
                            &compiled,
                            total_content,
                            total_reasoning,
                            dur,
                            total_reported_usage,
                            &trace,
                            tracked_sink.as_ref(),
                        );
                    }
                    Ok(ToolExecOutcome::CapabilityGranted {
                        capability,
                        reason,
                        payload,
                    }) => {
                        trace.record(
                            RunPhase::ExecutingTool,
                            turn,
                            0,
                            step,
                            "capability_requested",
                            None,
                            format!("capability={capability:?} granted=true reason={reason}"),
                        );
                        need_tool_refresh = true;
                        payload
                    }
                    Ok(ToolExecOutcome::Screenshot {
                        output: shot_output,
                        image_data_url,
                        digest,
                    }) => {
                        record_run_tool_state(
                            self.store.as_ref(),
                            &prepared.run_id,
                            &tc.name,
                            "completed",
                        );
                        trace.record(
                            RunPhase::ExecutingTool,
                            turn,
                            0,
                            step,
                            "tool_done",
                            None,
                            format!("tool={} duration_ms={tool_elapsed_ms}", tc.name),
                        );
                        if let Err(limit) = loop_guard.record_screenshot(digest) {
                            loop_limit_tail.get_or_insert((limit, output.tool_calls.len()));
                        }
                        screenshots.push(image_data_url);
                        shot_output
                    }
                    Ok(ToolExecOutcome::Output(raw)) => {
                        record_run_tool_state(
                            self.store.as_ref(),
                            &prepared.run_id,
                            &tc.name,
                            "completed",
                        );
                        record_tool_untrusted_if_needed(
                            &self.untrusted_corpus,
                            &prepared.conversation_id,
                            &tc.name,
                            &raw,
                            &mut untrusted_sources,
                        );
                        trace.record(
                            RunPhase::ExecutingTool,
                            turn,
                            0,
                            step,
                            "tool_done",
                            None,
                            format!("tool={} duration_ms={tool_elapsed_ms}", tc.name),
                        );
                        raw
                    }
                    Err(err @ AppError::ApprovalRejected(_)) => {
                        self.persist_partial_output(
                            &prepared.run_id,
                            &prepared.assistant_message_id,
                            &total_content,
                            &total_reasoning,
                            "approval_rejected",
                        );
                        trace.record(
                            RunPhase::Failed,
                            turn,
                            0,
                            step,
                            "approval_rejected",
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
                    Err(err) => {
                        record_run_tool_state(
                            self.store.as_ref(),
                            &prepared.run_id,
                            &tc.name,
                            "failed",
                        );
                        trace.record(
                            RunPhase::ExecutingTool,
                            turn,
                            0,
                            step,
                            "tool_error",
                            Some(err.code()),
                            format!("tool={} error={}", tc.name, err.detail()),
                        );
                        log_app_error(
                            &prepared.run_id,
                            &prepared.conversation_id,
                            "tool_exec_error",
                            &err,
                        );
                        format!("Tool '{}' failed: {}", tc.name, err)
                    }
                };

                input.push(json!({ "type": "function_call_output", "call_id": tc.id, "output": tool_text }));
            }
            for image in screenshots {
                shown_images.push(input.len());
                input.push(json!({"role": "user", "content": [{"type": "input_image", "image_url": image}]}));
            }

            if let Some((loop_err, exceeded_idx)) = loop_limit_tail {
                return self
                    .run_loop_limit_wrap_up(
                        loop_err,
                        turn,
                        loop_guard.step,
                        &config,
                        &compiled,
                        &mut input,
                        &output.tool_calls[exceeded_idx..],
                        total_content,
                        total_reasoning,
                        total_reported_usage,
                        &mut prepared,
                        &mut reasoning_timer,
                        &partial_buf,
                        has_bound_workspace,
                        &grounding_ledger,
                        &trace,
                        tracked_sink.as_ref(),
                    )
                    .await;
            }

            if need_tool_refresh {
                tools = refresh_response_tools(
                    self.store.as_ref(),
                    self.browser.as_ref(),
                    self.computer.as_deref(),
                    self.ssh.as_ref(),
                    &prepared,
                    &conversation,
                    preset.as_ref(),
                    has_offloaded_refs,
                    &mounted_palace_ids,
                    self.memory_store.is_some(),
                    allow_delegate,
                    self.plugin_host.is_some(),
                    plugin_snapshot.as_ref(),
                )
                .await;
                if let Some(turn) = &prepared.bot_turn {
                    turn.filter_tools(&mut tools);
                }
            }

            let _injected = drain_injected_into_messages(
                self,
                sink.as_ref(),
                &mut prepared,
                turn,
                None,
                &mut input,
                &mut tainted_by_untrusted,
                &mut untrusted_sources,
                &trace,
            )?;
        }
    }
}
