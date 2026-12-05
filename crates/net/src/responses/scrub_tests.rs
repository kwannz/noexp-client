//! 职责：PE10-REDACT-01 验证已知秘密重叠区间和同机脱敏基准。
//! 边界与依赖：直接执行请求诊断的 scrub_secrets，不建立测试替身。
//! 核心不变量：输出只来自原文的非秘密区间；已输出标记不再当成输入匹配。

use super::request::scrub_secrets;
use proptest::prelude::*;
use std::{hint::black_box, time::Instant};

#[test]
fn overlapping_secrets_cover_their_union_without_reprocessing_markers() {
    assert_eq!(
        scrub_secrets("前ABCDEFGH后", &["ABCDEF", "CDEFGH"]),
        "前[REDACTED]后"
    );
    assert_eq!(
        scrub_secrets("sensitive", &["sensitive", "RED"]),
        "[REDACTED]"
    );
    assert_eq!(scrub_secrets("abc", &["", "", "z"]), "abc");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, failure_persistence: None, ..ProptestConfig::default() })]
    #[test]
    fn overlapping_unicode_secrets_remove_the_entire_original_span(prefix in "[a-z]{1,10}", suffix in "[0-9]{1,10}") {
        let left = format!("{prefix}中文👩‍💻");
        let right = format!("中文👩‍💻{suffix}");
        prop_assert_eq!(scrub_secrets(&format!("前{prefix}中文👩‍💻{suffix}后"), &[&left, &right]), "前[REDACTED]后");
    }
}

#[test]
fn scrub_hotpath_timings() {
    let secrets: Vec<String> = (0..64)
        .map(|i| format!("fixture-credential-{i:03}-only"))
        .collect();
    let refs: Vec<&str> = secrets.iter().map(String::as_str).collect();
    let input = format!("中文 plain text {}\n", secrets.join(" ")).repeat(128);
    let mut samples = Vec::new();
    for _ in 0..41 {
        let start = Instant::now();
        black_box(scrub_secrets(black_box(&input), black_box(&refs)));
        samples.push(start.elapsed().as_nanos());
    }
    samples.sort_unstable();
    eprintln!(
        "PE10_BENCH scrub p50_ns={} p95_ns={}",
        samples[20], samples[38]
    );
}
