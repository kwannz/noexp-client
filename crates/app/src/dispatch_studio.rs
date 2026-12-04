//! 职责：Preview 工作室本地媒体能力分发（语音播报、离线转写、FFmpeg MP4 导出）。
//! 边界与依赖：归属 `crates/app`，仅调用 `drivers::{narration, transcription, video_export}` 与 `AppContext::video_exports`。
//! 核心不变量/约束：用户主动取消导出不计作告警；所有二进制载荷统一以标准 Base64 返回前端。

use std::path::Path;

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use kernel::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::AppContext;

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

fn log_video_err(err: &AppError, what: &str) {
    if matches!(err, AppError::Cancelled(_)) {
        tracing::info!(error = %err, "Video export stopped");
    } else {
        tracing::warn!(code = %err.code(), error = %err, "{what}");
    }
}

impl AppContext {
    pub fn check_narration_engine(&self) -> AppResult<NarrationEngine> {
        let engine = drivers::narration::speech_engine().inspect_err(|err| {
            tracing::warn!(code = %err.code(), error = %err, "No local speech engine for narration");
        })?;
        Ok(NarrationEngine {
            name: bin_name(&engine),
            max_chars: drivers::narration::MAX_NARRATION_CHARS as u32,
        })
    }

    pub async fn render_narration(&self, text: &str) -> AppResult<String> {
        let wav = drivers::narration::render_wav(text)
            .await
            .inspect_err(|err| {
                tracing::warn!(code = %err.code(), error = %err, "Narration render failed");
            })?;
        Ok(B64.encode(wav))
    }

    pub fn check_transcription_engine(&self) -> AppResult<TranscriptionEngine> {
        let found = drivers::transcription::recognizer().inspect_err(|err| {
            tracing::warn!(code = %err.code(), error = %err, "No offline transcription engine");
        })?;
        Ok(TranscriptionEngine {
            name: bin_name(&found.program),
            model: bin_name(&found.model),
            max_seconds: drivers::transcription::MAX_TRANSCRIPTION_SECONDS,
        })
    }

    pub async fn transcribe_audio(&self, wav: &str) -> AppResult<String> {
        drivers::transcription::transcribe_base64(wav)
            .await
            .inspect_err(|err| {
                tracing::warn!(code = %err.code(), error = %err, "Offline transcription failed");
            })
    }

    pub async fn check_video_encoder(&self) -> AppResult<VideoEncoderInfo> {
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

    pub fn begin_video_export(&self, image_count: u32, total_millis: u32) -> AppResult<String> {
        self.video_exports
            .begin(image_count, total_millis)
            .inspect_err(|err| log_video_err(err, "Video export could not start"))
    }

    pub fn append_video_frame(&self, export_id: &str, millis: u32, png: &str) -> AppResult<()> {
        self.video_exports
            .append_png(export_id, millis, png)
            .inspect_err(|err| log_video_err(err, "Video export refused an image"))
    }

    pub async fn finish_video_export(&self, export_id: &str) -> AppResult<String> {
        let mp4 = self
            .video_exports
            .finish(export_id)
            .await
            .inspect_err(|err| log_video_err(err, "Video export failed"))?;
        Ok(B64.encode(mp4))
    }

    pub fn cancel_video_export(&self, export_id: &str) -> AppResult<bool> {
        self.video_exports.cancel(export_id)
    }
}
