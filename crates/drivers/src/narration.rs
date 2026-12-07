//! CREAO-09: narration rendered by the host's offline speech engine.
//!
//! macOS uses `/usr/bin/say`; Linux uses eSpeak NG or eSpeak. `NOEXP_SPEECH_BIN` names another
//! binary that takes the same arguments. The text goes to the engine on stdin, the WAV is written
//! into a private temporary directory that is removed afterwards, and only a 16-bit PCM WAV with
//! audible samples is returned. One render runs at a time; a second one is refused, not queued.
//! Other platforms have no supported engine and say so (`SPK-003`).

use std::path::PathBuf;
use std::time::Duration;

use kernel::{AppError, AppResult, ErrorClass};
use tokio::sync::Semaphore;

use crate::binary_lookup::{resolve_binary, BinarySpec};
use crate::process::{self, ProcessSpec, RunLimits};

/// The longest narration, in characters, one render accepts.
pub const MAX_NARRATION_CHARS: usize = 1200;
/// The largest WAV a render returns.
const MAX_WAV_BYTES: u64 = 12 * 1024 * 1024;
const RENDER_TIMEOUT: Duration = Duration::from_secs(60);
/// What is kept of the engine's own output for an error message.
const ENGINE_OUTPUT_BYTES: usize = 16 * 1024;
/// A sample above this magnitude is audible; a WAV without one is silence.
const AUDIBLE_SAMPLE: u16 = 64;

static RENDER_SLOT: Semaphore = Semaphore::const_new(1);

fn coded(code: &str, class: ErrorClass, detail: impl Into<String>) -> AppError {
    AppError::coded(code, class, detail.into())
}

#[derive(Clone, Copy)]
enum Engine {
    Say,
    Espeak,
}

