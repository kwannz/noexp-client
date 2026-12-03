//! ACCT-SIGNIN-01: "Sign in to NOEXP" through the real AppContext, a temporary SQLite file with
//! the file secret backend, the real loopback callback listener and the loopback account
//! gateway peer. The test plays the browser: it opens the authorize URL with a real HTTP GET and
//! follows the gateway's redirect to the callback port. This covers sign-in up to the saved
//! refresh token; device setup (bootstrap) is NC-CL-06.
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app::{AppContext, Command};
use kernel::{AccountSignInPayload, EventSink, RunEvent, SignInPhase};
use serde_json::{json, Value};
use tokio::sync::mpsc;

#[path = "../../../tests/support/noexp_account_gateway.rs"]
mod noexp_account_gateway;
#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;

use noexp_account_gateway::{browser_get, AccountGatewayPeer, Consent};

#[path = "noexp_sign_in/refresh_failures.rs"]
mod refresh_failures;
#[path = "noexp_sign_in/reopen.rs"]
mod reopen;
#[path = "noexp_sign_in/storage_reads.rs"]
mod storage_reads;

fn run(test: impl std::future::Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(test);
}

/// The sign-in wait is read once when a context opens; contexts open one at a time.
static OPENING: Mutex<()> = Mutex::new(());

fn open(dir: &std::path::Path, peer: &AccountGatewayPeer, wait_ms: Option<u64>) -> AppContext {
    let _one = OPENING.lock().unwrap_or_else(|p| p.into_inner());
    match wait_ms {
        Some(ms) => std::env::set_var("NOEXP_TEST_SIGN_IN_WAIT_MS", ms.to_string()),
        None => std::env::remove_var("NOEXP_TEST_SIGN_IN_WAIT_MS"),
    }
    let ctx = support::open(dir, peer.addr);
    std::env::remove_var("NOEXP_TEST_SIGN_IN_WAIT_MS");
    ctx
}

struct Events(mpsc::UnboundedReceiver<AccountSignInPayload>);

fn sign_in_events() -> (Arc<dyn EventSink>, Events) {
    let (tx, rx) = mpsc::unbounded_channel();
    let sink: Arc<dyn EventSink> = Arc::new(move |event: RunEvent| {
        if let RunEvent::AccountSignIn(payload) = event {
            let _ = tx.send(payload);
        }
    });
    (sink, Events(rx))
}

impl Events {
    async fn next(&mut self) -> AccountSignInPayload {
        tokio::time::timeout(Duration::from_secs(15), self.0.recv())
            .await
            .expect("an account:sign_in event in time")
            .expect("event stream open")
    }

    async fn expect(&mut self, login_id: &str, phase: SignInPhase, code: Option<&str>) {
        let event = self.next().await;
        assert_eq!(
            (
                event.login_id.as_str(),
                event.phase,
                event.error_code.as_deref()
            ),
            (login_id, phase, code)
        );
    }
}

fn copy() -> Value {
    json!({
        "titleOk": "Signed in", "bodyOk": "Return to noexp.",
        "titleFail": "Sign-in failed", "bodyFail": "Start again in noexp.",
        "titleDeclined": "Sign-in declined", "bodyDeclined": "Nothing was shared.",
    })
}

fn start_command() -> Command {
    serde_json::from_value(json!({
        "cmd": "noexp_sign_in_start",
        "args": {"deviceName": "Test Mac", "callbackCopy": copy()},
    }))
    .expect("start command")
}

async fn start(ctx: &AppContext, sink: &Arc<dyn EventSink>) -> Value {
    ctx.dispatch(start_command(), Arc::clone(sink))
        .await
        .expect("sign-in starts")
}

async fn status(ctx: &AppContext) -> Value {
    ctx.dispatch(
        serde_json::from_value(json!({"cmd": "noexp_account_status"})).unwrap(),
        ctx.broadcast_sink(),
    )
    .await
    .expect("account status")
}

