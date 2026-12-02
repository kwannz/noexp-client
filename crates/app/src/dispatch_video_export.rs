//! CREAO-14: the video studio's MP4 export encoded by FFmpeg on the computer running noexp
//! (`drivers::video_export`), used when the window cannot record its canvas. The window sends one
//! 1280 × 720 PNG per image and gets the MP4 back as base64 text.
use base64::Engine as _;
use kernel::AppResult;

use crate::AppContext;

/// The FFmpeg program and MP4 encoder the video export uses, and the export's limits.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct VideoEncoderInfo {
    /// The program's file name, e.g. `ffmpeg`.
    pub name: String,
    /// `libx264` or `mpeg4`.
    pub codec: String,
    pub max_images: u32,
    pub max_seconds: u32,
}

/// Logs a refusal or failure; a Stop the user asked for is not one.
fn warn(err: &kernel::AppError, what: &str) {
    if matches!(err, kernel::AppError::Cancelled(_)) {
        tracing::info!(error = %err, "Video export stopped");
    } else {
        tracing::warn!(code = %err.code(), error = %err, "{what}");
    }
}

impl AppContext {
    /// The FFmpeg program and encoder the export uses, or why there is none.
    pub async fn check_video_encoder(&self) -> AppResult<VideoEncoderInfo> {
        let found = drivers::video_export::video_encoder()
            .await
            .inspect_err(|err| warn(err, "No local video encoder"))?;
        let name = found.program.file_name().map_or_else(
            || found.program.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        Ok(VideoEncoderInfo {
            name,
            codec: found.codec.to_owned(),
            max_images: drivers::video_export::MAX_VIDEO_IMAGES,
            max_seconds: drivers::video_export::MAX_VIDEO_MILLIS / 1000,
        })
    }

    /// Starts an export of `image_count` images lasting `total_millis`; the answer is its id.
    pub fn begin_video_export(&self, image_count: u32, total_millis: u32) -> AppResult<String> {
        self.video_exports
            .begin(image_count, total_millis)
            .inspect_err(|err| warn(err, "Video export could not start"))
    }

    /// Adds the next image (a base64 PNG of the canvas) to export `export_id`.
    pub fn append_video_frame(&self, export_id: &str, millis: u32, png: &str) -> AppResult<()> {
        self.video_exports
            .append_png(export_id, millis, png)
            .inspect_err(|err| warn(err, "Video export refused an image"))
    }

    /// Encodes export `export_id`; the answer is the MP4 file in base64.
    pub async fn finish_video_export(&self, export_id: &str) -> AppResult<String> {
        let mp4 = self
            .video_exports
            .finish(export_id)
            .await
            .inspect_err(|err| warn(err, "Video export failed"))?;
        Ok(base64::engine::general_purpose::STANDARD.encode(mp4))
    }

    /// Stops export `export_id`; false when it had already ended.
    pub fn cancel_video_export(&self, export_id: &str) -> AppResult<bool> {
        self.video_exports.cancel(export_id)
    }
}
