//! Pre-request first-token latency stage timing instrumentation (M13 / L1).
//! Records measured wall durations through the completed pre-turn checkpoint into `run_trace`.
//! Concurrent context stages overlap; their durations must not be added to get the total.

use std::time::Instant;

use kernel::RunPhase;

use crate::run::events::RunTraceRecorder;

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct PreRequestTimings {
    pub spawn_defer_ms: f64,
    pub read_history_ms: f64,
    pub compaction_check_ms: f64,
    pub memory_recall_ms: f64,
    pub workspace_context_ms: f64,
    pub tool_probe_ms: f64,
    pub prompt_compile_ms: f64,
    pub checkpoint_ms: f64,
    pub pre_request_total_ms: f64,
}

impl PreRequestTimings {
    pub(crate) fn elapsed_ms(started_at: Instant) -> f64 {
        started_at.elapsed().as_secs_f64() * 1000.0
    }

    pub(crate) fn record_trace(&self, trace: &RunTraceRecorder<'_>) {
        trace.record(
            RunPhase::CompilingPrompt,
            0,
            0,
            0,
            "latency_breakdown",
            None,
            format!(
                "spawn_defer_ms={:.3} read_history_ms={:.3} compaction_check_ms={:.3} memory_recall_ms={:.3} workspace_context_ms={:.3} tool_probe_ms={:.3} prompt_compile_ms={:.3} checkpoint_ms={:.3} pre_request_total_ms={:.3}",
                self.spawn_defer_ms,
                self.read_history_ms,
                self.compaction_check_ms,
                self.memory_recall_ms,
                self.workspace_context_ms,
                self.tool_probe_ms,
                self.prompt_compile_ms,
                self.checkpoint_ms,
                self.pre_request_total_ms,
            ),
        );
    }
}
