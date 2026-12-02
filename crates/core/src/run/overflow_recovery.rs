//! Context overflow recovery of a root run (CTX-OVF-01, ADR-018 F): when the gateway refuses a
//! request as larger than the model's window before any output, the run compacts once and
//! retries once; a second overflow, or one it cannot compact away, ends the run with a clear
//! error. A compaction of this reply that failed earlier does not skip the overflow's own.
//! The turn's desktop screenshots stay in the retry, since the refused request was never seen.
//! A step that succeeds in between makes the next overflow a fresh one (pi resets
//! `_overflowRecoveryAttempted` after every reply that did not end in an error).
//!
//! Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License.
//! (The overflow case of `_checkCompaction`, `_overflowRecoveryAttempted` and
//! `_omitRecoveryAttempt` in `packages/coding-agent/src/core/agent-session.ts`.)
//!
//! pi omits the failed attempt (its assistant message and tool results) with a context edit
//! before compacting, and writes nothing on the second failure. Here the failed attempt is never
//! stored: noexp writes a run's reply only when the run ends, the overflow is recovered only
//! when the attempt produced no output, and the retry is built without it. So no edit is needed
//! before the retry, and on the final failure the reply keeps, in the history and in the
//! context, the text of the steps that succeeded, as pi keeps them.

use serde_json::Value;

use kernel::{AppError, AppResult, ErrorClass, EventSink, GlobalConfig, RunPhase};

use crate::prompt::compiler::CompiledPrompt;
use crate::run::agent_loop::PromptSources;
use crate::run::events::{emit_app_error, RunTraceRecorder};
use crate::run::run_compaction::RunCompaction;
use crate::run::runner::{PreparedRun, RunEngine};
use crate::run::streaming::report_stream_failure;

/// pi's wording when the one compact-and-retry did not help.
const RECOVERY_FAILED: &str = "Context overflow recovery failed after one compact-and-retry attempt. Try reducing context or switching to a larger-context model.";

/// What the agent loop does after an overflow it was handed.
pub(super) enum OverflowRecovery {
    /// The context was compacted and the prompt compiled again: send the request once more.
    Retry,
    Cancelled,
}

/// The run's state an overflow recovery reads and changes.
pub(super) struct OverflowState<'s, 'a> {
    pub sources: &'s PromptSources<'a>,
    pub config: &'s GlobalConfig,
    pub prompt_len: &'s mut usize,
    pub input: &'s mut Vec<Value>,
    pub shown_images: &'s mut [usize],
    pub compiled: &'s mut CompiledPrompt,
    pub mounted_palace_ids: &'s [String],
    /// Set when this run compacted for an overflow; cleared by the next step that succeeds, so
    /// each overflow is retried only once.
    pub overflow_retried: &'s mut bool,
    /// Set when the overflow's compaction did not reduce the context, so the check after a tool
    /// batch does not try again in this run.
    pub compaction_failed: &'s mut bool,
}

impl RunEngine {
    /// Handles `overflow`, an overflow the streaming loop returned unreported. `Err` is the run's
    /// final error, already shown to the user.
    pub(super) async fn recover_from_overflow(
        &self,
        overflow: AppError,
        state: OverflowState<'_, '_>,
        prepared: &mut PreparedRun,
        turn: u32,
        trace: &RunTraceRecorder<'_>,
        sink: &dyn EventSink,
    ) -> AppResult<OverflowRecovery> {
        if !state.config.compaction.enabled {
            // pi: with automatic compaction off nothing recovers; the gateway's overflow stands.
            tracing::warn!(
                code = kernel::CONTEXT_OVERFLOW_CODE,
                run_id = %prepared.run_id,
                "Context overflow with automatic compaction off; not retrying"
            );
            report_stream_failure(
                trace,
                sink,
                prepared,
                turn,
                0,
                &overflow,
                ErrorClass::UserFixable,
                0,
            );
            return Err(overflow);
        }
        // pi gates the overflow compaction only on `enabled` and on the one attempt per
        // overflow: an earlier failed compaction of this reply does not skip it, since the
        // context may have changed since.
        let reason = if *state.overflow_retried {
            RECOVERY_FAILED.to_string()
        } else {
            *state.overflow_retried = true;
            let notice = AppError::coded(
                "CTX-019",
                ErrorClass::Transient,
                format!("The request was larger than the model's context window ({overflow}); compacting the conversation and retrying once."),
            )
            .with_module(module_path!());
            tracing::warn!(
                code = "CTX-019",
                run_id = %prepared.run_id,
                conversation_id = %prepared.conversation_id,
                "Context overflow before any output; compacting once and retrying once"
            );
            trace.record(
                RunPhase::CompilingPrompt,
                turn,
                0,
                0,
                "context_overflow_retry",
                Some("CTX-019"),
                notice.to_string(),
            );
            emit_app_error(sink, prepared, &notice, notice.class(), None, false);
            let compacted = self
                .compact_run_context(
                    kernel::CompactionReason::Overflow,
                    state.sources,
                    state.config,
                    prepared,
                    state.prompt_len,
                    state.input,
                    state.shown_images,
                    state.compiled,
                    state.mounted_palace_ids,
                    turn,
                    trace,
                    sink,
                )
                .await?;
            match compacted {
                RunCompaction::Compacted => return Ok(OverflowRecovery::Retry),
                RunCompaction::Cancelled => return Ok(OverflowRecovery::Cancelled),
                RunCompaction::NotReduced(warning) => {
                    *state.compaction_failed = true;
                    format!("Context overflow recovery failed: {warning}")
                }
            }
        };
        let failure =
            AppError::coded("CTX-020", ErrorClass::UserFixable, reason).with_module(module_path!());
        tracing::warn!(
            code = "CTX-020",
            run_id = %prepared.run_id,
            conversation_id = %prepared.conversation_id,
            overflow = %overflow,
            "Context overflow recovery failed"
        );
        report_stream_failure(
            trace,
            sink,
            prepared,
            turn,
            0,
            &failure,
            ErrorClass::UserFixable,
            0,
        );
        Err(failure)
    }
}
