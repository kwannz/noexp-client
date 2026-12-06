//! 职责：提供旁支对话（Side Chat）历史引用封装、窗口预算门禁（`CTX-012`）、分叉记忆召回截断（`SIDE-01`）、附件索引格式化、活动计划格式化与按会话用量累计器。
//! 边界与依赖：位于 `crates/app/src/pi`，复用 `core::context` 边界中和原语、`store::pi_exporter` JSONL 编解码器与 `store::SqliteStore`。
//! 核心不变量/约束：（1）分叉前缀消息一律封装为单条不可执行 `<untrusted_history kind="side_reference">`；（2）网关省略 `usage` 时累计值严格保持 `None`（零估算回退）。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;

use chrono::{DateTime, FixedOffset, Utc};
pub use core::context::{sanitize_single_line_metadata, wrap_untrusted_block};
use kernel::{
    estimate_tokens, AppError, AppResult, Attachment, Conversation, ErrorClass,
    GatewayReportedUsage, GroupBot, MemoryEntry, MessageNode, MessageRole, RunUsagePayload, Store,
    WorkflowStage, WorkflowState,
};
use serde_json::{json, Value};
use store::pi_exporter::{decode_tail_run_items, encode_run_items_jsonl_steps};
use store::{rewrite_jsonl_tail_atomically, serialize_assistant_jsonl_message, SqliteStore};
use uuid::Uuid;

use super::runtime::lock_std;

fn format_size_bytes(b: u64) -> String {
    if b >= 1_048_576 {
        format!("{:.1} MB", b as f64 / 1_048_576.0)
    } else if b >= 1_024 {
        format!("{:.1} KB", b as f64 / 1_024.0)
    } else {
        format!("{b} B")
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
        if self.estimated_tokens.saturating_add(256) >= total_window {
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
    let (mut entries, mut attachments, mut extra_tokens) = (Vec::new(), Vec::new(), 0_u32);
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
        extra_tokens =
            extra_tokens.saturating_add(saved_tc.saturating_sub(estimate_tokens(&node.content)));
        entries.push(entry);
    }
    (!entries.is_empty()).then(|| {
        let content = wrap_untrusted_block(
            "untrusted_history",
            r#"kind="side_reference""#,
            &entries.join("\n\n"),
        );
        let estimated_tokens = estimate_tokens(&content).saturating_add(extra_tokens);
        SideReferenceBundle {
            content,
            attachments,
            estimated_tokens,
        }
    })
}

pub fn inherited_reference_ids(
    store: &SqliteStore,
    context_end_message_id: Option<&str>,
) -> AppResult<HashSet<String>> {
    match context_end_message_id {
        None => Ok(HashSet::new()),
        Some(ref_end) => Ok(ancestors_through_node(store, ref_end)?
            .into_iter()
            .map(|n| n.id)
            .collect()),
    }
}

pub fn split_side_chat_chain<'a>(
    chain: &'a [MessageNode],
    inherited_ids: &HashSet<String>,
) -> (&'a [MessageNode], &'a [MessageNode]) {
    chain.split_at(
        chain
            .iter()
            .take_while(|n| inherited_ids.contains(&n.id))
            .count(),
    )
}

