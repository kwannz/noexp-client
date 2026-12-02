//! Parallel pre-request context gathering (Card 3.3 / M13 #3).
//!
//! Runs the four independent pre-request stages concurrently via `tokio::join!`:
//!   1. Memory palace recall (L5)       — timeout `MEMORY_RECALL_TIMEOUT`
//!   2. Workspace / Git project context — timeout `WORKSPACE_CONTEXT_TIMEOUT`
//!   3. Available tool capability probe — timeout `TOOL_PROBE_TIMEOUT`
//!   4. Context compaction check        — timeout `COMPACTION_CHECK_TIMEOUT`
//!
//! Invariant (Card 3 / E0): every parallel branch has an explicit named timeout.
//! On timeout, nothing is silently omitted: the omission is logged with a coded
//! warning (`RUN-061`..`RUN-064`), recorded in `run_trace`, and surfaced to the
//! user with an explicit non-terminal notice ("这次没带上").

use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::watch;

use kernel::{
    AppResult, BrowserDriver, CompactionReason, CompactionSegment, Conversation, EventSink,
    GlobalConfig, MemorySearchHit, MemoryStore, MessageNode, ModelClient, RunErrorPayload,
    RunEvent, RunPhase, Skill, Store, WorkspaceHost,
};

use crate::context::{assess_compaction_need, compact_context, CompactionReport, UnsentRunItems};
use crate::run::compaction_notice::{
    claim_compaction, CompactionClaim, CompactionInFlightRegistry, CompactionNotice,
};
use crate::run::events::{emit_error, emit_phase, RunTraceRecorder};
use crate::run::latency::PreRequestTimings;
use crate::run::memory_recall::{
    compute_active_tool_flags, maybe_auto_distill_level4_after_compaction,
    recall_l5_memories_for_turn,
};
use crate::run::runner::PreparedRun;
use crate::run::workspace_hooks::{
    load_project_context_for_conversation, resolve_active_workspace_dir,
};
use crate::tools::spec::ActiveToolFlags;
use crate::tools::SshManager;

pub(crate) const COMPACTING_STATUS_DETAIL: &str = "正在整理上下文";

pub(crate) const MEMORY_RECALL_TIMEOUT: Duration = Duration::from_millis(1_500);
pub(crate) const WORKSPACE_CONTEXT_TIMEOUT: Duration = Duration::from_millis(2_000);
pub(crate) const TOOL_PROBE_TIMEOUT: Duration = Duration::from_millis(1_500);
pub(crate) const COMPACTION_CHECK_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy)]
pub(crate) struct PreRequestTimeouts {
    pub memory_recall: Duration,
    pub workspace_context: Duration,
    pub tool_probe: Duration,
    pub compaction_check: Duration,
}

impl Default for PreRequestTimeouts {
    fn default() -> Self {
        Self {
            memory_recall: MEMORY_RECALL_TIMEOUT,
            workspace_context: WORKSPACE_CONTEXT_TIMEOUT,
            tool_probe: TOOL_PROBE_TIMEOUT,
            compaction_check: COMPACTION_CHECK_TIMEOUT,
        }
    }
}

pub(crate) struct PreRequestContextBundle {
    pub segments: Vec<CompactionSegment>,
    pub compact_report: CompactionReport,
    pub recalled_memories: Vec<MemorySearchHit>,
    pub project_context_block: Option<String>,
    pub has_bound_workspace: bool,
    pub tool_flags: ActiveToolFlags,
    pub memory_recall_ms: f64,
    pub workspace_context_ms: f64,
    pub tool_probe_ms: f64,
    pub compaction_check_ms: f64,
    pub omission_notices: Vec<String>,
}

pub(crate) struct GatherContextInput<'a> {
    pub store: &'a dyn Store,
    pub model_client: &'a dyn ModelClient,
    pub browser: &'a dyn BrowserDriver,
    pub ssh: &'a SshManager,
    pub memory_store: Option<&'a Arc<dyn MemoryStore>>,
    pub workspace_host: Option<&'a dyn WorkspaceHost>,
    pub config: &'a GlobalConfig,
    pub preset: Option<&'a Skill>,
    pub conversation: &'a Conversation,
    pub prepared: &'a PreparedRun,
    pub base_system_prompt: &'a str,
    pub history_nodes: &'a [MessageNode],
    /// The history replies whose run items this request does not send (CTX-ITEMS-01).
    pub unsent: &'a UnsentRunItems,
    pub mounted_palace_ids: &'a [String],
    pub stored_outputs_count: usize,
    pub context_window: u32,
    pub window_is_estimated: bool,
    pub cancel_rx: watch::Receiver<bool>,
    pub trace: &'a RunTraceRecorder<'a>,
    pub sink: &'a dyn EventSink,
}

