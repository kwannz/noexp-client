//! NC-CL-07+08: refresh, account and revoke through the real HTTP client and stateful gateway peer.
use kernel::Secret;
use net::account::{AccountClient, OAuthEndpoints, Pkce, TokenSet};
use net::HttpModelClient;
use serde_json::json;

#[path = "../../../tests/support/noexp_account_gateway.rs"]
mod noexp_account_gateway;
#[path = "../../../tests/support/responses.rs"]
mod responses;
use noexp_account_gateway::{browser_get, form_decode, AccountGatewayPeer};

async fn sign_in(peer: &AccountGatewayPeer) -> (AccountClient, OAuthEndpoints, String, TokenSet) {
    let client = HttpModelClient::for_loopback(peer.addr)
        .unwrap()
        .account_client();
    let endpoints = client.discover().await.unwrap();
    let redirect = "http://127.0.0.1:53111/callback";
    let id = client.register(&endpoints, redirect).await.unwrap();
    let pkce = Pkce::generate().unwrap();
    let url = client.authorize_url(&endpoints, &id, redirect, &pkce, "test-state");
    let response = browser_get(&url).await.unwrap();
    let query = response
        .header("Location")
        .unwrap()
        .split_once('?')
        .unwrap()
        .1;
    let code = form_decode(query)
        .into_iter()
        .find(|(k, _)| k == "code")
        .unwrap()
        .1;
    let tokens = client
        .exchange_code(&endpoints, &id, &Secret::new(code), redirect, &pkce)
        .await
        .unwrap();
    (client, endpoints, id, tokens)
}

#[tokio::test]
async fn account_reads_current_gateway_values_and_rotated_tokens_can_be_revoked() {
    let peer = AccountGatewayPeer::start().await;
    let (client, endpoints, id, tokens) = sign_in(&peer).await;
    let empty = client.account(&tokens.access_token).await.unwrap();
    assert_eq!(empty.month.requests, 0);
    peer.edit_account(|data| {
        data["balance"] = json!(-1.25);
        data["month"]["requests"] = json!(8);
        data["month"]["cost"] = json!(3.0);
        data["month"]["actual_cost"] = json!(2.5);
    });
    let refreshed = client
        .refresh(&endpoints, &id, &tokens.refresh_token)
        .await
        .unwrap();
    assert_ne!(
        refreshed.refresh_token.expose(),
        tokens.refresh_token.expose()
    );
    let account = client.account(&refreshed.access_token).await.unwrap();
    assert_eq!(
        (
            account.balance,
            account.month.requests,
            account.month.actual_cost
        ),
        (-1.25, 8, 2.5)
    );
    let public = serde_json::to_value(&account).unwrap();
    assert_eq!(public["month"]["actualCost"], 2.5);
    assert!(public.get("lowBalanceThreshold").unwrap().is_null());
    client
        .revoke(&endpoints, &id, &refreshed.refresh_token)
        .await
        .unwrap();
    assert_eq!(
        client
            .account(&refreshed.access_token)
            .await
            .unwrap_err()
            .code(),
        "ACC-006"
    );
    assert_eq!(
        client
            .refresh(&endpoints, &id, &refreshed.refresh_token)
            .await
            .err()
            .unwrap()
            .error
            .code(),
        "ACC-006"
    );
}

#[tokio::test]
async fn unavailable_summary_is_an_error_and_gateway_messages_are_not_exposed() {
    let peer = AccountGatewayPeer::start().await;
    let (client, _, _, tokens) = sign_in(&peer).await;
    peer.answer_next(
        "/api/v1/client/account",
        "503 Service Unavailable",
        &[],
        r#"{"code":503,"reason":"USAGE_UNAVAILABLE","message":"app_rt_sensitive"}"#,
    );
    let error = client.account(&tokens.access_token).await.unwrap_err();
    assert_eq!(error.code(), "ACC-022");
    assert!(!error.to_string().contains("sensitive"));
    peer.answer_next(
        "/api/v1/client/account",
        "200 OK",
        &[],
        r#"{"code":0,"data":{"balance":1}}"#,
    );
    assert_eq!(
        client
            .account(&tokens.access_token)
            .await
            .unwrap_err()
            .code(),
        "ACC-035"
    );
}

#[tokio::test]
async fn rate_limit_cooldown_is_shared_by_account_and_bootstrap_and_expires() {
    let peer = AccountGatewayPeer::start().await;
    let (client, _, _, tokens) = sign_in(&peer).await;
    let cloned = client.clone();
    peer.answer_next(
        "/api/v1/client/account",
        "429 Too Many Requests",
        &[("Retry-After", "1")],
        r#"{"code":429,"reason":"CLIENT_RATE_LIMITED","message":"wait"}"#,
    );
    assert_eq!(
        client
            .account(&tokens.access_token)
            .await
            .unwrap_err()
            .code(),
        "ACC-027"
    );
    let count = peer.requests().len();
    assert_eq!(
        cloned
            .account(&tokens.access_token)
            .await
            .unwrap_err()
            .code(),
        "ACC-027"
    );
    assert_eq!(
        client
            .bootstrap(&tokens.access_token, "1234567890abcdef", "Test machine")
            .await
            .unwrap_err()
            .code(),
        "ACC-027"
    );
    assert_eq!(
        peer.requests().len(),
        count,
        "no account request reaches a socket during Retry-After"
    );
    tokio::time::sleep(std::time::Duration::from_millis(1050)).await;
    client.account(&tokens.access_token).await.unwrap();
    assert_eq!(peer.requests().len(), count + 1);
}
