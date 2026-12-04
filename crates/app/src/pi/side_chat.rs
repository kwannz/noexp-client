//! 职责：提供旁支对话（Side Chat）历史引用封装、窗口预算门禁（`CTX-012`）、分叉记忆召回截断（`SIDE-01`）、附件索引格式化、活动计划格式化与按会话用量累计器。
//! 边界与依赖：位于 `crates/app/src/pi`，复用 `core::context` 边界中和原语、`kernel::estimate_tokens` 与 `store::SqliteStore`。
//! 核心不变量/约束：（1）分叉前缀消息一律封装为单条不可执行 `<untrusted_history kind="side_reference">`；（2）网关省略 `usage` 时累计值严格保持 `None`（零估算回退）。

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

use chrono::{DateTime, FixedOffset, Utc};
pub use core::context::{sanitize_single_line_metadata, wrap_untrusted_block};
use kernel::{
    estimate_tokens, AppError, AppResult, Attachment, Conversation, ErrorClass,
    GatewayReportedUsage, GroupBot, MemoryEntry, MessageNode, MessageRole, RunItem,
    RunUsagePayload, Store, WorkflowStage, WorkflowState,
};
use serde_json::{json, Value};
use store::SqliteStore;
use uuid::Uuid;

use super::runtime::lock_std;

fn format_size_bytes(size_bytes: u64) -> String {
    if size_bytes >= 1_048_576 {
        format!("{:.1} MB", size_bytes as f64 / 1_048_576.0)
    } else if size_bytes >= 1_024 {
        format!("{:.1} KB", size_bytes as f64 / 1_024.0)
    } else {
        format!("{size_bytes} B")
    }
}

pub fn format_attachment_index(attachments: &[Attachment]) -> String {
    let lines: Vec<String> = attachments
        .iter()
        .map(|att| {
            let label = format!(
                "- {}: {} ({}, {})",
                att.kind,
                att.name,
                att.mime_type,
                format_size_bytes(att.size_bytes)
            );
            match att.text_content() {
                Some(text) => {
                    wrap_untrusted_block("untrusted_attachment", "", &format!("{label}\n{text}"))
                }
                None => label,
            }
        })
        .collect();
    format!("[Attachments]\n{}", lines.join("\n"))
}

#[derive(Debug, Clone)]
pub struct SideReferenceBundle {
    pub content: String,
    pub attachments: Vec<Attachment>,
    pub estimated_tokens: u32,
}

impl SideReferenceBundle {
    pub fn verify_fits_context_window(&self, total_window: u32) -> AppResult<()> {
        let fixed_overhead = 256_u32;
        let local = total_window.saturating_sub(self.estimated_tokens);
        if self.estimated_tokens.saturating_add(fixed_overhead) >= total_window
            || local <= fixed_overhead
        {
            return Err(AppError::coded(
                "CTX-012",
                ErrorClass::UserFixable,
                format!(
                    "Side chat reference ({} estimated tokens) and required instructions cannot fit the model context window ({total_window}). Open the side chat from an earlier message.",
                    self.estimated_tokens
                ),
            ));
        }
        Ok(())
    }
}

pub fn compile_side_reference(nodes: &[MessageNode]) -> Option<SideReferenceBundle> {
    let mut entries = Vec::new();
    let mut attachments = Vec::new();
    let mut extra_tokens = 0_u32;
    for node in nodes
        .iter()
        .filter(|n| !n.muted_from_context && n.role != MessageRole::System)
    {
        if node.content.trim().is_empty() && node.attachments.is_empty() {
            continue;
        }
        let mut entry = format!("[{}]\n{}", node.role.as_str(), node.content);
        if !node.attachments.is_empty() {
            entry.push('\n');
            entry.push_str(&format_attachment_index(&node.attachments));
            attachments.extend_from_slice(&node.attachments);
        }
        let saved_tc = u32::try_from(node.token_count.max(0)).unwrap_or(0);
        let text_tc = estimate_tokens(&node.content);
        if saved_tc > text_tc {
            extra_tokens = extra_tokens.saturating_add(saved_tc - text_tc);
        }
        entries.push(entry);
    }
    if entries.is_empty() {
        return None;
    }
    let content = wrap_untrusted_block(
        "untrusted_history",
        r#"kind="side_reference""#,
        &entries.join("\n\n"),
    );
    let estimated_tokens = estimate_tokens(&content).saturating_add(extra_tokens);
    Some(SideReferenceBundle {
        content,
        attachments,
        estimated_tokens,
    })
}

