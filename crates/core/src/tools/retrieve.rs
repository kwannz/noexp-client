use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::context::recall::{
    format_recalled_memories_block, recall_mounted_memories, DEFAULT_RECALL_BUDGET_TOKENS,
    DEFAULT_RECALL_LIMIT,
};
use kernel::{AppError, AppResult, Embedder, MemorySearchHit, MemoryStore};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetrieveToolInput {
    pub query: String,
    #[serde(default)]
    pub palace: Option<String>,
    #[serde(default)]
    pub room: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetrieveToolOutput {
    pub hits: Vec<MemorySearchHit>,
    pub formatted: String,
}

pub struct RetrieveToolContext<'a> {
    pub mounted_palace_ids: &'a [String],
    pub keyword_only_palaces: &'a HashSet<String>,
    pub store: &'a dyn MemoryStore,
    pub embedder: Option<&'a dyn Embedder>,
    pub budget_tokens: usize,
}

/// Executes the `retrieve(query, palace?, room?)` tool strictly scoped to the
/// conversation's mounted palaces (enforcing palace isolation, Section 6.6).
pub async fn execute_retrieve_tool(
    input: &RetrieveToolInput,
    ctx: &RetrieveToolContext<'_>,
) -> AppResult<RetrieveToolOutput> {
    let query = input.query.trim();
    if query.is_empty() {
        return Err(AppError::InvalidInput(
            "retrieve requires a non-empty query".to_string(),
        ));
    }
    if ctx.mounted_palace_ids.is_empty() {
        return Ok(RetrieveToolOutput {
            hits: Vec::new(),
            formatted: "No memory palaces are mounted for this conversation.".to_string(),
        });
    }

    let target_palaces: Vec<String> = match input.palace.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(requested) => {
            if !ctx.mounted_palace_ids.iter().any(|p| p == requested) {
                return Err(AppError::InvalidInput(format!(
                    "Palace '{requested}' is not mounted in this conversation"
                )));
            }
            vec![requested.to_string()]
        }
        None => ctx.mounted_palace_ids.to_vec(),
    };

    let limit = input.limit.unwrap_or(DEFAULT_RECALL_LIMIT).clamp(1, 32);
    let budget = if ctx.budget_tokens == 0 {
        DEFAULT_RECALL_BUDGET_TOKENS
    } else {
        ctx.budget_tokens
    };

    let hits = recall_mounted_memories(
        &target_palaces,
        ctx.keyword_only_palaces,
        ctx.store,
        ctx.embedder,
        query,
        input.room.as_deref(),
        budget,
        limit,
    )
    .await?;

    let formatted = if hits.is_empty() {
        "No matching memories found.".to_string()
    } else {
        format_recalled_memories_block(&hits)
    };
    Ok(RetrieveToolOutput { hits, formatted })
}
