//! ACCT-SIGNIN-01: the OAuth half of "Sign in to NOEXP" against the loopback account gateway
//! peer, which checks every request the way the gateway's contract (§3) does.
use kernel::Secret;
use net::account::{new_state, AccountClient, Pkce};
use net::HttpModelClient;

#[path = "../../../tests/support/noexp_account_gateway.rs"]
mod noexp_account_gateway;
#[path = "../../../tests/support/responses.rs"]
mod responses;

use noexp_account_gateway::{browser_get, AccountGatewayPeer};

const REGISTER: &str = "POST /api/v1/mcp/oauth/register";

fn client_for(peer: &AccountGatewayPeer) -> AccountClient {
    HttpModelClient::for_loopback(peer.addr)
        .expect("loopback client")
        .account_client()
}

#[test]
fn pkce_challenge_is_the_rfc_7636_s256_of_the_verifier() {
    // RFC 7636 Appendix B.
    let pair = Pkce::from_verifier(Secret::new("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"));
    assert_eq!(
        pair.challenge(),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );

    let first = Pkce::generate().expect("random verifier");
    let second = Pkce::generate().expect("random verifier");
    assert_eq!(first.challenge().len(), 43);
    assert_ne!(first.challenge(), second.challenge());
    let state = new_state().expect("random state");
    assert_eq!(state.len(), 43);
    assert!(state
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
}

/// The parameter `name` of a URL's query.
fn param(url: &str, name: &str) -> Option<String> {
    let query = url.split_once('?')?.1;
    noexp_account_gateway::form_decode(query)
        .into_iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v)
}

#[tokio::test]
async fn discovery_registration_authorize_and_exchange_follow_the_contract() {
    let peer = AccountGatewayPeer::start().await;
    let client = client_for(&peer);
    let endpoints = client.discover().await.expect("discovery");
    let redirect_uri = "http://127.0.0.1:53111/callback";
    let client_id = client
        .register(&endpoints, redirect_uri)
        .await
        .expect("register");
    let pkce = Pkce::generate().unwrap();
    let state = new_state().unwrap();
    let url = client.authorize_url(&endpoints, &client_id, redirect_uri, &pkce, &state);

    assert!(
        url.starts_with(&format!("{}/oauth/mcp/authorize?", peer.origin())),
        "{url}"
    );
    assert_eq!(param(&url, "scope").as_deref(), Some("app"));
    assert_eq!(
        param(&url, "resource"),
        Some(format!("{}/api/v1/client", peer.origin()))
    );
    assert_eq!(
        param(&url, "code_challenge_method").as_deref(),
        Some("S256")
    );
    assert_eq!(
        param(&url, "code_challenge").as_deref(),
        Some(pkce.challenge())
    );
    assert_eq!(param(&url, "state"), Some(state.clone()));
    assert_eq!(param(&url, "redirect_uri").as_deref(), Some(redirect_uri));
    assert!(
        param(&url, "code_verifier").is_none(),
        "the verifier never leaves Rust"
    );

    // The browser opens the page; the gateway sends it back to the loopback redirect.
    let consent = browser_get(&url).await.expect("authorize page");
    assert_eq!(consent.status, 302);
    let location = consent.header("Location").expect("redirect").to_string();
    assert!(location.starts_with(redirect_uri), "{location}");
    assert_eq!(param(&location, "state"), Some(state));
    let code = Secret::new(param(&location, "code").expect("code"));

    // A verifier that does not match the challenge is refused like an expired code.
    let other = Pkce::generate().unwrap();
    let err = client
        .exchange_code(&endpoints, &client_id, &code, redirect_uri, &other)
        .await
        .err()
        .expect("wrong verifier");
    assert_eq!(err.code(), "ACC-007", "{err}");

    // The code was consumed by the failed attempt, exactly as the gateway does; a new one works.
    let again = browser_get(&url).await.expect("authorize page");
    let code = Secret::new(param(again.header("Location").unwrap(), "code").unwrap());
    let tokens = client
        .exchange_code(&endpoints, &client_id, &code, redirect_uri, &pkce)
        .await
        .expect("exchange");
    assert!(tokens.access_token.expose().starts_with("app_at_"));
    assert_eq!(
        peer.refresh_tokens(),
        vec![tokens.refresh_token.expose().to_string()]
    );
}

#[tokio::test]
async fn discovery_that_does_not_name_this_gateway_is_refused() {
    type Edit = fn(&AccountGatewayPeer);
    let cases: [(&str, Edit); 5] = [
        ("issuer", |p| {
            p.edit_authorization_server(|m| m["issuer"] = "http://evil.test".into())
        }),
        ("token endpoint on another origin", |p| {
            p.edit_authorization_server(|m| m["token_endpoint"] = "http://127.0.0.2:9/token".into())
        }),
        ("authorize host not this gateway", |p| {
            p.edit_authorization_server(|m| {
                m["authorization_endpoint"] = "https://evil.example/oauth/mcp/authorize".into()
            })
        }),
        ("authorize endpoint with user information", |p| {
            let origin = p.origin().replace("http://", "http://user@");
            p.edit_authorization_server(|m| {
                m["authorization_endpoint"] = format!("{origin}/oauth/mcp/authorize").into()
            })
        }),
        ("resource", |p| {
            p.edit_protected_resource(|m| m["resource"] = "http://evil.test/api/v1/client".into())
        }),
    ];
    for (name, edit) in cases {
        let peer = AccountGatewayPeer::start().await;
        edit(&peer);
        let err = client_for(&peer).discover().await.err().expect(name);
        assert_eq!(err.code(), "ACC-030", "{name}: {err}");
        assert!(!peer.requests().iter().any(|r| r == REGISTER), "{name}");
    }
}

