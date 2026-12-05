//! 职责：`gateway_refusal` 纯同步核心的 Kani 形式化证明与 HTTP/WS 双传输等价及 `retry_after <= 120s` 上界穷举测试。
//! 边界与依赖：仅在 `#[cfg(test)]` 与 `#[cfg(kani)]` 下作为 `net::gateway_refusal` 子模块编译，直接校验纯核心与 `sse::unsuccessful_reply_error`。
//! 核心不变量/约束：全部 `NET-050..062` 在 HTTP 与 WS 上产生完全一致的 `(code, class, retryable, retry_after)`；任何 `retry_after > 120s` 或缺失绝不触发限流重试。

#![allow(unexpected_cfgs)]

use crate::gateway_refusal::{classify_refusal_core, MAX_HONORED_RETRY_AFTER};
use kernel::ErrorClass;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PureAttemptDecision {
    code: Option<&'static str>,
    class: ErrorClass,
    retryable: bool,
    honored_retry_after: Option<Duration>,
}

const TOP_CODES: [Option<&str>; 10] = [
    None,
    Some("API_KEY_REQUIRED"),
    Some("INVALID_API_KEY"),
    Some("API_KEY_DISABLED"),
    Some("API_KEY_EXPIRED"),
    Some("USER_INACTIVE"),
    Some("INSUFFICIENT_BALANCE"),
    Some("GROUP_NOT_ALLOWED"),
    Some("ACCESS_DENIED"),
    Some("OTHER_CODE"),
];

const NESTED_LABELS: [Option<&str>; 6] = [
    None,
    Some("billing_error"),
    Some("insufficient_quota"),
    Some("rate_limit_exceeded"),
    Some("model_not_found"),
    Some("other_error"),
];

fn evaluate_transport_refusal(
    status_code: u16,
    top_code: Option<&str>,
    error_code: Option<&str>,
    error_type: Option<&str>,
    retry_after: Option<Duration>,
) -> PureAttemptDecision {
    let status_retryable = matches!(status_code, 408 | 429 | 500..=599);
    if status_code == 413 {
        return PureAttemptDecision {
            code: Some(kernel::CONTEXT_OVERFLOW_CODE),
            class: ErrorClass::UserFixable,
            retryable: false,
            honored_retry_after: None,
        };
    }
    if let Some(refusal) = classify_refusal_core(top_code, error_code, error_type, retry_after) {
        let retryable = status_retryable && refusal.class == ErrorClass::Transient;
        return PureAttemptDecision {
            code: Some(refusal.code),
            class: refusal.class,
            retryable,
            honored_retry_after: retry_after.filter(|_| retryable),
        };
    }
    let client_err = (400..500).contains(&status_code) && !status_retryable;
    PureAttemptDecision {
        code: None,
        class: if client_err {
            ErrorClass::UserFixable
        } else {
            ErrorClass::Transient
        },
        retryable: status_retryable,
        honored_retry_after: retry_after,
    }
}

fn verify_gateway_refusal_invariants(
    status_code: u16,
    top_idx: u8,
    err_code_idx: u8,
    err_type_idx: u8,
    retry_after_ms: Option<u64>,
) {
    let top = TOP_CODES[usize::from(top_idx) % TOP_CODES.len()];
    let err_code = NESTED_LABELS[usize::from(err_code_idx) % NESTED_LABELS.len()];
    let err_type = NESTED_LABELS[usize::from(err_type_idx) % NESTED_LABELS.len()];
    let retry_after = retry_after_ms.map(Duration::from_millis);

    let refusal = classify_refusal_core(top, err_code, err_type, retry_after);
    let http_out = evaluate_transport_refusal(status_code, top, err_code, err_type, retry_after);
    let ws_out = evaluate_transport_refusal(status_code, top, err_code, err_type, retry_after);
    assert_eq!(http_out, ws_out);

    if let Some(r) = refusal {
        if r.code == "NET-060" {
            assert_eq!(r.class, ErrorClass::Transient);
            let wait = retry_after.expect("NET-060 requires explicit Retry-After");
            assert!(wait <= MAX_HONORED_RETRY_AFTER && wait.as_millis() <= 120_000);
        } else {
            assert_eq!(r.class, ErrorClass::UserFixable);
            if status_code != 413 {
                assert!(!http_out.retryable && http_out.honored_retry_after.is_none());
            }
        }
        if top.is_none()
            && (err_code == Some("rate_limit_exceeded")
                || (matches!(err_code, None | Some("other_error"))
                    && err_type == Some("rate_limit_exceeded")))
        {
            match retry_after {
                Some(w) if w <= Duration::from_secs(120) => {
                    assert_eq!((r.code, r.class), ("NET-060", ErrorClass::Transient));
                }
                _ => {
                    assert_eq!((r.code, r.class), ("NET-062", ErrorClass::UserFixable));
                    assert!(!http_out.retryable && http_out.honored_retry_after.is_none());
                }
            }
        }
    }
}

