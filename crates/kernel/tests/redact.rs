//! XC-07: `kernel::redact` is the one redactor; it covers every shape the three former word
//! lists (log reader, feedback ingest, hook command summary) covered, plus the GitHub token
//! families the log list missed. All secret strings below are obviously fake test values.

use kernel::redact;

#[track_caller]
fn assert_redacted(raw: &str, secret: &str, kept: &[&str]) {
    let out = redact(raw);
    assert!(!out.contains(secret), "{secret:?} survived in {out:?}");
    assert!(out.contains("[REDACTED]"), "no marker in {out:?}");
    for k in kept {
        assert!(out.contains(k), "surrounding text {k:?} lost in {out:?}");
    }
}

#[test]
fn token_shapes_are_redacted_and_surrounding_text_is_kept() {
    for (raw, secret) in [
        ("call with sk-FAKEtestKEY0000 failed", "FAKEtestKEY0000"),
        ("call with sk-ant-FAKEtest0000 failed", "FAKEtest0000"),
        ("call with sk-proj-FAKEtest0000 failed", "FAKEtest0000"),
        ("call with ghp_FAKEtest0000abcd failed", "FAKEtest0000abcd"),
        ("call with gho_FAKEtest0000abcd failed", "FAKEtest0000abcd"),
        (
            "call with github_pat_FAKE_test_0000 failed",
            "FAKE_test_0000",
        ),
        (
            "call with AKIAFAKETEST00000000 failed",
            "AKIAFAKETEST00000000",
        ),
        ("call with bearer_FAKEtest failed", "FAKEtest"),
    ] {
        assert_redacted(raw, secret, &["call with ", " failed"]);
    }
    assert_eq!(
        redact("Authorization: Bearer FAKE.tok-en/0= next"),
        "Authorization: Bearer [REDACTED] next"
    );
}

#[test]
fn secret_assignments_in_text_json_env_and_debug_output_are_redacted() {
    for (raw, secret, kept) in [
        ("x api_key=FAKEv1 y", "FAKEv1", "api_key="),
        ("x apiKey: FAKEv2 y", "FAKEv2", "apiKey:"),
        (
            "{\"apiKey\":\"FAKEv3\",\"code\":\"NET-021\"}",
            "FAKEv3",
            "\"code\":\"NET-021\"",
        ),
        ("x-api-key: FAKEv4", "FAKEv4", "x-api-key:"),
        ("password=FAKEv5; ok", "FAKEv5", "; ok"),
        ("GITHUB_TOKEN=FAKEv6 git push", "FAKEv6", "git push"),
        ("client_secret = \"FAKEv7\"", "FAKEv7", "client_secret"),
        ("https://h/p?token=FAKEv8&page=2", "FAKEv8", "&page=2"),
        ("{\"msg\":\"api_key=\\\"FAKEv9\\\"\"}", "FAKEv9", "\"msg\""),
    ] {
        assert_redacted(raw, secret, &[kept]);
    }
}

#[test]
fn private_key_blocks_are_removed_whole() {
    let raw = "before -----BEGIN OPENSSH PRIVATE KEY-----\nFAKEb64line\n-----END OPENSSH PRIVATE KEY----- after";
    assert_eq!(redact(raw), "before [REDACTED] after");
    assert_eq!(
        redact("x -----BEGIN PRIVATE KEY-----\\nFAKEunterminated"),
        "x [REDACTED]"
    );
}

#[test]
fn ordinary_text_that_resembles_a_secret_is_left_alone() {
    for raw in [
        "task-1234abcd and desk-lamp and risk-free",
        "{\"input_tokens\":120,\"token_count\":5,\"has_api_key\":true}",
        "{\"timestamp\":\"2026-12-02T12:39:39Z\",\"level\":\"INFO\"}",
        "a short sk-1 mention",
        "中文 sk-混合 文本 key：值",
        "-----BEGIN CERTIFICATE----- public -----END CERTIFICATE-----",
    ] {
        assert_eq!(redact(raw), raw);
    }
}
