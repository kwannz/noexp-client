//! 职责：`crates/net` 集成测试用例模块 `retry_and_timeout`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

use net::{
    effective_first_byte_timeout, parse_retry_after_header, DEFAULT_FIRST_BYTE_TIMEOUT,
    MAX_FIRST_BYTE_TIMEOUT,
};
use std::time::Duration;

#[test]
fn r06_parse_retry_after_header_handles_seconds_floats_and_keeps_the_server_value() {
    assert_eq!(parse_retry_after_header("5"), Some(Duration::from_secs(5)));
    assert_eq!(
        parse_retry_after_header("0.25"),
        Some(Duration::from_millis(250))
    );
    assert_eq!(
        parse_retry_after_header("99999"),
        Some(Duration::from_secs(99999))
    );
    assert_eq!(parse_retry_after_header("not-a-date"), None);
}

#[test]
fn r07_first_byte_wait_is_bounded_and_preserves_shorter_overrides() {
    assert_eq!(
        effective_first_byte_timeout(DEFAULT_FIRST_BYTE_TIMEOUT),
        DEFAULT_FIRST_BYTE_TIMEOUT
    );
    assert_eq!(
        effective_first_byte_timeout(Duration::from_secs(180)),
        MAX_FIRST_BYTE_TIMEOUT
    );
    let shorter = Duration::from_millis(80);
    assert_eq!(effective_first_byte_timeout(shorter), shorter);
}
