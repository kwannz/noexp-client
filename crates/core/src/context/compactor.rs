//! Automatic and manual context compaction (Section 6.5 / T-07 / C-03).
//!
//! Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License.
//!
//! When to compact is decided by the one trigger `kernel::should_compact` (pi `shouldCompact`,
//! CTX-TRIG-01) at each check point: before a new request, after every batch of tool results
//! and after the run. Once triggered, everything but the newest `keep_recent_tokens` of verbatim
//! messages is summarised (pi `keepRecentTokens`), cut at a user message or an assistant reply
//! (`cut_point`), with pi's summary prompts (`summary_prompt`), updating the summary already in
//! the context so the model keeps one (pi `prepareCompaction` / `compact`, CTX-SUM-01).

use chrono::Utc;
use serde_json::json;
use tokio::sync::watch;
use uuid::Uuid;

use kernel::{
    effective_context, estimate_tokens, message_token_count, should_compact, AppError, AppResult,
    BudgetLayers, CompactionLevel, CompactionSegment, CompactionSettings, ContextEntry,
    EffectiveContext, ErrorClass, GlobalConfig, MessageNode, MessageRole, ModelClient,
    ModelStreamRequest, ReportedContext, RunItemsByMessage, Store, StreamAttemptOutput,
    TokenBudget,
};

use crate::context::aux_turn::aux_request;
use crate::context::cut_point::find_cut_point;
use crate::context::summary_prompt::{
    history_prompt, merge_summary, serialize_conversation, take_file_lists, turn_prefix_prompt,
    FileLists, FileTools, SummaryKind, NUDGE, SUMMARIZATION_SYSTEM_PROMPT,
};
use crate::context::UnsentRunItems;

