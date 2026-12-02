//! Context overflow recovery of a root run (CTX-OVF-01, ADR-018 F): when the gateway refuses a
//! request as larger than the model's window before any output, the run compacts once and
//! retries once; a second overflow, or one it cannot compact away, ends the run with a clear
//! error, and the reply the run leaves behind is moved out of later requests by a context edit.
//!
//! Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License.
//! (The overflow case of `_checkCompaction`, `_overflowRecoveryAttempted` and
//! `_omitRecoveryAttempt` in `packages/coding-agent/src/core/agent-session.ts`.)
//!
//! Unlike pi, the failed attempt is not stored before the retry: noexp writes a reply to the
//! conversation only when the run ends, and an overflow before any output leaves nothing of the
//! attempt behind. The context edit is therefore made when the run ends on the overflow and its
//! reply (text from earlier steps of the run) is kept in the history.

use serde_json::Value;

use kernel::{AppError, AppResult, ErrorClass, EventSink, GlobalConfig, RunPhase};

use crate::prompt::compiler::CompiledPrompt;
use crate::run::agent_loop::{PromptSources, RunCompaction};
use crate::run::events::{emit_app_error, emit_error, RunTraceRecorder};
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
    /// Set once this run has compacted for an overflow; the run retries only once.
    pub overflow_retried: &'s mut bool,
    /// Set once an automatic compaction of this run failed.
    pub compaction_failed: &'s mut bool,
    /// The reply text and reasoning the run has so far, kept in the history if it ends here.
    pub content: &'s str,
    pub reasoning: &'s str,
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
        let reason = if *state.overflow_retried {
            RECOVERY_FAILED.to_string()
        } else if *state.compaction_failed {
            format!(
                "{RECOVERY_FAILED} An earlier compaction in this reply did not reduce the context."
            )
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
        if !state.content.trim().is_empty() || !state.reasoning.trim().is_empty() {
            if let Err(err) = self.store.omit_from_context(
                &prepared.conversation_id,
                &prepared.assistant_message_id,
                &prepared.run_id,
            ) {
                tracing::warn!(
                    code = "CTX-020",
                    run_id = %prepared.run_id,
                    error = %err,
                    "Could not move the overflowed reply out of the context"
                );
                emit_error(
                    sink,
                    prepared,
                    &format!("Could not leave this reply out of later requests ({err}); mute it to keep it out of the context."),
                    None,
                    false,
                );
            }
        }
        Err(failure)
    }
}
