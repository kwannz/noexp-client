//! 职责：`crates/net` 集成测试用例模块 `account_callback`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! ACCT-SIGNIN-01: the single-use loopback callback listener, driven by real TCP requests the
//! way a browser (or a page trying to rebind DNS onto it) would send them.
use net::account::{CallbackListener, CallbackOutcome, CallbackPage};

use crate::noexp_account_gateway::{browser_get, send_raw};

fn copy() -> CallbackPage {
    CallbackPage {
        title_ok: "Signed in <ok> & done".into(),
        body_ok: "Return to noexp.".into(),
        title_fail: "Sign-in failed".into(),
        body_fail: "Start again in noexp.".into(),
        title_declined: "Sign-in declined".into(),
        body_declined: "Nothing was shared.".into(),
    }
}

fn authority(listener: &CallbackListener) -> String {
    listener
        .redirect_uri()
        .trim_start_matches("http://")
        .trim_end_matches("/callback")
        .to_string()
}

fn get(authority: &str, target: &str, host: &str) -> String {
    format!("GET {target} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n")
        .replace("{authority}", authority)
}

#[tokio::test]
async fn only_the_matching_request_ends_the_wait_and_the_port_then_closes() {
    let listener = CallbackListener::bind().await.expect("bind");
    let redirect = listener.redirect_uri();
    assert!(redirect.starts_with("http://127.0.0.1:") && redirect.ends_with("/callback"));
    let host = authority(&listener);
    let waiting = tokio::spawn(async move {
        match listener.wait("state-good", &copy()).await {
            CallbackOutcome::Code(code) => code.expose().to_string(),
            _ => panic!("expected a code"),
        }
    });

    let refused: [(&str, String, u16); 7] = [
        ("wrong state", get(&host, "/callback?code=c1&state=state-bad", &host), 400),
        ("other path", get(&host, "/other?code=c1&state=state-good", &host), 404),
        ("rebinding host", get(&host, "/callback?code=c1&state=state-good", "evil.test:80"), 400),
        (
            "two hosts",
            format!("GET /callback?code=c1&state=state-good HTTP/1.1\r\nHost: {host}\r\nHost: {host}\r\n\r\n"),
            400,
        ),
        ("repeated key", get(&host, "/callback?code=c1&code=c2&state=state-good", &host), 400),
        ("code and error", get(&host, "/callback?code=c1&error=x&state=state-good", &host), 400),
        (
            "not GET",
            format!("POST /callback?code=c1&state=state-good HTTP/1.1\r\nHost: {host}\r\nContent-Length: 0\r\n\r\n"),
            400,
        ),
    ];
    for (name, request, status) in refused {
        let response = send_raw(&host, &request).await.expect(name);
        assert_eq!(response.status, status, "{name}");
        assert!(!waiting.is_finished(), "{name}: the sign-in keeps waiting");
    }

    let ok = browser_get(&format!("{redirect}?code=c-real&state=state-good"))
        .await
        .expect("callback");
    assert_eq!(ok.status, 200);
    assert_eq!(
        ok.header("Content-Security-Policy"),
        Some("default-src 'none'; style-src 'unsafe-inline'")
    );
    assert_eq!(ok.header("Cache-Control"), Some("no-store"));
    assert_eq!(ok.header("Referrer-Policy"), Some("no-referrer"));
    assert_eq!(ok.header("X-Content-Type-Options"), Some("nosniff"));
    assert!(
        ok.body.contains("Signed in &lt;ok&gt; &amp; done"),
        "{}",
        ok.body
    );
    assert!(
        !ok.body.contains("c-real") && !ok.body.contains("state-good"),
        "{}",
        ok.body
    );
    assert!(!ok.body.contains("<script"), "{}", ok.body);
    assert_eq!(waiting.await.unwrap(), "c-real");

    assert!(
        send_raw(
            &host,
            &get(&host, "/callback?code=c2&state=state-good", &host)
        )
        .await
        .is_err(),
        "a second matching request finds the port closed"
    );
}

#[tokio::test]
async fn a_declined_or_failed_authorization_shows_its_page() {
    for (query, declined) in [("error=access_denied", true), ("error=server_error", false)] {
        let listener = CallbackListener::bind().await.expect("bind");
        let redirect = listener.redirect_uri();
        let waiting = tokio::spawn(async move { listener.wait("s", &copy()).await });
        let page = browser_get(&format!("{redirect}?{query}&state=s"))
            .await
            .unwrap();
        assert_eq!(page.status, 200);
        match (waiting.await.unwrap(), declined) {
            (CallbackOutcome::Declined, true) => assert!(page.body.contains("Sign-in declined")),
            (CallbackOutcome::Failed, false) => assert!(page.body.contains("Sign-in failed")),
            _ => panic!("{query}: wrong outcome"),
        }
    }
}

#[tokio::test]
async fn malformed_and_oversized_headers_do_not_consume_the_sign_in() {
    let listener = CallbackListener::bind().await.unwrap();
    let redirect = listener.redirect_uri();
    let host = authority(&listener);
    let waiting = tokio::spawn(async move { listener.wait("s", &copy()).await });
    let prefix = format!("GET /callback?code=c&state=s HTTP/1.1\r\nHost: {host}\r\nX-Padding: ");
    // Include the final CRLFCRLF in the 8 KiB request-head limit. The last socket read can
    // contain the delimiter and exceed the limit together.
    let oversized = format!("{prefix}{}\r\n\r\n", "x".repeat(8193 - prefix.len() - 4));
    for (name, request) in [
        ("oversized", oversized),
        (
            "invalid version",
            format!("GET /callback?code=c&state=s HTTP/1.invalid\r\nHost: {host}\r\n\r\n"),
        ),
        (
            "fragment",
            get(&host, "/callback?code=c&state=s#ignored", &host),
        ),
        (
            "invalid header",
            format!(
                "GET /callback?code=c&state=s HTTP/1.1\r\nHost: {host}\r\nnot-a-header\r\n\r\n"
            ),
        ),
    ] {
        let response = send_raw(&host, &request).await.unwrap();
        assert_eq!(response.status, 400, "{name}");
        assert!(!waiting.is_finished(), "{name} consumed the sign-in");
    }
    let response = browser_get(&format!("{redirect}?code=valid&state=s"))
        .await
        .unwrap();
    assert_eq!(response.status, 200);
    match waiting.await.unwrap() {
        CallbackOutcome::Code(code) => assert_eq!(code.expose(), "valid"),
        _ => panic!("the valid callback must still complete the sign-in"),
    }
}