pub fn inherited_reference_ids(
    store: &SqliteStore,
    context_end_message_id: Option<&str>,
) -> AppResult<HashSet<String>> {
    let Some(ref_end) = context_end_message_id else {
        return Ok(HashSet::new());
    };
    Ok(ancestors_through_node(store, ref_end)?
        .into_iter()
        .map(|n| n.id)
        .collect())
}

pub fn split_side_chat_chain<'a>(
    chain: &'a [MessageNode],
    inherited_ids: &HashSet<String>,
) -> (&'a [MessageNode], &'a [MessageNode]) {
    let prefix_len = chain
        .iter()
        .take_while(|n| inherited_ids.contains(&n.id))
        .count();
    (&chain[..prefix_len], &chain[prefix_len..])
}

pub fn ancestors_through_node(store: &SqliteStore, leaf_id: &str) -> AppResult<Vec<MessageNode>> {
    let mut rev = Vec::new();
    let mut visited = HashSet::new();
    let mut cur = Some(leaf_id.to_string());
    while let Some(id) = cur {
        if !visited.insert(id.clone()) {
            return Err(AppError::Storage(format!(
                "Cycle detected in message tree at {id}"
            )));
        }
        let node = store.get_message_node(&id)?;
        cur = node.parent_id.clone();
        rev.push(node);
    }
    rev.reverse();
    Ok(rev)
}

pub fn verify_side_chat_retry_allowed(
    store: &SqliteStore,
    conv: &Conversation,
    user_parent_id: &str,
) -> AppResult<()> {
    let Some(ref_end) = conv.context_end_message_id.as_deref() else {
        return Ok(());
    };
    if ancestors_through_node(store, ref_end)?
        .iter()
        .any(|n| n.id == user_parent_id)
    {
        return Err(AppError::coded(
            "CTX-013",
            ErrorClass::UserFixable,
            "This reply belongs to the side chat reference. Send a new message in the side chat to act on it.",
        ));
    }
    Ok(())
}

pub fn verify_side_chat_compaction_allowed(
    store: &SqliteStore,
    conv: &Conversation,
) -> AppResult<()> {
    let Some(ref_end) = conv.context_end_message_id.as_deref() else {
        return Ok(());
    };
    let inherited_ids = inherited_reference_ids(store, Some(ref_end))?;
    let active_path = store.get_active_path(&conv.id)?;
    let (_, local_turns) = split_side_chat_chain(&active_path, &inherited_ids);
    if !local_turns.iter().any(|n| n.role == MessageRole::User) {
        return Err(AppError::InvalidInput(
            "Nothing to compact: side chat has no local messages after its reference prefix."
                .to_string(),
        ));
    }
    Ok(())
}

pub struct ForkMemoryCutoff {
    sources: HashMap<String, SourceCutoff>,
}

struct SourceCutoff {
    prefix: HashSet<String>,
    forked_at: Option<DateTime<FixedOffset>>,
}