pub fn ancestors_through_node(store: &SqliteStore, leaf_id: &str) -> AppResult<Vec<MessageNode>> {
    let (mut rev, mut visited, mut cur) = (Vec::new(), HashSet::new(), Some(leaf_id.to_string()));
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
    if let Some(ref_end) = conv.context_end_message_id.as_deref() {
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
    if !split_side_chat_chain(&active_path, &inherited_ids)
        .1
        .iter()
        .any(|n| n.role == MessageRole::User)
    {
        return Err(AppError::InvalidInput(
            "Nothing to compact: side chat has no local messages after its reference prefix."
                .into(),
        ));
    }
    Ok(())
}

pub struct ForkMemoryCutoff {
    sources: HashMap<String, (HashSet<String>, Option<DateTime<FixedOffset>>)>,
}

impl ForkMemoryCutoff {
    pub fn for_conversation(store: &SqliteStore, conversation: &Conversation) -> AppResult<Self> {
        let mut sources = HashMap::new();
        let (mut source_id, mut fork_mid) = (
            conversation.parent_conversation_id.clone(),
            conversation.fork_message_id.clone(),
        );
        while let Some(id) = source_id {
            if id == conversation.id || sources.contains_key(&id) {
                return Err(AppError::Internal(format!(
                    "Side chat {} has a cycle in its source chats at {id}",
                    conversation.id
                )));
            }
            let chain = match fork_mid.as_deref() {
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
            sources.insert(id, (prefix, forked_at));
            (source_id, fork_mid) = (source.parent_conversation_id, source.fork_message_id);
        }
        Ok(Self { sources })
    }

    pub fn allows(&self, entry: &MemoryEntry) -> bool {
        let Some((prefix, forked_at)) = entry
            .conversation_id
            .as_deref()
            .and_then(|id| self.sources.get(id))
        else {
            return true;
        };
        match entry.message_id.as_deref() {
            Some(mid) => prefix.contains(mid),
            None => {
                matches!((*forked_at, DateTime::parse_from_rfc3339(&entry.created_at)), (Some(f_at), Ok(c_at)) if c_at <= f_at)
            }
        }
    }
}

pub fn format_active_plan_section(active_plan: Option<&WorkflowState>) -> Option<String> {
    let wf = active_plan.filter(|w| {
        matches!(
            w.stage,
            WorkflowStage::Execute | WorkflowStage::Dispatched | WorkflowStage::Verify
        )
    })?;
    let goal = sanitize_single_line_metadata(&wf.summary);
    if goal.is_empty() && wf.steps.is_empty() {
        return None;
    }
    let mut lines = vec!["[ACTIVE APPROVED PLAN]".to_string()];
    if !goal.is_empty() {
        lines.push(format!("Goal: {goal}"));
    }
    lines.push(format!(
        "Stage: {}",
        if wf.stage == WorkflowStage::Verify {
            "Verify"
        } else {
            "Execute"
        }
    ));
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
    let verifs: Vec<String> = wf
        .verification
        .iter()
        .map(|i| sanitize_single_line_metadata(i))
        .filter(|s| !s.is_empty())
        .map(|s| format!("- {s}"))
        .collect();
    if !verifs.is_empty() {
        lines.push("Verification:".to_string());
        lines.extend(verifs);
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
        let (in_tok, out_tok) = (
            reported.prompt_tokens.map(u64::from),
            reported.completion_tokens.map(u64::from),
        );
        let mut guard = lock_std(&self.by_conversation);
        let e = guard
            .entry(conversation_id.to_string())
            .or_insert(ConvUsageTotals {
                input_tokens: Some(0),
                output_tokens: Some(0),
                ..Default::default()
            });
        e.input_tokens = e.input_tokens.zip(in_tok).map(|(a, b)| a.saturating_add(b));
        e.output_tokens = e
            .output_tokens
            .zip(out_tok)
            .map(|(a, b)| a.saturating_add(b));
        if is_root_context_request {
            e.last_root_context_tokens = reported.context_tokens().map(u64::from);
            e.last_root_context_window = context_window;
            e.last_root_compaction_threshold = compaction_threshold;
        }
        RunUsagePayload {
            run_id: run_id.to_string(),
            conversation_id: conversation_id.to_string(),
            message_id: message_id.to_string(),
            turn,
            input_tokens: in_tok,
            output_tokens: out_tok,
            context_tokens: e.last_root_context_tokens,
            context_window: e.last_root_context_window,
            compaction_threshold: e.last_root_compaction_threshold,
            conversation_input_tokens: e.input_tokens,
            conversation_output_tokens: e.output_tokens,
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
    for (turn, item) in decode_tail_run_items(parsed_tail) {
        if let Err(err) = store.append_run_item(assistant_id, run_id, turn.max(1), &item) {
            tracing::warn!(module = "PI", code = %err.code(), assistant_id, run_id, error = %err, "Failed persisting tail run_item");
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
    let (prior, last_prompt) = formatted
        .split_last()
        .map_or((&[][..], String::new()), |(last, rest)| {
            (rest, last.2.clone())
        });

    let own_ids: Vec<&str> = prior
        .iter()
        .filter(|(r, _, _)| *r == "assistant")
        .map(|(_, n, _)| n.id.as_str())
        .collect();
    let mut stored_items = if own_ids.is_empty() {
        HashMap::new()
    } else {
        (store as &dyn Store).run_items(&own_ids)?
    };

    let now_ms = Utc::now().timestamp_millis();
    let mut records = vec![json!({
        "type": "session", "version": 3, "id": format!("grp-{}-{}", bot.id, Uuid::new_v4()),
        "timestamp": Utc::now().to_rfc3339(), "cwd": cwd.to_string_lossy(),
    })];
    let mut prev_eid: Option<String> = None;
    let mut push_msg = |eid: String, ts: &str, message: Value| {
        records.push(json!({ "type": "message", "id": eid, "parentId": prev_eid, "timestamp": ts, "message": message }));
        prev_eid = Some(eid);
    };

    for (role, node, text) in prior {
        if *role == "assistant" {
            if text.trim().is_empty() && !stored_items.contains_key(&node.id) {
                continue;
            }
            if let Some(items) = stored_items.remove(&node.id) {
                for (eid, _, msg) in
                    encode_run_items_jsonl_steps(&node.id, &bot.model_id, now_ms, &items)
                {
                    push_msg(eid, &node.created_at, msg);
                }
            }
        }
        let message_obj = if *role == "assistant" {
            serialize_assistant_jsonl_message(
                vec![json!({ "type": "text", "text": text })],
                &bot.model_id,
                None,
                "stop",
                now_ms,
            )
        } else if node.attachments.is_empty() {
            json!({ "role": "user", "content": [{ "type": "text", "text": text }], "timestamp": now_ms })
        } else {
            let (u_text, u_imgs) =
                super::projector::encode_prompt_and_attachments(text, &node.attachments);
            let mut blocks = vec![json!({ "type": "text", "text": u_text })];
            blocks.extend(u_imgs);
            json!({ "role": "user", "content": blocks, "timestamp": now_ms })
        };
        push_msg(node.id.clone(), &node.created_at, message_obj);
    }

    rewrite_jsonl_tail_atomically(session_path, &[], &records)?;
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
        let mut runner = TestRunner::new(Config::with_cases(32));
        runner
            .run(&("[a-z0-9]{4,10}", "[A-Za-z0-9 _-]{1,40}"), |(sfx, out_txt)| {
                let tmp = tempfile::tempdir().expect("tempdir");
                let store = SqliteStore::open_with_secret_mode(tmp.path().join("items.db"), SecretBackendMode::File).expect("open store");
                let conv = store.create_conversation(Some("Group Items".into()), None, None).expect("conv");
                let u1 = store.add_message_branch(&conv.id, None, MessageRole::User, None, "Turn 1".into(), None, Vec::new(), None).expect("u1");
                let bot = GroupBot {
                    id: "a".into(),
                    name: "Astra".into(),
                    model_id: kernel::DEFAULT_MODEL_ID.into(),
                    role: None,
                    reasoning_effort: ReasoningEffort::Default,
                    palace_id: None,
                };
                let a1 = (&store as &dyn Store).add_bot_reply(&conv.id, &u1.id, &bot, "Done.".into()).expect("a1");
                let u2 = store.add_message_branch(&conv.id, Some(a1.id.clone()), MessageRole::User, None, "Turn 2".into(), None, Vec::new(), None).expect("u2");

                let (cid, rid) = (format!("call_{sfx}"), format!("run_{sfx}"));
                let tail = vec![
                    json!({ "type": "message", "message": { "role": "assistant", "content": [{ "type": "toolCall", "id": cid, "name": "ssh_exec", "arguments": { "host": "prod", "command": "uptime" } }] } }),
                    json!({ "type": "message", "message": { "role": "toolResult", "toolCallId": cid, "toolName": "ssh_exec", "content": [{ "type": "text", "text": out_txt }] } }),
                ];
                persist_tail_run_items(&store, &a1.id, &rid, &tail);
                let stored = (&store as &dyn Store).run_items(&[a1.id.as_str()]).expect("items");
                assert_eq!(stored[&a1.id].len(), 2);

                let sess = tmp.path().join("bot-a.jsonl");
                let prompt = write_bot_session_history(&store, &sess, tmp.path(), &bot, std::slice::from_ref(&bot), &[&u1, &a1, &u2]).expect("write");
                assert_eq!(prompt, "Turn 2");
                let written = std::fs::read_to_string(&sess).expect("read");
                assert!(written.contains(&cid) && written.contains(&out_txt));
                assert!(written.contains("\"totalTokens\":0"));
                Ok(())
            })
            .expect("proptest");
    }

    #[test]
    fn split_side_chat_chain_keeps_all_copied_ancestors_as_reference_across_sibling_branches() {
        let mk = |id: String| MessageNode {
            id,
            conversation_id: "c1".into(),
            parent_id: None,
            children_ids: Vec::new(),
            active_child_id: None,
            role: MessageRole::User,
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
        };
        let mut runner = TestRunner::new(Config::with_cases(64));
        runner
            .run(
                &(1usize..=8, 0usize..=8, 0usize..=6),
                |(ref_len, branch_at, loc_len)| {
                    let depth = branch_at.min(ref_len);
                    let inherited: HashSet<String> =
                        (0..ref_len).map(|i| format!("inh-{i}")).collect();
                    let mut chain: Vec<MessageNode> =
                        (0..depth).map(|i| mk(format!("inh-{i}"))).collect();
                    chain.extend((0..loc_len).map(|j| mk(format!("loc-{j}"))));
                    let (ref_prefix, local_turns) = split_side_chat_chain(&chain, &inherited);
                    assert_eq!((ref_prefix.len(), local_turns.len()), (depth, loc_len));
                    assert!(ref_prefix.iter().all(|n| inherited.contains(&n.id)));
                    assert!(local_turns.iter().all(|n| !inherited.contains(&n.id)));
                    Ok(())
                },
            )
            .expect("proptest");
    }
}

#[cfg(test)]
mod boundary_tests {
    use super::SideReferenceBundle;

    #[test]
    fn side_reference_keeps_the_256_token_instruction_boundary() {
        for estimated_tokens in [0, 1, 1000, u32::MAX - 512] {
            let reference = SideReferenceBundle {
                content: String::new(),
                attachments: Vec::new(),
                estimated_tokens,
            };
            for remaining in [0, 255, 256, 257, 300, 512] {
                assert_eq!(
                    reference
                        .verify_fits_context_window(estimated_tokens + remaining)
                        .is_ok(),
                    remaining > 256,
                    "estimate={estimated_tokens}, remaining={remaining}"
                );
            }
        }
    }
}
