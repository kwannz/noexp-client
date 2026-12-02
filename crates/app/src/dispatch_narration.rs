//! CREAO-09: Preview's narration tool. The WAV comes from the host's speech engine
//! (`drivers::narration`) and travels to the window as base64 text.
use base64::Engine as _;
use kernel::AppResult;

use crate::AppContext;

/// The speech engine narration uses and the longest text it renders.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct NarrationEngine {
    /// The engine's file name, e.g. `say`.
    pub name: String,
    pub max_chars: u32,
}

impl AppContext {
    /// The speech engine narration uses, or why there is none.
    pub fn check_narration_engine(&self) -> AppResult<NarrationEngine> {
        let engine = drivers::narration::speech_engine().inspect_err(|err| {
            tracing::warn!(code = %err.code(), error = %err, "No local speech engine for narration");
        })?;
        let name = engine.file_name().map_or_else(
            || engine.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        Ok(NarrationEngine {
            name,
            max_chars: drivers::narration::MAX_NARRATION_CHARS as u32,
        })
    }

    /// Renders `text` with the speech engine; the answer is the WAV file in base64.
    pub async fn render_narration(&self, text: &str) -> AppResult<String> {
        let wav = drivers::narration::render_wav(text)
            .await
            .inspect_err(|err| {
                tracing::warn!(code = %err.code(), error = %err, "Narration render failed");
            })?;
        Ok(base64::engine::general_purpose::STANDARD.encode(wav))
    }
}