/// The callback port in the authorize URL's `redirect_uri`.
fn callback_authority(authorize_url: &str) -> String {
    let query = authorize_url.split_once('?').unwrap().1;
    let redirect = noexp_account_gateway::form_decode(query)
        .into_iter()
        .find(|(k, _)| k == "redirect_uri")
        .unwrap()
        .1;
    redirect
        .trim_start_matches("http://")
        .trim_end_matches("/callback")
        .to_string()
}

async fn port_closed(authority: &str) -> bool {
    for _ in 0..50 {
        if tokio::net::TcpStream::connect(authority).await.is_err() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

#[test]
fn an_approved_sign_in_saves_the_refresh_token_in_this_builds_slot() {
    run(an_approved_sign_in_saves_the_refresh_token_in_this_builds_slot_flow());
}

async fn an_approved_sign_in_saves_the_refresh_token_in_this_builds_slot_flow() {
    let dir = tempfile::tempdir().unwrap();
    let peer = AccountGatewayPeer::start().await;
    let ctx = open(dir.path(), &peer, None);
    assert_eq!(status(&ctx).await["signedIn"], false);
    let (sink, mut events) = sign_in_events();

    let started = start(&ctx, &sink).await;
    let login_id = started["loginId"].as_str().unwrap().to_string();
    let url = started["authorizeUrl"].as_str().unwrap().to_string();
    assert_eq!(started["opened"], false, "tests never open a browser");
    assert!(url.starts_with(&peer.origin()), "{url}");
    assert!(started.get("codeVerifier").is_none() && !url.contains("code_verifier"));
    events.expect(&login_id, SignInPhase::Opening, None).await;
    events
        .expect(&login_id, SignInPhase::WaitingBrowser, None)
        .await;
    assert_eq!(status(&ctx).await["loginPending"]["loginId"], login_id);

    let consent = browser_get(&url).await.unwrap();
    assert_eq!(consent.status, 302);
    let back = browser_get(consent.header("Location").unwrap())
        .await
        .unwrap();
    assert_eq!(back.status, 200);
    assert!(back.body.contains("Signed in"), "{}", back.body);
    events
        .expect(&login_id, SignInPhase::Exchanging, None)
        .await;
    events.expect(&login_id, SignInPhase::SettingUp, None).await;
    events.expect(&login_id, SignInPhase::Done, None).await;

    let saved = ctx.store.gateway_sign_in().unwrap().expect("signed in");
    assert_eq!(
        vec![saved.refresh_token.expose().to_string()],
        peer.refresh_tokens()
    );
    assert!(saved.client_id.starts_with("mcp_client_"));
    let after = status(&ctx).await;
    assert_eq!(after["signedIn"], true);
    assert_eq!(after["loginPending"], Value::Null);
    assert!(!after.to_string().contains("app_rt_"), "{after}");
    assert!(port_closed(&callback_authority(&url)).await);
}

#[test]
fn cancel_ends_the_sign_in_and_closes_its_port() {
    run(cancel_ends_the_sign_in_and_closes_its_port_flow());
}

async fn cancel_ends_the_sign_in_and_closes_its_port_flow() {
    let dir = tempfile::tempdir().unwrap();
    let peer = AccountGatewayPeer::start().await;
    let ctx = open(dir.path(), &peer, None);
    let (sink, mut events) = sign_in_events();
    let started = start(&ctx, &sink).await;
    let login_id = started["loginId"].as_str().unwrap().to_string();
    let authority = callback_authority(started["authorizeUrl"].as_str().unwrap());
    events.expect(&login_id, SignInPhase::Opening, None).await;
    events
        .expect(&login_id, SignInPhase::WaitingBrowser, None)
        .await;

    let cancel: Command = serde_json::from_value(
        json!({"cmd": "noexp_sign_in_cancel", "args": {"loginId": login_id}}),
    )
    .unwrap();
    assert_eq!(
        ctx.dispatch(cancel, ctx.broadcast_sink()).await.unwrap(),
        Value::Null
    );
    events.expect(&login_id, SignInPhase::Cancelled, None).await;
    assert!(port_closed(&authority).await);
    assert_eq!(status(&ctx).await["loginPending"], Value::Null);
    assert!(ctx.store.gateway_sign_in().unwrap().is_none());
}

#[test]
fn a_browser_that_never_returns_times_out_with_the_grant_limit_hint() {
    run(a_browser_that_never_returns_times_out_with_the_grant_limit_hint_flow());
}

async fn a_browser_that_never_returns_times_out_with_the_grant_limit_hint_flow() {
    let dir = tempfile::tempdir().unwrap();
    let peer = AccountGatewayPeer::start().await;
    peer.set_consent(Consent::GrantLimit);
    let ctx = open(dir.path(), &peer, Some(400));
    let (sink, mut events) = sign_in_events();
    let started = start(&ctx, &sink).await;
    let login_id = started["loginId"].as_str().unwrap().to_string();
    events.expect(&login_id, SignInPhase::Opening, None).await;
    events
        .expect(&login_id, SignInPhase::WaitingBrowser, None)
        .await;

    let consent = browser_get(started["authorizeUrl"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(consent.status, 409, "the consent page stops; no redirect");
    events
        .expect(&login_id, SignInPhase::TimedOut, Some("ACC-002"))
        .await;
    assert!(ctx.store.gateway_sign_in().unwrap().is_none());
    assert!(
        port_closed(&callback_authority(
            started["authorizeUrl"].as_str().unwrap()
        ))
        .await
    );
}

#[test]
fn a_second_start_cancels_the_first_and_a_declined_sign_in_saves_nothing() {
    run(a_second_start_cancels_the_first_and_a_declined_sign_in_saves_nothing_flow());
}

async fn a_second_start_cancels_the_first_and_a_declined_sign_in_saves_nothing_flow() {
    let dir = tempfile::tempdir().unwrap();
    let peer = AccountGatewayPeer::start().await;
    let ctx = open(dir.path(), &peer, None);
    let (sink, mut events) = sign_in_events();
    let first = start(&ctx, &sink).await;
    let first_id = first["loginId"].as_str().unwrap().to_string();
    events.expect(&first_id, SignInPhase::Opening, None).await;
    events
        .expect(&first_id, SignInPhase::WaitingBrowser, None)
        .await;

    let second = start(&ctx, &sink).await;
    let second_id = second["loginId"].as_str().unwrap().to_string();
    // Different login tasks may interleave; each login's own transition order is stable.
    let transitions = [
        events.next().await,
        events.next().await,
        events.next().await,
    ];
    assert!(transitions
        .iter()
        .any(|event| event.login_id == first_id && event.phase == SignInPhase::Cancelled));
    let second_phases: Vec<_> = transitions
        .iter()
        .filter(|event| event.login_id == second_id)
        .map(|event| event.phase)
        .collect();
    assert_eq!(
        second_phases,
        vec![SignInPhase::Opening, SignInPhase::WaitingBrowser]
    );
    assert!(port_closed(&callback_authority(first["authorizeUrl"].as_str().unwrap())).await);
    assert_eq!(status(&ctx).await["loginPending"]["loginId"], second_id);

    peer.set_consent(Consent::Deny);
    let consent = browser_get(second["authorizeUrl"].as_str().unwrap())
        .await
        .unwrap();
    let back = browser_get(consent.header("Location").unwrap())
        .await
        .unwrap();
    assert!(back.body.contains("Sign-in declined"), "{}", back.body);
    events.expect(&second_id, SignInPhase::Declined, None).await;
    assert!(ctx.store.gateway_sign_in().unwrap().is_none());
    assert!(peer.refresh_tokens().is_empty());
}

#[test]
fn bad_discovery_bad_input_and_lan_callers_stop_before_registration() {
    run(bad_discovery_bad_input_and_lan_callers_stop_before_registration_flow());
}

async fn bad_discovery_bad_input_and_lan_callers_stop_before_registration_flow() {
    let dir = tempfile::tempdir().unwrap();
    let peer = AccountGatewayPeer::start().await;
    let ctx = open(dir.path(), &peer, None);

    // A LAN browser of the Web shell cannot finish a sign-in: refused before any request.
    let lan = ctx
        .dispatch_raw(
            json!({"cmd": "noexp_sign_in_start", "args": {"deviceName": "Phone", "callbackCopy": copy()}}),
            ctx.broadcast_sink(),
            false,
        )
        .await
        .unwrap_err();
    assert_eq!(lan.code(), "ACC-040", "{lan}");
    let lan_cancel = ctx
        .dispatch_raw(
            json!({"cmd": "noexp_sign_in_cancel", "args": {"loginId": "x"}}),
            ctx.broadcast_sink(),
            false,
        )
        .await
        .unwrap_err();
    assert_eq!(lan_cancel.code(), "ACC-040");

    // Invisible characters in the device name, and an over-long page text.
    let mut long = copy();
    long["bodyOk"] = "x".repeat(201).into();
    for args in [
        json!({"deviceName": "a\u{202E}b", "callbackCopy": copy()}),
        json!({"deviceName": "Mac", "callbackCopy": long}),
    ] {
        let err = ctx
            .dispatch_raw(
                json!({"cmd": "noexp_sign_in_start", "args": args}),
                ctx.broadcast_sink(),
                true,
            )
            .await
            .unwrap_err();
        assert_eq!(err.code(), "ACC-031", "{err}");
    }
    assert!(peer.requests().is_empty(), "{:?}", peer.requests());

    // Discovery naming another issuer: the sign-in fails before the client is registered.
    peer.edit_authorization_server(|m| m["issuer"] = "http://evil.test".into());
    let (sink, mut events) = sign_in_events();
    let err = ctx.dispatch(start_command(), sink).await.unwrap_err();
    assert_eq!(err.code(), "ACC-030", "{err}");
    let opening = events.next().await;
    assert_eq!(opening.phase, SignInPhase::Opening);
    events
        .expect(&opening.login_id, SignInPhase::Failed, Some("ACC-030"))
        .await;
    assert!(!peer
        .requests()
        .iter()
        .any(|r| r == "POST /api/v1/mcp/oauth/register"));
}

async fn invoke(ctx: &AppContext, value: Value) -> kernel::AppResult<Value> {
    ctx.dispatch(serde_json::from_value(value).unwrap(), ctx.broadcast_sink())
        .await
}

async fn approve(ctx: &AppContext) {
    let (sink, mut events) = sign_in_events();
    let started = start(ctx, &sink).await;
    let response = browser_get(started["authorizeUrl"].as_str().unwrap())
        .await
        .unwrap();
    browser_get(response.header("Location").unwrap())
        .await
        .unwrap();
    loop {
        match events.next().await.phase {
            SignInPhase::Done => break,
            SignInPhase::Failed => panic!("sign-in failed"),
            _ => {}
        }
    }
}

#[test]
fn simultaneous_account_reads_rotate_once_on_401_and_return_current_values() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let peer = AccountGatewayPeer::start().await;
        let ctx = open(dir.path(), &peer, None);
        approve(&ctx).await;
        peer.edit_account(|data| {
            data["balance"] = json!(9.125);
            data["month"]["actual_cost"] = json!(0.875);
        });
        peer.answer_next(
            "/api/v1/client/account",
            "401 Unauthorized",
            &[],
            r#"{"code":401,"reason":"INVALID_APP_TOKEN"}"#,
        );
        let (first, second, third) = tokio::join!(
            invoke(&ctx, json!({"cmd":"noexp_account_refresh"})),
            invoke(&ctx, json!({"cmd":"noexp_account_refresh"})),
            invoke(&ctx, json!({"cmd":"noexp_account_refresh"}))
        );
        for value in [first.unwrap(), second.unwrap(), third.unwrap()] {
            assert_eq!(value["balance"], 9.125);
            assert_eq!(value["month"]["actualCost"], 0.875);
            assert!(!value.to_string().contains("app_rt_"));
        }
        assert_eq!(
            peer.refresh_tokens().len(),
            2,
            "initial exchange and exactly one renewal"
        );
        assert_eq!(
            ctx.store
                .gateway_sign_in()
                .unwrap()
                .unwrap()
                .refresh_token
                .expose(),
            peer.refresh_tokens().last().unwrap()
        );
        peer.answer_next(
            "/api/v1/client/account",
            "503 Service Unavailable",
            &[],
            r#"{"code":503,"reason":"USAGE_UNAVAILABLE","message":"private"}"#,
        );
        assert_eq!(
            invoke(&ctx, json!({"cmd":"noexp_account_refresh"}))
                .await
                .unwrap_err()
                .code(),
            "ACC-022"
        );
        assert_eq!(peer.refresh_tokens().len(), 2, "503 never triggers renewal");
    });
}

#[test]
fn sign_out_revokes_the_grant_and_preserves_or_clears_only_the_app_key() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let peer = AccountGatewayPeer::start().await;
        let ctx = open(dir.path(), &peer, None);
        approve(&ctx).await;
        let key = ctx.store.get_config().unwrap().api_key;
        let kept = invoke(
            &ctx,
            json!({"cmd":"noexp_sign_out","args":{"clearAppKey":false}}),
        )
        .await
        .unwrap();
        assert_eq!(kept["remoteRevoked"], true);
        assert!(ctx.store.gateway_sign_in().unwrap().is_none());
        assert_eq!(ctx.store.get_config().unwrap().api_key, key);
        assert_eq!(
            invoke(&ctx, json!({"cmd":"noexp_account_refresh"}))
                .await
                .unwrap_err()
                .code(),
            "ACC-006"
        );
        approve(&ctx).await;
        invoke(
            &ctx,
            json!({"cmd":"noexp_sign_out","args":{"clearAppKey":true}}),
        )
        .await
        .unwrap();
        assert!(!ctx.store.get_config().unwrap().has_api_key);
        approve(&ctx).await;
        let mut config = ctx.store.get_config().unwrap();
        config.api_key = "sk-test-user-entered-manual".into();
        ctx.store.save_config(&config).unwrap();
        invoke(
            &ctx,
            json!({"cmd":"noexp_sign_out","args":{"clearAppKey":true}}),
        )
        .await
        .unwrap();
        assert_eq!(
            ctx.store.get_config().unwrap().api_key,
            "sk-test-user-entered-manual"
        );
    });
}

