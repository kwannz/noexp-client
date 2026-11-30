use kernel::{AppError, AppErrorPayload, ErrorClass, Secret};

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