fn emit_omission_notice(
    code: &'static str,
    trace_event: &'static str,
    notice: String,
    prepared: &PreparedRun,
    trace: &RunTraceRecorder<'_>,
    sink: &dyn EventSink,
    omission_notices: &mut Vec<String>,
) {
    tracing::warn!(
        code = code,
        run_id = %prepared.run_id,
        conversation_id = %prepared.conversation_id,
        notice = %notice,
        "Pre-request context branch timed out; explicitly marking as omitted"
    );
    trace.record(
        RunPhase::CompilingPrompt,
        0,
        0,
        0,
        trace_event,
        Some(code),
        notice.clone(),
    );
    emit_error(sink, prepared, &notice, None, false);
    omission_notices.push(notice);
}

pub(crate) async fn gather_pre_request_context(
    input: GatherContextInput<'_>,
    timeouts: PreRequestTimeouts,
) -> AppResult<PreRequestContextBundle> {
    let has_bound_workspace = resolve_active_workspace_dir(input.conversation).is_some();
    let has_offloaded_refs = input.stored_outputs_count > 0;
    let has_memory_store = input.memory_store.is_some();
    let mut compact_cancel_rx = input.cancel_rx.clone();

    let memory_fut = async {
        let t0 = Instant::now();
        let res = tokio::time::timeout(
            timeouts.memory_recall,
            recall_l5_memories_for_turn(
                input.mounted_palace_ids,
                input.memory_store,
                input.store,
                input.conversation,
                input.history_nodes,
                input.trace,
            ),
        )
        .await;
        (res, PreRequestTimings::elapsed_ms(t0))
    };

    let workspace_fut = async {
        let t0 = Instant::now();
        let res = tokio::time::timeout(
            timeouts.workspace_context,
            load_project_context_for_conversation(input.conversation, input.workspace_host),
        )
        .await;
        (res, PreRequestTimings::elapsed_ms(t0))
    };

    let tool_probe_fut = async {
        let t0 = Instant::now();
        let res = tokio::time::timeout(
            timeouts.tool_probe,
            compute_active_tool_flags(
                input.store,
                input.browser,
                input.ssh,
                &input.prepared.conversation_id,
                input.preset,
                input.prepared.enable_browser,
                has_offloaded_refs,
                input.mounted_palace_ids,
                has_memory_store,
            ),
        )
        .await;
        (res, PreRequestTimings::elapsed_ms(t0))
    };

    // Only the check runs beside the other branches under the named timeout; a compaction it
    // calls for is a model summary that must finish before the prompt is compiled, so it runs
    // after them, cancellable by the user but not cut short by the check's timeout.
    let compaction_fut = async {
        let t0 = Instant::now();
        let res = tokio::time::timeout(timeouts.compaction_check, async {
            assess_compaction_need(
                input.store,
                input.base_system_prompt,
                &input.prepared.conversation_id,
                input.history_nodes,
                input.stored_outputs_count,
                input.context_window,
                input.window_is_estimated,
                &input.config.compaction,
                &input.prepared.model_id,
                input.unsent,
            )
        })
        .await;
        (res, PreRequestTimings::elapsed_ms(t0))
    };

    let (
        (memory_res, memory_recall_ms),
        (workspace_res, workspace_context_ms),
        (tool_res, tool_probe_ms),
        (compaction_res, compaction_check_ms),
    ) = tokio::join!(memory_fut, workspace_fut, tool_probe_fut, compaction_fut);

    let mut omission_notices = Vec::new();

    let recalled_memories = match memory_res {
        Ok(hits) => hits,
        Err(_) => {
            emit_omission_notice(
                "RUN-061",
                "memory_recall_timeout",
                format!(
                    "记忆检索超时（>{}ms），这次没带上记忆宫殿上下文",
                    timeouts.memory_recall.as_millis()
                ),
                input.prepared,
                input.trace,
                input.sink,
                &mut omission_notices,
            );
            Vec::new()
        }
    };

    let project_context_block = match workspace_res {
        Ok(block) => block,
        Err(_) => {
            emit_omission_notice(
                "RUN-062",
                "workspace_context_timeout",
                format!(
                    "工作区上下文读取超时（>{}ms），这次没带上工作区项目上下文",
                    timeouts.workspace_context.as_millis()
                ),
                input.prepared,
                input.trace,
                input.sink,
                &mut omission_notices,
            );
            None
        }
    };

    let tool_flags = match tool_res {
        Ok(flags) => flags,
        Err(_) => {
            emit_omission_notice(
                "RUN-063",
                "tool_probe_timeout",
                format!(
                    "可用工具探测超时（>{}ms），这次没带上浏览器/SSH 工具状态",
                    timeouts.tool_probe.as_millis()
                ),
                input.prepared,
                input.trace,
                input.sink,
                &mut omission_notices,
            );
            let has_mounted_palaces = has_memory_store && !input.mounted_palace_ids.is_empty();
            ActiveToolFlags {
                enable_browser: false,
                enable_ssh: false,
                has_offloaded_refs,
                has_mounted_palaces,
                has_writable_palace: has_mounted_palaces,
                allow_request_capability: false,
                allow_computer_requests: false,
            }
        }
    };

    let mut compaction_check_ms = compaction_check_ms;
    let (segments, compact_report) = match compaction_res {
        Ok(assessment) => {
            let assessment = assessment?;
            let mut segments = assessment.segments;
            if assessment.compact {
                let t0 = Instant::now();
                // CTX-TRIG-01 (pi `_compactBeforeNextAssistantResponse`): past the threshold the
                // context is compacted before this request is sent.
                input.trace.record(
                    RunPhase::CompilingPrompt,
                    0,
                    0,
                    0,
                    "compaction_threshold_before_request",
                    None,
                    format!(
                        "total_tokens={} threshold={} window={}",
                        assessment.budget.total_context_tokens,
                        input
                            .config
                            .compaction
                            .threshold(&input.prepared.model_id, input.context_window),
                        input.context_window
                    ),
                );
                emit_phase(
                    input.sink,
                    input.prepared,
                    RunPhase::CompilingPrompt,
                    Some(COMPACTING_STATUS_DETAIL.to_string()),
                );
                let notice = CompactionNotice::start(
                    input.store,
                    input.sink,
                    &input.prepared.conversation_id,
                    Some(&input.prepared.run_id),
                    CompactionReason::Threshold,
                    false,
                );
                let result = compact_context(
                    input.store,
                    input.model_client,
                    input.config,
                    &crate::tools::registry::SUMMARY_FILE_TOOLS,
                    input.base_system_prompt,
                    &input.prepared.conversation_id,
                    input.history_nodes,
                    input.stored_outputs_count,
                    input.context_window,
                    input.window_is_estimated,
                    0,
                    input.unsent,
                    &mut compact_cancel_rx,
                )
                .await;
                notice.end_with_report(result.as_ref());
                let report = result?;
                segments.extend(report.segments_created.iter().cloned());
                compaction_check_ms += PreRequestTimings::elapsed_ms(t0);
                (segments, report)
            } else {
                (segments, CompactionReport::default())
            }
        }
        Err(_) => {
            emit_omission_notice(
                "RUN-064",
                "compaction_check_timeout",
                format!(
                    "上下文整理检查超时（>{}ms），这次没带上自动压缩结果",
                    timeouts.compaction_check.as_millis()
                ),
                input.prepared,
                input.trace,
                input.sink,
                &mut omission_notices,
            );
            let fallback_segments = input
                .store
                .list_compaction_segments(&input.prepared.conversation_id)?;
            (fallback_segments, CompactionReport::default())
        }
    };

    Ok(PreRequestContextBundle {
        segments,
        compact_report,
        recalled_memories,
        project_context_block,
        has_bound_workspace,
        tool_flags,
        memory_recall_ms,
        workspace_context_ms,
        tool_probe_ms,
        compaction_check_ms,
        omission_notices,
    })
}

