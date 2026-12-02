mod history;
pub(crate) use history::{ancestors_through, history_before_reply, RunHistory};
pub mod budget;
pub mod compactor;
pub mod stored_output;
pub mod rag;
pub mod recall;


pub use budget::{calculate_token_budget, calculate_token_budget_with_extras, model_context_window};
pub(crate) use compactor::{assess_compaction_need, CompactionDecision};
pub use compactor::{
    compact_conversation_with_model, maybe_compact_context, validate_single_message_fits,
    CompactionReport, LEVEL2_TRIM_THRESHOLD_PCT, LEVEL3_SUMMARY_THRESHOLD_PCT, LEVEL3_TARGET_PCT,
};
pub use stored_output::store_large_output;
pub use rag::{mmr_select, rrf_fuse, DEFAULT_RRF_K};
pub use recall::{
    auto_distill_pure_user_memories, extract_pure_user_distill_candidates,
    format_recalled_memories_block, recall_mounted_memories, sanitize_memory_content,
    DistillCandidate, DistillableTurn, DEFAULT_MEMORY_ROOM, DEFAULT_RECALL_BUDGET_TOKENS,
    DEFAULT_RECALL_LIMIT,
};
