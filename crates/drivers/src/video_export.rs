//! CREAO-14: the video studio's MP4 export encoded by this computer's FFmpeg, for windows that cannot
//! record a canvas (the desktop WebView) or whose recording failed.
//!
//! The window draws each image on its 1280 × 720 canvas and sends that canvas as a PNG, one image per
//! call, with the image's duration. Each PNG is decoded here and must be exactly 1280 × 720; it is
//! stored as a raw PPM raster in a private temporary directory, so FFmpeg only ever reads pixels this
//! code wrote and file names it chose. `finish` encodes the sequence with FFmpeg (libx264, or its
//! built-in MPEG-4 encoder) and returns the MP4 bytes; the directory is removed afterwards. One export
//! runs at a time; Stop (`cancel`) kills FFmpeg and its process tree and never yields a file.
//!
//! FFmpeg is the program `NOEXP_FFMPEG_BIN` names, otherwise `ffmpeg` in the usual install folders.

use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use base64::Engine as _;
use kernel::{AppError, AppResult, ErrorClass};
use png::{ColorType, Decoder, Transformations};
use tempfile::TempDir;
use tokio::sync::watch;

use crate::binary_lookup::{resolve_binary, BinarySpec};
use crate::process::{self, ProcessSpec, RunLimits};

/// The most images one export takes.
pub const MAX_VIDEO_IMAGES: u32 = 64;
/// The longest export, in milliseconds.
pub const MAX_VIDEO_MILLIS: u32 = 300_000;
/// The shortest time one image is shown, in milliseconds.
const MIN_IMAGE_MILLIS: u32 = 100;
const WIDTH: usize = 1280;
const HEIGHT: usize = 720;
/// The largest PNG accepted for one frame (a 1280 × 720 RGBA raster is 3.5 MiB uncompressed).
const MAX_FRAME_PNG_BYTES: usize = 6 * 1024 * 1024;
/// The largest MP4 an export returns; FFmpeg is told to stop at this size.
const MAX_VIDEO_BYTES: u64 = 48 * 1024 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const ENCODE_TIMEOUT: Duration = Duration::from_secs(300);
/// An export not touched for this long (the window went away without Stop) gives up its slot.
const ABANDONED_AFTER: Duration = Duration::from_secs(120);
/// What is kept of FFmpeg's own output for an error message.
const ENCODER_OUTPUT_BYTES: usize = 256 * 1024;
/// The end of that output shown in an error message.
const ENCODER_OUTPUT_TAIL: usize = 2 * 1024;

fn coded(code: &str, class: ErrorClass, detail: impl Into<String>) -> AppError {
    AppError::coded(code, class, detail.into())
}

fn invalid(detail: impl Into<String>) -> AppError {
    coded("VID-004", ErrorClass::UserFixable, detail)
}

/// The FFmpeg program an export uses and the MP4 encoder it picked.
#[derive(Debug)]
pub struct VideoEncoder {
    pub program: PathBuf,
    /// `libx264` when FFmpeg has it, otherwise `mpeg4`.
    pub codec: &'static str,
}

fn tail(output: &[u8]) -> String {
    let said = String::from_utf8_lossy(output);
    let said = said.trim();
    said.char_indices()
        .rev()
        .nth(ENCODER_OUTPUT_TAIL)
        .map_or(said, |(at, _)| &said[at..])
        .to_owned()
}

/// The FFmpeg program and MP4 encoder an export would use, or why there is none.
pub async fn video_encoder() -> AppResult<VideoEncoder> {
    probe_encoder(None).await
}

