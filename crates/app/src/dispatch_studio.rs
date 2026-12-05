//! 职责：Preview 工作室本地媒体能力契约类型与辅助函数（语音播报、离线转写、FFmpeg MP4 导出）。
//! 边界与依赖：归属 `crates/app`，仅调用 `drivers::{narration, transcription, video_export}`，供 `command_registry` 与 `ts-rs` 复用。
//! 核心不变量/约束：用户主动取消导出不计作告警；所有二进制载荷统一以标准 Base64 返回前端。

use std::path::Path;

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use kernel::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct NarrationEngine {
    pub name: String,
    pub max_chars: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionEngine {
    pub name: String,
    pub model: String,
    pub max_seconds: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct VideoEncoderInfo {
    pub name: String,
    pub codec: String,
    pub max_images: u32,
    pub max_seconds: u32,
}

fn bin_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

pub(crate) fn log_video_err(err: &AppError, what: &str) {
    if matches!(err, AppError::Cancelled(_)) {
        tracing::info!(error = %err, "Video export stopped");
    } else {
        tracing::warn!(code = %err.code(), error = %err, "{what}");
    }
}

pub(crate) fn check_narration() -> AppResult<NarrationEngine> {
    let engine = drivers::narration::speech_engine()
        .inspect_err(|err| tracing::warn!(code = %err.code(), error = %err, "No local speech engine for narration"))?;
    Ok(NarrationEngine {
        name: bin_name(&engine),
        max_chars: drivers::narration::MAX_NARRATION_CHARS as u32,
    })
}

pub(crate) async fn render_narration(text: &str) -> AppResult<String> {
    drivers::narration::render_wav(text)
        .await
        .map(|wav| B64.encode(wav))
        .inspect_err(
            |err| tracing::warn!(code = %err.code(), error = %err, "Narration render failed"),
        )
}

pub(crate) fn check_transcription() -> AppResult<TranscriptionEngine> {
    let found = drivers::transcription::recognizer().inspect_err(
        |err| tracing::warn!(code = %err.code(), error = %err, "No offline transcription engine"),
    )?;
    Ok(TranscriptionEngine {
        name: bin_name(&found.program),
        model: bin_name(&found.model),
        max_seconds: drivers::transcription::MAX_TRANSCRIPTION_SECONDS,
    })
}

pub(crate) async fn check_video_encoder() -> AppResult<VideoEncoderInfo> {
    let found = drivers::video_export::video_encoder()
        .await
        .inspect_err(|err| log_video_err(err, "No local video encoder"))?;
    Ok(VideoEncoderInfo {
        name: bin_name(&found.program),
        codec: found.codec.to_owned(),
        max_images: drivers::video_export::MAX_VIDEO_IMAGES,
        max_seconds: drivers::video_export::MAX_VIDEO_MILLIS / 1000,
    })
}

pub(crate) fn encode_b64(bytes: Vec<u8>) -> String {
    B64.encode(bytes)
}
