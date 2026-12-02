//! A compaction inside a root run (CTX-TRIG-01): summarise older history now and compile the
//! prompt again with the run's own items after it (pi `_compactBeforeNextAssistantResponse`).
//! Split from `agent_loop.rs`, whose tool-batch check and overflow recovery call it.
//!
//! Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License.

use serde_json::Value;

use kernel::{
    estimate_response_items_tokens, AppResult, CompactionReason, EventSink, GlobalConfig, RunPhase,
};

use crate::context::compact_context;
use crate::prompt::compiler::{
    compile_prompt_with_base_system, compile_side_reference, CompiledPrompt,
};
use crate::run::agent_loop::PromptSources;
use crate::run::compaction_notice::CompactionNotice;
use crate::run::context_gather::COMPACTING_STATUS_DETAIL;
use crate::run::events::{emit_phase, RunTraceRecorder};
use crate::run::memory_recall::maybe_auto_distill_level4_after_compaction;
use crate::run::protocol_helpers::response_input;
use crate::run::runner::{PreparedRun, RunEngine};

/// How a compaction inside the run ended.
pub(super) enum RunCompaction {
    /// Older history was summarised and the prompt compiled again.
    Compacted,
    Cancelled,
    /// Nothing was summarised; the warning says why.
    NotReduced(String),
}

impl RunEngine {
    /// Summarises older history now and compiles the prompt again, keeping this run's own items
    /// after it (CTX-TRIG-01). The check after a tool batch and the overflow recovery
    /// (CTX-OVF-01) both compact through here; `reason` names which in `compaction:start` and
    /// `compaction:end` (CTX-UX-01), and after an overflow a compacted end says the request is
    /// sent again.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn compact_run_context(
        &self,
        reason: CompactionReason,
        sources: &PromptSources<'_>,
        config: &GlobalConfig,
        prepared: &mut PreparedRun,
        prompt_len: &mut usize,
        input: &mut Vec<Value>,
        shown_images: &mut [usize],
        compiled: &mut CompiledPrompt,
        mounted_palace_ids: &[String],
        turn: u32,
        trace: &RunTraceRecorder<'_>,
        sink: &dyn EventSink,
    ) -> AppResult<RunCompaction> {
        let in_run_tokens = estimate_response_items_tokens(&input[*prompt_len..]);
        emit_phase(
            sink,
            prepared,
            RunPhase::CompilingPrompt,
            Some(COMPACTING_STATUS_DETAIL.to_string()),
        );
        let read_epoch = self.store.context_epoch(&prepared.conversation_id)?;
        let mut cancel_rx = prepared.cancel_rx.clone();
        let notice = CompactionNotice::start(
            self.store.as_ref(),
            sink,
            &prepared.conversation_id,
            Some(&prepared.run_id),
            reason,
            reason == CompactionReason::Overflow,
        );
        let result = compact_context(
            self.store.as_ref(),
            self.model_client.as_ref(),
            config,
            &crate::tools::registry::SUMMARY_FILE_TOOLS,
            &sources.base_system.system_prompt,
            &prepared.conversation_id,
            sources.history_nodes,
            sources.stored_outputs_count,
            sources.local_window,
            sources.window_is_estimated,
            in_run_tokens,
            sources.unsent,
            &mut cancel_rx,
        )
        .await;
        notice.end_with_report(result.as_ref());
        let report = result?;
        if report.cancelled {
            return Ok(RunCompaction::Cancelled);
        }
        if let Some(warning) = report.warning {
            return Ok(RunCompaction::NotReduced(warning));
        }
        let saved: u32 = report
            .segments_created
            .iter()
            .fold(0_u32, |acc, s| acc.saturating_add(s.saved_tokens));
        trace.record(
            RunPhase::CompilingPrompt,
            turn,
            0,
            0,
            "context_compacted_after_tools",
            None,
            format!(
                "segments={} saved_tokens={saved}",
                report.segments_created.len()
            ),
        );
        maybe_auto_distill_level4_after_compaction(
            mounted_palace_ids,
            self.memory_store.as_ref(),
            sources.history_nodes,
            &report.summarized_message_ids,
            prepared,
            trace,
            sink,
        )
        .await;
        let segments = self
            .store
            .list_compaction_segments(&prepared.conversation_id)?;
        let reported = sources.unsent.anchors(
            self.store.reported_context(&prepared.conversation_id)?,
            sources.prompt_nodes,
        );
        prepared.context_epoch =
            self.compiled_context_epoch(prepared, read_epoch, report.segments_created.len())?;
        *compiled = compile_prompt_with_base_system(
            sources.base_system,
            compile_side_reference(sources.reference_nodes),
            sources.prompt_nodes,
            &segments,
            sources.recalled_memories,
            sources.project_context_block,
            sources.stored_outputs_count,
            sources.context_window,
            sources.window_is_estimated,
            &reported,
            sources.run_items,
        );
        let own_items = input.split_off(*prompt_len);
        *input = response_input(compiled);
        let new_len = input.len();
        for index in shown_images.iter_mut() {
            *index = *index - *prompt_len + new_len;
        }
        *prompt_len = new_len;
        input.extend(own_items);
        Ok(RunCompaction::Compacted)
    }
}