async fn probe_encoder(cancel: Option<watch::Receiver<bool>>) -> AppResult<VideoEncoder> {
    let file = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let candidates = if cfg!(windows) {
        Vec::new()
    } else {
        ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"]
            .into_iter()
            .map(|dir| PathBuf::from(dir).join(file))
            .collect()
    };
    let program = resolve_binary(&BinarySpec {
        tool: "FFmpeg",
        explicit: None,
        env_var: kernel::env::FFMPEG_BIN.name,
        discovery_disabled: false,
        test_mode_block_code: None,
        invalid_code: "VID-001",
        not_found_code: "VID-002",
        not_found_hint: "install FFmpeg or set NOEXP_FFMPEG_BIN to it",
        candidates,
    })?;
    let ran = process::run(
        ProcessSpec::new(&program).args(["-hide_banner", "-encoders"]),
        RunLimits::new(Some(PROBE_TIMEOUT))
            .cancel_on(cancel)
            .max_output_bytes(ENCODER_OUTPUT_BYTES),
    )
    .await?;
    if !ran.status.success() {
        return Err(coded(
            "VID-003",
            ErrorClass::UserFixable,
            format!(
                "{} could not list its encoders ({}): {}",
                program.display(),
                ran.status,
                tail(&ran.stderr.bytes)
            ),
        ));
    }
    let listed = String::from_utf8_lossy(&ran.stdout.bytes);
    for codec in ["libx264", "mpeg4"] {
        if listed
            .lines()
            .any(|line| line.split_whitespace().nth(1) == Some(codec))
        {
            return Ok(VideoEncoder { program, codec });
        }
    }
    Err(coded(
        "VID-003",
        ErrorClass::UserFixable,
        format!(
            "{} has neither the libx264 nor the mpeg4 encoder",
            program.display()
        ),
    ))
}

/// Decodes one base64 PNG frame into its 1280 × 720 RGB raster.
fn frame_rgb(png_base64: &str) -> AppResult<Vec<u8>> {
    let text = png_base64.trim();
    if text.len() > MAX_FRAME_PNG_BYTES.div_ceil(3) * 4 {
        return Err(invalid("The frame is larger than 6 MiB"));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|_| invalid("The frame is not valid base64 text"))?;
    let mut decoder = Decoder::new(Cursor::new(bytes.as_slice()));
    decoder.set_transformations(Transformations::normalize_to_color8());
    let mut reader = decoder
        .read_info()
        .map_err(|err| invalid(format!("The frame is not a PNG image ({err})")))?;
    let info = reader.info();
    if (info.width as usize, info.height as usize) != (WIDTH, HEIGHT) {
        return Err(invalid(format!(
            "The frame is {} × {}; it must be {WIDTH} × {HEIGHT}",
            info.width, info.height
        )));
    }
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| invalid("The frame is too large to decode"))?;
    let mut pixels = vec![0u8; size];
    let frame = reader
        .next_frame(&mut pixels)
        .map_err(|err| invalid(format!("The frame's PNG data is corrupt ({err})")))?;
    let channels = match frame.color_type {
        ColorType::Rgb => 3,
        ColorType::Rgba => 4,
        other => {
            return Err(invalid(format!(
                "The frame must be an RGB or RGBA PNG, not {other:?}"
            )))
        }
    };
    let mut rgb = Vec::with_capacity(WIDTH * HEIGHT * 3);
    for row in pixels.chunks_exact(frame.line_size).take(HEIGHT) {
        for pixel in row[..WIDTH * channels].chunks_exact(channels) {
            rgb.extend_from_slice(&pixel[..3]);
        }
    }
    Ok(rgb)
}

struct Session {
    id: String,
    dir: Arc<TempDir>,
    expected_images: u32,
    expected_millis: u32,
    durations: Vec<u32>,
    touched: Instant,
    encoding: bool,
    cancel: watch::Sender<bool>,
}

impl Session {
    fn shown_millis(&self) -> u32 {
        self.durations.iter().sum()
    }
}

/// Gives up an encoding export's slot and frames when `finish` ends or is dropped.
struct EncodingSlot<'a> {
    exports: &'a VideoExports,
    id: &'a str,
}

impl Drop for EncodingSlot<'_> {
    fn drop(&mut self) {
        self.exports.release(self.id);
    }
}