#[test]
fn uncertain_refresh_never_replays_the_consumed_token_and_remote_signout_failure_is_visible() {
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
        let requests = peer.requests().len();
        assert_eq!(
            invoke(&ctx, json!({"cmd":"noexp_account_refresh"}))
                .await
                .unwrap_err()
                .code(),
            "ACC-006"
        );
        assert_eq!(
            peer.requests().len(),
            requests,
            "the consumed token is not sent again"
        );
        approve(&ctx).await;
        peer.answer_next(
            "/api/v1/mcp/oauth/revoke",
            "503 Service Unavailable",
            &[],
            r#"{"error":"server_error"}"#,
        );
        let out = invoke(
            &ctx,
            json!({"cmd":"noexp_sign_out","args":{"clearAppKey":true}}),
        )
        .await
        .unwrap();
        assert_eq!(out["remoteRevoked"], false);
        assert!(!status(&ctx).await["signedIn"].as_bool().unwrap());
        assert!(!ctx.store.get_config().unwrap().has_api_key);
    });
}

#[test]
fn bootstrap_failure_can_retry_without_registering_again_and_signout_stops_a_waiting_login() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let peer = AccountGatewayPeer::start().await;
        let ctx = open(dir.path(), &peer, None);
        peer.answer_next(
            "/api/v1/client/bootstrap",
            "503 Service Unavailable",
            &[],
            r#"{"code":503,"reason":"APP_GROUP_NOT_CONFIGURED"}"#,
        );
        let (sink, mut events) = sign_in_events();
        let started = start(&ctx, &sink).await;
        let response = browser_get(started["authorizeUrl"].as_str().unwrap())
            .await
            .unwrap();
        browser_get(response.header("Location").unwrap())
            .await
            .unwrap();
        loop {
            let event = events.next().await;
            if event.phase == SignInPhase::Failed {
                assert_eq!(event.error_code.as_deref(), Some("ACC-020"));
                break;
            }
        }
        let before = status(&ctx).await;
        assert_eq!(before["signedIn"], true);
        assert_eq!(before["setupNeeded"], true);
        invoke(
            &ctx,
            json!({"cmd":"noexp_account_setup","args":{"deviceName":"Retry device"}}),
        )
        .await
        .unwrap();
        assert_eq!(status(&ctx).await["setupNeeded"], false);
        assert_eq!(
            peer.requests()
                .iter()
                .filter(|r| r.as_str() == "POST /api/v1/mcp/oauth/register")
                .count(),
            1
        );
        invoke(
            &ctx,
            json!({"cmd":"noexp_sign_out","args":{"clearAppKey":false}}),
        )
        .await
        .unwrap();
        let (sink, mut events) = sign_in_events();
        let pending = start(&ctx, &sink).await;
        invoke(
            &ctx,
            json!({"cmd":"noexp_sign_out","args":{"clearAppKey":true}}),
        )
        .await
        .unwrap();
        loop {
            if events.next().await.phase == SignInPhase::Cancelled {
                break;
            }
        }
        assert!(
            port_closed(&callback_authority(
                pending["authorizeUrl"].as_str().unwrap()
            ))
            .await
        );
        assert_eq!(status(&ctx).await["signedIn"], false);
    });
}

