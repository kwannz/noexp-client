//! NC-CL-06: real HTTP request serialization and bootstrap validation, with a socket peer.
use kernel::Secret;
use net::HttpModelClient;
use serde_json::{json, Value};
use tokio::net::TcpListener;

#[path = "../../../tests/support/responses.rs"]
mod responses;

fn successful_key() -> Value {
    json!({"code":0,"message":"success","data":{
        "api_key":{"id":123,"key":"sk-test-device-key","name":"Test laptop","status":"active","source":"app","created":true},
        "group":{"id":7,"name":"Device group","platform":"anthropic"},
        "balance":2.5,"currency":"USD","low_balance_threshold":null,
        "beta_credit":{"status":"disabled","granted_now":false,"amount":null,"granted_at":null}
    }})
}

async fn request(body: Value, status: &'static str) -> kernel::AppResult<Secret> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = HttpModelClient::for_loopback(listener.local_addr().unwrap())
        .unwrap()
        .account_client();
    let peer = tokio::spawn(async move {
        let (socket, request) = responses::read(&listener).await;
        assert_eq!(request.line, "POST /api/v1/client/bootstrap HTTP/1.1");
        assert_eq!(
            request.authorization.as_deref(),
            Some("Bearer app_at_test_current")
        );
        assert_eq!(
            request.body,
            json!({"device_id":"abcdefghijklmnopqrstuv", "device_name":"测试电脑"})
        );
        assert!(request
            .headers
            .iter()
            .any(|(k, v)| k == "content-type" && v.starts_with("application/json")));
        assert!(!request
            .headers
            .iter()
            .any(|(k, _)| k == "origin" || k == "cookie"));
        responses::reply(socket, status, "application/json", &body.to_string()).await;
    });
    let result = client
        .bootstrap(
            &Secret::new("app_at_test_current"),
            "abcdefghijklmnopqrstuv",
            "测试电脑",
        )
        .await;
    peer.await.unwrap();
    result
}

#[tokio::test]
async fn bootstrap_sends_device_identity_and_returns_only_an_active_app_key() {
    let key = request(successful_key(), "200 OK").await.unwrap();
    assert_eq!(key.expose(), "sk-test-device-key");
    assert!(!format!("{key:?}").contains("sk-test-device-key"));
}

#[tokio::test]
async fn bootstrap_refuses_disabled_keys_and_malformed_successes() {
    let mut disabled = successful_key();
    disabled["data"]["api_key"]["status"] = "disabled".into();
    assert_eq!(
        request(disabled, "200 OK").await.unwrap_err().code(),
        "ACC-033"
    );
    for (field, value) in [("source", "user"), ("key", ""), ("key", "app_at_not_a_key")] {
        let mut bad = successful_key();
        bad["data"]["api_key"][field] = value.into();
        assert_eq!(request(bad, "200 OK").await.unwrap_err().code(), "ACC-032");
    }
}

#[tokio::test]
async fn bootstrap_handles_reason_without_exposing_server_message_or_secret() {
    let rejected =
        json!({"code":401,"reason":"INVALID_APP_TOKEN","message":"private app_at_do_not_log"});
    let error = request(rejected, "401 Unauthorized").await.unwrap_err();
    assert_eq!(error.code(), "ACC-006");
    assert!(!error.to_string().contains("app_at_do_not_log"));
}