/// The one video export in progress, if any. The app holds one of these for its lifetime.
#[derive(Default)]
pub struct VideoExports {
    active: Mutex<Option<Session>>,
}

impl VideoExports {
    fn lock(&self) -> AppResult<MutexGuard<'_, Option<Session>>> {
        self.active
            .lock()
            .map_err(|_| AppError::Internal("The video export state is poisoned".into()))
    }

    /// Starts an export of `image_count` images lasting `total_millis` in all, and returns its id.
    pub fn begin(&self, image_count: u32, total_millis: u32) -> AppResult<String> {
        if !(1..=MAX_VIDEO_IMAGES).contains(&image_count) {
            return Err(invalid(format!(
                "An export takes 1 to {MAX_VIDEO_IMAGES} images, not {image_count}"
            )));
        }
        if total_millis > MAX_VIDEO_MILLIS || total_millis < image_count * MIN_IMAGE_MILLIS {
            return Err(invalid(format!(
                "An export lasts at most {} seconds, with at least 0.1 seconds per image",
                MAX_VIDEO_MILLIS / 1000
            )));
        }
        let mut active = self.lock()?;
        if active
            .as_ref()
            .is_some_and(|s| s.encoding || s.touched.elapsed() < ABANDONED_AFTER)
        {
            return Err(coded(
                "VID-005",
                ErrorClass::Transient,
                "Another video export is still running",
            ));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let dir = tempfile::Builder::new().prefix("noexp-video-").tempdir()?;
        *active = Some(Session {
            id: id.clone(),
            dir: Arc::new(dir),
            expected_images: image_count,
            expected_millis: total_millis,
            durations: Vec::new(),
            touched: Instant::now(),
            encoding: false,
            cancel: watch::channel(false).0,
        });
        Ok(id)
    }

    /// Adds the next image of export `id`: the canvas as a base64 PNG, shown for `millis`.
    pub fn append_png(&self, id: &str, millis: u32, png_base64: &str) -> AppResult<()> {
        if millis < MIN_IMAGE_MILLIS {
            return Err(invalid("Each image must be shown for at least 0.1 seconds"));
        }
        let rgb = frame_rgb(png_base64)?;
        let mut active = self.lock()?;
        let session = active
            .as_mut()
            .filter(|s| s.id == id && !s.encoding)
            .ok_or_else(|| invalid("This video export is not open; start the export again"))?;
        if session.durations.len() as u32 >= session.expected_images
            || session.shown_millis() + millis > session.expected_millis
        {
            return Err(invalid(
                "The images run past the length declared when the export began",
            ));
        }
        let path = session
            .dir
            .path()
            .join(format!("{}.ppm", session.durations.len()));
        let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
        write!(file, "P6\n{WIDTH} {HEIGHT}\n255\n")?;
        file.write_all(&rgb)?;
        file.flush()?;
        session.durations.push(millis);
        session.touched = Instant::now();
        Ok(())
    }

    /// Stops export `id`: a running encode is killed and no file is made. False when no such export.
    pub fn cancel(&self, id: &str) -> AppResult<bool> {
        let mut active = self.lock()?;
        Ok(Self::end(&mut active, id))
    }

    /// Encodes the complete export `id` with FFmpeg and returns the MP4 file's bytes.
    pub async fn finish(&self, id: &str) -> AppResult<Vec<u8>> {
        let (dir, durations, cancel) = {
            let mut active = self.lock()?;
            let session = active
                .as_mut()
                .filter(|s| s.id == id && !s.encoding)
                .ok_or_else(|| invalid("This video export is not open; start the export again"))?;
            if session.durations.len() as u32 != session.expected_images
                || session.shown_millis() != session.expected_millis
            {
                return Err(invalid("Some images of this export have not arrived"));
            }
            session.encoding = true;
            (
                Arc::clone(&session.dir),
                session.durations.clone(),
                session.cancel.subscribe(),
            )
        };
        // DRV-01: the slot is given up however this ends, including when the caller drops the
        // request mid-encode (a closed tab); FFmpeg dies with the dropped future.
        let _slot = EncodingSlot { exports: self, id };
        self.encode(id, dir.path(), &durations, cancel).await
    }

    /// Ends export `id` if it is the active one: its encode is told to stop and its frames go.
    fn end(active: &mut Option<Session>, id: &str) -> bool {
        if !active.as_ref().is_some_and(|s| s.id == id) {
            return false;
        }
        if let Some(session) = active.take() {
            session.cancel.send_replace(true);
        }
        true
    }

    /// `end` from a drop, where a poisoned lock must still give the slot up.
    fn release(&self, id: &str) {
        let mut active = match self.active.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        Self::end(&mut active, id);
    }

    async fn encode(
        &self,
        id: &str,
        dir: &Path,
        durations: &[u32],
        cancel: watch::Receiver<bool>,
    ) -> AppResult<Vec<u8>> {
        let VideoEncoder { program, codec } = probe_encoder(Some(cancel.clone())).await?;
        let mut manifest = String::from("ffconcat version 1.0\n");
        for (index, millis) in durations.iter().enumerate() {
            manifest.push_str(&format!(
                "file '{index}.ppm'\nduration {:.3}\n",
                f64::from(*millis) / 1000.0
            ));
        }
        // The concat demuxer applies the last duration only when another entry follows it.
        manifest.push_str(&format!("file '{}.ppm'\n", durations.len() - 1));
        std::fs::write(dir.join("frames.ffconcat"), manifest)?;
        let total = format!("{:.3}", f64::from(durations.iter().sum::<u32>()) / 1000.0);
        let output = dir.join("export.mp4");
        let mut spec = ProcessSpec::new(&program)
            .current_dir(dir)
            .args(["-nostdin", "-hide_banner", "-v", "error"])
            .args(["-protocol_whitelist", "file", "-f", "concat", "-safe", "1"])
            .args([
                "-i",
                "frames.ffconcat",
                "-an",
                "-vf",
                "fps=24,format=yuv420p",
            ])
            .args(["-t", &total, "-c:v", codec, "-threads", "2"]);
        spec = if codec == "libx264" {
            spec.args(["-preset", "veryfast", "-tune", "stillimage", "-crf", "20"])
        } else {
            spec.args(["-q:v", "3"])
        };
        let spec = spec
            .args([
                "-fs",
                &MAX_VIDEO_BYTES.to_string(),
                "-movflags",
                "+faststart",
            ])
            .args(["-f", "mp4", "-y"])
            .arg(&output);
        let ran = process::run(
            spec,
            RunLimits::new(Some(ENCODE_TIMEOUT))
                .cancel_on(Some(cancel))
                .max_output_bytes(ENCODER_OUTPUT_BYTES),
        )
        .await?;
        if !ran.status.success() {
            return Err(coded(
                "VID-006",
                ErrorClass::Transient,
                format!(
                    "{} exited with {}: {}",
                    program.display(),
                    ran.status,
                    tail(&ran.stderr.bytes)
                ),
            ));
        }
        // A Stop that arrived after FFmpeg exited still means no file.
        if !self.lock()?.as_ref().is_some_and(|s| s.id == id) {
            return Err(AppError::Cancelled("The video export was stopped".into()));
        }
        let unusable = |detail: String| coded("VID-007", ErrorClass::Transient, detail);
        let size = std::fs::metadata(&output)
            .map_err(|err| unusable(format!("FFmpeg wrote no video file: {err}")))?
            .len();
        if size >= MAX_VIDEO_BYTES {
            return Err(unusable(format!(
                "The video reached the {} MiB export limit",
                MAX_VIDEO_BYTES / 1024 / 1024
            )));
        }
        let mp4 = std::fs::read(&output)?;
        if mp4.len() < 8 || &mp4[4..8] != b"ftyp" {
            return Err(unusable("FFmpeg did not write an MP4 file".into()));
        }
        Ok(mp4)
    }
}
