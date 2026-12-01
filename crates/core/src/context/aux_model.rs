//! Auxiliary model routing (M20 §3, Card 3.5).
//!
//! Lives in Layer 0 (`context`) so both Layer 0 (`compactor`) and Layer 1 (`prompt::text_gen` /
//! `prompt::compiler`) can share the single canonical routing function without violating the
//! strictly downward `crates/core` layer boundary (Rule 3).

use kernel::{GlobalConfig, DEFAULT_MODEL_ID};

/// Auxiliary non-chat model tasks (M20 §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuxTaskKind {
    PromptEnhance,
    ContextCompaction,
    CommitMessage,
    BranchName,
    ConversationTitle,
}

/// Resolves the target model ID for an auxiliary task:
/// - `PromptEnhance | ContextCompaction | ConversationTitle`: `config.auxiliary_model` -> `conversation_active_model` -> `config.default_model` -> `DEFAULT_MODEL_ID`
/// - `CommitMessage | BranchName`: `config.commit_model` -> `config.auxiliary_model` -> `config.default_model` -> `DEFAULT_MODEL_ID`
pub fn resolve_auxiliary_model(
    config: &GlobalConfig,
    task_kind: AuxTaskKind,
    conversation_active_model: Option<&str>,
) -> String {
    let pick = |candidate: Option<&str>| -> Option<String> {
        candidate
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
    };
    let resolved = match task_kind {
        AuxTaskKind::PromptEnhance
        | AuxTaskKind::ContextCompaction
        | AuxTaskKind::ConversationTitle => pick(config.auxiliary_model.as_deref())
            .or_else(|| pick(conversation_active_model))
            .or_else(|| pick(Some(config.default_model.as_str()))),
        AuxTaskKind::CommitMessage | AuxTaskKind::BranchName => {
            pick(config.commit_model.as_deref())
                .or_else(|| pick(config.auxiliary_model.as_deref()))
                .or_else(|| pick(Some(config.default_model.as_str())))
        }
    };
    match resolved {
        Some(model_id) => model_id,
        None => DEFAULT_MODEL_ID.to_string(),
    }
}