#[derive(Debug, Clone, Default)]
pub struct CompactionReport {
    pub segments_created: Vec<CompactionSegment>,
    pub warning: Option<String>,
    pub cancelled: bool,
    /// Every message was among the newest kept verbatim, so nothing was summarised; `warning`
    /// says so.
    pub nothing_to_compact: bool,
    /// The messages handed to the summariser this time; messages a folded previous summary
    /// already covered are not among them.
    pub summarized_message_ids: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct CompactionAssessment {
    pub(crate) segments: Vec<CompactionSegment>,
    /// The budget the decision was taken on, from the same effective context the store and
    /// the prompt compiler use (CTX-DUP-01); the caller traces its utilization and total.
    pub(crate) budget: TokenBudget,
    /// `kernel::should_compact` on that budget: compact before sending this request.
    pub(crate) compact: bool,
}

/// Evaluates the pre-request check once using stored `MessageNode.token_count` and returns
/// already-loaded compaction segments so the caller does not reload or re-budget them (M13 #4/#7).
#[allow(clippy::too_many_arguments)]
pub(crate) fn assess_compaction_need(
    store: &dyn Store,
    fixed_system_prompt: &str,
    conversation_id: &str,
    active_path: &[MessageNode],
    stored_outputs_count: usize,
    context_window: u32,
    window_is_estimated: bool,
    settings: &CompactionSettings,
    model_id: &str,
    unsent: &UnsentRunItems,
) -> AppResult<CompactionAssessment> {
    let segments = store.list_compaction_segments(conversation_id)?;
    let reported = unsent.anchors(store.reported_context(conversation_id)?, active_path);
    let budget = compaction_budget(
        &effective_context(active_path, &segments),
        &reported,
        fixed_system_prompt,
        stored_outputs_count,
        context_window,
        window_is_estimated,
    );
    validate_single_message_fits(active_path, budget.system_protocol_tokens, context_window)?;
    let compact = should_compact(
        budget.total_context_tokens,
        context_window,
        settings,
        model_id,
    );
    Ok(CompactionAssessment {
        segments,
        budget,
        compact,
    })
}

/// Validates that no single active (non-muted) message alone plus fixed prompt overhead
/// exceeds the model's context window. Never silently truncates oversized single messages (Sec 6.5).
pub fn validate_single_message_fits(
    active_path: &[MessageNode],
    fixed_overhead_tokens: u32,
    context_window: u32,
) -> AppResult<()> {
    if context_window == 0 {
        return Ok(());
    }
    for node in active_path {
        if node.muted_from_context {
            continue;
        }
        let msg_tokens = message_token_count(node);
        let single_total = fixed_overhead_tokens.saturating_add(msg_tokens);
        if single_total > context_window {
            return Err(AppError::InvalidInput(format!(
                "Single message ({msg_tokens} tokens, plus {fixed_overhead_tokens} prompt overhead) \
                 exceeds the model context window ({context_window} tokens). \
                 Split the message or reduce the context."
            )));
        }
    }
    Ok(())
}

/// The compactor's budget: the effective context under the turn's fixed system prompt.
fn compaction_budget(
    context: &EffectiveContext<'_>,
    reported: &[ReportedContext],
    fixed_system_prompt: &str,
    stored_outputs_count: usize,
    context_window: u32,
    window_is_estimated: bool,
) -> TokenBudget {
    context.budget(BudgetLayers {
        system_protocol_tokens: estimate_tokens(fixed_system_prompt),
        global_rules_tokens: 0,
        skill_tokens: 0,
        stored_outputs_count,
        context_window,
        window_is_estimated,
        reported,
    })
}

/// Runs one automatic compaction after a check point found `kernel::should_compact` true. It
/// has a single level, the model summary (Section 6.5 / T-07 / C-03, CTX-DEAD-01):
/// - Rejects any single message that alone exceeds `context_window` (no silent truncation).
/// - Cuts the effective context so the newest `keep_recent_tokens` stay verbatim (pi
///   `findCutPoint`, CTX-SUM-01) and summarises everything before the cut into one segment that
///   updates the summary already in the context (pi `<previous-summary>`); the original messages
///   and the older segments stay and can be restored.
/// - `in_run_tokens` is the running run's own tool calls and results, not yet part of a stored
///   history reply: they count towards the window but cannot be summarised.
/// - Nothing older to summarise: a warning while the context still fits the window, else an
///   explicit error.
/// - C-03 / Rule 15: if model summarization fails, NEVER falls back to character truncation:
///   emits a warning and continues if the context still fits (<100%), or returns an explicit
///   error if it overflows (>=100%).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn compact_context(
    store: &dyn Store,
    model_client: &dyn ModelClient,
    config: &GlobalConfig,
    file_tools: &FileTools,
    fixed_system_prompt: &str,
    conversation_id: &str,
    active_path: &[MessageNode],
    stored_outputs_count: usize,
    context_window: u32,
    window_is_estimated: bool,
    in_run_tokens: u32,
    unsent: &UnsentRunItems,
    cancel_rx: &mut watch::Receiver<bool>,
) -> AppResult<CompactionReport> {
    let mut report = CompactionReport::default();
    let segments = store.list_compaction_segments(conversation_id)?;

    let reported = unsent.anchors(store.reported_context(conversation_id)?, active_path);
    let context = effective_context(active_path, &segments);
    let current_budget = compaction_budget(
        &context,
        &reported,
        fixed_system_prompt,
        stored_outputs_count,
        context_window,
        window_is_estimated,
    );
    validate_single_message_fits(
        active_path,
        current_budget.system_protocol_tokens,
        context_window,
    )?;
    let total_tokens = current_budget
        .total_context_tokens
        .saturating_add(in_run_tokens);
    let fits = context_window == 0 || total_tokens < context_window;

    let Some(preparation) = prepare_compaction(
        store,
        file_tools,
        active_path,
        &context,
        config.compaction.keep_recent_tokens,
    )?
    else {
        if !fits {
            return Err(AppError::InvalidInput(format!(
                "The context ({total_tokens} tokens) exceeds the model context window ({context_window} tokens) and no older messages remain to compact."
            )));
        }
        report.nothing_to_compact = true;
        report.warning = Some(format!(
            "The context ({total_tokens} tokens) passed the compaction threshold, but every message is among the newest {} tokens kept verbatim, so nothing was compacted.",
            config.compaction.keep_recent_tokens
        ));
        return Ok(report);
    };

    match summarize_preparation(
        model_client,
        config,
        conversation_id,
        &preparation,
        None,
        cancel_rx,
    )
    .await
    {
        Ok(None) => {
            report.cancelled = true;
            Ok(report)
        }
        Ok(Some(segment)) => {
            let saved = store.save_compaction_segment(&segment)?;
            report.segments_created.push(saved);
            report.summarized_message_ids = preparation.summarized_message_ids();
            Ok(report)
        }
        Err(err) => {
            // C-03 / Rule 15: NEVER fall back to silent character truncation.
            if fits {
                report.warning = Some(format!(
                    "Automatic context compaction failed ({err}); continuing with uncompacted context ({total_tokens} of {context_window} tokens)."
                ));
                Ok(report)
            } else {
                Err(AppError::Gateway(format!(
                    "Context compaction failed and prompt ({total_tokens} tokens) exceeds context window ({context_window} tokens): {err}"
                )))
            }
        }
    }
}

