//! NC-CL-09-NATIVE-OPEN: run the actual desktop envelope and system-launcher validation.
use super::*;

async fn reopen(ctx: &AppContext, login_id: &str) -> kernel::AppResult<Value> {
    ctx.dispatch_desktop(
        json!({"cmd":"noexp_sign_in_open","args":{"loginId":login_id}}),
        ctx.broadcast_sink(),
    )
    .await
}

#[test]
fn desktop_reopen_uses_only_the_current_waiting_login_and_never_restarts_it() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let peer = AccountGatewayPeer::start().await;
        let ctx = open(dir.path(), &peer, None);
        assert_eq!(reopen(&ctx, "missing").await.unwrap_err().code(), "ACC-011");
        let (sink, mut events) = sign_in_events();
        let started = start(&ctx, &sink).await;
        let id = started["loginId"].as_str().unwrap();
        events.expect(id, SignInPhase::Opening, None).await;
        events.expect(id, SignInPhase::WaitingBrowser, None).await;
        let before = status(&ctx).await;
        assert_eq!(before["loginPending"]["canOpenAuthorizationPage"], true);
        let requests = peer.requests();
        assert_eq!(reopen(&ctx, "stale").await.unwrap_err().code(), "ACC-011");
        // The real launcher refuses the loopback peer URL before touching the user's browser.
        // Reaching ACC-117 proves the current login reached launcher validation, unlike stale IDs.
        for _ in 0..2 {
            let error = reopen(&ctx, id).await.unwrap_err();
            assert_eq!(error.code(), "ACC-117");
            assert!(!error
                .to_string()
                .contains(started["authorizeUrl"].as_str().unwrap()));
        }
        assert_eq!(status(&ctx).await, before);
        assert_eq!(
            peer.requests(),
            requests,
            "no discovery, registration or token exchange"
        );
        for loopback in [false, true] {
            let error = ctx
                .dispatch_raw(
                    json!({"cmd":"noexp_sign_in_open","args":{"loginId":id}}),
                    ctx.broadcast_sink(),
                    loopback,
                )
                .await
                .unwrap_err();
            assert!(error.to_string().contains("Unknown command"), "{error}");
        }
        invoke(
            &ctx,
            json!({"cmd":"noexp_sign_in_cancel","args":{"loginId":id}}),
        )
        .await
        .unwrap();
        events.expect(id, SignInPhase::Cancelled, None).await;
        assert_eq!(reopen(&ctx, id).await.unwrap_err().code(), "ACC-011");
        assert!(
            port_closed(&callback_authority(
                started["authorizeUrl"].as_str().unwrap()
            ))
            .await
        );
    });
}

#[test]
fn desktop_reopen_is_unavailable_during_exchange_setup_and_after_completion() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let peer = AccountGatewayPeer::start().await;
        let ctx = open(dir.path(), &peer, None);
        let (exchange_arrived, exchange_resume) = peer.hold_next("/api/v1/mcp/oauth/token");
        let (setup_arrived, setup_resume) = peer.hold_next("/api/v1/client/bootstrap");
        let (sink, mut events) = sign_in_events();
        let started = start(&ctx, &sink).await;
        let id = started["loginId"].as_str().unwrap();
        let response = browser_get(started["authorizeUrl"].as_str().unwrap())
            .await
            .unwrap();
        browser_get(response.header("Location").unwrap())
            .await
            .unwrap();
        exchange_arrived.await.unwrap();
        assert_eq!(
            status(&ctx).await["loginPending"]["canOpenAuthorizationPage"],
            false
        );
        assert_eq!(reopen(&ctx, id).await.unwrap_err().code(), "ACC-011");
        exchange_resume.send(()).unwrap();
        setup_arrived.await.unwrap();
        assert_eq!(reopen(&ctx, id).await.unwrap_err().code(), "ACC-009");
        setup_resume.send(()).unwrap();
        loop {
            if events.next().await.phase == SignInPhase::Done {
                break;
            }
        }
        assert_eq!(reopen(&ctx, id).await.unwrap_err().code(), "ACC-011");
        assert_eq!(status(&ctx).await["signedIn"], true);
    });
}

#[test]
fn desktop_reopen_cannot_revive_a_timed_out_authorization_page() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let peer = AccountGatewayPeer::start().await;
        let ctx = open(dir.path(), &peer, Some(60));
        let (sink, mut events) = sign_in_events();
        let started = start(&ctx, &sink).await;
        loop {
            if events.next().await.phase == SignInPhase::TimedOut {
                break;
            }
        }
        assert_eq!(
            reopen(&ctx, started["loginId"].as_str().unwrap())
                .await
                .unwrap_err()
                .code(),
            "ACC-011"
        );
        assert_eq!(status(&ctx).await["signedIn"], false);
    });
}
