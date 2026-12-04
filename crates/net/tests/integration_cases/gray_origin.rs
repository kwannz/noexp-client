//! 职责：`crates/net` 集成测试用例模块 `gray_origin`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! NC-CL-01 / ADR-016: the production model client accepts exactly this build's gateway, derived
//! from the build's compile-time origin. Run for the gray build with
//! `cargo test -p net --features kernel/gray-gateway`. No request leaves the machine: every case
//! stops at the client's own origin check before any connection is made.
use kernel::{GlobalConfig, ModelClient, DEFAULT_GATEWAY_URL, GATEWAY_IS_GRAY};
use net::HttpModelClient;

#[tokio::test]
async fn production_client_takes_its_gateway_from_the_build_origin() {
    let expected_origin = if GATEWAY_IS_GRAY {
        "https://pro.noexp.net"
    } else {
        "https://ai.noexp.net"
    };
    assert_eq!(
        DEFAULT_GATEWAY_URL,
        format!("{expected_origin}/v1"),
        "the cargo feature selects the origin"
    );
    let client = HttpModelClient::production().expect("client");

    // This build's gateway passes the gateway check and stops only at the missing key.
    let own = GlobalConfig {
        api_key: String::new(),
        ..GlobalConfig::default()
    };
    assert_eq!(own.gateway_base_url, DEFAULT_GATEWAY_URL);
    let err = client
        .sync_gateway_models(&own)
        .await
        .expect_err("no key saved");
    assert_eq!(err.code(), "NET-010");
    assert!(err.to_string().contains("Save a gateway API key"), "{err}");

    // The other build's gateway is refused before any request, even with a key.
    let other = if GATEWAY_IS_GRAY {
        "https://ai.noexp.net/v1"
    } else {
        "https://pro.noexp.net/v1"
    };
    let foreign = GlobalConfig {
        gateway_base_url: other.into(),
        api_key: "sk-test-not-sent".into(),
        ..GlobalConfig::default()
    };
    let err = client
        .sync_gateway_models(&foreign)
        .await
        .expect_err("other build's gateway");
    assert_eq!(err.code(), "NET-010");
    assert!(
        err.to_string()
            .contains("requires the configured NOEXP model gateway"),
        "{err}"
    );
}
