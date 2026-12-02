//! XC-07c: the console log layer redacts secrets like the log file does.
//!
//! `app::init_logging` adds a console layer in debug builds or with `NOEXP_LOG_CONSOLE=1`. The
//! test re-runs this test binary as a child process in which the real `init_logging` is the
//! global subscriber, emits events carrying obviously fake secrets, and reads the child's real
//! stdout and stderr bytes (the console is whichever of the two the layer writes to).

use std::process::Command;

// Obviously fake values in the documented shapes; none of these is or was ever a real key.
const FAKE_SK: &str = "sk-FAKE0TEST0ONLY0NOT0A0REAL0KEY0000";
const FAKE_GHP: &str = "ghp_FAKE0TEST0ONLY0NOT0A0REAL0TOKEN00";
const FAKE_BEARER: &str = "FAKE-bearer-value-for-test-only";
const FAKE_FIELD: &str = "FAKE-field-secret-for-test-only";
const CHILD_ENV: &str = "NOEXP_TEST_CONSOLE_LOG_CHILD";
const TEST_NAME: &str = "console_log_output_never_contains_secrets";

#[test]
fn console_log_output_never_contains_secrets() {
    if let Some(data_dir) = std::env::var_os(CHILD_ENV) {
        app::init_logging(std::path::Path::new(&data_dir)).expect("init real logging");
        tracing::info!("console before-marker {FAKE_SK} middle-marker {FAKE_GHP} after-marker");
        tracing::warn!(
            api_key = FAKE_FIELD,
            header = %format!("Authorization: Bearer {FAKE_BEARER}"),
            "console-field-marker"
        );
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let output = Command::new(std::env::current_exe().expect("test binary path"))
        .args(["--exact", TEST_NAME, "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, dir.path())
        .env("NOEXP_LOG_CONSOLE", "1")
        .env("NOEXP_LOG", "info")
        .output()
        .expect("run the child test process");
    assert!(
        output.status.success(),
        "child test process failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let console = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    for marker in [
        "console before-marker",
        "middle-marker",
        "after-marker",
        "console-field-marker",
        "Authorization: Bearer",
        "[REDACTED]",
    ] {
        assert!(
            console.contains(marker),
            "surrounding text {marker:?} must reach the console; console was:\n{console}"
        );
    }
    for secret in [FAKE_SK, FAKE_GHP, FAKE_BEARER, FAKE_FIELD] {
        assert!(
            !console.contains(secret),
            "secret {secret:?} must not reach the console; console was:\n{console}"
        );
    }
}