#[test]
fn aborted_refresh_keeps_its_lock_until_persistence_and_status_never_observes_a_half_rotation() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let peer = AccountGatewayPeer::start().await;
        let ctx = Arc::new(open(dir.path(), &peer, None));
        approve(&ctx).await;
        peer.answer_next(
            "/api/v1/client/account",
            "401 Unauthorized",
            &[],
            r#"{"code":401,"reason":"INVALID_APP_TOKEN"}"#,
        );
        let (arrived, resume) = peer.hold_next("/api/v1/mcp/oauth/token");
        let refreshing = Arc::clone(&ctx);
        let request = tokio::spawn(async move {
            invoke(&refreshing, json!({"cmd":"noexp_account_refresh"})).await
        });
        arrived.await.unwrap();
        assert!(
            ctx.store.gateway_sign_in().unwrap().is_none(),
            "rotation has consumed its persisted token"
        );
        request.abort();
        let reading = Arc::clone(&ctx);
        let mut stable_status = tokio::spawn(async move { status(&reading).await });
        assert!(
            tokio::time::timeout(Duration::from_millis(40), &mut stable_status)
                .await
                .is_err(),
            "status waits for a stable credential state"
        );
        let signing_out = Arc::clone(&ctx);
        let mut logout = tokio::spawn(async move {
            invoke(
                &signing_out,
                json!({"cmd":"noexp_sign_out","args":{"clearAppKey":true}}),
            )
            .await
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(40), &mut logout)
                .await
                .is_err(),
            "HTTP cancellation did not release the operation lock"
        );
        resume.send(()).unwrap();
        assert_eq!(stable_status.await.unwrap()["signedIn"], true);
        assert_eq!(logout.await.unwrap().unwrap()["remoteRevoked"], true);
        assert!(ctx.store.gateway_sign_in().unwrap().is_none());
        assert!(!ctx.store.get_config().unwrap().has_api_key);
        assert_eq!(peer.refresh_tokens().len(), 2);
        assert_eq!(
            invoke(&ctx, json!({"cmd":"noexp_account_refresh"}))
                .await
                .unwrap_err()
                .code(),
            "ACC-006"
        );
    });
}

