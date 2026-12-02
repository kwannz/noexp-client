use kernel::{AppError, AppErrorPayload, ErrorClass, PermissionMode, Secret};

#[test]
fn permission_mode_serde_and_parse_share_one_spelling_table() {
    for mode in [
        PermissionMode::Plan,
        PermissionMode::Collaborate,
        PermissionMode::Yolo,
    ] {
        let json = serde_json::to_string(&mode).expect("serialize");
        assert_eq!(json, format!("\"{}\"", mode.as_str()));
        assert_eq!(
            serde_json::from_str::<PermissionMode>(&json).expect("round trip"),
            mode
        );
        assert_eq!(PermissionMode::parse(mode.as_str()), Some(mode));
    }
    for spelling in [
        "plan",
        "Collaborate",
        "supervised",
        "auto_edit",
        "autoedit",
        " YOLO ",
        "auto",
        "",
        "bogus",
    ] {
        let via_serde =
            serde_json::from_value::<PermissionMode>(serde_json::Value::from(spelling)).ok();
        assert_eq!(via_serde, PermissionMode::parse(spelling), "{spelling:?}");
    }
    assert_eq!(
        PermissionMode::parse(" AutoEdit "),
        Some(PermissionMode::Collaborate)
    );
    assert_eq!(PermissionMode::parse("auto"), Some(PermissionMode::Yolo));
    assert_eq!(PermissionMode::parse(""), None);
}

#[test]
fn app_error_serializes_with_7_1_fields_and_legacy_message() {
    let err = AppError::coded("NET-429", ErrorClass::Transient, "Rate limit exceeded")
        .with_cause("HTTP 429 retry-after=3")
        .with_run_id("run-abc");

    let json = serde_json::to_value(&err).expect("serialize AppError");
    assert_eq!(json["code"], "NET-429");
    assert_eq!(json["class"], "transient");
    assert_eq!(json["detail"], "Rate limit exceeded");
    assert!(json["message"]
        .as_str()
        .is_some_and(|m| m.contains("Rate limit exceeded")));
    assert_eq!(json["causes"][0], "HTTP 429 retry-after=3");
    assert_eq!(json["runId"], "run-abc");

    let roundtrip: AppErrorPayload = serde_json::from_value(json).expect("deserialize payload");
    assert_eq!(roundtrip.code, "NET-429");
    assert_eq!(roundtrip.class, ErrorClass::Transient);
}

#[test]
fn app_error_bug_constructor_records_location_and_bug_class() {
    let err = AppError::bug("RUN-900", "unreachable phase transition", "runner.rs", 42);
    assert_eq!(err.code(), "RUN-900");
    assert_eq!(err.class(), ErrorClass::Bug);
    assert_eq!(err.causes(), &["at runner.rs:42".to_string()]);
}

#[test]
#[should_panic(expected = "BUG [RUN-999]: broken invariant")]
fn bug_macro_panics_immediately_in_test_and_debug_builds() {
    let _err: AppError = kernel::bug!("RUN-999", "broken invariant {}", 1);
}

#[test]
fn secret_redacts_debug_and_display_and_produces_safe_hint() {
    let s = Secret::new("sk-live-1234567890abcd");
    assert_eq!(format!("{s:?}"), "[REDACTED]");
    assert_eq!(format!("{s}"), "[REDACTED]");
    assert_eq!(s.expose(), "sk-live-1234567890abcd");
    assert_eq!(s.masked_hint().as_deref(), Some("sk-...abcd"));

    let empty = Secret::new("   ");
    assert!(empty.is_empty());
    assert_eq!(empty.masked_hint(), None);
}

#[test]
fn app_error_captures_track_caller_location_and_normalizes_separators() {
    let err = AppError::coded("APP-400", ErrorClass::UserFixable, "bad input")
        .with_module("kernel::protocol_tests");
    let payload = err.to_payload();
    assert!(
        payload
            .source_file
            .as_deref()
            .is_some_and(|f| f.ends_with("protocol_tests.rs") && !f.contains('\\')),
        "expected normalized caller file, got: {:?}",
        payload.source_file
    );
    assert!(payload.source_line.is_some_and(|l| l > 0));
    assert_eq!(
        payload.module_path.as_deref(),
        Some("kernel::protocol_tests")
    );

    let win_err =
        AppError::bug("APP-500", "boom", r"crates\net\src\sse.rs", 99).with_module("net::sse");
    assert_eq!(win_err.source_file(), Some("crates/net/src/sse.rs"));
    assert_eq!(win_err.source_line(), Some(99));
    assert_eq!(win_err.module_path(), Some("net::sse"));
}

#[test]
fn path_separator_normalizer_rewrites_only_windows_separators() {
    assert_eq!(
        kernel::normalize_path_separators(r"src\ui\app.tsx"),
        "src/ui/app.tsx"
    );
    assert_eq!(
        kernel::normalize_path_separators(r"C:\Users\a\b.rs"),
        "C:/Users/a/b.rs"
    );
    assert_eq!(
        kernel::normalize_path_separators(r" .\mixed/dir\f.rs "),
        " ./mixed/dir/f.rs "
    );
}
