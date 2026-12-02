//! EXT-OPEN-01: the one system launcher only opens https pages on this build's gateway host.
//! Every case runs with `NOEXP_TEST_MODE=1`, where the launcher refuses even a valid gateway
//! page, so no test here ever starts a browser. Each refusal names its reason, which shows the
//! URL check (not the test-mode guard) rejected the bad URLs, before anything is launched.

use drivers::open_https_url;
use kernel::GATEWAY_ORIGIN;

fn gateway_host() -> &'static str {
    GATEWAY_ORIGIN
        .strip_prefix("https://")
        .expect("the build's gateway origin is https")
}

fn test_mode_on() {
    std::env::set_var("NOEXP_TEST_MODE", "1");
}

#[tokio::test]
async fn urls_outside_the_gateway_are_refused_with_acc_117_before_launching() {
    test_mode_on();
    let host = gateway_host();
    let cases = [
        ("file:///etc/passwd".to_string(), "not https"),
        (format!("http://{host}/purchase"), "not https"),
        (
            "https://evil.example/purchase".to_string(),
            "not the gateway host",
        ),
        (
            format!("https://{host}.evil.example/purchase"),
            "not the gateway host",
        ),
        (format!("https://u@{host}/purchase"), "user information"),
        (format!("https://u:p@{host}/purchase"), "user information"),
        (
            format!("https://{host}:8443/purchase"),
            "not the gateway port",
        ),
        ("not a url".to_string(), "not a valid URL"),
    ];
    for (url, reason) in cases {
        let err = open_https_url(&url)
            .await
            .expect_err("a URL outside the gateway must be refused");
        assert_eq!(err.code(), "ACC-117", "{url}: {err}");
        assert!(
            err.to_string().contains(reason),
            "{url}: expected '{reason}' in '{err}'"
        );
    }
}

#[tokio::test]
async fn test_mode_refuses_even_a_gateway_page() {
    test_mode_on();
    let url = format!("{GATEWAY_ORIGIN}/purchase");
    let err = open_https_url(&url)
        .await
        .expect_err("test mode never launches a browser");
    assert_eq!(err.code(), "ACC-117", "{err}");
    assert!(err.to_string().contains("test mode"), "{err}");
}
