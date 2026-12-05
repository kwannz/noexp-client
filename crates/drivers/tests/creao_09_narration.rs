//! CREAO-09: narration is rendered by the host's own speech engine (macOS `say`, Linux eSpeak NG or
//! eSpeak) into a WAV file. These tests run the real engine; nothing stands in for it.

#[cfg(unix)]
use drivers::narration::speech_engine;
use drivers::narration::{render_wav, MAX_NARRATION_CHARS};

/// The engine override is process-wide, so tests that resolve the engine take turns.
#[cfg(unix)]
static ENGINE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn code(err: &kernel::AppError) -> String {
    err.code().to_string()
}

/// The sample frames of the WAV's `data` chunk as 16-bit little-endian samples.
#[cfg(target_os = "macos")]
fn pcm_samples(wav: &[u8]) -> Vec<i16> {
    assert_eq!(&wav[..4], b"RIFF");
    assert_eq!(&wav[8..12], b"WAVE");
    let mut at = 12;
    while at + 8 <= wav.len() {
        let size = u32::from_le_bytes(wav[at + 4..at + 8].try_into().unwrap()) as usize;
        if &wav[at..at + 4] == b"data" {
            return wav[at + 8..at + 8 + size]
                .chunks_exact(2)
                .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
                .collect();
        }
        at += 8 + size + (size & 1);
    }
    panic!("the WAV has no data chunk");
}

#[tokio::test]
async fn creao_09_rejects_text_the_engine_must_not_receive() {
    for text in [
        String::new(),
        "   \n\t ".to_string(),
        "a".repeat(MAX_NARRATION_CHARS + 1),
        "before\0after".to_string(),
        "[[rate 400]] fast".to_string(),
    ] {
        let err = render_wav(&text)
            .await
            .expect_err("refused before any engine runs");
        assert_eq!(code(&err), "SPK-004", "{err}");
    }
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn creao_09_macos_say_renders_audible_pcm_and_one_render_runs_at_a_time() {
    let _turn = ENGINE.lock().await;
    let engine = speech_engine().expect("macOS ships /usr/bin/say");
    assert_eq!(engine.file_name().unwrap(), "say");

    let limit = "九".repeat(MAX_NARRATION_CHARS);
    let (first, second) = tokio::join!(render_wav("The meeting starts at ten."), async {
        tokio::task::yield_now().await;
        render_wav(&limit).await
    });
    let wav = first.expect("say renders a WAV");
    let samples = pcm_samples(&wav);
    assert!(
        samples.len() > 22_050 / 2,
        "at least half a second of audio"
    );
    assert!(
        samples.iter().any(|sample| sample.unsigned_abs() > 1_000),
        "the audio is not silent"
    );
    let busy = second.expect_err("a second render waits for none and is refused");
    assert_eq!(code(&busy), "SPK-005", "{busy}");

    // The engine is free again once the first render returned.
    let again = render_wav("Done.").await.expect("a later render runs");
    assert!(!pcm_samples(&again).is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn creao_09_a_configured_engine_that_does_not_exist_is_reported() {
    let _turn = ENGINE.lock().await;
    let missing = tempfile::tempdir()
        .unwrap()
        .path()
        .join("no-such-speech-engine");
    std::env::set_var(kernel::env::SPEECH_BIN.name, &missing);
    let resolved = speech_engine();
    let rendered = render_wav("Hello.").await;
    std::env::remove_var(kernel::env::SPEECH_BIN.name);
    assert_eq!(code(&resolved.expect_err("missing engine")), "SPK-001");
    assert_eq!(code(&rendered.expect_err("missing engine")), "SPK-001");
}
