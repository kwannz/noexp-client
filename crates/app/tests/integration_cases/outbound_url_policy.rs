//! 职责：`crates/app` 集成测试用例模块 `outbound_url_policy`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! D8a / D8b outbound gateway policy and upstream error redaction tests.
//!
//! The application talks to exactly one model gateway (NOEXP). A gateway connection test with
//! any other draft URL must be refused before a request leaves the process, and an HTTP error
//! from the real gateway must be reported by status code without echoing the upstream body.

use std::sync::Arc;

use crate::responses;
use crate::support;

use app::AppContext;
use app::Command;
use kernel::{
    AppError, GlobalConfig, RunEvent, RunTraceEvent, DEFAULT_GATEWAY_URL, DEFAULT_MODEL_ID,
};
use tokio::net::TcpListener;

async fn refused(ctx: &AppContext, base: &GlobalConfig, target: &str) -> AppError {
    let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});
    let mut draft = base.clone();
    draft.gateway_base_url = target.to_owned();
    ctx.dispatch(
        Command::TestGatewayConnection {
            config: draft,
            provider_id: None,
        },
        sink,
    )
    .await
    .expect_err(&format!("D8a must refuse draft gateway {target}"))
}

#[test]
fn d8a_and_d8b_outbound_policy_and_upstream_error_redaction() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let dir = tempfile::tempdir().expect("tempdir");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind gateway");
        let address = listener.local_addr().expect("gateway address");
        let marker = "SECRET-UPSTREAM-MARKER-D8B-99421";
        let directory = responses::directory(&[DEFAULT_MODEL_ID]);
        let (gw_requests, gateway) = responses::queued(listener, vec![
            responses::Reply { status: "200 OK", mime: "application/json", body: directory },
            responses::Reply { status: "500 Internal Server Error", mime: "text/plain", body: format!("internal error page {marker}") },
        ]);
        let gw_hits = || gw_requests.lock().expect("gateway requests").len();
        let ctx = support::context(dir.path(), address, "sk-test-d8-policy-key");
        let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});

        // Record one trace event so a telemetry flush would have a payload if it still existed.
        ctx.store
            .append_run_trace(&RunTraceEvent {
                run_id: "run-d8a".to_string(),
                parent_run_id: None,
                conversation_id: "conv-d8a".to_string(),
                seq: 1,
                ts: "2026-12-01T00:00:00Z".to_string(),
                phase: "failed".to_string(),
                turn: 1,
                attempt: 1,
                step: 1,
                role: Some("assistant".to_string()),
                event: "run_failed".to_string(),
                error_code: Some("NET-001".to_string()),
                summary: "d8a probe trace".to_string(),
            })
            .expect("insert run trace");

        let mut base_draft = ctx.get_config().expect("sanitized config");
        assert_eq!(base_draft.gateway_base_url, DEFAULT_GATEWAY_URL);
        base_draft.api_key = "sk-draft-probe-key".to_string();
        base_draft.has_api_key = false;

        // D8a: loopback, private and link-local drafts (including the test gateway's own address)
        // are refused with the single-gateway policy code and never reach the gateway.
        for target in [
            format!("http://{address}/v1"),
            format!("http://localhost:{}/v1", address.port()),
            format!("http://[::1]:{}/v1", address.port()),
            "http://10.0.0.1/v1".to_string(),
            "http://169.254.169.254/latest/meta-data/".to_string(),
        ] {
            let err = refused(&ctx, &base_draft, &target).await;
            assert_eq!(err.code(), "NET-010", "D8a draft {target} must be refused with NET-010, got: {err}");
        }
        assert_eq!(gw_hits(), 0, "D8a refused drafts must not send any request");

        // D8a: remote telemetry commands are deleted (Card 2.6) and return NotFound (HTTP 404)
        for target in [
            format!("http://{address}/telemetry"),
            "http://10.0.0.1/telemetry".to_string(),
            "http://169.254.169.254/telemetry".to_string(),
        ] {
            let save_err = ctx
                .dispatch_raw(
                    serde_json::json!({
                        "cmd": "save_telemetry_config",
                        "args": { "config": { "mode": "stats", "endpoint": target, "updatedAt": "" } }
                    }),
                    Arc::clone(&sink), true,
                )
                .await
                .expect_err("deleted save_telemetry_config must return NotFound");
            assert!(
                matches!(save_err, AppError::NotFound(_)),
                "D8a save_telemetry_config must return NotFound, got: {save_err:?}"
            );
            let flush_err = ctx
                .dispatch_raw(serde_json::json!({ "cmd": "flush_telemetry_now" }), Arc::clone(&sink), true)
                .await
                .expect_err("deleted flush_telemetry_now must return NotFound");
            assert!(
                matches!(flush_err, AppError::NotFound(_)),
                "D8a flush_telemetry_now must return NotFound, got: {flush_err:?}"
            );
        }
        assert_eq!(gw_hits(), 0, "deleted telemetry commands must not send any request");

        // D8a control: the NOEXP gateway draft issues exactly one directory request and succeeds.
        let mut control_draft = base_draft.clone();
        control_draft.gateway_base_url = DEFAULT_GATEWAY_URL.to_string();
        let control_res = ctx
            .dispatch(Command::TestGatewayConnection { config: control_draft.clone(), provider_id: None }, Arc::clone(&sink))
            .await
            .expect("D8a control with the NOEXP gateway must succeed");
        assert_eq!(control_res[0]["id"], DEFAULT_MODEL_ID, "control must report the directory model: {control_res}");
        assert_eq!(gw_hits(), 1, "D8a control must hit the gateway exactly once");
        assert_eq!(gw_requests.lock().expect("gateway requests")[0].line, "GET /v1/models HTTP/1.1");

        // D8b: the gateway answers HTTP 500 with a marker in its body.
        let err = ctx
            .dispatch(Command::TestGatewayConnection { config: control_draft, provider_id: None }, Arc::clone(&sink))
            .await
            .expect_err("D8b HTTP 500 must return error");
        assert_eq!(gw_hits(), 2, "D8b request must reach the gateway once");
        let payload = err.to_payload();
        assert_eq!(
            payload.code, "NET-012",
            "D8b must return our coded gateway status error NET-012, got: {payload:?}"
        );
        assert!(
            payload.message.contains("500") || payload.detail.contains("500"),
            "D8b must include HTTP 500 status code, got: {payload:?}"
        );
        assert!(
            !payload.message.contains(marker) && !payload.detail.contains(marker),
            "D8b MUST NOT echo upstream error body marker back to client, got: {payload:?}"
        );
        assert_eq!(gw_requests.lock().expect("gateway requests")[1].line, "GET /v1/models HTTP/1.1");
        gateway.await.expect("serve both directory replies");
    });
}

