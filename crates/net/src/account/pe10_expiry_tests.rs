//! 职责：PE10-EXPIRY-01 校验 OAuth 有效期外部输入。
//! 边界与依赖：直接执行生产令牌解码器，凭据仅为测试字符串。
//! 核心不变量：零与超范围值不能进入 Instant 运算，任何 u64 输入均无 panic。

use super::{decode_tokens, SCOPE};
use proptest::prelude::*;

fn check(seconds: u64) {
    let body = serde_json::json!({"access_token":"app_at_fixture", "refresh_token":"app_rt_fixture", "token_type":"Bearer", "scope":SCOPE, "expires_in":seconds}).to_string();
    let decoded = decode_tokens(&body);
    if (1..=86_400).contains(&seconds) {
        assert_eq!(decoded.unwrap().expires_in, seconds);
    } else {
        assert_eq!(
            decoded.err().expect("expiry must fail validation").code(),
            "ACC-004"
        );
    }
}

#[test]
fn expiry_zero_max_and_day_boundary_are_checked_before_installation() {
    for seconds in [0, 1, 29, 30, 31, 86_400, 86_401, u64::MAX] {
        check(seconds);
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, failure_persistence: None, ..Default::default() })]
    #[test]
    fn arbitrary_expiry_values_are_validated_without_overflow(seconds in prop_oneof![0u64..100_000, any::<u64>()]) { check(seconds); }
}
