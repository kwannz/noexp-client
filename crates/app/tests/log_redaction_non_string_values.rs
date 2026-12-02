//! XC-07 round 3: a secret-named field whose value is not a JSON string (a number, a boolean,
//! an array, an object) must not reach the host log file, while usage counts stay readable.
//!
//! Installs the real process logging (`app::init_logging`) in a temp data directory and emits
//! numeric and boolean secret fields through `tracing`; array and object values, which the
//! `tracing` JSON formatter cannot produce, are written as whole records through the product's
//! own `DailyFileWriter`. Then the log FILE bytes are read. This test owns its process, so the
//! global subscriber is the real one. All secret values are obviously fake test values.

use std::fs;
use std::io::Write;

use tracing_subscriber::fmt::MakeWriter;

#[path = "../../../tests/support/process_logging.rs"]
mod process_logging;

#[test]
fn non_string_secret_values_never_reach_the_log_file_and_counts_stay_readable() {
    let dir = tempfile::tempdir().expect("tempdir");
    let logs_dir = process_logging::init(dir.path());

    tracing::info!(
        password = 918273645u64,
        input_tokens = 120u64,
        author = "Ann",
        keyboard = "US",
        "numeric-secret-marker"
    );
    let writer = app::logging::DailyFileWriter::new(logs_dir.clone());
    writer
        .make_writer()
        .write_all(b"{\"api_key\":[\"FAKE0ARRAY0plain\"],\"m\":\"array-marker\"}\n")
        .expect("write array record");
    writer
        .make_writer()
        .write_all(b"{\"auth\":{\"x\":\"FAKE0OBJECT0value\"},\"m\":\"object-marker\"}\n")
        .expect("write object record");

    let mut on_disk = String::new();
    for entry in fs::read_dir(&logs_dir).expect("read logs dir") {
        let path = entry.expect("log dir entry").path();
        let bytes = fs::read(&path).expect("read log file bytes");
        on_disk.push_str(&String::from_utf8_lossy(&bytes));
    }

    for kept in [
        "numeric-secret-marker",
        "array-marker",
        "object-marker",
        r#""password":"[REDACTED]""#,
        r#""api_key":"[REDACTED]""#,
        r#""auth":"[REDACTED]""#,
        r#""input_tokens":120"#,
        r#""author":"Ann""#,
        r#""keyboard":"US""#,
    ] {
        assert!(
            on_disk.contains(kept),
            "{kept:?} must be in the log file; file was:\n{on_disk}"
        );
    }
    for secret in ["918273645", "FAKE0ARRAY0plain", "FAKE0OBJECT0value"] {
        assert!(
            !on_disk.contains(secret),
            "secret {secret:?} must not reach the log file on disk; file was:\n{on_disk}"
        );
    }
}