#[test]
fn named_hosts_other_than_noexp_are_refused_before_any_request() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let dir = tempfile::tempdir().expect("tempdir");
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind gateway");
        let address = listener.local_addr().expect("gateway address");
        // One queued reply keeps the gateway listening, so a leaked request would be counted.
        let directory = responses::directory(&[DEFAULT_MODEL_ID]);
        let (gw_requests, gateway) = responses::queued(
            listener,
            vec![responses::Reply {
                status: "200 OK",
                mime: "application/json",
                body: directory,
            }],
        );
        let gw_hits = || gw_requests.lock().expect("gateway requests").len();
        let ctx = support::context(dir.path(), address, "sk-test-dns-policy");

        let mut draft = ctx.get_config().expect("get config");
        draft.api_key = "sk-test-dns-policy".to_string();
        draft.has_api_key = false;

        for target in [
            format!("http://localhost:{}/v1", address.port()),
            format!("http://loopback.policy.test:{}/v1", address.port()),
            "http://private.policy.test/v1".to_string(),
            "http://lan.policy.test/v1".to_string(),
            "http://linklocal.policy.test/latest/meta-data/".to_string(),
            "http://metadata.google.internal/computeMetadata/v1/".to_string(),
        ] {
            let err = refused(&ctx, &draft, &target).await;
            assert_eq!(
                err.code(),
                "NET-010",
                "named host {target} must be refused with NET-010, got: {err}"
            );
        }
        assert_eq!(
            gw_hits(),
            0,
            "refused named hosts must not send any request"
        );
        assert!(
            !gateway.is_finished(),
            "the gateway was still listening for any leaked request"
        );
        gateway.abort();
    });
}
