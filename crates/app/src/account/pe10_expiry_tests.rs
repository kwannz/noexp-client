//! 职责：PE10-EXPIRY-01 核验账户内存令牌的单调时钟到期边界。
//! 边界与依赖：执行 AuthState 实际读取判定，不替换网关或持久化路径。
//! 核心不变量：now 等于或超过 expiry 必须刷新，墙上时钟不参与有效期计算。

use super::AuthState;
use kernel::Secret;
use proptest::prelude::*;
use std::time::{Duration, Instant};

fn check(offset: u64) {
    let origin = Instant::now();
    let expiry = origin + Duration::from_secs(offset);
    let state = AuthState {
        access: Some((Secret::new("fixture-access"), expiry)),
        endpoints: None,
    };
    assert!(state.current_access(expiry).is_none());
    assert!(state
        .current_access(expiry + Duration::from_nanos(1))
        .is_none());
    assert_eq!(
        state
            .current_access(expiry - Duration::from_nanos(1))
            .unwrap()
            .expose(),
        "fixture-access"
    );
}

#[test]
fn exact_expiry_is_never_accepted() {
    for offset in [0, 1, 30, 86_400] {
        check(offset);
    }
}

#[test]
fn monotonic_clock_offsets_keep_a_strict_expiry_boundary() {
    proptest::test_runner::TestRunner::new(ProptestConfig {
        cases: 512,
        failure_persistence: None,
        ..Default::default()
    })
    .run(&(0u64..=86_400), |offset| {
        check(offset);
        Ok(())
    })
    .unwrap();
}
