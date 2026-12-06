//! 职责：定义工作区模型能力分类（`ModelKind`）与基于模型 ID 的确定性推断规则。
//! 边界与依赖：归属 `crates/kernel`，仅依赖 `serde`、`ts_rs` 与标准库；零网络或存储依赖。
//! 核心不变量/约束：推断函数恒幂等且永不 panic；除明确音频/向量模型外，其余对话与生图模型均允许进入工作区目录。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// High-level capability family for a model listed by the gateway directory.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ModelKind {
    #[default]
    Chat,
    Image,
    Audio,
    Embedding,
}

impl ModelKind {
    /// Deterministically infers the capability family of a gateway model ID.
    /// Never hard-blocks unknown chat model families (GPT, Claude, Gemini, DeepSeek, Grok, aliases).
    pub fn infer(model_id: &str) -> Self {
        let lower = model_id.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return Self::Chat;
        }
        if lower.starts_with("gpt-image")
            || lower.starts_with("dall-e")
            || lower.starts_with("imagen-")
            || lower == "imagen"
            || lower.starts_with("flux-")
            || lower == "flux"
        {
            return Self::Image;
        }
        if lower.starts_with("tts-")
            || lower.starts_with("whisper")
            || (lower.starts_with("gpt-") && lower.split('-').any(|part| part == "tts"))
        {
            return Self::Audio;
        }
        if lower.starts_with("text-embedding-") || lower.starts_with("embedding-") {
            return Self::Embedding;
        }
        Self::Chat
    }

    /// Returns true when the workspace supports executing turns against this model kind.
    pub fn is_selectable_in_workspace(self) -> bool {
        matches!(self, Self::Chat | Self::Image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn infers_live_noexp_and_multi_vendor_models() {
        for id in [
            "gpt-6-astra",
            "gpt-6-luna",
            "gpt-6.1-terra",
            "claude-sonnet-4-6",
            "gemini-2.5-pro",
            "deepseek-r1",
            "grok-3",
            "team-alias",
        ] {
            assert_eq!(ModelKind::infer(id), ModelKind::Chat, "{id}");
            assert!(ModelKind::infer(id).is_selectable_in_workspace());
        }
        for id in [
            "gpt-image-2",
            "gpt-image-2.6-flare",
            "gpt-image-2.6-sunburst",
            "dall-e-3",
            "imagen-3.0",
            "flux-pro",
        ] {
            assert_eq!(ModelKind::infer(id), ModelKind::Image, "{id}");
            assert!(ModelKind::infer(id).is_selectable_in_workspace());
        }
        for id in ["tts-1", "gpt-4o-mini-tts", "whisper-1"] {
            assert_eq!(ModelKind::infer(id), ModelKind::Audio, "{id}");
            assert!(!ModelKind::infer(id).is_selectable_in_workspace());
        }
        for id in ["text-embedding-3-small", "embedding-001"] {
            assert_eq!(ModelKind::infer(id), ModelKind::Embedding, "{id}");
            assert!(!ModelKind::infer(id).is_selectable_in_workspace());
        }
    }

    proptest! {
        #[test]
        fn infer_is_case_and_whitespace_invariant(raw in "[A-Za-z0-9._-]{1,48}") {
            let direct = ModelKind::infer(&raw);
            let padded = ModelKind::infer(&format!("  {}  ", raw.to_ascii_uppercase()));
            prop_assert_eq!(direct, padded);
        }

        #[test]
        fn gpt_image_prefix_is_always_selectable_image(suffix in "[a-z0-9.-]{0,24}") {
            let id = format!("gpt-image{suffix}");
            prop_assert_eq!(ModelKind::infer(&id), ModelKind::Image);
            prop_assert!(ModelKind::infer(&id).is_selectable_in_workspace());
        }

        #[test]
        fn audio_and_embedding_prefixes_never_enter_workspace(
            prefix in prop_oneof![Just("tts-"), Just("text-embedding-"), Just("embedding-")],
            suffix in "[a-z0-9.-]{1,20}"
        ) {
            let id = format!("{prefix}{suffix}");
            prop_assert!(!ModelKind::infer(&id).is_selectable_in_workspace());
        }
    }
}
