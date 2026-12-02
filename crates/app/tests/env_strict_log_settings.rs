//! XC-10: an invalid log setting stops `init_logging` with `CFG-001` naming the variable.
//! Before, `NOEXP_LOG_MAX_BYTES=lots` (or `0`) and `NOEXP_LOG_RETENTION_DAYS=-1` silently fell
//! back to the 200 MiB / 14 day defaults and an invalid `NOEXP_LOG` filter silently became
//! `info`. One test in its own process, so the variables it sets reach nothing else.

#[test]
fn invalid_log_settings_are_reported_instead_of_replaced_by_defaults() {
    let data_dir = tempfile::tempdir().expect("temp data dir");
    for (name, raw) in [
        ("NOEXP_LOG_MAX_BYTES", "lots"),
        ("NOEXP_LOG_MAX_BYTES", "0"),
        ("NOEXP_LOG_MAX_BYTES", " 1024"),
        ("NOEXP_LOG_RETENTION_DAYS", "-1"),
        ("NOEXP_LOG_RETENTION_DAYS", "two weeks"),
        ("NOEXP_LOG", "app=loudest"),
    ] {
        std::env::set_var(name, raw);
        let result = app::init_logging(data_dir.path());
        std::env::remove_var(name);
        let err = result.expect_err(&format!("{name}={raw} must not fall back to a default"));
        assert_eq!(err.code(), "CFG-001", "{name}={raw}: {err}");
        assert!(err.to_string().contains(name), "{name}={raw}: {err}");
    }
}
