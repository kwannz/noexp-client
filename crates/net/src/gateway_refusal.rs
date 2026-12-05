//! 职责：识别 `sub2api` 网关 `/v1/responses` 前置拒绝响应并映射为精确 `NET-050..062` 错误码与重试分类（`GWA-ERR-01`）。
//! 边界与依赖：归属 `crates/net`，仅依赖 `kernel`、`serde_json` 与标准库 `Duration`，由 HTTP（`sse.rs`）与 WS（`websocket.rs`）共用。
//! 核心不变量/约束：HTTP 与 WS 拒绝分类严格等价；仅当 `Retry-After <= 120s`（`MAX_HONORED_RETRY_AFTER`）时限流判为 `Transient`（`NET-060`），其余一律 `UserFixable` 不重试。

#![allow(unexpected_cfgs)]

use kernel::{ErrorClass, MAX_HONORED_RETRY_AFTER};
use serde_json::Value;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub(crate) code: &'static str,
    pub(crate) class: ErrorClass,
}

const fn refusal(code: &'static str, class: ErrorClass) -> Option<Refusal> {
    Some(Refusal { code, class })
}

/// Pure `Value`-free synchronous classifier shared by HTTP, WebSocket upgrade, and formal proofs.
pub(crate) fn classify_refusal_core(
    top_code: Option<&str>,
    error_code: Option<&str>,
    error_type: Option<&str>,
    retry_after: Option<Duration>,
) -> Option<Refusal> {
    use ErrorClass::{Transient, UserFixable};
    if let Some(code) = top_code {
        return match code {
            "API_KEY_REQUIRED" => refusal("NET-050", UserFixable),
            "INVALID_API_KEY" => refusal("NET-051", UserFixable),
            "API_KEY_DISABLED" => refusal("NET-052", UserFixable),
            "API_KEY_EXPIRED" => refusal("NET-053", UserFixable),
            "USER_INACTIVE" => refusal("NET-054", UserFixable),
            "INSUFFICIENT_BALANCE" => refusal("NET-055", UserFixable),
            "GROUP_NOT_ALLOWED" => refusal("NET-056", UserFixable),
            "ACCESS_DENIED" => refusal("NET-057", UserFixable),
            _ => None,
        };
    }
    [error_code, error_type]
        .into_iter()
        .flatten()
        .find_map(|label| match label {
            "billing_error" => refusal("NET-058", UserFixable),
            "insufficient_quota" => refusal("NET-059", UserFixable),
            "rate_limit_exceeded" => match retry_after {
                Some(wait) if wait <= MAX_HONORED_RETRY_AFTER => refusal("NET-060", Transient),
                _ => refusal("NET-062", UserFixable),
            },
            "model_not_found" => refusal("NET-061", UserFixable),
            _ => None,
        })
}

pub(crate) fn recognise(body: &Value, retry_after: Option<Duration>) -> Option<Refusal> {
    if let Some(code) = body.get("code").and_then(Value::as_str) {
        return classify_refusal_core(Some(code), None, None, retry_after);
    }
    let error = body.get("error")?;
    classify_refusal_core(
        None,
        error.get("code").and_then(Value::as_str),
        error.get("type").and_then(Value::as_str),
        retry_after,
    )
}

#[cfg(test)]
#[path = "gateway_refusal_formal_tests.rs"]
mod formal_tests;

#[cfg(kani)]
#[path = "gateway_refusal_formal_tests.rs"]
mod formal_kani;
