//! CREAO-15: offline transcription runs this computer's whisper.cpp (`whisper-cli`) with the GGML model
//! `NOEXP_WHISPER_MODEL` names. These tests run the real driver; the programs it starts are real
//! system programs, and the recognition test runs only where whisper.cpp and a model are installed.

use std::path::Path;

use base64::Engine as _;
#[cfg(unix)]
use drivers::transcription::recognizer;
use drivers::transcription::{transcribe_base64, MAX_TRANSCRIPTION_SECONDS};
use kernel::env::{WHISPER_BIN, WHISPER_MODEL};

/// The engine settings are process-wide, so tests that change them take turns.
static ENGINE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The window sends the WAV as base64 text.
async fn transcribe_wav(wav: &[u8]) -> kernel::AppResult<String> {
    transcribe_base64(&base64::engine::general_purpose::STANDARD.encode(wav)).await
}

fn code(err: &kernel::AppError) -> String {
    err.code().to_string()
}

/// A WAV with one `fmt ` chunk (PCM, `channels`, `rate`, 16-bit) and `samples` 16-bit samples.
fn wav(channels: u16, rate: u32, samples: usize) -> Vec<u8> {
    let data = samples * 2;
    let mut out = Vec::with_capacity(44 + data);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
    out.extend_from_slice(&(channels * 2).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data as u32).to_le_bytes());
    out.extend((0..samples).flat_map(|i| (((i % 64) as i16 - 32) * 500).to_le_bytes()));
    out
}

/// Points the engine at `program` and `model` (unset when `None`) for the duration of `run`.
async fn with_engine<T>(
    program: Option<&Path>,
    model: Option<&Path>,
    run: impl std::future::Future<Output = T>,
) -> T {
    match program {
        Some(path) => std::env::set_var(WHISPER_BIN.name, path),
        None => std::env::remove_var(WHISPER_BIN.name),
    }
    match model {
        Some(path) => std::env::set_var(WHISPER_MODEL.name, path),
        None => std::env::remove_var(WHISPER_MODEL.name),
    }
    let out = run.await;
    std::env::remove_var(WHISPER_BIN.name);
    std::env::remove_var(WHISPER_MODEL.name);
    out
}

#[tokio::test]
async fn creao_15_refuses_audio_that_is_not_short_16khz_mono_pcm_before_any_program_runs() {
    let _turn = ENGINE.lock().await;
    let longest = MAX_TRANSCRIPTION_SECONDS as usize * 16_000;
    let mut truncated = wav(1, 16_000, 100);
    truncated.truncate(60);
    let cases = [
        ("empty", Vec::new()),
        ("not RIFF", b"ID3 not a wave file".to_vec()),
        ("44.1 kHz", wav(1, 44_100, 1000)),
        ("stereo", wav(2, 16_000, 1000)),
        ("no samples", wav(1, 16_000, 0)),
        ("truncated", truncated),
        ("41 seconds", wav(1, 16_000, longest + 16_000)),
    ];
    // No program is configured: each refusal happens before one would be looked for.
    with_engine(None, None, async {
        for (name, audio) in cases {
            let err = transcribe_wav(&audio).await.expect_err(name);
            assert_eq!(code(&err), "STT-004", "{name}: {err}");
        }
        let err = transcribe_base64("not base64!")
            .await
            .expect_err("bad text");
        assert_eq!(code(&err), "STT-004", "{err}");
    })
    .await;
}

#[cfg(unix)]
#[tokio::test]
async fn creao_15_a_missing_program_or_model_is_reported() {
    let _turn = ENGINE.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("ggml-test.bin");
    std::fs::write(&model, b"model bytes").unwrap();
    let audio = wav(1, 16_000, 16_000);

    let missing = dir.path().join("no-such-whisper-cli");
    let (resolved, ran) = with_engine(Some(&missing), Some(&model), async {
        (recognizer().err(), transcribe_wav(&audio).await)
    })
    .await;
    assert_eq!(code(&resolved.expect("missing program")), "STT-001");
    assert_eq!(code(&ran.expect_err("missing program")), "STT-001");

    // A real program, but no model configured, or a model path that is not a file.
    let program = Path::new("/usr/bin/true");
    let unset = with_engine(Some(program), None, async { recognizer().err() }).await;
    let unset = unset.expect("no model configured");
    assert_eq!(code(&unset), "STT-003");
    assert!(unset.to_string().contains("NOEXP_WHISPER_MODEL"), "{unset}");
    let absent = dir.path().join("absent.bin");
    let wrong = with_engine(Some(program), Some(&absent), transcribe_wav(&audio)).await;
    assert_eq!(code(&wrong.expect_err("model is not a file")), "STT-003");
}

#[cfg(unix)]
#[tokio::test]
async fn creao_15_a_program_that_fails_or_writes_no_transcript_is_reported() {
    let _turn = ENGINE.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("ggml-test.bin");
    std::fs::write(&model, b"model bytes").unwrap();
    let audio = wav(1, 16_000, 16_000);

    let failed = with_engine(
        Some(Path::new("/usr/bin/false")),
        Some(&model),
        transcribe_wav(&audio),
    )
    .await
    .expect_err("the program exited with failure");
    assert_eq!(code(&failed), "STT-006", "{failed}");
    assert!(failed.to_string().contains("/usr/bin/false"), "{failed}");

    let silent = with_engine(
        Some(Path::new("/usr/bin/true")),
        Some(&model),
        transcribe_wav(&audio),
    )
    .await
    .expect_err("the program wrote no transcript");
    assert_eq!(code(&silent), "STT-007", "{silent}");

    // The slot is free again after each failure.
    let again = with_engine(
        Some(Path::new("/usr/bin/false")),
        Some(&model),
        transcribe_wav(&audio),
    )
    .await
    .expect_err("runs again");
    assert_eq!(code(&again), "STT-006");
}

/// Speech from macOS `say`, recognized by the installed whisper.cpp. Needs `NOEXP_WHISPER_MODEL`
/// (and `whisper-cli` on the usual path or `NOEXP_WHISPER_BIN`), so it runs only when asked for.
#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "needs an installed whisper.cpp and NOEXP_WHISPER_MODEL; run with --ignored"]
async fn creao_15_installed_whisper_transcribes_spoken_audio() {
    let _turn = ENGINE.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let speech = dir.path().join("speech.wav");
    let said = std::process::Command::new("/usr/bin/say")
        .args(["--file-format=WAVE", "--data-format=LEI16@16000", "-o"])
        .arg(&speech)
        .arg("The quarterly meeting starts at ten in the morning.")
        .status()
        .unwrap();
    assert!(said.success());
    let text = transcribe_wav(&std::fs::read(&speech).unwrap())
        .await
        .expect("whisper.cpp transcribes the clip")
        .to_lowercase();
    assert!(
        text.contains("meeting") && text.contains("morning"),
        "{text}"
    );
}
