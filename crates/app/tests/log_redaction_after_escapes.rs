//! XC-07 round 2: a secret right after a newline or tab must not reach the host log file.
//!
//! The JSON log stores a newline as the two characters `\n` and a tab as `\t`, so a token that
//! follows one is preceded by `n` / `t` in the serialized line. This test installs the real
//! process logging (`app::init_logging`) in a temp data directory, emits such events through
//! `tracing`, then reads the log FILE bytes. It owns its process, so the global subscriber is
//! the real one. All secret strings are obviously fake test values.

use std::fs;

#[path = "../../../tests/support/process_logging.rs"]
mod process_logging;

const FAKE_SK: &str = "sk-FAKE0AFTER0NEWLINE0TEST0ONLY0000";
const FAKE_GHP: &str = "ghp_FAKE0AFTER0TAB0TEST0ONLY0000000";
const FAKE_FIELD_SK: &str = "sk-FAKE0FIELD0AFTER0CR0TEST0ONLY000";

#[test]
fn secrets_after_newline_or_tab_never_reach_the_log_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let logs_dir = process_logging::init(dir.path());

    tracing::info!("escape-marker line1\n{FAKE_SK} and col\t{FAKE_GHP} end-marker");
    tracing::warn!(
        detail = %format!("row\r{FAKE_FIELD_SK}"),
        "field-escape-marker"
    );

    let mut on_disk = String::new();
    for entry in fs::read_dir(&logs_dir).expect("read logs dir") {
        let path = entry.expect("log dir entry").path();
        let bytes = fs::read(&path).expect("read log file bytes");
        on_disk.push_str(&String::from_utf8_lossy(&bytes));
    }

    for marker in [
        "escape-marker line1",
        "end-marker",
        "field-escape-marker",
        "[REDACTED]",
    ] {
        assert!(
            on_disk.contains(marker),
            "surrounding text {marker:?} must be written to the log file; file was:\n{on_disk}"
        );
    }
    for secret in [FAKE_SK, FAKE_GHP, FAKE_FIELD_SK] {
        let body = &secret[4..];
        assert!(
            !on_disk.contains(body),
            "secret {secret:?} must not reach the log file on disk; file was:\n{on_disk}"
        );
    }
}
