//! CREAO-14: the video studio's MP4 export encoded by this computer's FFmpeg. These tests run the real
//! driver against real programs: the installed `ffmpeg`, `/usr/bin/false`, and a small shell script that
//! lists an encoder and then fails. The encoding tests run only where FFmpeg is installed and say so
//! when it is not.

use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine as _;
use drivers::video_export::{video_encoder, VideoExports, MAX_VIDEO_IMAGES, MAX_VIDEO_MILLIS};
use kernel::env::FFMPEG_BIN;

/// The encoder setting is process-wide, so tests that read or change it take turns.
static ENCODER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn code<T: std::fmt::Debug>(result: kernel::AppResult<T>) -> String {
    result.expect_err("must fail").code().to_string()
}

/// A `width` × `height` PNG of one colour, base64-encoded as the window sends it.
fn png(width: u32, height: u32, rgb: [u8; 3]) -> String {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("png header");
        let pixels = [rgb[0], rgb[1], rgb[2], 255].repeat((width * height) as usize);
        writer.write_image_data(&pixels).expect("png data");
    }
    base64::engine::general_purpose::STANDARD.encode(out)
}

fn frame(rgb: [u8; 3]) -> String {
    png(1280, 720, rgb)
}

/// The installed FFmpeg, or `None` (reported) where this computer has none.
fn installed_ffmpeg() -> Option<PathBuf> {
    let found = [
        "/opt/homebrew/bin/ffmpeg",
        "/usr/local/bin/ffmpeg",
        "/usr/bin/ffmpeg",
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|path| path.is_file());
    if found.is_none() {
        eprintln!(
            "CREAO-14: FFmpeg is not installed on this computer; the encoding test did not run"
        );
    }
    found
}

/// Runs `run` with `NOEXP_FFMPEG_BIN` set to `program` (unset when `None`).
async fn with_encoder<T>(program: Option<&Path>, run: impl std::future::Future<Output = T>) -> T {
    let _turn = ENCODER.lock().await;
    match program {
        Some(path) => std::env::set_var(FFMPEG_BIN.name, path),
        None => std::env::remove_var(FFMPEG_BIN.name),
    }
    let out = run.await;
    std::env::remove_var(FFMPEG_BIN.name);
    out
}

/// The RGB colour at the centre of `video` at `seconds`, decoded by FFmpeg.
fn colour_at(ffmpeg: &Path, video: &Path, seconds: &str) -> [u8; 3] {
    let out = std::process::Command::new(ffmpeg)
        .args(["-v", "error", "-ss", seconds, "-i"])
        .arg(video)
        .args(["-vf", "crop=8:8:636:356,scale=1:1", "-frames:v", "1"])
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
        .output()
        .expect("run ffmpeg");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout.try_into().expect("one rgb pixel")
}

#[tokio::test]
async fn an_export_refuses_bad_bounds_frames_and_a_second_export_and_frees_its_slot_on_cancel() {
    let exports = VideoExports::default();
    assert_eq!(code(exports.begin(0, 1000)), "VID-004");
    assert_eq!(code(exports.begin(MAX_VIDEO_IMAGES + 1, 7000)), "VID-004");
    assert_eq!(code(exports.begin(1, MAX_VIDEO_MILLIS + 1)), "VID-004");
    assert_eq!(
        code(exports.begin(2, 150)),
        "VID-004",
        "each image needs 0.1 s"
    );

    let id = exports.begin(2, 1000).expect("begin");
    assert_eq!(code(exports.begin(1, 500)), "VID-005");
    assert_eq!(
        code(exports.append_png("other", 500, &frame([0, 0, 0]))),
        "VID-004"
    );
    assert_eq!(
        code(exports.append_png(&id, 500, &png(640, 360, [0, 0, 0]))),
        "VID-004"
    );
    assert_eq!(code(exports.append_png(&id, 500, "not base64!")), "VID-004");
    let not_png = base64::engine::general_purpose::STANDARD.encode(b"GIF89a....");
    assert_eq!(code(exports.append_png(&id, 500, &not_png)), "VID-004");
    assert_eq!(
        code(exports.append_png(&id, 50, &frame([0, 0, 0]))),
        "VID-004"
    );
    exports
        .append_png(&id, 400, &frame([0, 20, 30]))
        .expect("append");
    assert_eq!(
        code(exports.append_png(&id, 700, &frame([0, 20, 30]))),
        "VID-004",
        "the frames may not run past the declared length"
    );
    assert_eq!(
        code(exports.finish(&id).await),
        "VID-004",
        "one image is still missing"
    );

    assert!(!exports.cancel("other").expect("cancel other"));
    assert!(exports.cancel(&id).expect("cancel"));
    assert_eq!(
        code(exports.append_png(&id, 600, &frame([0, 0, 0]))),
        "VID-004"
    );
    exports.begin(1, 100).expect("the slot is free again");
}