impl ForkMemoryCutoff {
    pub fn for_conversation(store: &SqliteStore, conversation: &Conversation) -> AppResult<Self> {
        let mut sources = HashMap::new();
        let mut source_id = conversation.parent_conversation_id.clone();
        let mut fork_message_id = conversation.fork_message_id.clone();
        while let Some(id) = source_id {
            if id == conversation.id || sources.contains_key(&id) {
                return Err(AppError::Internal(format!(
                    "Side chat {} has a cycle in its source chats at {id}",
                    conversation.id
                )));
            }
            let chain = match fork_message_id.as_deref() {
                Some(mid) => ancestors_through_node(store, mid)?,
                None => Vec::new(),
            };
            let forked_at = chain
                .last()
                .map(|fork| DateTime::parse_from_rfc3339(&fork.created_at))
                .transpose()
                .map_err(|err| AppError::Storage(format!("Invalid fork timestamp: {err}")))?;
            let prefix = chain.into_iter().map(|n| n.id).collect();
            let source = (store as &dyn Store).get_conversation(&id)?;
            sources.insert(id, SourceCutoff { prefix, forked_at });
            source_id = source.parent_conversation_id;
            fork_message_id = source.fork_message_id;
        }
        Ok(Self { sources })
    }

    pub fn allows(&self, entry: &MemoryEntry) -> bool {
        let Some(cutoff) = entry
            .conversation_id
            .as_deref()
            .and_then(|id| self.sources.get(id))
        else {
            return true;
        };
        if let Some(mid) = entry.message_id.as_deref() {
            return cutoff.prefix.contains(mid);
        }
        matches!(
            (cutoff.forked_at, DateTime::parse_from_rfc3339(&entry.created_at)),
            (Some(forked_at), Ok(created_at)) if created_at <= forked_at
        )
    }
}

pub fn format_active_plan_section(active_plan: Option<&WorkflowState>) -> Option<String> {
    let wf = active_plan?;
    if !matches!(
        wf.stage,
        WorkflowStage::Execute | WorkflowStage::Dispatched | WorkflowStage::Verify
    ) {
        return None;
    }
    let goal = sanitize_single_line_metadata(&wf.summary);
    if goal.is_empty() && wf.steps.is_empty() {
        return None;
    }
    let mut lines = vec!["[ACTIVE APPROVED PLAN]".to_string()];
    if !goal.is_empty() {
        lines.push(format!("Goal: {goal}"));
    }
    lines.push(format!("Stage: {:?}", wf.stage));
    if !wf.steps.is_empty() {
        lines.push("Steps:".to_string());
        for step in &wf.steps {
            let mark = if step.done { "x" } else { " " };
            let mut line = format!(
                "- [{mark}] {}: {}",
                sanitize_single_line_metadata(&step.id),
                sanitize_single_line_metadata(&step.title)
            );
            let risk = sanitize_single_line_metadata(&step.risk);
            if !risk.is_empty() {
                line.push_str(&format!(" (risk: {risk})"));
            }
            let files: Vec<String> = step
                .files
                .iter()
                .map(|f| sanitize_single_line_metadata(f))
                .filter(|s| !s.is_empty())
                .collect();
            if !files.is_empty() {
                line.push_str(&format!(" [files: {}]", files.join(", ")));
            }
            if let Some(ev) = step
                .evidence
                .as_deref()
                .map(sanitize_single_line_metadata)
                .filter(|s| !s.is_empty())
            {
                line.push_str(&format!(" [evidence: {ev}]"));
            }
            lines.push(line);
        }
    }
    if !wf.verification.is_empty() {
        lines.push("Verification:".to_string());
        for item in &wf.verification {
            let clean = sanitize_single_line_metadata(item);
            if !clean.is_empty() {
                lines.push(format!("- {clean}"));
            }
        }
    }
    Some(lines.join("\n"))
}

#[derive(Debug, Default, Clone, Copy)]
struct ConvUsageTotals {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    last_root_context_tokens: Option<u64>,
    last_root_context_window: Option<u64>,
    last_root_compaction_threshold: Option<u64>,
}

#[derive(Default)]
pub struct PiUsageTracker {
    by_conversation: Mutex<HashMap<String, ConvUsageTotals>>,
}