#[test]
fn a_rotated_token_lost_with_the_http_response_is_never_replayed() {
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
        assert_eq!(
            peer.refresh_tokens().len(),
            2,
            "gateway rotated before dropping the socket"
        );
        assert!(ctx.store.gateway_sign_in().unwrap().is_none());
        let requests = peer.requests().len();
        assert_eq!(
            invoke(&ctx, json!({"cmd":"noexp_account_refresh"}))
                .await
                .unwrap_err()
                .code(),
            "ACC-006"
        );
        assert_eq!(peer.requests().len(), requests);
    });
}

#[test]
fn committing_setup_refuses_cancel_and_another_login_then_signout_honors_the_keep_key_choice() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let peer = AccountGatewayPeer::start().await;
        let ctx = Arc::new(open(dir.path(), &peer, None));
        let (arrived, resume) = peer.hold_next("/api/v1/client/bootstrap");
        let (sink, mut events) = sign_in_events();
        let started = start(&ctx, &sink).await;
        let response = browser_get(started["authorizeUrl"].as_str().unwrap())
            .await
            .unwrap();
        browser_get(response.header("Location").unwrap())
            .await
            .unwrap();
        arrived.await.unwrap();
        assert_eq!(
            invoke(
                &ctx,
                json!({"cmd":"noexp_sign_in_cancel","args":{"loginId":started["loginId"]}})
            )
            .await
            .unwrap_err()
            .code(),
            "ACC-009"
        );
        assert_eq!(
            ctx.dispatch(start_command(), ctx.broadcast_sink())
                .await
                .unwrap_err()
                .code(),
            "ACC-009"
        );
        let signing_out = Arc::clone(&ctx);
        let mut logout = tokio::spawn(async move {
            invoke(
                &signing_out,
                json!({"cmd":"noexp_sign_out","args":{"clearAppKey":false}}),
            )
            .await
        });
        assert!(tokio::time::timeout(Duration::from_millis(40), &mut logout)
            .await
            .is_err());
        resume.send(()).unwrap();
        assert_eq!(logout.await.unwrap().unwrap()["remoteRevoked"], true);
        loop {
            let event = events.next().await;
            assert_ne!(
                event.phase,
                SignInPhase::Cancelled,
                "a committed setup is not described as rolled back"
            );
            if event.phase == SignInPhase::Done {
                break;
            }
        }
        assert!(ctx.store.gateway_sign_in().unwrap().is_none());
        assert!(
            ctx.store.get_config().unwrap().has_api_key,
            "keep-App-Key signout is honored"
        );
    });
}

