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

fn run(test: impl std::future::Future<Output = ()>) {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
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
    events.expect(&first_id, SignInPhase::Cancelled, None).await;
    events.expect(&second_id, SignInPhase::Opening, None).await;
    events
        .expect(&second_id, SignInPhase::WaitingBrowser, None)
        .await;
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
