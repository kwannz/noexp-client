//! 职责：PE10-REDACT-01 的脱敏语义与同机基准。
//! 边界与依赖：直接执行 kernel 公共脱敏入口，全部凭据为临时测试字符串。
//! 核心不变量：多语言内容保持 UTF-8，各类秘密在同一诊断中完整移除。

use std::{hint::black_box, time::Instant};

#[test]
fn mixed_secret_kinds_preserve_unicode_and_usage() {
    let input = "中文👩‍💻 input_tokens=42 sk-abcdefghi AWS=AKIA1234567890123456 password='测试秘密'"; // FAKE credentials for the real redactor
    assert_eq!(
        kernel::redact(input),
        "中文👩‍💻 input_tokens=42 [REDACTED] AWS=[REDACTED] password='[REDACTED]'"
    );
    let pem = "-----BEGIN PRIVATE KEY-----\n测试\n-----END PRIVATE KEY-----尾";
    assert_eq!(kernel::redact(pem), "[REDACTED]尾");
}

#[test]
fn redact_hotpath_timings() {
    for (name, text) in [
        (
            "clean",
            "中文👩‍💻 plain log message 0123456789\n".repeat(4096),
        ),
        (
            "secrets",
            "中文 password='fixture-only' Bearer test-value sk-abcdefghijk\n".repeat(4096),
        ),
    ] {
        let mut samples = Vec::new();
        for _ in 0..41 {
            let start = Instant::now();
            black_box(kernel::redact(black_box(&text)));
            samples.push(start.elapsed().as_nanos());
        }
        samples.sort_unstable();
        eprintln!(
            "PE10_BENCH redact_{name} p50_ns={} p95_ns={}",
            samples[20], samples[38]
        );
    }
}

#[test]
fn prefixed_pem_blocks_are_redacted_as_a_whole() {
    for prefix in ["Bearer ", "bearer:", "sk-abcdefgh", "ghp_abcdefgh"] {
        let input = format!("{prefix}-----BEGIN PRIVATE KEY-----\nfixture-private-body\n-----END PRIVATE KEY-----尾");
        let redacted = kernel::redact(&input);
        assert!(!redacted.contains("fixture-private-body"), "{redacted}");
        assert!(!redacted.contains("PRIVATE KEY"), "{redacted}");
        assert!(redacted.ends_with('尾'), "{redacted}");
    }
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config { cases: 512, failure_persistence: None, ..Default::default() })]
    #[test]
    fn pem_union_with_token_prefix_preserves_only_surroundings(body in "[A-Za-z0-9]{1,200}", padding in "[a-z]{8,24}") {
        let input = format!("前 sk-{padding}-----BEGIN RSA PRIVATE KEY-----\n{body}\n-----END RSA PRIVATE KEY-----尾");
        proptest::prop_assert_eq!(kernel::redact(&input), "前 [REDACTED]尾");
    }
}
