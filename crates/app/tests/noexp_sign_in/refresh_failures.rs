//! NC-CL-08-GRANT-01: a failed token renewal never leaves an App sign-in holding one of the
//! user's 10 slots (contract §3.3). A renewal that never reached the gateway keeps the saved
//! sign-in; one that may have reached it revokes the grant it can no longer use.
use super::*;

const REVOKE: &str = "POST /api/v1/mcp/oauth/revoke";

#[test]
fn a_renewal_that_never_reaches_the_gateway_keeps_the_sign_in() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let peer = AccountGatewayPeer::start().await;
        // 30 s minus the client's 30 s margin: every account call renews first.
        peer.set_access_lifetime(30);
        let ctx = open(dir.path(), &peer, None);
        approve(&ctx).await;
        let before = ctx.store.gateway_sign_in().unwrap().expect("signed in");
        peer.go_offline().await;
        assert_eq!(
            invoke(&ctx, json!({"cmd":"noexp_account_refresh"}))
                .await
                .unwrap_err()
                .code(),
            "ACC-034"
        );
        let kept = ctx.store.gateway_sign_in().unwrap().expect("sign-in kept");
        assert_eq!(kept.client_id, before.client_id);
        assert_eq!(kept.refresh_token.expose(), before.refresh_token.expose());
        assert_eq!(status(&ctx).await["signedIn"], true);
        peer.come_back().await;
        invoke(&ctx, json!({"cmd":"noexp_account_refresh"}))
            .await
            .expect("the kept sign-in renews once the gateway is back");
        assert_eq!(peer.live_grants(), 1);
        assert!(!peer.requests().iter().any(|r| r == REVOKE));
    });
}

#[test]
fn a_renewal_refused_by_the_gateway_releases_the_grant_slot() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let peer = AccountGatewayPeer::start().await;
        let ctx = open(dir.path(), &peer, None);
        approve(&ctx).await;
        assert_eq!(peer.live_grants(), 1);
        peer.answer_next(
            "/api/v1/client/account",
            "401 Unauthorized",
            &[],
            r#"{"code":401,"reason":"INVALID_APP_TOKEN"}"#,
        );
        peer.answer_next(
            "/api/v1/mcp/oauth/token",
            "503 Service Unavailable",
            &[],
            r#"{"error":"server_error"}"#,
        );
        assert_eq!(
            invoke(&ctx, json!({"cmd":"noexp_account_refresh"}))
                .await
                .unwrap_err()
                .code(),
            "ACC-005"
        );
        assert!(ctx.store.gateway_sign_in().unwrap().is_none());
        assert_eq!(peer.live_grants(), 0, "the unusable grant was revoked");
    });
}

#[test]
fn a_renewal_whose_answer_is_lost_releases_the_rotated_grant() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let peer = AccountGatewayPeer::start().await;
        let ctx = open(dir.path(), &peer, None);
        approve(&ctx).await;
        peer.answer_next(
            "/api/v1/client/account",
            "401 Unauthorized",
            &[],
            r#"{"code":401,"reason":"INVALID_APP_TOKEN"}"#,
        );
        peer.disconnect_next_response("/api/v1/mcp/oauth/token");
        assert_eq!(
            invoke(&ctx, json!({"cmd":"noexp_account_refresh"}))
                .await
                .unwrap_err()
                .code(),
            "ACC-034"
        );
        assert_eq!(peer.refresh_tokens().len(), 2, "the gateway rotated");
        assert!(ctx.store.gateway_sign_in().unwrap().is_none());
        assert_eq!(
            peer.live_grants(),
            0,
            "the lost rotation's grant was revoked"
        );
    });
}

/// NC-CL-08-GRANT-02: the gateway's limiter answers 429 before any token handling, so the
/// refresh token is still the grant's current one. The sign-in is kept, the user is told to
/// wait (ACC-027), nothing is revoked, and Retry-After is honoured before renewing again.
#[test]
fn a_rate_limited_renewal_keeps_the_sign_in_and_waits() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let peer = AccountGatewayPeer::start().await;
        // 30 s minus the client's 30 s margin: every account call renews first.
        peer.set_access_lifetime(30);
        let ctx = open(dir.path(), &peer, None);
        approve(&ctx).await;
        let before = ctx.store.gateway_sign_in().unwrap().expect("signed in");
        let issued = peer.refresh_tokens().len();
        peer.answer_next(
            "/api/v1/mcp/oauth/token",
            "429 Too Many Requests",
            &[("Retry-After", "1")],
            r#"{"error":"rate limit exceeded","message":"Too many requests, please try again later"}"#,
        );
        assert_eq!(
            invoke(&ctx, json!({"cmd":"noexp_account_refresh"}))
                .await
                .unwrap_err()
                .code(),
            "ACC-027"
        );
        let kept = ctx.store.gateway_sign_in().unwrap().expect("sign-in kept");
        assert_eq!(kept.client_id, before.client_id);
        assert_eq!(kept.refresh_token.expose(), before.refresh_token.expose());
        assert_eq!(status(&ctx).await["signedIn"], true);
        assert_eq!(peer.live_grants(), 1, "the grant was not revoked");
        let sent = peer.requests().len();
        assert_eq!(
            invoke(&ctx, json!({"cmd":"noexp_account_refresh"}))
                .await
                .unwrap_err()
                .code(),
            "ACC-027"
        );
        assert_eq!(
            peer.requests().len(),
            sent,
            "nothing is sent before Retry-After"
        );
        assert_eq!(status(&ctx).await["signedIn"], true);
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        invoke(&ctx, json!({"cmd":"noexp_account_refresh"}))
            .await
            .expect("the kept sign-in renews after Retry-After");
        assert_eq!(
            peer.refresh_tokens().len(),
            issued + 1,
            "renewed once, with the kept token"
        );
        assert_eq!(peer.live_grants(), 1);
        assert!(!peer.requests().iter().any(|r| r == REVOKE));
    });
}

/// NC-CL-08-GRANT-03: when the account API still answers 401 right after a successful
/// renewal, the sign-in is dropped and the grant that renewal just rotated is revoked too.
#[test]
fn a_401_after_a_fresh_renewal_releases_the_rotated_grant() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let peer = AccountGatewayPeer::start().await;
        let ctx = open(dir.path(), &peer, None);
        approve(&ctx).await;
        let issued = peer.refresh_tokens().len();
        for _ in 0..2 {
            peer.answer_next(
                "/api/v1/client/account",
                "401 Unauthorized",
                &[],
                r#"{"code":401,"reason":"INVALID_APP_TOKEN"}"#,
            );
        }
        assert_eq!(
            invoke(&ctx, json!({"cmd":"noexp_account_refresh"}))
                .await
                .unwrap_err()
                .code(),
            "ACC-006"
        );
        assert_eq!(
            peer.refresh_tokens().len(),
            issued + 1,
            "the gateway rotated"
        );
        assert!(ctx.store.gateway_sign_in().unwrap().is_none());
        assert_eq!(status(&ctx).await["signedIn"], false);
        assert_eq!(peer.live_grants(), 0, "the rotated grant was revoked");
    });
}