impl PiUsageTracker {
    pub fn clear_conversation(&self, conversation_id: &str) {
        lock_std(&self.by_conversation).remove(conversation_id);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_turn_usage(
        &self,
        run_id: &str,
        conversation_id: &str,
        message_id: &str,
        turn: u32,
        reported: &GatewayReportedUsage,
        is_root_context_request: bool,
        context_window: Option<u64>,
        compaction_threshold: Option<u64>,
        seq: Option<u64>,
    ) -> RunUsagePayload {
        let input_tokens = reported.prompt_tokens.map(u64::from);
        let output_tokens = reported.completion_tokens.map(u64::from);
        let (
            context_tokens,
            effective_window,
            effective_threshold,
            conversation_input_tokens,
            conversation_output_tokens,
        ) = {
            let mut guard = lock_std(&self.by_conversation);
            let entry = guard
                .entry(conversation_id.to_string())
                .or_insert(ConvUsageTotals {
                    input_tokens: Some(0),
                    output_tokens: Some(0),
                    last_root_context_tokens: None,
                    last_root_context_window: None,
                    last_root_compaction_threshold: None,
                });
            entry.input_tokens = entry
                .input_tokens
                .zip(input_tokens)
                .map(|(sum, c)| sum.saturating_add(c));
            entry.output_tokens = entry
                .output_tokens
                .zip(output_tokens)
                .map(|(sum, c)| sum.saturating_add(c));
            if is_root_context_request {
                let ctx_tok = reported.context_tokens().map(u64::from);
                entry.last_root_context_tokens = ctx_tok;
                entry.last_root_context_window = context_window;
                entry.last_root_compaction_threshold = compaction_threshold;
            }
            (
                entry.last_root_context_tokens,
                entry.last_root_context_window,
                entry.last_root_compaction_threshold,
                entry.input_tokens,
                entry.output_tokens,
            )
        };

        RunUsagePayload {
            run_id: run_id.to_string(),
            conversation_id: conversation_id.to_string(),
            message_id: message_id.to_string(),
            turn,
            input_tokens,
            output_tokens,
            context_tokens,
            context_window: effective_window,
            compaction_threshold: effective_threshold,
            conversation_input_tokens,
            conversation_output_tokens,
            seq,
        }
    }
}

pub fn persist_tail_run_items(
    store: &SqliteStore,
    assistant_id: &str,
    run_id: &str,
    parsed_tail: &[Value],
) {
    let mut turn: u32 = 0;
    for rec in parsed_tail {
        if rec.get("type").and_then(Value::as_str) != Some("message") {
            continue;
        }
        match rec.pointer("/message/role").and_then(Value::as_str) {
            Some("assistant") => {
                let Some(arr) = rec.pointer("/message/content").and_then(Value::as_array) else {
                    continue;
                };
                if arr
                    .iter()
                    .any(|b| b.get("type").and_then(Value::as_str) == Some("toolCall"))
                {
                    turn = turn.saturating_add(1);
                }
                for block in arr {
                    if block.get("type").and_then(Value::as_str) != Some("toolCall") {
                        continue;
                    }
                    let cid = block.get("id").and_then(Value::as_str).unwrap_or("");
                    let name = block.get("name").and_then(Value::as_str).unwrap_or("");
                    if cid.is_empty() || name.is_empty() {
                        continue;
                    }
                    let args_str = match block.get("arguments") {
                        Some(Value::String(s)) => s.clone(),
                        Some(other) => {
                            serde_json::to_string(other).unwrap_or_else(|_| "{}".to_string())
                        }
                        None => "{}".to_string(),
                    };
                    if let Err(err) = store.append_run_item(
                        assistant_id,
                        run_id,
                        turn.max(1),
                        &RunItem::FunctionCall {
                            call_id: cid.to_string(),
                            name: name.to_string(),
                            arguments: args_str,
                        },
                    ) {
                        tracing::warn!(module = "PI", code = %err.code(), assistant_id, run_id, error = %err, "Failed persisting tail FunctionCall run_item");
                    }
                }
            }
            Some("toolResult") => {
                let cid = rec
                    .pointer("/message/toolCallId")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if cid.is_empty() {
                    continue;
                }
                let mut out_text = String::new();
                if let Some(arr) = rec.pointer("/message/content").and_then(Value::as_array) {
                    for b in arr {
                        if let Some(t) = b.get("text").and_then(Value::as_str) {
                            out_text.push_str(t);
                        }
                    }
                }
                if let Err(err) = store.append_run_item(
                    assistant_id,
                    run_id,
                    turn.max(1),
                    &RunItem::FunctionCallOutput {
                        call_id: cid.to_string(),
                        output: out_text,
                    },
                ) {
                    tracing::warn!(module = "PI", code = %err.code(), assistant_id, run_id, error = %err, "Failed persisting tail FunctionCallOutput run_item");
                }
            }
            _ => {}
        }
    }
}

fn format_node_for_bot(
    node: &MessageNode,
    bot: &GroupBot,
    roster: &[GroupBot],
) -> (&'static str, String) {
    match node.role {
        MessageRole::User | MessageRole::System | MessageRole::Tool => {
            ("user", node.content.clone())
        }
        MessageRole::Assistant if node.bot_id.as_deref() == Some(bot.id.as_str()) => {
            ("assistant", node.content.clone())
        }
        MessageRole::Assistant => {
            let speaker = node
                .bot_id
                .as_deref()
                .and_then(|id| roster.iter().find(|m| m.id == id))
                .map_or("Assistant", |m| m.name.as_str());
            (
                "user",
                wrap_untrusted_block(
                    "untrusted_history",
                    r#"kind="group_member""#,
                    &format!("[{speaker}]: {}", node.content),
                ),
            )
        }
    }
}

pub(crate) fn write_bot_session_history(
    store: &SqliteStore,
    session_path: &Path,
    cwd: &Path,
    bot: &GroupBot,
    roster: &[GroupBot],
    slice: &[&MessageNode],
) -> AppResult<String> {
    if let Some(parent) = session_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let formatted: Vec<(&'static str, &MessageNode, String)> = slice
        .iter()
        .map(|node| {
            let (role, text) = format_node_for_bot(node, bot, roster);
            (role, *node, text)
        })
        .collect();

    let (prior, last_prompt) = match formatted.split_last() {
        Some((last, rest)) => (rest, last.2.clone()),
        None => (&[][..], String::new()),
    };

    let own_ids: Vec<&str> = prior
        .iter()
        .filter(|(role, _, _)| *role == "assistant")
        .map(|(_, node, _)| node.id.as_str())
        .collect();
    let mut stored_items = if own_ids.is_empty() {
        HashMap::new()
    } else {
        (store as &dyn Store).run_items(&own_ids)?
    };

    let now_ms = Utc::now().timestamp_millis();
    let zero_usage = json!({
        "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0, "totalTokens": 0,
        "cost": { "input": 0.0, "output": 0.0, "cacheRead": 0.0, "cacheWrite": 0.0, "total": 0.0, "totalFromProvider": false }
    });
    let mut lines: Vec<String> = Vec::with_capacity(prior.len() + 1);
    lines.push(serde_json::to_string(&json!({
        "type": "session",
        "version": 3,
        "id": format!("grp-{}-{}", bot.id, Uuid::new_v4()),
        "timestamp": Utc::now().to_rfc3339(),
        "cwd": cwd.to_string_lossy(),
    }))?);

    let mut parent_entry_id: Option<String> = None;
    for (role, node, text) in prior {
        if *role == "assistant" {
            if text.trim().is_empty() && !stored_items.contains_key(&node.id) {
                continue;
            }
            if let Some(items) = stored_items.remove(&node.id) {
                let mut call_names: HashMap<String, String> = HashMap::new();
                for (r_idx, rec) in items.iter().enumerate() {
                    match &rec.item {
                        RunItem::FunctionCall {
                            call_id,
                            name,
                            arguments,
                        } => {
                            call_names.insert(call_id.clone(), name.clone());
                            let args_val = serde_json::from_str::<Value>(arguments)
                                .unwrap_or_else(|_| json!({}));
                            let tc_eid = format!("{}-tc-{r_idx}", node.id);
                            lines.push(serde_json::to_string(&json!({
                                "type": "message",
                                "id": tc_eid,
                                "parentId": parent_entry_id,
                                "timestamp": node.created_at,
                                "message": {
                                    "role": "assistant",
                                    "content": [{ "type": "toolCall", "id": call_id, "name": name, "arguments": args_val }],
                                    "api": "openai-responses",
                                    "provider": super::config::PI_PROVIDER_ID,
                                    "model": bot.model_id,
                                    "usage": zero_usage,
                                    "stopReason": "toolUse",
                                    "timestamp": now_ms,
                                }
                            }))?);
                            parent_entry_id = Some(tc_eid);
                        }
                        RunItem::FunctionCallOutput { call_id, output } => {
                            let tname = call_names.get(call_id).map_or("", String::as_str);
                            let tr_eid = format!("{}-tr-{r_idx}", node.id);
                            lines.push(serde_json::to_string(&json!({
                                "type": "message",
                                "id": tr_eid,
                                "parentId": parent_entry_id,
                                "timestamp": node.created_at,
                                "message": {
                                    "role": "toolResult",
                                    "toolCallId": call_id,
                                    "toolName": tname,
                                    "content": [{ "type": "text", "text": output }],
                                    "isError": false,
                                    "timestamp": now_ms,
                                }
                            }))?);
                            parent_entry_id = Some(tr_eid);
                        }
                    }
                }
            }
        }
        let eid = node.id.clone();
        let message_obj = if *role == "assistant" {
            json!({
                "role": "assistant",
                "content": [{ "type": "text", "text": text }],
                "api": "openai-responses",
                "provider": super::config::PI_PROVIDER_ID,
                "model": bot.model_id,
                "usage": zero_usage,
                "stopReason": "stop",
                "timestamp": now_ms,
            })
        } else {
            json!({
                "role": "user",
                "content": [{ "type": "text", "text": text }],
                "timestamp": now_ms,
            })
        };
        lines.push(serde_json::to_string(&json!({
            "type": "message",
            "id": eid,
            "parentId": parent_entry_id,
            "timestamp": node.created_at,
            "message": message_obj,
        }))?);
        parent_entry_id = Some(eid);
    }

    let tmp_path = session_path.with_extension("jsonl.tmp");
    {
        let mut f = std::fs::File::create(&tmp_path)?;
        for line in &lines {
            f.write_all(line.as_bytes())?;
            f.write_all(b"\n")?;
        }
        f.sync_all()?;
    }
    std::fs::rename(&tmp_path, session_path)?;
    Ok(last_prompt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel::ReasoningEffort;
    use proptest::test_runner::{Config, TestRunner};
    use store::SecretBackendMode;

    #[test]
    fn persist_tail_run_items_stores_under_assistant_id_and_replays_in_bot_history() {
        let strategy = ("[a-z0-9]{4,10}", "[A-Za-z0-9 _-]{1,40}");
        let mut runner = TestRunner::new(Config::with_cases(32));
        runner
            .run(&strategy, |(call_suffix, output_text)| {
                let tmp = tempfile::tempdir().expect("tempdir");
                let store = SqliteStore::open_with_secret_mode(
                    tmp.path().join("items.db"),
                    SecretBackendMode::File,
                )
                .expect("open store");
                let conv = store
                    .create_conversation(Some("Group Items".into()), None, None)
                    .expect("conv");
                let user1 = store
                    .add_message_branch(
                        &conv.id,
                        None,
                        MessageRole::User,
                        None,
                        "Turn 1".into(),
                        None,
                        Vec::new(),
                        None,
                    )
                    .expect("user1");
                let bot = GroupBot {
                    id: "a".into(),
                    name: "Astra".into(),
                    model_id: kernel::DEFAULT_MODEL_ID.into(),
                    role: None,
                    reasoning_effort: ReasoningEffort::Default,
                    palace_id: None,
                };
                let asst1 = (&store as &dyn Store)
                    .add_bot_reply(&conv.id, &user1.id, &bot, "Done.".into())
                    .expect("asst1");
                let user2 = store
                    .add_message_branch(
                        &conv.id,
                        Some(asst1.id.clone()),
                        MessageRole::User,
                        None,
                        "Turn 2".into(),
                        None,
                        Vec::new(),
                        None,
                    )
                    .expect("user2");

                let call_id = format!("call_{call_suffix}");
                let run_id = format!("run_{call_suffix}");
                let tail = vec![
                    json!({
                        "type": "message",
                        "message": {
                            "role": "assistant",
                            "content": [{
                                "type": "toolCall",
                                "id": call_id,
                                "name": "ssh_exec",
                                "arguments": { "host": "prod", "command": "uptime" }
                            }]
                        }
                    }),
                    json!({
                        "type": "message",
                        "message": {
                            "role": "toolResult",
                            "toolCallId": call_id,
                            "toolName": "ssh_exec",
                            "content": [{ "type": "text", "text": output_text }]
                        }
                    }),
                ];

                persist_tail_run_items(&store, &asst1.id, &run_id, &tail);
                let stored = (&store as &dyn Store)
                    .run_items(&[asst1.id.as_str()])
                    .expect("load run_items");
                let items = stored.get(&asst1.id).expect("items under assistant_id");
                assert_eq!(items.len(), 2);
                assert_eq!(items[0].turn, 1);

                let sess_file = tmp.path().join("bot-a.jsonl");
                let slice = [&user1, &asst1, &user2];
                let prompt = write_bot_session_history(
                    &store,
                    &sess_file,
                    tmp.path(),
                    &bot,
                    std::slice::from_ref(&bot),
                    &slice,
                )
                .expect("write history");
                assert_eq!(prompt, "Turn 2");
                let written = std::fs::read_to_string(&sess_file).expect("read jsonl");
                assert!(written.contains(&call_id));
                assert!(written.contains(&output_text));
                assert!(written.contains("\"totalTokens\":0"));
                Ok(())
            })
            .expect("proptest");
    }

    #[test]
    fn split_side_chat_chain_keeps_all_copied_ancestors_as_reference_across_sibling_branches() {
        fn node(id: String, role: MessageRole) -> MessageNode {
            MessageNode {
                id,
                conversation_id: "c1".into(),
                parent_id: None,
                children_ids: Vec::new(),
                active_child_id: None,
                role,
                model: None,
                bot_id: None,
                content: "msg".into(),
                reasoning: None,
                reasoning_duration_ms: None,
                muted_from_context: false,
                token_count: 4,
                attachments: Vec::new(),
                token_usage: None,
                created_at: "2026-12-01T00:00:00Z".into(),
            }
        }
        let mut runner = TestRunner::new(Config::with_cases(64));
        runner
            .run(
                &(1usize..=8, 0usize..=8, 0usize..=6),
                |(ref_len, branch_at, local_len)| {
                    let depth = branch_at.min(ref_len);
                    let inherited: HashSet<String> =
                        (0..ref_len).map(|i| format!("inh-{i}")).collect();
                    let mut chain: Vec<MessageNode> = (0..depth)
                        .map(|i| node(format!("inh-{i}"), MessageRole::User))
                        .collect();
                    chain.extend(
                        (0..local_len).map(|j| node(format!("loc-{j}"), MessageRole::User)),
                    );
                    let (ref_prefix, local_turns) = split_side_chat_chain(&chain, &inherited);
                    assert_eq!((ref_prefix.len(), local_turns.len()), (depth, local_len));
                    assert!(ref_prefix.iter().all(|n| inherited.contains(&n.id)));
                    assert!(local_turns.iter().all(|n| !inherited.contains(&n.id)));
                    Ok(())
                },
            )
            .expect("proptest");
    }
}
