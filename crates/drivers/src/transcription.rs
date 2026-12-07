//! CREAO-15: offline transcription of a short audio clip with this computer's whisper.cpp.
//!
//! The program is `whisper-cli`, found through `NOEXP_WHISPER_BIN` or the usual install folders; the
//! GGML model is the file `NOEXP_WHISPER_MODEL` names (nothing is downloaded). Only a 16 kHz mono
//! 16-bit PCM WAV of at most 40 seconds is accepted. It is written into a private temporary directory
//! that is removed afterwards, together with the transcript whisper.cpp writes there. One
//! transcription runs at a time; a second one is refused, not queued.

use std::path::PathBuf;
use std::time::Duration;

use base64::Engine as _;
use kernel::{AppError, AppResult, ErrorClass};
use tokio::sync::Semaphore;

use crate::binary_lookup::{resolve_binary, BinarySpec};
use crate::process::{self, ProcessSpec, RunLimits};

/// The longest clip, in seconds, one transcription accepts.
pub const MAX_TRANSCRIPTION_SECONDS: u32 = 40;
const SAMPLE_RATE: u32 = 16_000;
const MAX_DATA_BYTES: usize = MAX_TRANSCRIPTION_SECONDS as usize * SAMPLE_RATE as usize * 2;
/// The largest WAV accepted: the longest data chunk plus room for the header chunks.
const MAX_TRANSCRIPTION_WAV_BYTES: usize = MAX_DATA_BYTES + 4096;
const TRANSCRIBE_TIMEOUT: Duration = Duration::from_secs(180);
/// What is kept of the program's own output for an error message.
const ENGINE_OUTPUT_BYTES: usize = 64 * 1024;
/// The end of that output shown in an error message.
const ENGINE_OUTPUT_TAIL: usize = 2 * 1024;

static TRANSCRIBE_SLOT: Semaphore = Semaphore::const_new(1);

fn coded(code: &str, class: ErrorClass, detail: impl Into<String>) -> AppError {
    AppError::coded(code, class, detail.into())
}

/// The whisper.cpp program and model a transcription uses.
pub struct Recognizer {
    pub program: PathBuf,
    pub model: PathBuf,
}

/// The program and model a transcription would use, or why there is none.
pub fn recognizer() -> AppResult<Recognizer> {
    let candidates = if cfg!(windows) {
        Vec::new()
    } else {
        ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"]
            .into_iter()
            .map(|dir| PathBuf::from(dir).join("whisper-cli"))
            .collect()
    };
    let program = resolve_binary(&BinarySpec {
        tool: "whisper.cpp",
        explicit: None,
        env_var: kernel::env::WHISPER_BIN.name,
        discovery_disabled: false,
        test_mode_block_code: None,
        invalid_code: "STT-001",
        not_found_code: "STT-002",
        not_found_hint: "install whisper.cpp (whisper-cli) or set NOEXP_WHISPER_BIN to it",
        candidates,
    })?;
    let missing_model = |detail: String| coded("STT-003", ErrorClass::UserFixable, detail);
    let model = match kernel::env::WHISPER_MODEL.get() {
        None => {
            return Err(missing_model(format!(
                "No whisper.cpp model is configured; set {} to a GGML model file",
                kernel::env::WHISPER_MODEL.name
            )))
        }
        Some(raw) => PathBuf::from(raw),
    };
    if !model.is_absolute() || !model.is_file() {
        return Err(missing_model(format!(
            "{} must name an existing model file by its absolute path: {}",
            kernel::env::WHISPER_MODEL.name,
            model.display()
        )));
    }
    Ok(Recognizer { program, model })
}