pub(crate) struct PostTurnCompactionJob {
    pub store: Arc<dyn Store>,
    pub model_client: Arc<dyn ModelClient>,
    pub memory_store: Option<Arc<dyn MemoryStore>>,
    pub registry: CompactionInFlightRegistry,
    pub config: GlobalConfig,
    pub base_system_prompt: String,
    pub prepared: PreparedRun,
    pub reference_end_id: Option<String>,
    pub mounted_palace_ids: Vec<String>,
    pub stored_outputs_count: usize,
    pub context_window: u32,
    pub window_is_estimated: bool,
    /// This speaker's history replies whose run items alone pass the window; they count their
    /// text only, as in the run's own compaction check (CTX-023).
    pub run_items_left_out: Vec<String>,
    pub notice_sink: Arc<dyn EventSink>,
}

/// The check after the run (CTX-TRIG-01, pi `_checkCompaction` after `agent_end`): when the
/// context the run leaves behind passes `kernel::should_compact`, compacts in the background.
/// `context_tokens` is the last request's reported context, which includes this run's own
/// function calls and tool outputs (stored with the reply and sent again, CTX-ITEMS-01), or the
/// estimate when the gateway reported none. A run whose own automatic compaction already failed
/// does not try again. Returns whether a compaction was scheduled.
pub(crate) fn maybe_schedule_post_turn_compaction(
    context_tokens: u32,
    compaction_failed_this_run: bool,
    silent_overflow: bool,
    job: PostTurnCompactionJob,
) -> bool {
    // pi case 2 (CTX-OVF-01): a silent overflow compacts whatever the threshold says.
    let due = if silent_overflow {
        job.config.compaction.enabled
    } else {
        kernel::should_compact(
            context_tokens,
            job.context_window,
            &job.config.compaction,
            &job.prepared.model_id,
        )
    };
    if compaction_failed_this_run || !due {
        return false;
    }
    let reason = if silent_overflow {
        CompactionReason::Overflow
    } else {
        CompactionReason::Threshold
    };
    spawn_post_turn_compaction(job, reason)
}