fn platform_engine() -> AppResult<(Engine, Vec<PathBuf>, &'static str)> {
    if cfg!(target_os = "macos") {
        Ok((
            Engine::Say,
            vec![PathBuf::from("/usr/bin/say")],
            "checked /usr/bin/say",
        ))
    } else if cfg!(target_os = "linux") {
        let candidates = [
            "/usr/bin/espeak-ng",
            "/usr/local/bin/espeak-ng",
            "/usr/bin/espeak",
            "/usr/local/bin/espeak",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();
        Ok((Engine::Espeak, candidates, "install espeak-ng or espeak"))
    } else {
        Err(coded(
            "SPK-003",
            ErrorClass::UserFixable,
            format!(
                "Local narration supports macOS say and Linux eSpeak; {} has no supported speech engine",
                std::env::consts::OS
            ),
        ))
    }
}

fn resolve() -> AppResult<(Engine, PathBuf)> {
    let (engine, candidates, hint) = platform_engine()?;
    let path = resolve_binary(&BinarySpec {
        tool: "speech engine",
        explicit: None,
        env_var: kernel::env::SPEECH_BIN.name,
        discovery_disabled: false,
        test_mode_block_code: None,
        invalid_code: "SPK-001",
        not_found_code: "SPK-002",
        not_found_hint: hint,
        candidates,
    })?;
    Ok((engine, path))
}

/// The speech engine narration would use, or why there is none.
pub fn speech_engine() -> AppResult<PathBuf> {
    resolve().map(|(_, path)| path)
}

fn validate(text: &str) -> AppResult<&str> {
    let invalid = |detail: &str| coded("SPK-004", ErrorClass::UserFixable, detail);
    let text = text.trim();
    if text.is_empty() {
        return Err(invalid("Narration text is empty"));
    }
    if text.chars().count() > MAX_NARRATION_CHARS {
        return Err(invalid(&format!(
            "Narration text is longer than {MAX_NARRATION_CHARS} characters"
        )));
    }
    if text.contains('\0') {
        return Err(invalid("Narration text contains a NUL character"));
    }
    // `say` reads `[[ ... ]]` as embedded speech commands; narration is plain text only.
    if text.contains("[[") || text.contains("]]") {
        return Err(invalid(
            "Narration text contains [[ or ]], which the speech engine reads as commands",
        ));
    }
    Ok(text)
}

/// Renders `text` to a WAV with the host's speech engine.
pub async fn render_wav(text: &str) -> AppResult<Vec<u8>> {
    let text = validate(text)?;
    let (engine, program) = resolve()?;
    let _slot = RENDER_SLOT.try_acquire().map_err(|_| {
        coded(
            "SPK-005",
            ErrorClass::Transient,
            "Another narration is still rendering",
        )
    })?;
    let dir = tempfile::Builder::new()
        .prefix("noexp-narration-")
        .tempdir()?;
    let wav_path = dir.path().join("narration.wav");
    let spec = match engine {
        Engine::Say => ProcessSpec::new(&program)
            .args(["--file-format=WAVE", "--data-format=LEI16@22050", "-o"])
            .arg(&wav_path)
            .args(["-f", "-"]),
        Engine::Espeak => ProcessSpec::new(&program)
            .args(["-b", "1", "-w"])
            .arg(&wav_path)
            .arg("--stdin"),
    }
    .stdin_bytes(text.as_bytes().to_vec());
    let output = process::run(
        spec,
        RunLimits::new(Some(RENDER_TIMEOUT)).max_output_bytes(ENGINE_OUTPUT_BYTES),
    )
    .await?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr.bytes);
        return Err(coded(
            "SPK-006",
            ErrorClass::Transient,
            format!(
                "{} exited with {}: {}",
                program.display(),
                output.status,
                said.trim()
            ),
        ));
    }
    let size = std::fs::metadata(&wav_path)
        .map_err(|err| {
            coded(
                "SPK-007",
                ErrorClass::Transient,
                format!("The speech engine wrote no WAV file: {err}"),
            )
        })?
        .len();
    if size > MAX_WAV_BYTES {
        return Err(coded(
            "SPK-008",
            ErrorClass::UserFixable,
            "The narration audio is larger than 12 MiB; shorten the text",
        ));
    }
    let wav = std::fs::read(&wav_path)?;
    check_audible_pcm(&wav)?;
    Ok(wav)
}

/// Accepts a 16-bit PCM WAV whose `data` chunk holds at least one audible sample.
fn check_audible_pcm(wav: &[u8]) -> AppResult<()> {
    let unusable = |detail: &str| coded("SPK-007", ErrorClass::Transient, detail);
    if wav.len() < 12 || &wav[..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err(unusable("The speech engine did not write a WAV file"));
    }
    let mut pcm16 = false;
    let mut at = 12;
    while at + 8 <= wav.len() {
        let size =
            u32::from_le_bytes([wav[at + 4], wav[at + 5], wav[at + 6], wav[at + 7]]) as usize;
        let body = &wav[at + 8..wav.len().min(at + 8 + size)];
        match &wav[at..at + 4] {
            b"fmt " if body.len() >= 16 => {
                pcm16 = u16::from_le_bytes([body[0], body[1]]) == 1
                    && u16::from_le_bytes([body[14], body[15]]) == 16;
            }
            b"data" => {
                if !pcm16 {
                    return Err(unusable(
                        "The speech engine wrote audio that is not 16-bit PCM",
                    ));
                }
                let audible = body.chunks(2).filter(|pair| pair.len() == 2).any(|pair| {
                    i16::from_le_bytes([pair[0], pair[1]]).unsigned_abs() > AUDIBLE_SAMPLE
                });
                return if audible {
                    Ok(())
                } else {
                    Err(unusable(
                        "The speech engine produced no audible speech; check that its default voice is installed and can be used",
                    ))
                };
            }
            _ => {}
        }
        at += 8 + size + (size & 1);
    }
    Err(unusable("The speech engine wrote a WAV file without audio"))
}