/// Accepts a RIFF WAV holding one 16 kHz mono 16-bit PCM `fmt ` chunk and one non-empty `data` chunk
/// of at most [`MAX_TRANSCRIPTION_SECONDS`].
fn check_speech_wav(wav: &[u8]) -> AppResult<()> {
    let invalid = |detail: &str| coded("STT-004", ErrorClass::UserFixable, detail);
    if wav.len() > MAX_TRANSCRIPTION_WAV_BYTES {
        return Err(invalid(&format!(
            "The audio is longer than {MAX_TRANSCRIPTION_SECONDS} seconds"
        )));
    }
    if wav.len() < 12 || &wav[..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err(invalid("The audio is not a WAV file"));
    }
    let (mut format, mut data) = (false, false);
    let mut at = 12;
    while at < wav.len() {
        let Some(header) = wav.get(at..at + 8) else {
            return Err(invalid("The WAV file ends inside a chunk header"));
        };
        let size = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        let Some(body) = wav.get(at + 8..at + 8 + size) else {
            return Err(invalid("The WAV file ends inside a chunk"));
        };
        match &header[..4] {
            b"fmt " => {
                let speech = body.len() >= 16
                    && u16::from_le_bytes([body[0], body[1]]) == 1
                    && u16::from_le_bytes([body[2], body[3]]) == 1
                    && u32::from_le_bytes([body[4], body[5], body[6], body[7]]) == SAMPLE_RATE
                    && u16::from_le_bytes([body[14], body[15]]) == 16;
                if format || !speech {
                    return Err(invalid("The audio must be 16 kHz mono 16-bit PCM"));
                }
                format = true;
            }
            b"data" => {
                if data || !format || size == 0 || !size.is_multiple_of(2) {
                    return Err(invalid("The WAV file has no usable audio samples"));
                }
                if size > MAX_DATA_BYTES {
                    return Err(invalid(&format!(
                        "The audio is longer than {MAX_TRANSCRIPTION_SECONDS} seconds"
                    )));
                }
                data = true;
            }
            _ => {}
        }
        at += 8 + size + (size & 1);
    }
    if !data {
        return Err(invalid("The WAV file has no usable audio samples"));
    }
    Ok(())
}

/// Transcribes the base64-encoded WAV `encoded` with whisper.cpp on this computer. An empty answer
/// means no speech was found.
pub async fn transcribe_base64(encoded: &str) -> AppResult<String> {
    let invalid = |detail: &str| coded("STT-004", ErrorClass::UserFixable, detail);
    if encoded.len() > MAX_TRANSCRIPTION_WAV_BYTES.div_ceil(3) * 4 {
        return Err(invalid(&format!(
            "The audio is longer than {MAX_TRANSCRIPTION_SECONDS} seconds"
        )));
    }
    let wav = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .map_err(|_| invalid("The audio is not valid base64 text"))?;
    transcribe_wav(&wav).await
}

async fn transcribe_wav(wav: &[u8]) -> AppResult<String> {
    check_speech_wav(wav)?;
    let Recognizer { program, model } = recognizer()?;
    let _slot = TRANSCRIBE_SLOT.try_acquire().map_err(|_| {
        coded(
            "STT-005",
            ErrorClass::Transient,
            "Another transcription is still running",
        )
    })?;
    let dir = tempfile::Builder::new()
        .prefix("noexp-transcription-")
        .tempdir()?;
    let input = dir.path().join("audio.wav");
    let output = dir.path().join("transcript");
    std::fs::write(&input, wav)?;
    let spec = ProcessSpec::new(&program)
        .arg("-m")
        .arg(&model)
        .arg("-f")
        .arg(&input)
        .args(["-l", "auto", "-nt", "-np", "-otxt", "-of"])
        .arg(&output);
    let ran = process::run(
        spec,
        RunLimits::new(Some(TRANSCRIBE_TIMEOUT)).max_output_bytes(ENGINE_OUTPUT_BYTES),
    )
    .await?;
    if !ran.status.success() {
        let said = String::from_utf8_lossy(&ran.stderr.bytes);
        let said = said.trim();
        let tail = said
            .char_indices()
            .rev()
            .nth(ENGINE_OUTPUT_TAIL)
            .map_or(said, |(at, _)| &said[at..]);
        return Err(coded(
            "STT-006",
            ErrorClass::Transient,
            format!("{} exited with {}: {}", program.display(), ran.status, tail),
        ));
    }
    let text = std::fs::read_to_string(output.with_extension("txt")).map_err(|err| {
        coded(
            "STT-007",
            ErrorClass::Transient,
            format!("whisper.cpp wrote no transcript: {err}"),
        )
    })?;
    Ok(text.trim().to_owned())
}
