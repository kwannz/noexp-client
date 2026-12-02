//! Isolated sub-run execution engine (Section 6.3 / 6.7 L494).
//!
//! A sub-run:
//! - Receives ONLY its task brief + specified role template & tool allowlist (NO parent chat history).
//! - Inherits the parent's `cancel_rx` for <1s cascading cancellation.
//! - Enforces its clamped `(max_steps, max_duration)` budget.
//! - Records every lifecycle event to `run_trace` with `parent_run_id` and `role`.
//! - NEVER invokes `finish_space` on parent conversation browser spaces (Section 6.7 L494).
//! - NEVER overwrites the parent assistant message node in SQLite.

use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use tokio::sync::watch;
use tracing::Instrument;

use kernel::{run_span, AppError, AppResult, CustomRoleConfig, EventSink, RunPhase};

use crate::run::finalize::CatchUnwindFuture;
use crate::run::runner::{ActiveRunGuard, RunEngine};
use crate::run::sub_run_resources::{
    acquire_sub_run_slot, emit_sub_phase, release_sub_run_page, AbortOnDrop, OwnedPageHandle,
    SubRunForwardingSink,
};
use crate::run::sub_run_worktree::{
    apply_worktree_merge_outcome, finalize_sub_run_worktree, prepare_sub_run_worktree,
    OwnedWorktreeHandle,
};
use crate::tools::delegate::BuiltInRole;

/// Isolated sub-run specification constructed by Layer 3 `orchestrate`.
/// Role template & tool allowlist come strictly from canonical `BuiltInRole` (Rule 5).
#[derive(Clone)]
pub struct SubRunSpec {
    pub run_id: String,
    pub parent_run_id: String,
    pub conversation_id: String,
    pub role: BuiltInRole,
    pub custom_role: Option<CustomRoleConfig>,
    pub task_brief: String,
    pub model_id: String,
    pub enable_thinking: bool,
    pub enable_browser: bool,
    pub parent_tainted_by_untrusted: bool,
    pub max_steps: u32,
    pub max_duration: Duration,
    pub cancel_rx: watch::Receiver<bool>,
}

/// Result of an isolated sub-run returned to the Layer 3 `DelegateExecutor`.
#[derive(Debug)]
pub struct SubRunOutcome {
    pub run_id: String,
    pub role: BuiltInRole,
    pub content: String,
    pub cancelled: bool,
    /// Verifiable `StoredOutput` / stored output reference IDs produced during this sub-run.
    pub produced_refs: Vec<String>,
    pub merge_conflict_files: Vec<String>,
    pub owned_worktree: Option<OwnedWorktreeHandle>,
    pub tool_calls_executed: u32,
    /// Usage exactly as the gateway reported it; `None` fields were not reported.
    pub reported_usage: kernel::GatewayReportedUsage,
    pub duration_ms: u64,
}

impl SubRunOutcome {
    pub(super) fn finished(
        run_id: String,
        role: BuiltInRole,
        content: String,
        cancelled: bool,
        produced_refs: Vec<String>,
        tool_calls_executed: u32,
        started: Instant,
    ) -> Self {
        Self {
            run_id,
            role,
            content,
            cancelled,
            produced_refs,
            merge_conflict_files: Vec::new(),
            owned_worktree: None,
            tool_calls_executed,
            reported_usage: kernel::GatewayReportedUsage::default(),
            duration_ms: started.elapsed().as_millis() as u64,
        }
    }
    pub(super) fn with_usage(mut self, usage: kernel::GatewayReportedUsage) -> Self {
        self.reported_usage = usage;
        self
    }
}