#[cfg(test)]
pub(crate) async fn wait_for_post_turn_compaction(
    registry: &CompactionInFlightRegistry,
    conversation_id: &str,
) {
    let notify = {
        let guard = registry
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard
            .get(conversation_id)
            .map(|in_flight| Arc::clone(&in_flight.notify))
    };
    if let Some(n) = notify {
        match tokio::time::timeout(Duration::from_secs(5), n.notified()).await {
            Ok(()) | Err(_) => {}
        }
    }
}

/// A post-turn compaction problem shown to the user as a non-terminal notice of the run.
fn post_turn_notice(job: &PostTurnCompactionJob, code: &str, message: String) {
    job.notice_sink.emit(RunEvent::Error(RunErrorPayload {
        run_id: format!("compact:{}", job.prepared.run_id),
        conversation_id: job.prepared.conversation_id.clone(),
        message_id: job.prepared.assistant_message_id.clone(),
        message,
        error_code: Some(code.to_string()),
        source_file: None,
        source_line: None,
        module_path: None,
        retry_attempt: None,
        terminal: false,
        seq: None,
        error_class: None,
    }));
}

/// Schedules asynchronous post-turn compaction after a turn completes normally (Card 3.4 / M13 #4).
/// One per conversation outside a request (`claim_compaction`); returns whether it was scheduled.
/// `reason` is threshold, or overflow after a silent overflow (pi case 2).
fn spawn_post_turn_compaction(job: PostTurnCompactionJob, reason: CompactionReason) -> bool {
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        tracing::warn!(
            code = "CMP-011",
            conversation_id = %job.prepared.conversation_id,
            "Tokio runtime unavailable; skipping post-turn background compaction"
        );
        post_turn_notice(
            &job,
            "CMP-011",
            "The compaction after this reply could not start; the conversation stays uncompacted."
                .to_string(),
        );
        return false;
    };

    // One compaction per conversation outside a request; the claim carries its cancel signal
    // (`cancel_compaction`) and frees the slot when the task ends.
    let Some((claim, mut cancel_rx)) =
        claim_compaction(&job.registry, &job.prepared.conversation_id, false)
    else {
        return false;
    };

    handle.spawn(async move {
        let _claim: CompactionClaim = claim;
        let (active_path, unsent) = match job.store.get_active_path(&job.prepared.conversation_id) {
            Ok(path) => {
                // Counted as the run counted it: its left-out replies and the replies of other
                // members (also those written while it ran) by their text only (CTX-ITEMS-01).
                let unsent = UnsentRunItems::new(
                    job.run_items_left_out.clone(),
                    crate::run::group_turn::quoted_reply_ids(&job.prepared, &path),
                    &job.prepared.assistant_message_id,
                );
                let path = if unsent.is_empty() {
                    path
                } else {
                    unsent.text_only(&path)
                };
                (path, unsent)
            }
            Err(err) => {
                tracing::warn!(
                    code = "CMP-012",
                    conversation_id = %job.prepared.conversation_id,
                    error = %err,
                    "Post-turn compaction failed to load active path"
                );
                post_turn_notice(
                    &job,
                    "CMP-012",
                    format!(
                        "The compaction after this reply could not read the conversation: {err}"
                    ),
                );
                return;
            }
        };
        let trace = RunTraceRecorder::new(
            job.store.as_ref(),
            &job.prepared.run_id,
            &job.prepared.conversation_id,
        );
        let notice = CompactionNotice::start(
            job.store.as_ref(),
            job.notice_sink.as_ref(),
            &job.prepared.conversation_id,
            Some(&job.prepared.run_id),
            reason,
            false,
        );
        let outcome = async {
            let history = crate::context::RunHistory::for_active_path(
                job.store.as_ref(),
                job.reference_end_id.as_deref(),
                &active_path,
            )?;
            let report = compact_context(
                job.store.as_ref(),
                job.model_client.as_ref(),
                &job.config,
                &crate::tools::registry::SUMMARY_FILE_TOOLS,
                &job.base_system_prompt,
                &job.prepared.conversation_id,
                history.current,
                job.stored_outputs_count,
                job.context_window,
                job.window_is_estimated,
                0,
                &unsent,
                &mut cancel_rx,
            )
            .await?;
            Ok::<_, kernel::AppError>((report, history.current))
        }
        .await;
        notice.end_with_report(outcome.as_ref().map(|(report, _)| report));

        match outcome {
            Ok((report, current)) => {
                if !report.segments_created.is_empty() {
                    let saved: u32 = report
                        .segments_created
                        .iter()
                        .fold(0_u32, |acc, s| acc.saturating_add(s.saved_tokens));
                    trace.record(
                        RunPhase::Completed,
                        0,
                        0,
                        0,
                        "context_compacted_post_turn",
                        None,
                        format!(
                            "segments={} saved_tokens={saved}",
                            report.segments_created.len()
                        ),
                    );
                    maybe_auto_distill_level4_after_compaction(
                        &job.mounted_palace_ids,
                        job.memory_store.as_ref(),
                        current,
                        &report.summarized_message_ids,
                        &job.prepared,
                        &trace,
                        job.notice_sink.as_ref(),
                    )
                    .await;
                }
                if let Some(warning) = report.warning {
                    tracing::warn!(
                        code = "CMP-010",
                        run_id = %job.prepared.run_id,
                        conversation_id = %job.prepared.conversation_id,
                        warning = %warning,
                        "Post-turn context compaction failed; continuing uncompacted"
                    );
                    trace.record(
                        RunPhase::Completed,
                        0,
                        0,
                        0,
                        "compaction_failed_continuing",
                        Some("NET-001"),
                        warning.clone(),
                    );
                    post_turn_notice(&job, "CMP-010", warning);
                }
            }
            Err(err) => {
                tracing::warn!(
                    code = "CMP-013",
                    run_id = %job.prepared.run_id,
                    conversation_id = %job.prepared.conversation_id,
                    error = %err,
                    "Post-turn context compaction errored"
                );
                trace.record(
                    RunPhase::Completed,
                    0,
                    0,
                    0,
                    "compaction_failed_continuing",
                    Some(err.code()),
                    err.to_string(),
                );
                post_turn_notice(&job, err.code(), err.to_string());
            }
        }
    });
    true
}

#[cfg(test)]
#[path = "tests/context_gather.rs"]
mod tests;