/// Compacting by hand found no older message to summarise (pi "Nothing to compact").
pub(crate) const NOTHING_TO_COMPACT_CODE: &str = "CTX-026";

/// Manual model-backed compaction entry point (`T-07`), summarizing older turns into a
/// restorable `CompactionSegment` without muting or deleting original messages. Manual
/// compaction keeps only the latest message verbatim and works with automatic compaction off.
/// `instructions` (`/compact [instructions]`, CTX-UX-01) is pi `customInstructions`.
pub async fn compact_conversation_with_model(
    store: &dyn Store,
    model_client: &dyn ModelClient,
    file_tools: &FileTools,
    conversation_id: &str,
    instructions: Option<&str>,
    cancel_rx: &mut watch::Receiver<bool>,
) -> AppResult<CompactionSegment> {
    let config = store.get_config()?;
    let view = store.get_tree_view(conversation_id)?;
    let segments = store.list_compaction_segments(conversation_id)?;
    let history = super::RunHistory::for_active_path(
        store,
        view.conversation.context_end_message_id.as_deref(),
        &view.active_path,
    )?;
    let context = effective_context(history.current, &segments);
    let Some(preparation) = prepare_compaction(store, file_tools, history.current, &context, 0)?
    else {
        return Err(AppError::coded(
            NOTHING_TO_COMPACT_CODE,
            ErrorClass::UserFixable,
            "Nothing to compact: there is no older message before the latest one, which compaction keeps.",
        ));
    };
    match summarize_preparation(
        model_client,
        &config,
        conversation_id,
        &preparation,
        instructions,
        cancel_rx,
    )
    .await?
    {
        None => Err(AppError::Cancelled(
            "Context compaction cancelled by user".to_string(),
        )),
        Some(segment) => store.save_compaction_segment(&segment),
    }
}

/// pi `CompactionPreparation`: what one compaction summarises and the path range its segment
/// covers.
struct CompactionPreparation<'a> {
    /// Verbatim messages before the cut (before the split turn's start when there is one).
    messages_to_summarize: Vec<&'a MessageNode>,
    /// The split turn's messages before the cut (pi `turnPrefixMessages`).
    turn_prefix: Vec<&'a MessageNode>,
    /// The summary in the context before the cut, its file lists taken off (pi
    /// `previousSummary`). Several only in a profile compacted before CTX-SUM-01; they are
    /// joined in order.
    previous_summary: Option<String>,
    run_items: RunItemsByMessage,
    files: FileLists,
    /// The active path range the new segment covers: from the first entry of the context
    /// (the previous summary's first message, if any) to the message before the cut.
    first: &'a MessageNode,
    last: &'a MessageNode,
    message_count: u32,
    original_tokens: u32,
}

impl CompactionPreparation<'_> {
    fn summarized_message_ids(&self) -> Vec<String> {
        self.messages_to_summarize
            .iter()
            .chain(&self.turn_prefix)
            .map(|node| node.id.clone())
            .collect()
    }
}