impl RunEngine {
    /// Executes an isolated sub-run without parent conversation history and without touching
    /// parent browser lifecycle (`finish_space`) or parent assistant messages.
    pub async fn execute_sub_run(
        &self,
        spec: SubRunSpec,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<SubRunOutcome> {
        self.execute_sub_run_with_worktree_control(spec, sink, false, None)
            .await
    }

    /// Executes an isolated sub-run with explicit worktree lifecycle control (R2):
    /// - When `defer_worktree_finalize == true` (used by `DefaultDelegateExecutor`), a completed
    ///   non-cancelled worker returns its `OwnedWorktreeHandle` on `SubRunOutcome.owned_worktree`
    ///   without merging into the parent repo yet, allowing `Verifier` to inspect it before
    ///   accepting/merging or discarding.
    /// - When `external_worktree_override == Some(path)` (used by `Verifier`), tools inspect the
    ///   worker's isolated worktree while the parent repository remains untouched.
    pub(crate) async fn execute_sub_run_with_worktree_control(
        &self,
        mut spec: SubRunSpec,
        sink: Arc<dyn EventSink>,
        defer_worktree_finalize: bool,
        external_worktree_override: Option<PathBuf>,
    ) -> AppResult<SubRunOutcome> {
        let started = Instant::now();
        let role_display: String = spec
            .custom_role
            .as_ref()
            .map(|c| c.name.clone())
            .unwrap_or_else(|| spec.role.display_name().to_string());
        let run_id = spec.run_id.clone();
        let conversation_id = spec.conversation_id.clone();

        // Register sub-run in `active_runs` so `runner.cancel_run(&sub_run_id)` cancels it in <1s.
        let own_cancel_rx = self.register_run(&run_id)?;
        let _active_guard = ActiveRunGuard {
            active_runs: Arc::clone(&self.active_runs),
            run_id: run_id.clone(),
        };
        let parent_cancel_rx = spec.cancel_rx.clone();
        let initially_cancelled = *parent_cancel_rx.borrow() || *own_cancel_rx.borrow();
        let (merged_tx, merged_rx) = watch::channel(initially_cancelled);
        let _cancel_bridge = AbortOnDrop(tokio::spawn(async move {
            let mut p_rx = parent_cancel_rx;
            let mut o_rx = own_cancel_rx;
            loop {
                if *p_rx.borrow() || *o_rx.borrow() {
                    let _sent = merged_tx.send(true);
                    break;
                }
                tokio::select! {
                    res = p_rx.changed() => {
                        if res.is_err() || *p_rx.borrow() {
                            let _sent = merged_tx.send(true);
                            break;
                        }
                    }
                    res = o_rx.changed() => {
                        if res.is_err() || *o_rx.borrow() {
                            let _sent = merged_tx.send(true);
                            break;
                        }
                    }
                }
            }
        }));
        spec.cancel_rx = merged_rx;

        // Sub-runs use a forwarding sink that suppresses streaming deltas while forwarding
        // approvals, phase lifecycle (for BackgroundTaskKind::SubAgent), and space updates.
        let sub_sink: Arc<dyn EventSink> = Arc::new(SubRunForwardingSink {
            inner: Arc::clone(&sink),
        });
        emit_sub_phase(
            sub_sink.as_ref(),
            &run_id,
            &conversation_id,
            RunPhase::CompilingPrompt,
            Some(format!("Sub-agent ({role_display}) started")),
        );

        // Acquire a dedicated sub-run slot (separate from tool-call slots) to avoid parent/child deadlock.
        let _sub_run_permit =
            match acquire_sub_run_slot(&self.sub_run_slots, &mut spec.cancel_rx).await? {
                Some(permit) => permit,
                None => {
                    emit_sub_phase(
                        sub_sink.as_ref(),
                        &run_id,
                        &conversation_id,
                        RunPhase::Cancelled,
                        Some(format!(
                            "Sub-agent ({role_display}) cancelled while waiting for slot"
                        )),
                    );
                    return Ok(SubRunOutcome::finished(
                        run_id,
                        spec.role,
                        String::new(),
                        true,
                        Vec::new(),
                        0,
                        started,
                    ));
                }
            };

        let custom_allow_ref: Option<Vec<String>> =
            spec.custom_role.as_ref().map(|c| c.allowed_tools.clone());
        let owned_worktree = if external_worktree_override.is_some() {
            None
        } else {
            prepare_sub_run_worktree(
                self.store.as_ref(),
                self.workspace_host.as_deref(),
                self.data_dir.as_deref(),
                &self.resource_locks,
                &self.resources,
                &run_id,
                &conversation_id,
                spec.role,
                custom_allow_ref.as_deref(),
                sub_sink.as_ref(),
            )
            .await?
        };
        let wt_override: Option<PathBuf> = external_worktree_override.or_else(|| {
            owned_worktree
                .as_ref()
                .map(|h| h.worktree_path().to_path_buf())
        });

        let owned_page_slot: Arc<StdMutex<Option<OwnedPageHandle>>> = Arc::new(StdMutex::new(None));
        let span = run_span(&run_id, Some(&spec.parent_run_id), &conversation_id);
        let guarded = CatchUnwindFuture::new(
            self.execute_sub_run_inner(
                spec,
                Arc::clone(&sub_sink),
                Arc::clone(&owned_page_slot),
                wt_override,
                started,
            )
            .instrument(span),
        )
        .await;
        let mut res = match guarded {
            Ok(inner) => inner,
            Err(panic_msg) => Err(AppError::bug(
                "RUN-901",
                format!("Sub-run panicked without affecting sibling runs: {panic_msg}"),
                file!(),
                line!(),
            )
            .with_run_id(&run_id)),
        };

        // Deterministically close the sub-run's owned browser page first.
        let taken_page = match owned_page_slot.lock() {
            Ok(mut g) => g.take(),
            Err(poisoned) => poisoned.into_inner().take(),
        };
        if let Some(handle) = taken_page {
            release_sub_run_page(handle, self.browser.as_ref(), &self.resources).await;
        }

        // R2: When `defer_worktree_finalize` is set on a non-cancelled completed worker, hand
        // ownership of the worktree to `DefaultDelegateExecutor` so Verifier inspects it before
        // merge/discard. Otherwise finalize immediately and assert owned_resources(run_id) == 0.
        let mut deferred_wt_handed_off = false;
        if let Some(wt_handle) = owned_worktree {
            if defer_worktree_finalize && matches!(&res, Ok(out) if !out.cancelled) {
                if let Ok(ref mut out) = res {
                    out.owned_worktree = Some(wt_handle);
                    deferred_wt_handed_off = true;
                }
            } else {
                let accepted =
                    !defer_worktree_finalize && matches!(&res, Ok(out) if !out.cancelled);
                if let Some(merge_outcome) = finalize_sub_run_worktree(
                    wt_handle,
                    accepted,
                    self.workspace_host.as_deref(),
                    &self.resource_locks,
                    &self.resources,
                )
                .await
                {
                    if let Ok(ref mut out) = res {
                        apply_worktree_merge_outcome(
                            merge_outcome,
                            &mut out.content,
                            &mut out.merge_conflict_files,
                        );
                    }
                }
            }
        }
        if !deferred_wt_handed_off {
            let _leaked = self
                .resources
                .assert_and_cleanup_run_resources(
                    &run_id,
                    self.browser.as_ref(),
                    self.workspace_host.as_deref(),
                )
                .await;
        }
        let held_at_exit = self.resource_locks.held_locks_count(&run_id);
        if held_at_exit > 0 {
            tracing::error!(
                module = "RUN",
                code = "RUN-079",
                run_id = %run_id,
                held_at_exit,
                "Sub-run exited while still holding resource locks"
            );
        }

        match &res {
            Ok(out) if out.cancelled => emit_sub_phase(
                sub_sink.as_ref(),
                &run_id,
                &conversation_id,
                RunPhase::Cancelled,
                Some(format!("Sub-agent ({role_display}) cancelled")),
            ),
            Ok(out) => emit_sub_phase(
                sub_sink.as_ref(),
                &run_id,
                &conversation_id,
                RunPhase::Completed,
                Some(format!(
                    "Sub-agent ({role_display}) completed ({} tool calls)",
                    out.tool_calls_executed
                )),
            ),
            Err(err) => emit_sub_phase(
                sub_sink.as_ref(),
                &run_id,
                &conversation_id,
                RunPhase::Failed,
                Some(format!("Sub-agent ({role_display}) failed: {err}")),
            ),
        }
        res
    }
}