#[tokio::test]
async fn a_redirected_discovery_is_never_followed() {
    let peer = AccountGatewayPeer::start().await;
    let elsewhere = format!("{}/elsewhere", peer.origin());
    peer.answer_next(
        "/.well-known/oauth-protected-resource/api/v1/client",
        "302 Found",
        &[("Location", elsewhere.as_str())],
        "",
    );
    let err = client_for(&peer).discover().await.err().expect("redirect");
    assert_eq!(err.code(), "ACC-030", "{err}");
    assert_eq!(
        peer.requests(),
        vec!["GET /.well-known/oauth-protected-resource/api/v1/client"],
        "the redirect target was never requested"
    );
}

#[tokio::test]
async fn gateway_and_registration_failures_map_to_their_codes() {
    // The live gateway answers discovery 503 server_error while MCP_PUBLIC_URL is unset.
    let peer = AccountGatewayPeer::start().await;
    peer.answer_next(
        "/.well-known/oauth-protected-resource/api/v1/client",
        "503 Service Unavailable",
        &[],
        r#"{"error":"server_error","error_description":"MCP is disabled"}"#,
    );
    let err = client_for(&peer).discover().await.err().expect("503");
    assert_eq!(err.code(), "ACC-005", "{err}");

    // A redirect the gateway's App rule refuses (localhost) is our defect.
    let client = client_for(&peer);
    let endpoints = client.discover().await.expect("discovery");
    let err = client
        .register(&endpoints, "http://localhost:53111/callback")
        .await
        .err()
        .expect("refused");
    assert_eq!(err.code(), "ACC-004", "{err}");
    assert!(!err.to_string().contains("error_description"), "{err}");

    // Nothing listens: the gateway cannot be reached.
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let unreachable = HttpModelClient::for_loopback(closed)
        .unwrap()
        .account_client();
    let err = unreachable.discover().await.err().expect("unreachable");
    assert_eq!(err.code(), "ACC-034", "{err}");
}

/// What the gateway's fail-closed limiter answers before any OAuth handling (sub2api
/// `abortRateLimit`, in front of register, token and revoke).
const RATE_LIMITED: &str =
    r#"{"error":"rate limit exceeded","message":"Too many requests, please try again later"}"#;

/// ACCT-ERR-01: a rate-limited OAuth request is a retryable rate limit (ACC-027), not a
/// gateway configuration fault, and its Retry-After is honoured before asking again.
#[tokio::test]
async fn a_rate_limited_oauth_request_is_a_retryable_rate_limit() {
    let peer = AccountGatewayPeer::start().await;
    let client = client_for(&peer);
    let endpoints = client.discover().await.expect("discovery");
    let redirect_uri = "http://127.0.0.1:53111/callback";
    peer.answer_next(
        "/api/v1/mcp/oauth/register",
        "429 Too Many Requests",
        &[("Retry-After", "1")],
        RATE_LIMITED,
    );
    let err = client
        .register(&endpoints, redirect_uri)
        .await
        .err()
        .expect("rate limited");
    assert_eq!(
        (err.code(), err.class()),
        ("ACC-027", kernel::ErrorClass::Transient),
        "{err}"
    );
    let sent = peer.requests().len();
    let err = client
        .register(&endpoints, redirect_uri)
        .await
        .err()
        .expect("still waiting");
    assert_eq!(err.code(), "ACC-027", "{err}");
    assert_eq!(
        peer.requests().len(),
        sent,
        "nothing is sent before Retry-After"
    );
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let client_id = client
        .register(&endpoints, redirect_uri)
        .await
        .expect("registers after Retry-After");

    let pkce = Pkce::generate().unwrap();
    let url = client.authorize_url(&endpoints, &client_id, redirect_uri, &pkce, "s");
    let consent = browser_get(&url).await.expect("authorize page");
    let code = Secret::new(param(consent.header("Location").unwrap(), "code").unwrap());
    peer.answer_next(
        "/api/v1/mcp/oauth/token",
        "429 Too Many Requests",
        &[],
        RATE_LIMITED,
    );
    let err = client
        .exchange_code(&endpoints, &client_id, &code, redirect_uri, &pkce)
        .await
        .err()
        .expect("rate limited");
    assert_eq!(
        (err.code(), err.class()),
        ("ACC-027", kernel::ErrorClass::Transient),
        "{err}"
    );
}