/// pi `prepareCompaction` over noexp's effective context. `None` when nothing before the cut is
/// left to summarise, or the cut would keep no message.
fn prepare_compaction<'a>(
    store: &dyn Store,
    file_tools: &FileTools,
    active_path: &'a [MessageNode],
    context: &EffectiveContext<'a>,
    keep_recent_tokens: u32,
) -> AppResult<Option<CompactionPreparation<'a>>> {
    let entries = &context.entries;
    let boundary_start = entries
        .iter()
        .rposition(|entry| matches!(entry, ContextEntry::Summary(_)))
        .map_or(0, |idx| idx + 1);
    let cut = find_cut_point(entries, boundary_start, entries.len(), keep_recent_tokens);
    let Some(ContextEntry::Message(first_kept)) = entries.get(cut.first_kept) else {
        return Ok(None);
    };
    let history_end = cut.split_turn_start.unwrap_or(cut.first_kept);
    let messages = |range: std::ops::Range<usize>| -> Vec<&'a MessageNode> {
        entries[range]
            .iter()
            .filter_map(|entry| match entry {
                ContextEntry::Message(node) => Some(*node),
                ContextEntry::Summary(_) => None,
            })
            .collect()
    };
    let messages_to_summarize = messages(0..history_end);
    let turn_prefix = cut
        .split_turn_start
        .map_or_else(Vec::new, |start| messages(start..cut.first_kept));
    if messages_to_summarize.is_empty() && turn_prefix.is_empty() {
        return Ok(None);
    }

    let mut files = FileLists::default();
    let previous: Vec<&str> = entries[..history_end]
        .iter()
        .filter_map(|entry| match entry {
            ContextEntry::Summary(segment) => {
                Some(take_file_lists(&segment.summary_text, &mut files))
            }
            ContextEntry::Message(_) => None,
        })
        .collect();
    let previous_summary = (!previous.is_empty()).then(|| previous.join("\n\n"));
    let replies: Vec<&str> = messages_to_summarize
        .iter()
        .chain(&turn_prefix)
        .filter(|node| node.role == MessageRole::Assistant)
        .map(|node| node.id.as_str())
        .collect();
    let run_items = if replies.is_empty() {
        RunItemsByMessage::new()
    } else {
        store.run_items(&replies)?
    };
    for records in run_items.values() {
        files.add_calls(file_tools, records);
    }

    let index_of = |id: &str| active_path.iter().position(|node| node.id == id);
    let first_index = match entries.first() {
        Some(ContextEntry::Summary(segment)) => {
            match (
                index_of(&segment.start_message_id),
                index_of(&segment.end_message_id),
            ) {
                (Some(start), Some(end)) => Some(start.min(end)),
                _ => None,
            }
        }
        Some(ContextEntry::Message(node)) => index_of(&node.id),
        None => None,
    };
    let (Some(first_index), Some(kept_index)) = (first_index, index_of(&first_kept.id)) else {
        return Err(AppError::Internal(
            "Compaction range is not on the active path".to_string(),
        ));
    };
    if kept_index <= first_index {
        return Ok(None);
    }
    let covered = &active_path[first_index..kept_index];
    let visible = covered.iter().filter(|node| !node.muted_from_context);
    let original_tokens = visible.clone().fold(0_u32, |acc, node| {
        acc.saturating_add(message_token_count(node))
    });
    Ok(Some(CompactionPreparation {
        messages_to_summarize,
        turn_prefix,
        previous_summary,
        run_items,
        files,
        first: &covered[0],
        last: &covered[covered.len() - 1],
        message_count: u32::try_from(visible.count()).unwrap_or(u32::MAX),
        original_tokens,
    }))
}

/// pi `compact`: the history summary (updating the previous one), the split turn's prefix
/// summary, and the file lists, as one restorable segment. `None` when the user cancelled.
async fn summarize_preparation(
    model_client: &dyn ModelClient,
    config: &GlobalConfig,
    conversation_id: &str,
    preparation: &CompactionPreparation<'_>,
    instructions: Option<&str>,
    cancel_rx: &mut watch::Receiver<bool>,
) -> AppResult<Option<CompactionSegment>> {
    let history = if preparation.messages_to_summarize.is_empty() {
        None
    } else {
        let conversation =
            serialize_conversation(&preparation.messages_to_summarize, &preparation.run_items);
        let prompt = history_prompt(
            &conversation,
            preparation.previous_summary.as_deref(),
            instructions,
        );
        match generate_summary(
            model_client,
            config,
            SummaryKind::History,
            &prompt,
            cancel_rx,
        )
        .await?
        {
            Some(text) => Some(text),
            None => return Ok(None),
        }
    };
    let history = history.or_else(|| preparation.previous_summary.clone());
    let turn_prefix = if preparation.turn_prefix.is_empty() {
        None
    } else {
        let conversation = serialize_conversation(&preparation.turn_prefix, &preparation.run_items);
        let prompt = turn_prefix_prompt(&conversation, instructions);
        match generate_summary(
            model_client,
            config,
            SummaryKind::TurnPrefix,
            &prompt,
            cancel_rx,
        )
        .await?
        {
            Some(text) => Some(text),
            None => return Ok(None),
        }
    };
    let summary_text = merge_summary(
        history.as_deref(),
        turn_prefix.as_deref(),
        &preparation.files,
    );

    let compacted_tokens = estimate_tokens(&summary_text);
    Ok(Some(CompactionSegment {
        id: Uuid::new_v4().to_string(),
        conversation_id: conversation_id.to_string(),
        level: CompactionLevel::Summary,
        start_message_id: preparation.first.id.clone(),
        end_message_id: preparation.last.id.clone(),
        message_count: preparation.message_count,
        original_tokens: preparation.original_tokens,
        compacted_tokens,
        saved_tokens: preparation.original_tokens.saturating_sub(compacted_tokens),
        summary_text,
        restored: false,
        created_at: Utc::now().to_rfc3339(),
    }))
}