#[test]
fn cancelling_an_exchanged_login_reports_when_remote_revocation_is_unconfirmed() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let peer = AccountGatewayPeer::start().await;
        let ctx = open(dir.path(), &peer, None);
        let (arrived, resume) = peer.hold_next("/api/v1/mcp/oauth/token");
        let (sink, mut events) = sign_in_events();
        let started = start(&ctx, &sink).await;
        let response = browser_get(started["authorizeUrl"].as_str().unwrap())
            .await
            .unwrap();
        browser_get(response.header("Location").unwrap())
            .await
            .unwrap();
        arrived.await.unwrap();
        invoke(
            &ctx,
            json!({"cmd":"noexp_sign_in_cancel","args":{"loginId":started["loginId"]}}),
        )
        .await
        .unwrap();
        peer.answer_next(
            "/api/v1/mcp/oauth/revoke",
            "503 Service Unavailable",
            &[],
            r#"{"error":"server_error"}"#,
        );
        resume.send(()).unwrap();
        loop {
            let event = events.next().await;
            if matches!(event.phase, SignInPhase::Failed | SignInPhase::Cancelled) {
                assert_eq!(event.phase, SignInPhase::Failed);
                assert_eq!(event.error_code.as_deref(), Some("ACC-039"));
                break;
            }
        }
        assert!(ctx.store.gateway_sign_in().unwrap().is_none());
        assert!(!ctx.store.get_config().unwrap().has_api_key);
    });
}

