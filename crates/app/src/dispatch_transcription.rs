//! CREAO-15: Preview's offline transcription tool. The window sends a 16 kHz mono PCM WAV as base64
//! text; whisper.cpp on this computer (`drivers::transcription`) turns it into text.
use kernel::AppResult;

use crate::AppContext;

/// The whisper.cpp program and model transcription uses, and the longest clip it accepts.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionEngine {
    /// The program's file name, e.g. `whisper-cli`.
    pub name: String,
    /// The model's file name, e.g. `ggml-base.bin`.
    pub model: String,
    pub max_seconds: u32,
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

impl AppContext {
    /// The program and model transcription uses, or why there is none.
    pub fn check_transcription_engine(&self) -> AppResult<TranscriptionEngine> {
        let found = drivers::transcription::recognizer().inspect_err(|err| {
            tracing::warn!(code = %err.code(), error = %err, "No offline transcription engine");
        })?;
        Ok(TranscriptionEngine {
            name: file_name(&found.program),
            model: file_name(&found.model),
            max_seconds: drivers::transcription::MAX_TRANSCRIPTION_SECONDS,
        })
    }

    /// Transcribes the base64 WAV `wav`; an empty answer means no speech was recognized.
    pub async fn transcribe_audio(&self, wav: &str) -> AppResult<String> {
        let result = drivers::transcription::transcribe_base64(wav).await;
        result.inspect_err(|err| {
            tracing::warn!(code = %err.code(), error = %err, "Offline transcription failed");
        })
    }
}
