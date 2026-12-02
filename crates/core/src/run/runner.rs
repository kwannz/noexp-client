//! Main run path (M12 #3): `dispatch.rs` -> `prepare.rs` -> `runner.rs` (the engine, the
//! active-run guard and panic recovery) -> `turn_loop.rs` (the turn loop).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::watch;
use tracing::Instrument;

use kernel::{
    run_span, AppError, AppResult, BrowserDriver, ComputerDriver, EventSink, MemoryStore,
    ModelClient, PluginHost, ReasoningEffort, RunPhase, Store, TokenUsage, WorkspaceHost,
};

use crate::guard::AskGate;
use crate::run::background_cmd::BackgroundCommandManager;
use crate::run::compaction_notice::CompactionInFlightRegistry;
use crate::run::concurrency::{
    AdaptiveConcurrency, KeyedResourceLocks, DEFAULT_SUB_RUN_CONCURRENCY,
};
use crate::run::delegate_port::DelegateExecutor;
use crate::run::events::{
    emit_terminal_failure_if_missing, log_app_error, RunIdentity, RunTraceRecorder,
    TerminalTrackingSink,
};
use crate::run::finalize::{CatchUnwindFuture, PartialOutputBuffer};
use crate::run::inject::InjectRegistry;
use crate::run::limits::{DEFAULT_RETRY_BASE_BACKOFF, DEFAULT_RUN_MAX_DURATION};
use crate::run::memory_recall::{clear_untrusted_snippets, UntrustedCorpusRegistry};
use crate::run::settling_runs::SettlingRootRuns;
use crate::run::sub_run_resources::RunResourceRegistry;
use crate::run::usage_tracker::ConversationUsageTracker;
use crate::run::workspace_hooks::RunLedgerRegistry;
use crate::tools::computer_control::ComputerControl;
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
    /// The context epoch the prompt was compiled from, set once the prompt is compiled for a run
    /// that sends the conversation's context (CTX-ACCT-01). Each request's usage is stamped with
    /// it, so an edit made while the request streams leaves that usage stale. `None` until then,
    /// and for runs whose requests do not send the conversation's context.
    pub(crate) context_epoch: Option<i64>,
}

impl PreparedRun {
    /// Returns true for top-level user runs (`parent_run_id.is_none()`).
    /// Sub-runs MUST NOT call `finish_space` on parent conversation browser spaces (Section 6.7 L494).
    pub fn is_root_run(&self) -> bool {
        self.parent_run_id.is_none()
    }

    /// Whether this run's requests send the conversation's context, so their usage measures it
    /// (CTX-ACCT-01). Sub-runs send a brief; a direct-delegation run's one request sends the
    /// delegate cards.
    pub fn sends_conversation_context(&self) -> bool {
        self.is_root_run() && self.direct_delegations.is_empty()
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
    pub(crate) settling_runs: Arc<SettlingRootRuns>,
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
            settling_runs: Arc::new(SettlingRootRuns::default()),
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
        // Held past `on_root_run_terminal`: compacting by hand waits for it (CTX-UX-01).
        let _settling = is_root.then(|| self.settling_runs.enter(&prepared.conversation_id));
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
}
