//! 职责：定义工作区可用模型的能力分类（`ModelKind`）与基于模型 ID 的确定性推断规则。
//! 边界与依赖：归属 `crates/kernel`，仅依赖 `serde`、`ts_rs` 与标准库；零网络或存储依赖。
//! 核心不变量/约束：推断函数恒幂等且永不 panic；音频与向量模型返回 `None`，仅真实可执行的 `Chat` 与 `Image` 进入工作区目录。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Executable capability family for a model listed by the gateway directory.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ModelKind {
    #[default]
    Chat,
    Image,
}

impl ModelKind {
    /// Deterministically infers the workspace capability family of a gateway model ID.
    /// Returns `None` for empty IDs and unsupported audio/embedding families.
    pub fn infer(model_id: &str) -> Option<Self> {
        let lower = model_id.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return None;
        }
        if lower.starts_with("tts-")
            || lower.starts_with("whisper")
            || (lower.starts_with("gpt-") && lower.split('-').any(|part| part == "tts"))
            || lower.starts_with("text-embedding-")
            || lower.starts_with("embedding-")
        {
            return None;
        }
        if lower.starts_with("gpt-image")
            || lower.starts_with("dall-e")
            || lower.starts_with("imagen-")
            || lower == "imagen"
            || lower.starts_with("flux-")
            || lower == "flux"
        {
            return Some(Self::Image);
        }
        Some(Self::Chat)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn infers_live_noexp_models_and_excludes_audio_or_embedding() {
        for id in [
            "gpt-6-astra",
            "gpt-6-luna",
            "gpt-6.1-terra",
            "gpt-6.2-sol",
            "team-alias",
        ] {
            assert_eq!(ModelKind::infer(id), Some(ModelKind::Chat), "{id}");
        }
        for id in [
            "gpt-image-2",
            "gpt-image-2.6-flare",
            "gpt-image-2.6-sunburst",
            "dall-e-3",
        ] {
            assert_eq!(ModelKind::infer(id), Some(ModelKind::Image), "{id}");
        }
        for id in [
            "",
            "   ",
            "tts-1",
            "gpt-4o-mini-tts",
            "whisper-1",
            "text-embedding-3-small",
            "embedding-001",
        ] {
            assert_eq!(ModelKind::infer(id), None, "{id}");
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
        fn gpt_image_prefix_is_always_image(suffix in "[a-z0-9.-]{0,24}") {
            let id = format!("gpt-image{suffix}");
            prop_assert_eq!(ModelKind::infer(&id), Some(ModelKind::Image));
        }

        #[test]
        fn audio_and_embedding_prefixes_return_none(
            prefix in prop_oneof![Just("tts-"), Just("text-embedding-"), Just("embedding-")],
            suffix in "[a-z0-9.-]{1,20}"
        ) {
            let id = format!("{prefix}{suffix}");
            prop_assert_eq!(ModelKind::infer(&id), None);
        }
    }
}