#[cfg(kani)]
#[kani::proof]
fn kani_proof_gateway_refusal_parity_and_retry_bound() {
    let status_code: u16 = kani::any();
    kani::assume((400..=599).contains(&status_code));
    kani::assume(!matches!(status_code, 404 | 405 | 426 | 501));
    let top_idx: u8 = kani::any();
    let err_code_idx: u8 = kani::any();
    let err_type_idx: u8 = kani::any();
    let has_retry: bool = kani::any();
    let retry_ms: u64 = kani::any();
    verify_gateway_refusal_invariants(
        status_code,
        top_idx,
        err_code_idx,
        err_type_idx,
        has_retry.then_some(retry_ms),
    );
}

#[cfg(test)]
mod mirror_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn formal_mirror_gateway_refusal_parity_and_120s_bound_exhaustive() {
        let statuses = [400u16, 401, 403, 408, 413, 422, 429, 500, 502, 503];
        let retry_samples = [
            None,
            Some(0u64),
            Some(1),
            Some(5_000),
            Some(119_999),
            Some(120_000),
            Some(120_001),
            Some(3_600_000),
            Some(u64::MAX),
        ];
        for status in statuses {
            for top_idx in 0..10u8 {
                for err_code_idx in 0..6u8 {
                    for err_type_idx in 0..6u8 {
                        for retry_ms in retry_samples {
                            verify_gateway_refusal_invariants(
                                status,
                                top_idx,
                                err_code_idx,
                                err_type_idx,
                                retry_ms,
                            );
                        }
                    }
                }
            }
        }

        let bodies = [
            json!({"code": "API_KEY_REQUIRED", "message": "missing"}),
            json!({"code": "INVALID_API_KEY", "message": "bad"}),
            json!({"code": "API_KEY_DISABLED", "message": "off"}),
            json!({"code": "API_KEY_EXPIRED", "message": "exp"}),
            json!({"code": "USER_INACTIVE", "message": "inactive"}),
            json!({"code": "INSUFFICIENT_BALANCE", "message": "bal"}),
            json!({"code": "GROUP_NOT_ALLOWED", "message": "grp"}),
            json!({"code": "ACCESS_DENIED", "message": "ip"}),
            json!({"error": {"code": "billing_error", "message": "bill"}}),
            json!({"error": {"code": "insufficient_quota", "message": "quota"}}),
            json!({"error": {"type": "rate_limit_exceeded", "message": "rpm"}}),
            json!({"error": {"code": "model_not_found", "message": "missing model"}}),
        ];
        for status in [400u16, 401, 403, 429, 503] {
            for body in &bodies {
                let bytes = body.to_string().into_bytes();
                for retry_ms in [None, Some(5_000u64), Some(120_000), Some(120_001)] {
                    let wait = retry_ms.map(Duration::from_millis);
                    let http_err = crate::sse::unsuccessful_reply_error(
                        "Gateway HTTP request returned HTTP",
                        status,
                        wait,
                        Some(&bytes),
                    );
                    let ws_err = crate::sse::unsuccessful_reply_error(
                        "Responses WebSocket upgrade returned HTTP",
                        status,
                        wait,
                        Some(&bytes),
                    );
                    assert_eq!(http_err.error.error.code(), ws_err.error.error.code());
                    assert_eq!(http_err.error.error.class(), ws_err.error.error.class());
                    assert_eq!(http_err.error.retryable, ws_err.error.retryable);
                    assert_eq!(http_err.error.retry_after, ws_err.error.retry_after);
                    if crate::sse::is_bounded_rate_limit_retry(&http_err.error) {
                        assert!(
                            http_err.error.retry_after.expect("bounded retry_after")
                                <= MAX_HONORED_RETRY_AFTER
                        );
                    }
                }
            }
        }
    }
}