#[tokio::test]
async fn a_missing_or_unusable_encoder_is_reported_and_ends_the_export() {
    let exports = VideoExports::default();
    let missing = Path::new("/nonexistent/noexp-ffmpeg");
    with_encoder(Some(missing), async {
        assert_eq!(code(video_encoder().await), "VID-001");
        let id = exports.begin(1, 500).expect("begin");
        exports
            .append_png(&id, 500, &frame([9, 9, 9]))
            .expect("append");
        assert_eq!(code(exports.finish(&id).await), "VID-001");
        exports
            .begin(1, 500)
            .map(|id| exports.cancel(&id))
            .expect("slot freed")
            .expect("cancel");
    })
    .await;
    with_encoder(Some(Path::new("/usr/bin/false")), async {
        assert_eq!(code(video_encoder().await), "VID-003");
    })
    .await;

    // A program that lists an MP4 encoder but fails to encode: its own message reaches the user.
    let dir = tempfile::tempdir().expect("tempdir");
    let script = dir.path().join("ffmpeg");
    std::fs::write(
        &script,
        "#!/bin/sh\ncase \"$*\" in *-encoders*) echo ' V....D libx264 H.264'; exit 0;; esac\necho 'cannot open frames' >&2\nexit 3\n",
    )
    .expect("write script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    with_encoder(Some(&script), async {
        assert_eq!(video_encoder().await.expect("probe").codec, "libx264");
        let id = exports.begin(1, 500).expect("begin");
        exports
            .append_png(&id, 500, &frame([9, 9, 9]))
            .expect("append");
        let err = exports.finish(&id).await.expect_err("encode fails");
        assert_eq!(err.code(), "VID-006");
        assert!(err.to_string().contains("cannot open frames"), "{err}");
        exports.begin(1, 500).expect("slot freed after a failure");
    })
    .await;
}

