//! 职责：Layer 0 上下文召回、RAG 融合（RRF + MMR）、大输出落盘与模型结构化摘要模块入口。
//! 边界与依赖：位于 `crates/core/src/context`（Layer 0），仅依赖 `kernel`。
//! 核心不变量/约束：严守单向分层，不引用同层 `guard` 或任何上层模块。

pub(crate) mod aux_turn;
pub mod compactor;
mod cut_point;
mod history;
pub mod rag;
pub mod recall;
pub mod stored_output;
mod summary_prompt;

pub use compactor::compact_conversation_with_model;
pub(crate) use history::RunHistory;
pub use rag::{mmr_select, rrf_fuse, DEFAULT_RRF_K};
pub use recall::{
    auto_distill_pure_user_memories, escape_untrusted_boundary,
    extract_pure_user_distill_candidates, format_recalled_memories_block, recall_mounted_memories,
    sanitize_memory_content, sanitize_single_line_metadata, wrap_untrusted_block, DistillCandidate,
    DistillableTurn, DEFAULT_MEMORY_ROOM, DEFAULT_RECALL_BUDGET_TOKENS, DEFAULT_RECALL_LIMIT,
};
pub use stored_output::store_large_output;
pub use summary_prompt::FileTools;
