//! Automatic compaction settings and the one trigger every run path uses (CTX-TRIG-01,
//! ADR-018 defect #1).
//!
//! Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License.
//! Portions ported from opencode (https://github.com/sst/opencode), Copyright (c) 2025 opencode, MIT License.
//!
//! pi: `shouldCompact(contextTokens, contextWindow, settings)` is
//! `enabled && contextTokens > contextWindow - reserveTokens`, with `keepRecentTokens` 20,000 and a
//! reserve that a per-model override replaces (`compaction.modelOverrides`).
//! opencode: the default reserve is `max(16,000, 15% of the window)` and the user may give it as a
//! percentage or a token count. pi's 16,384 replaces opencode's 16,000 as the floor, so on the
//! 1,050,000-token window the default threshold is 892,500 tokens.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::error::{AppError, AppResult};

/// pi's `reserveTokens` default, used as the floor of the default reserve.
const MIN_COMPACTION_RESERVE_TOKENS: u32 = 16_384;
/// opencode's default share of the window kept free (`RESERVE_SHARE`).
const DEFAULT_COMPACTION_RESERVE_PERCENT: u32 = 15;
/// pi's `keepRecentTokens` default: the newest messages a compaction keeps verbatim.
const DEFAULT_KEEP_RECENT_TOKENS: u32 = 20_000;
/// The largest percentage a reserve may name; a larger one would leave almost no room to work.
const MAX_COMPACTION_RESERVE_PERCENT: u32 = 90;

/// How much of the model's context window is kept free before compaction starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum CompactionReserve {
    /// `max(16,384, 15% of the window)`.
    #[default]
    Default,
    /// A share of the window, in percent.
    Percent(u32),
    /// A fixed number of tokens, e.g. 850,000 to compact at about 200,000 on a 1,050,000 window.
    Tokens(u32),
}

impl CompactionReserve {
    fn tokens(self, context_window: u32) -> u32 {
        let share = |percent: u32| (u64::from(context_window) * u64::from(percent) / 100) as u32;
        match self {
            Self::Default => {
                MIN_COMPACTION_RESERVE_TOKENS.max(share(DEFAULT_COMPACTION_RESERVE_PERCENT))
            }
            Self::Percent(percent) => share(percent),
            Self::Tokens(tokens) => tokens,
        }
    }

    fn validate(self, field: &str) -> AppResult<()> {
        match self {
            Self::Percent(percent) if percent > MAX_COMPACTION_RESERVE_PERCENT => {
                Err(AppError::InvalidInput(format!(
                    "{field}: a reserve of {percent}% is above the {MAX_COMPACTION_RESERVE_PERCENT}% limit"
                )))
            }
            Self::Tokens(0) => Err(AppError::InvalidInput(format!(
                "{field}: a reserve given in tokens must be above zero"
            ))),
            _ => Ok(()),
        }
    }
}

/// A reserve that replaces the general one for one model (pi `compaction.modelOverrides`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CompactionModelOverride {
    pub model_id: String,
    pub reserve: CompactionReserve,
}

/// The user's automatic compaction settings (pi `CompactionSettings`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
pub struct CompactionSettings {
    /// When off, nothing compacts on its own; compacting by hand still works (pi).
    pub enabled: bool,
    pub reserve: CompactionReserve,
    pub keep_recent_tokens: u32,
    pub model_overrides: Vec<CompactionModelOverride>,
}

impl Default for CompactionSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            reserve: CompactionReserve::Default,
            keep_recent_tokens: DEFAULT_KEEP_RECENT_TOKENS,
            model_overrides: Vec::new(),
        }
    }
}

impl CompactionSettings {
    /// The tokens kept free for `model_id`: its override when one is set, else the general reserve.
    pub fn reserve_tokens(&self, model_id: &str, context_window: u32) -> u32 {
        self.model_overrides
            .iter()
            .find(|entry| entry.model_id == model_id)
            .map_or(self.reserve, |entry| entry.reserve)
            .tokens(context_window)
    }

    /// The context size above which `model_id` compacts: the window minus its reserve.
    #[cfg(test)]
    fn threshold(&self, model_id: &str, context_window: u32) -> u32 {
        context_window.saturating_sub(self.reserve_tokens(model_id, context_window))
    }

    /// Refuses a reserve no window can use and overrides that name no model or one model twice.
    pub fn validate(&self) -> AppResult<()> {
        self.reserve.validate("Compaction reserve")?;
        for (index, entry) in self.model_overrides.iter().enumerate() {
            let model = entry.model_id.trim();
            if model.is_empty() {
                return Err(AppError::InvalidInput(
                    "A compaction override must name a model".to_string(),
                ));
            }
            if self.model_overrides[..index]
                .iter()
                .any(|earlier| earlier.model_id.trim() == model)
            {
                return Err(AppError::InvalidInput(format!(
                    "Model {model} has more than one compaction override"
                )));
            }
            entry
                .reserve
                .validate(&format!("Compaction reserve for {model}"))?;
        }
        Ok(())
    }
}

/// pi `shouldCompact`: whether a context of `context_tokens` on `model_id` must compact now.
/// Never when automatic compaction is off or the window is unknown (0).
#[cfg(test)]
fn should_compact(
    context_tokens: u32,
    context_window: u32,
    settings: &CompactionSettings,
    model_id: &str,
) -> bool {
    settings.enabled
        && context_window > 0
        && context_tokens > settings.threshold(model_id, context_window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_reserve_is_fifteen_percent_with_a_16384_token_floor() {
        let settings = CompactionSettings::default();
        assert_eq!(settings.threshold("gpt-6.1-terra", 1_050_000), 892_500);
        assert_eq!(settings.threshold("small", 64_000), 64_000 - 16_384);
        assert!(!should_compact(
            892_500,
            1_050_000,
            &settings,
            "gpt-6.1-terra"
        ));
        assert!(should_compact(
            892_501,
            1_050_000,
            &settings,
            "gpt-6.1-terra"
        ));
        assert!(!should_compact(u32::MAX, 0, &settings, "unknown window"));
    }

    #[test]
    fn a_model_override_replaces_the_reserve_and_disabling_stops_every_trigger() {
        let mut settings = CompactionSettings {
            reserve: CompactionReserve::Percent(50),
            model_overrides: vec![CompactionModelOverride {
                model_id: "gpt-6.1-terra".into(),
                reserve: CompactionReserve::Tokens(850_000),
            }],
            ..CompactionSettings::default()
        };
        assert_eq!(settings.threshold("gpt-6.1-terra", 1_050_000), 200_000);
        assert_eq!(settings.threshold("gpt-6-luna", 1_050_000), 525_000);
        settings.enabled = false;
        assert!(!should_compact(
            1_000_000,
            1_050_000,
            &settings,
            "gpt-6.1-terra"
        ));
    }

    #[test]
    fn validation_refuses_unusable_reserves_and_duplicate_overrides() {
        let percent = CompactionSettings {
            reserve: CompactionReserve::Percent(95),
            ..CompactionSettings::default()
        };
        assert!(percent.validate().is_err());
        let entry = CompactionModelOverride {
            model_id: "gpt-6-luna".into(),
            reserve: CompactionReserve::Tokens(10),
        };
        let twice = CompactionSettings {
            model_overrides: vec![entry.clone(), entry],
            ..CompactionSettings::default()
        };
        assert!(twice.validate().is_err());
        assert!(CompactionSettings::default().validate().is_ok());
    }
}
