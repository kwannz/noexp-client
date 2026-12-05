//! 职责：为每次 pi 上下文请求补充真实记忆与匹配工作区指令。
//! 边界与依赖：复用 memory recall 与 workspace_context；不增加侧车接口或权限。
//! 核心不变量：工作区规则每次重新读取；外部文本保持不可信边界，失败返回桥接错误。
use super::bridge::PiTurnBridgeContext;
use core::context::{
    format_recalled_memories_block, recall_mounted_memories, DEFAULT_RECALL_BUDGET_TOKENS,
    DEFAULT_RECALL_LIMIT,
};
use kernel::{AppResult, MemoryStore};
use serde_json::{json, Value};
use std::collections::HashSet;

impl PiTurnBridgeContext {
    pub(super) async fn handle_recall_context(&self, payload: &Value) -> AppResult<Value> {
        if payload
            .get("hasUntrustedToolOutput")
            .and_then(Value::as_bool)
            == Some(true)
        {
            self.mark_tainted_by_untrusted();
        }
        let paths: Vec<String> = match payload.get("contextFiles") {
            Some(value) => serde_json::from_value(value.clone())?,
            None => Vec::new(),
        };
        let workspace = if self.has_bound_workspace {
            let root = self.workspace_cwd.clone();
            let managed = self
                .store
                .get_conversation(&self.conversation_id)?
                .worktree_path
                .is_some();
            tokio::task::spawn_blocking(move || {
                crate::workspace_context::rules_for_paths(&root, managed, &paths)
            })
            .await
            .map_err(|err| {
                kernel::AppError::Internal(format!("Context rule loading failed: {err}"))
            })??
        } else {
            String::new()
        };
        let mut response = json!({});
        if !workspace.is_empty() {
            self.mark_tainted_by_untrusted();
            response["workspaceInstructions"] = Value::String(core::context::wrap_untrusted_block(
                "untrusted_workspace_instructions",
                "",
                &workspace,
            ));
        }
        let query = self
            .recall_query_override
            .as_deref()
            .or_else(|| payload.get("query").and_then(Value::as_str))
            .map(str::trim)
            .unwrap_or("");
        if query.is_empty() {
            return Ok(response);
        }

        let target_palaces: Vec<String> = if let Some(ref bot_palace) = self.group_bot_palace_id {
            vec![bot_palace.clone()]
        } else {
            let bot_palaces: HashSet<String> = self
                .store
                .list_group_bots(&self.conversation_id)?
                .into_iter()
                .filter_map(|b| b.palace_id)
                .collect();
            self.store
                .list_conversation_palaces(&self.conversation_id)?
                .into_iter()
                .filter(|m| !bot_palaces.contains(&m.palace_id))
                .map(|m| m.palace_id)
                .collect()
        };
        if target_palaces.is_empty() {
            return Ok(response);
        }

        let conv = self.store.get_conversation(&self.conversation_id)?;
        let cutoff = super::side_chat::ForkMemoryCutoff::for_conversation(&self.store, &conv)?;
        let mut hits = recall_mounted_memories(
            &target_palaces,
            self.memory.as_ref() as &dyn MemoryStore,
            query,
            None,
            DEFAULT_RECALL_BUDGET_TOKENS,
            DEFAULT_RECALL_LIMIT,
        )
        .await?;
        hits.retain(|hit| cutoff.allows(&hit.entry));
        if hits.is_empty() {
            return Ok(response);
        }
        let block = format_recalled_memories_block(&hits);
        response["systemMessage"] =
            Value::String(format!("<untrusted_memory>\n{block}\n</untrusted_memory>"));
        Ok(response)
    }
}