#[tokio::test]
async fn ffmpeg_encodes_the_images_in_order_for_their_durations_and_stop_kills_a_long_encode() {
    let Some(ffmpeg) = installed_ffmpeg() else {
        return;
    };
    with_encoder(None, async {
        let encoder = video_encoder().await.expect("encoder");
        assert!(["libx264", "mpeg4"].contains(&encoder.codec));

        let exports = VideoExports::default();
        let id = exports.begin(2, 2000).expect("begin");
        exports.append_png(&id, 800, &frame([20, 60, 220])).expect("blue");
        exports.append_png(&id, 1200, &frame([220, 50, 40])).expect("red");
        let mp4 = exports.finish(&id).await.expect("encode");
        assert_eq!(&mp4[4..8], b"ftyp");
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("out.mp4");
        std::fs::write(&video, &mp4).expect("write");

        let probe = std::process::Command::new(ffmpeg.with_file_name("ffprobe"))
            .args(["-v", "error", "-show_entries", "format=duration:stream=width,height", "-of", "json"])
            .arg(&video)
            .output()
            .expect("ffprobe");
        assert!(probe.status.success());
        let meta: serde_json::Value = serde_json::from_slice(&probe.stdout).expect("json");
        let seconds: f64 = meta["format"]["duration"].as_str().expect("duration").parse().expect("f64");
        assert!((seconds - 2.0).abs() < 0.1, "duration {seconds}");
        assert_eq!(meta["streams"][0]["width"], 1280);
        assert_eq!(meta["streams"][0]["height"], 720);
        for (at, blue) in [("0.1", true), ("0.7", true), ("0.95", false), ("1.8", false)] {
            let [r, _, b] = colour_at(&ffmpeg, &video, at);
            if blue {
                assert!(b > r.saturating_add(80), "{at}s should be blue: {r},{b}");
            } else {
                assert!(r > b.saturating_add(80), "{at}s should be red: {r},{b}");
            }
        }

        // Stop during a five-minute encode kills FFmpeg and frees the slot.
        let long = exports.begin(1, MAX_VIDEO_MILLIS).expect("begin long");
        exports.append_png(&long, MAX_VIDEO_MILLIS, &frame([65, 10, 35])).expect("append");
        let task = exports.finish(&long);
        tokio::pin!(task);
        tokio::select! {
            result = &mut task => panic!("the long encode ended before Stop: {:?}", result.map(|b| b.len())),
            () = tokio::time::sleep(Duration::from_millis(300)) => {}
        }
        assert_eq!(code(exports.begin(1, 500)), "VID-005", "encoding holds the slot");
        assert!(exports.cancel(&long).expect("cancel"));
        let stopped = tokio::time::timeout(Duration::from_secs(5), task).await.expect("stops promptly");
        assert!(matches!(stopped, Err(kernel::AppError::Cancelled(_))), "{:?}", stopped.map(|b| b.len()));
        exports.begin(1, 500).expect("slot freed after Stop");
    })
    .await;
}

/// DRV-01: when the window goes away mid-encode (a closed tab drops the request), the dropped
/// export gives up its slot and its frames: the next export can begin and the folder is removed.
#[tokio::test]
async fn an_encode_dropped_by_its_caller_frees_the_slot_and_removes_its_frames() {
    let dir = tempfile::tempdir().expect("tempdir");
    let seen = dir.path().join("export-dir.txt");
    let script = dir.path().join("ffmpeg");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\ncase \"$*\" in *-encoders*) echo ' V....D libx264 H.264'; exit 0;; esac\npwd > '{}.tmp' && mv '{}.tmp' '{}'\nexec sleep 30\n",
            seen.display(),
            seen.display(),
            seen.display()
        ),
    )
    .expect("write script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    with_encoder(Some(&script), async {
        let exports = VideoExports::default();
        let id = exports.begin(1, 500).expect("begin");
        exports
            .append_png(&id, 500, &frame([9, 9, 9]))
            .expect("append");
        {
            // The caller goes away once the encoder is running: the future is dropped mid-await.
            let task = exports.finish(&id);
            tokio::pin!(task);
            let started = tokio::time::timeout(Duration::from_secs(5), async {
                while !seen.is_file() {
                    tokio::select! {
                        result = &mut task => panic!("the encode ended on its own: {:?}", result.map(|b| b.len())),
                        () = tokio::time::sleep(Duration::from_millis(20)) => {}
                    }
                }
            })
            .await;
            started.expect("the encoder started");
        }
        let export_dir = std::fs::read_to_string(&seen).expect("export dir");
        let export_dir = Path::new(export_dir.trim());
        let next = exports
            .begin(1, 500)
            .expect("a dropped encode must not keep the slot");
        exports.cancel(&next).expect("cancel");
        assert!(
            !export_dir.exists(),
            "the dropped export's frames stay at {}",
            export_dir.display()
        );
    })
    .await;
}
