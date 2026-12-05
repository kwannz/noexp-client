//! 职责：以属性测试与关闭码穷举验证 WS-LIVE-FIX-01 的安全恢复分类。
//! 边界与依赖：直接调用生产纯分类器与诊断构造器，不读取源码、不替换被测对象。
//! 核心不变量：任何已有进展均不重发；策略拒绝默认终止；诊断先脱敏再按 UTF-8 字节截断。

use super::{WsCloseDiagnostic as Diagnostic, WsCloseDisposition as Disposition};
use proptest::prelude::*;

fn codes() -> impl Strategy<Value = Option<u16>> {
    prop_oneof![
        Just(None),
        (1000u16..=1015).prop_map(Some),
        any::<u16>().prop_map(Some)
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn any_progress_forbids_replay(code in codes(), reason in any::<String>(), progress in 1u64..=u64::MAX, reused in any::<bool>(), proxy in any::<bool>()) {
        let diagnostic = Diagnostic::new(code, &reason, progress, reused, proxy, &[]);
        prop_assert!(matches!(diagnostic.disposition(), Disposition::MidStreamInterrupted { .. }), "output must prevent replay");
    }

    #[test]
    fn policy_refusals_stay_terminal_for_arbitrary_reason(reason in any::<String>(), reused in any::<bool>(), proxy in any::<bool>()) {
        let diagnostic = Diagnostic::new(Some(1008), &format!("Model X is not available for this group: {reason}"), 0, reused, proxy, &[]);
        prop_assert!(matches!(diagnostic.disposition(), Disposition::TerminalUserFixable { .. }), "policy refusal must stay terminal");
        prop_assert!(diagnostic.reason.starts_with("Model X is not available for this group:"));
    }

    #[test]
    fn zero_progress_transport_faults_are_recoverable(code in prop_oneof![Just(None), prop::sample::select(vec![1001,1006,1011,1012,1013]).prop_map(Some)], reason in any::<String>(), reused in any::<bool>(), proxy in any::<bool>()) {
        let diagnostic = Diagnostic::new(code, &reason, 0, reused, proxy, &[]);
        let disposition = diagnostic.disposition();
        prop_assert!(matches!(disposition, Disposition::FallbackToHttp { mark_lane_http_only: false, .. } | Disposition::RetryFreshSocket), "zero-progress transport must recover");
    }

    #[test]
    fn diagnostics_redact_before_bounded_unicode_truncation(prefix in ".{0,400}", suffix in any::<String>(), key in "[a-zA-Z0-9]{16,80}", code in codes(), reused in any::<bool>(), proxy in any::<bool>()) {
        let key = format!("opaque-{key}");
        let longer = format!("{key}-private-suffix");
        let raw = format!("{prefix} {longer} {key} Authorization: Bearer sk-sensitive-value\nCookie: session=cookie-sensitive-value; other=also-sensitive\n{suffix}");
        let diagnostic = Diagnostic::new(code, &raw, 0, reused, proxy, &[&key, &longer]);
        prop_assert!(diagnostic.reason.len() <= 256);
        prop_assert!(!diagnostic.reason.contains(&key));
        prop_assert!(!diagnostic.reason.contains("private-suffix"));
        prop_assert!(!diagnostic.reason.contains("sk-sensitive-value"));
        prop_assert!(!diagnostic.reason.contains("cookie-sensitive-value"));
        prop_assert!(!diagnostic.reason.contains("also-sensitive"));
        prop_assert!(!diagnostic.reason.chars().any(char::is_control));
        prop_assert_eq!(diagnostic.code, code);
        prop_assert_eq!(diagnostic.reused_socket, reused);
        prop_assert_eq!(diagnostic.proxy_active, proxy);
    }
}

#[test]
fn every_close_code_is_conservative_across_reuse_and_progress() {
    for code in 0..=u16::MAX {
        for reused in [false, true] {
            let diagnostic = Diagnostic::new(Some(code), "reason", 0, reused, false, &[]);
            match diagnostic.disposition() {
                Disposition::FallbackToHttp {
                    code: notice_code,
                    mark_lane_http_only,
                    ..
                } => {
                    assert!(matches!(code, 1001 | 1006 | 1011 | 1012 | 1013));
                    assert_eq!(notice_code, "NET-015");
                    assert!(!mark_lane_http_only);
                }
                Disposition::RetryFreshSocket => assert!(reused && matches!(code, 1000 | 1001)),
                Disposition::TerminalUserFixable { .. } => {
                    assert!(!matches!(code, 1001 | 1006 | 1011 | 1012 | 1013));
                    assert!(!(reused && code == 1000));
                }
                other => panic!("unexpected zero-progress disposition {other:?}"),
            }
            let diagnostic = Diagnostic::new(Some(code), "reason", 1, reused, true, &[]);
            assert!(matches!(
                diagnostic.disposition(),
                Disposition::MidStreamInterrupted { .. }
            ));
        }
    }
}

#[test]
fn only_exact_gateway_transport_refusal_can_pin_http_lane() {
    let disabled = "websocket mode is disabled for this account";
    let diagnostic = Diagnostic::new(Some(1008), disabled, 0, false, false, &[]);
    assert!(matches!(
        diagnostic.disposition(),
        Disposition::FallbackToHttp {
            mark_lane_http_only: true,
            ..
        }
    ));
    for reason in [
        format!("Model not allowed; {disabled}"),
        format!("{disabled}; billing check failed"),
        format!("{}x", "x".repeat(300)),
    ] {
        let diagnostic = Diagnostic::new(Some(1008), &reason, 0, true, true, &[]);
        assert!(matches!(
            diagnostic.disposition(),
            Disposition::TerminalUserFixable { .. }
        ));
    }
}

#[test]
fn quoted_cookie_fields_are_redacted_before_logging() {
    for reason in [
        r#"Model denied; {"Cookie": "session=private-session-value"}"#,
        "Model denied; 'Set-Cookie': session=private-session-value",
        "Model denied; COOKIE=session=private-session-value",
    ] {
        let diagnostic = Diagnostic::new(Some(1008), reason, 0, false, false, &[]);
        assert!(!diagnostic.reason.contains("private-session-value"));
        assert!(diagnostic.reason.starts_with("Model denied;"));
    }
}