#[test]
fn a_stale_page_cannot_replace_an_existing_login_and_abandon_its_grant() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let peer = AccountGatewayPeer::start().await;
        let ctx = open(dir.path(), &peer, None);
        approve(&ctx).await;
        let saved = ctx.store.gateway_sign_in().unwrap().unwrap();
        let requests = peer.requests().len();
        assert_eq!(
            ctx.dispatch(start_command(), ctx.broadcast_sink())
                .await
                .unwrap_err()
                .code(),
            "ACC-010"
        );
        assert_eq!(
            peer.requests().len(),
            requests,
            "no second public client or grant is registered"
        );
        assert_eq!(
            ctx.store
                .gateway_sign_in()
                .unwrap()
                .unwrap()
                .refresh_token
                .expose(),
            saved.refresh_token.expose()
        );
        invoke(
            &ctx,
            json!({"cmd":"noexp_sign_out","args":{"clearAppKey":false}}),
        )
        .await
        .unwrap();
        approve(&ctx).await;
        assert_eq!(
            peer.refresh_tokens().len(),
            2,
            "a new login is allowed after an explicit sign-out"
        );
    });
}

#[test]
fn sqlite_failure_after_app_key_storage_keeps_device_setup_retryable() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let peer = AccountGatewayPeer::start().await;
        let ctx = open(dir.path(), &peer, None);
        let database = rusqlite::Connection::open(dir.path().join("app.db")).unwrap();
        database.execute_batch("UPDATE global_config SET gateway_key_needs_replacement=1 WHERE id=1;
            CREATE TRIGGER reject_migration_clear BEFORE UPDATE OF gateway_key_needs_replacement ON global_config
            BEGIN SELECT RAISE(FAIL, 'test storage write unavailable'); END;").unwrap();
        let (sink, mut events) = sign_in_events();
        let started = start(&ctx, &sink).await;
        let response = browser_get(started["authorizeUrl"].as_str().unwrap())
            .await
            .unwrap();
        browser_get(response.header("Location").unwrap())
            .await
            .unwrap();
        loop {
            let event = events.next().await;
            if event.phase == SignInPhase::Failed {
                assert_eq!(event.error_code.as_deref(), Some("ACC-037"));
                break;
            }
        }
        let partial = status(&ctx).await;
        assert_eq!(partial["signedIn"], true);
        assert_eq!(partial["keySource"], "app");
        assert_eq!(
            partial["hasApiKey"], false,
            "the migration guard still blocks using the stored Key"
        );
        assert_eq!(
            database
                .query_row(
                    "SELECT gateway_key_needs_replacement FROM global_config WHERE id=1",
                    [],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
            1
        );
        assert_eq!(
            partial["setupNeeded"], true,
            "an App Key alone does not complete the configuration write"
        );
        let secrets: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join(".noexp_secret")).unwrap(),
        )
        .unwrap();
        let key = secrets["gateways"][kernel::GATEWAY_ORIGIN]["api_key"]
            .as_str()
            .unwrap()
            .to_string();
        database
            .execute_batch("DROP TRIGGER reject_migration_clear;")
            .unwrap();
        invoke(
            &ctx,
            json!({"cmd":"noexp_account_setup","args":{"deviceName":"Recovered device"}}),
        )
        .await
        .unwrap();
        assert_eq!(status(&ctx).await["setupNeeded"], false);
        assert!(ctx.store.get_config().unwrap().has_api_key);
        assert_eq!(
            database
                .query_row(
                    "SELECT gateway_key_needs_replacement FROM global_config WHERE id=1",
                    [],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
            0
        );
        assert_eq!(
            ctx.store.get_config().unwrap().api_key,
            key,
            "retry reuses the device key already issued"
        );
    });
}
