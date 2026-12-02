//! XC-07 round 4: dotted (`client.secret.id`), plural (`access_tokens`) and run-together
//! (`DBPASSWORD`, `GITHUBTOKEN`) secret names must not reach the host log file, while usage
//! counts (`input_tokens`, `max_tokens`, `token_count`) and ordinary names stay readable.
//!
//! Installs the real process logging (`app::init_logging`) in a temp data directory, emits the
//! fields through `tracing`, then reads the log FILE bytes. This test owns its process, so the
//! global subscriber is the real one. All secret values are obviously fake test values.

use std::fs;

#[path = "../../../tests/support/process_logging.rs"]
mod process_logging;

#[test]
fn dotted_plural_and_run_together_secret_names_never_reach_the_log_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let logs_dir = process_logging::init(dir.path());

    tracing::info!(
        access_tokens = "FAKE0PLURAL0tokens",
        DBPASSWORD = "FAKE0RUN0password",
        GITHUBTOKEN = 918273645u64,
        input_tokens = 120u64,
        max_tokens = 4096u64,
        token_count = 5u64,
        author = "Ann",
        "client.secret.id=FAKE0DOTTED0secret tail-marker"
    );

    let mut on_disk = String::new();
    for entry in fs::read_dir(&logs_dir).expect("read logs dir") {
        let path = entry.expect("log dir entry").path();
        let bytes = fs::read(&path).expect("read log file bytes");
        on_disk.push_str(&String::from_utf8_lossy(&bytes));
    }

    for kept in [
        "client.secret.id=[REDACTED] tail-marker",
        r#""access_tokens":"[REDACTED]""#,
        r#""DBPASSWORD":"[REDACTED]""#,
        r#""GITHUBTOKEN":"[REDACTED]""#,
        r#""input_tokens":120"#,
        r#""max_tokens":4096"#,
        r#""token_count":5"#,
        r#""author":"Ann""#,
    ] {
        assert!(
            on_disk.contains(kept),
            "{kept:?} must be in the log file; file was:\n{on_disk}"
        );
    }
    for secret in [
        "FAKE0PLURAL0tokens",
        "FAKE0RUN0password",
        "918273645",
        "FAKE0DOTTED0secret",
    ] {
        assert!(
            !on_disk.contains(secret),
            "secret {secret:?} must not reach the log file on disk; file was:\n{on_disk}"
        );
    }
}
