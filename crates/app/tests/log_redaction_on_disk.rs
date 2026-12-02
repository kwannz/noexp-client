//! XC-07: secrets are redacted when the host log is written, not only when it is read.
//!
//! Installs the real process logging (`app::init_logging`) into a temp data directory, emits
//! events through `tracing` that carry obviously fake secret strings, then reads the log FILE
//! bytes from disk. This test owns its own process, so the global subscriber is the real one.

use std::fs;

#[path = "../../../tests/support/process_logging.rs"]
mod process_logging;

// Obviously fake values in the documented shapes; none of these is or was ever a real key.
const FAKE_SK: &str = "sk-FAKE0TEST0ONLY0NOT0A0REAL0KEY0000";
const FAKE_GHP: &str = "ghp_FAKE0TEST0ONLY0NOT0A0REAL0TOKEN00";
const FAKE_BEARER: &str = "FAKE-bearer-value-for-test-only";
const FAKE_FIELD: &str = "FAKE-field-secret-for-test-only";

#[test]
fn host_log_file_on_disk_never_contains_secrets_but_keeps_surrounding_text() {
    let dir = tempfile::tempdir().expect("tempdir");
    let logs_dir = process_logging::init(dir.path());

    tracing::info!("gateway call before-marker {FAKE_SK} middle-marker {FAKE_GHP} after-marker");
    tracing::warn!(
        api_key = FAKE_FIELD,
        header = %format!("Authorization: Bearer {FAKE_BEARER}"),
        "structured-field-marker"
    );

    let mut on_disk = String::new();
    for entry in fs::read_dir(&logs_dir).expect("read logs dir") {
        let path = entry.expect("log dir entry").path();
        let bytes = fs::read(&path).expect("read log file bytes");
        on_disk.push_str(&String::from_utf8_lossy(&bytes));
    }

    for marker in [
        "gateway call before-marker",
        "middle-marker",
        "after-marker",
        "structured-field-marker",
        "Authorization: Bearer",
        "[REDACTED]",
    ] {
        assert!(
            on_disk.contains(marker),
            "surrounding text {marker:?} must be written to the log file; file was:\n{on_disk}"
        );
    }
    for secret in [FAKE_SK, FAKE_GHP, FAKE_BEARER, FAKE_FIELD] {
        assert!(
            !on_disk.contains(secret),
            "secret {secret:?} must not reach the log file on disk; file was:\n{on_disk}"
        );
    }
}