/// One summary request through the auxiliary model call. Following pi
/// `getSummarizationFailure`, a reply cut off by the output limit or one that calls a tool
/// fails; following opencode, a reply without a template heading gets one reminder (`NUDGE`)
/// before it fails. `None` when the user cancelled.
async fn generate_summary(
    model_client: &dyn ModelClient,
    config: &GlobalConfig,
    kind: SummaryKind,
    prompt: &str,
    cancel_rx: &mut watch::Receiver<bool>,
) -> AppResult<Option<String>> {
    let request = || ModelStreamRequest::auxiliary(config, SUMMARIZATION_SYSTEM_PROMPT, prompt);
    // No time limit: the conversation can be long, and the caller's cancel ends the call.
    let first = match aux_request(
        model_client,
        request(),
        "context compaction",
        None,
        Some(&mut *cancel_rx),
    )
    .await
    {
        Ok(output) => output,
        Err(AppError::Cancelled(_)) => return Ok(None),
        Err(err) => return Err(err),
    };
    check_summary_reply(kind, &first)?;
    if kind.is_filled_by(&first.content) {
        return Ok(Some(first.content.trim().to_string()));
    }

    tracing::info!(
        code = "CTX-024",
        kind = kind.label(),
        "Compaction summary missed its template; sending one reminder"
    );
    // opencode resends the prompted request with only the reminder appended; the rejected
    // reply is not sent back, so the retry does not pay for its tokens again.
    let mut nudged = request();
    let mut input = nudged.input.to_vec();
    input.push(json!({"role":"user","content":[{"type":"input_text","text":NUDGE}]}));
    nudged.input = input.into();
    let retry = match aux_request(
        model_client,
        nudged,
        "context compaction",
        None,
        Some(&mut *cancel_rx),
    )
    .await
    {
        Ok(output) => output,
        Err(AppError::Cancelled(_)) => return Ok(None),
        Err(err) => return Err(err),
    };
    check_summary_reply(kind, &retry)?;
    if kind.is_filled_by(&retry.content) {
        return Ok(Some(retry.content.trim().to_string()));
    }
    Err(summary_failure(if retry.content.trim().is_empty() {
        "Compaction produced no summary".to_string()
    } else {
        "Compaction summary did not match the required template".to_string()
    }))
}

/// pi `getSummarizationFailure` and its tool-call check. A reply the transport continued after
/// the output limit (OUT-CONT-01, one usage entry per request) stopped at the limit first.
fn check_summary_reply(kind: SummaryKind, output: &StreamAttemptOutput) -> AppResult<()> {
    if output.output_limited || output.request_usages.len() > 1 {
        return Err(summary_failure(format!(
            "{} failed: generation hit the token cap and the summary is incomplete",
            kind.label()
        )));
    }
    if !output.tool_calls.is_empty() {
        return Err(summary_failure(format!(
            "{} attempted to call a tool",
            kind.label()
        )));
    }
    Ok(())
}

fn summary_failure(message: String) -> AppError {
    tracing::warn!(code = "CTX-024", %message, "Compaction summary refused");
    AppError::coded("CTX-024", ErrorClass::Transient, message)
}
