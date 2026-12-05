//! 职责：执行模型驱动的对话上下文结构化摘要压缩（`compact_conversation_with_model`），保留附件与文件读写清单并生成可恢复分段。
//! 边界与依赖：位于 `crates/core/src/context`（Layer 0），仅依赖 `kernel` 与同层 `aux_turn`/`cut_point`/`history`/`summary_prompt`。
//! 核心不变量/约束：始终通过辅助模型与 `SUMMARIZATION_SYSTEM_PROMPT` 生成摘要，保留最新消息原文，模板缺失时至多发送一次提醒且拒绝截断或工具调用回复。

use chrono::Utc;
use serde_json::json;
use tokio::sync::watch;
use uuid::Uuid;

use kernel::{
    effective_context, estimate_tokens, message_token_count, AppError, AppResult, CompactionLevel,
    CompactionSegment, ContextEntry, EffectiveContext, ErrorClass, GlobalConfig, MessageNode,
    MessageRole, ModelClient, ModelStreamRequest, RunItemsByMessage, Store, StreamAttemptOutput,
};

use crate::context::aux_turn::aux_request;
use crate::context::cut_point::find_cut_point;
use crate::context::history::current_conversation_messages;
use crate::context::summary_prompt::{
    history_prompt, merge_summary, serialize_conversation, take_file_lists, turn_prefix_prompt,
    FileLists, SummaryKind, NUDGE, SUMMARIZATION_SYSTEM_PROMPT,
};

const NOTHING_TO_COMPACT_CODE: &str = "CTX-026";

/// Manual and bridged model-backed compaction entry point (`T-07`), summarizing older turns into
/// a restorable `CompactionSegment` without muting or deleting original messages.
pub async fn compact_conversation_with_model(
    store: &dyn Store,
    model_client: &dyn ModelClient,
    conversation_id: &str,
    instructions: Option<&str>,
    cancel_rx: &mut watch::Receiver<bool>,
) -> AppResult<CompactionSegment> {
    let config = store.get_config()?;
    let view = store.get_tree_view(conversation_id)?;
    let segments = store.list_compaction_segments(conversation_id)?;
    let history = current_conversation_messages(
        store,
        view.conversation.context_end_message_id.as_deref(),
        &view.active_path,
    )?;
    let context = effective_context(history, &segments);
    let Some(preparation) = prepare_compaction(store, history, &context)? else {
        return Err(AppError::coded(
            NOTHING_TO_COMPACT_CODE,
            ErrorClass::UserFixable,
            "Nothing to compact: there is no older message before the latest one, which compaction keeps.",
        ));
    };
    let segment = summarize_preparation(
        model_client,
        &config,
        conversation_id,
        &preparation,
        instructions,
        cancel_rx,
    )
    .await?;
    store.save_compaction_segment(&segment)
}

struct CompactionPreparation<'a> {
    messages_to_summarize: Vec<&'a MessageNode>,
    turn_prefix: Vec<&'a MessageNode>,
    previous_summary: Option<String>,
    run_items: RunItemsByMessage,
    files: FileLists,
    first: &'a MessageNode,
    last: &'a MessageNode,
    message_count: u32,
    original_tokens: u32,
}

fn prepare_compaction<'a>(
    store: &dyn Store,
    active_path: &'a [MessageNode],
    context: &EffectiveContext<'a>,
) -> AppResult<Option<CompactionPreparation<'a>>> {
    let entries = &context.entries;
    let boundary_start = entries
        .iter()
        .rposition(|entry| matches!(entry, ContextEntry::Summary(_)))
        .map_or(0, |idx| idx + 1);
    let cut = find_cut_point(entries, boundary_start);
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
        files.add_calls(records);
    }

    let index_of = |id: &str| active_path.iter().position(|node| node.id == id);
    let first_index = match entries.first() {
        Some(ContextEntry::Summary(segment)) => match (
            index_of(&segment.start_message_id),
            index_of(&segment.end_message_id),
        ) {
            (Some(start), Some(end)) => Some(start.min(end)),
            _ => None,
        },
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

async fn summarize_preparation(
    model_client: &dyn ModelClient,
    config: &GlobalConfig,
    conversation_id: &str,
    preparation: &CompactionPreparation<'_>,
    instructions: Option<&str>,
    cancel_rx: &mut watch::Receiver<bool>,
) -> AppResult<CompactionSegment> {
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
        Some(
            generate_summary(
                model_client,
                config,
                SummaryKind::History,
                &prompt,
                cancel_rx,
            )
            .await?,
        )
    };
    let history = history.or_else(|| preparation.previous_summary.clone());
    let turn_prefix = if preparation.turn_prefix.is_empty() {
        None
    } else {
        let conversation = serialize_conversation(&preparation.turn_prefix, &preparation.run_items);
        let prompt = turn_prefix_prompt(&conversation, instructions);
        Some(
            generate_summary(
                model_client,
                config,
                SummaryKind::TurnPrefix,
                &prompt,
                cancel_rx,
            )
            .await?,
        )
    };
    let summary_text = merge_summary(
        history.as_deref(),
        turn_prefix.as_deref(),
        &preparation.files,
    );

    let compacted_tokens = estimate_tokens(&summary_text);
    Ok(CompactionSegment {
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
    })
}

async fn generate_summary(
    model_client: &dyn ModelClient,
    config: &GlobalConfig,
    kind: SummaryKind,
    prompt: &str,
    cancel_rx: &mut watch::Receiver<bool>,
) -> AppResult<String> {
    let request = || ModelStreamRequest::auxiliary(config, SUMMARIZATION_SYSTEM_PROMPT, prompt);
    let first = aux_request(
        model_client,
        request(),
        "context compaction",
        None,
        Some(&mut *cancel_rx),
    )
    .await?;
    check_summary_reply(kind, &first)?;
    if kind.is_filled_by(&first.content) {
        return Ok(first.content.trim().to_string());
    }

    tracing::info!(
        code = "CTX-024",
        kind = kind.label(),
        "Compaction summary missed its template; sending one reminder"
    );
    let mut nudged = request();
    let mut input = nudged.input.to_vec();
    input.push(json!({"role":"user","content":[{"type":"input_text","text":NUDGE}]}));
    nudged.input = input.into();
    let retry = aux_request(
        model_client,
        nudged,
        "context compaction",
        None,
        Some(&mut *cancel_rx),
    )
    .await?;
    check_summary_reply(kind, &retry)?;
    if kind.is_filled_by(&retry.content) {
        return Ok(retry.content.trim().to_string());
    }
    Err(summary_failure(if retry.content.trim().is_empty() {
        "Compaction produced no summary".to_string()
    } else {
        "Compaction summary did not match the required template".to_string()
    }))
}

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
