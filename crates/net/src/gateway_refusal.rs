//! The refusals the NOEXP gateway (sub2api) sends for `/v1/responses` before it answers, each
//! under its own noexp error code so the user is told what to do (GWA-ERR-01, GWA-ERR-02). Only
//! codes the gateway source really emits are listed; any other refusal keeps the generic `NET-001`.

use kernel::{ErrorClass, MAX_HONORED_RETRY_AFTER};
use serde_json::Value;
use std::time::Duration;

/// One recognised refusal: its noexp code and class.
pub(crate) struct Refusal {
    pub(crate) code: &'static str,
    pub(crate) class: ErrorClass,
}

const fn refusal(code: &'static str, class: ErrorClass) -> Option<Refusal> {
    Some(Refusal { code, class })
}

/// The one refusal table. `rate_limited` decides the gateway's `rate_limit_exceeded`, which
/// depends on where it arrived. File references are to sub2api `backend/internal`.
fn lookup(body: &Value, rate_limited: impl Fn() -> Option<Refusal>) -> Option<Refusal> {
    use ErrorClass::{Transient, UserFixable};
    if let Some(code) = body.get("code").and_then(Value::as_str) {
        return match code {
            // server/middleware/api_key_auth.go:99
            "API_KEY_REQUIRED" => refusal("NET-050", UserFixable),
            // server/middleware/api_key_auth.go:50, 82, 110
            "INVALID_API_KEY" => refusal("NET-051", UserFixable),
            // server/middleware/api_key_auth.go:136
            "API_KEY_DISABLED" => refusal("NET-052", UserFixable),
            // server/middleware/api_key_auth.go:233, 239
            "API_KEY_EXPIRED" => refusal("NET-053", UserFixable),
            // server/middleware/api_key_auth.go:165
            "USER_INACTIVE" => refusal("NET-054", UserFixable),
            // server/middleware/api_key_auth.go:274
            "INSUFFICIENT_BALANCE" => refusal("NET-055", UserFixable),
            // server/middleware/api_key_auth.go:432
            "GROUP_NOT_ALLOWED" => refusal("NET-056", UserFixable),
            // server/middleware/api_key_auth.go:151 (the key's IP allow/deny list)
            "ACCESS_DENIED" => refusal("NET-057", UserFixable),
            // server/middleware/api_key_auth.go:317-324: the key's quota, flat on paths that are
            // not OpenAI-compatible such as the model directory (`insufficient_quota` below).
            "API_KEY_QUOTA_EXHAUSTED" => refusal("NET-059", UserFixable),
            // server/middleware/api_key_auth.go:260-268: the subscription's daily, weekly or
            // monthly limit, 429 with no Retry-After; used up until the period ends.
            "USAGE_LIMIT_EXCEEDED" => refusal("NET-062", UserFixable),
            // server/middleware/api_key_auth.go:215 (none for the key's group) and 260-268
            // (expired or suspended)
            "SUBSCRIPTION_NOT_FOUND" | "SUBSCRIPTION_INVALID" => refusal("NET-063", UserFixable),
            // server/middleware/api_key_auth.go:417-422, 449-456
            "GROUP_DELETED" | "GROUP_DISABLED" => refusal("NET-064", UserFixable),
            // server/middleware/api_key_auth.go:158
            "USER_NOT_FOUND" => refusal("NET-065", UserFixable),
            // server/middleware/api_key_auth.go:43 and ingress_reject.go:46-62: this network sent
            // too many invalid keys; blocked for the Retry-After it sends, then let through.
            "INVALID_AUTH_RATE_LIMITED" => refusal("NET-066", Transient),
            _ => None,
        };
    }
    let error = body.get("error")?;
    let labels = [error.get("code"), error.get("type")];
    labels
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .find_map(|label| match label {
            // handler/gateway_handler.go:2579 via handler/openai_gateway_handler.go:626-631, 638-643
            "billing_error" => refusal("NET-058", UserFixable),
            // server/middleware/middleware.go:84-91 via server/middleware/api_key_auth.go:318-322:
            // the key's own quota is used up; trying again cannot succeed.
            "insufficient_quota" => refusal("NET-059", UserFixable),
            "rate_limit_exceeded" => rate_limited(),
            // handler/no_account_error.go:132 via handler/openai_gateway_handler.go:733-738, 749-753
            // (no upstream in the key's group serves it), and the group's model allowlist
            // server/middleware/group_model_allowlist.go:86 via middleware.go:131-137 (`code`).
            "model_not_found" => refusal("NET-061", UserFixable),
            _ => None,
        })
}

/// The refusal an unsuccessful reply's JSON body names: the flat `{"code": ...}` of the gateway's
/// API key middleware, or the OpenAI-style `{"error": {"type"|"code": ...}}` of its Responses
/// handler. `retry_after` is the reply's own `Retry-After`. File references are to sub2api
/// `backend/internal`.
pub(crate) fn recognise(body: &Value, retry_after: Option<Duration>) -> Option<Refusal> {
    use ErrorClass::{Transient, UserFixable};
    // handler/gateway_handler.go:2544-2569 sends this one type for three limits. The
    // group/user RPM limit sends a Retry-After under a minute: retried after it. The
    // key's 5h/1d/7d windows send none, and the user's daily/weekly/monthly platform
    // quotas send the time to their reset, hours or days: used up until then, so not
    // retried; a reset within the run engine's ceiling is waited for like the RPM.
    lookup(body, || match retry_after {
        Some(wait) if wait <= MAX_HONORED_RETRY_AFTER => refusal("NET-060", Transient),
        _ => refusal("NET-062", UserFixable),
    })
}

/// The refusal a `response.failed` or `error` event names once the reply has started, e.g. a
/// billing refusal after the gateway kept the stream alive with pings while waiting for a user
/// slot (handler/openai_gateway_handler.go:613-643 via 4053-4075 and
/// handler/stream_error_event.go:60-80, 160-179) (GWA-ERR-04). A started stream carries no
/// Retry-After, and there the gateway also names an upstream 429 `rate_limit_exceeded`
/// (openai_gateway_handler.go:4022 via stream_error_event.go:166-167), so which limit that was
/// is in its message only: it is left to the generic classification.
pub(crate) fn recognise_in_stream(body: &Value) -> Option<Refusal> {
    lookup(body, || None)
}
