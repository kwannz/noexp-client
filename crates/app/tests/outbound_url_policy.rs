//! D8a / D8b outbound gateway policy and upstream error redaction tests.
//!
//! The application talks to exactly one model gateway (NOEXP). A gateway connection test with
//! any other draft URL must be refused before a request leaves the process, and an HTTP error
//! from the real gateway must be reported by status code without echoing the upstream body.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

mod support;
#[path = "../../../tests/support/responses.rs"]
mod responses;

use app::AppContext;
use kernel::{AppError, Command, GlobalConfig, RunEvent, RunTraceEvent, DEFAULT_GATEWAY_URL, DEFAULT_MODEL_ID};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpListener;

/// A loopback model directory that answers each `GET /v1/models` with the next queued reply and
/// counts every request it receives.
fn spawn_directory(
    listener: TcpListener,
    replies: Vec<(&'static str, &'static str, String)>,
) -> (Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>) {
    let hits = Arc::new(AtomicUsize::new(0));
    let lines = Arc::new(Mutex::new(Vec::new()));
    let (hits_c, lines_c) = (Arc::clone(&hits), Arc::clone(&lines));
    tokio::spawn(async move {
        for (status, mime, body) in replies {
            let (socket, _) = listener.accept().await.expect("accept directory request");
            let mut reader = BufReader::new(socket);
            let mut line = String::new();
            reader.read_line(&mut line).await.expect("request line");
            lines_c.lock().expect("request lines").push(line.trim_end().to_owned());
            let mut header = String::new();
            while header != "\r\n" {
                header.clear();
                assert_ne!(reader.read_line(&mut header).await.expect("header"), 0, "truncated headers");
            }
            hits_c.fetch_add(1, Ordering::SeqCst);
            responses::reply(reader.into_inner(), status, mime, &body).await;
        }
    });
    (hits, lines)
}

async fn refused(ctx: &AppContext, base: &GlobalConfig, target: &str) -> AppError {
    let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});
    let mut draft = base.clone();
    draft.gateway_base_url = target.to_owned();
    ctx.dispatch(Command::TestGatewayConnection { config: draft }, sink)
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
        let directory = format!(r#"{{"data":[{{"id":"{DEFAULT_MODEL_ID}","owned_by":"noexp"}}]}}"#);
        let (gw_hits, gw_lines) = spawn_directory(listener, vec![
            ("200 OK", "application/json", directory),
            ("500 Internal Server Error", "text/plain", format!("internal error page {marker}")),
        ]);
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
        assert_eq!(gw_hits.load(Ordering::SeqCst), 0, "D8a refused drafts must not send any request");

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
                    Arc::clone(&sink),
                )
                .await
                .expect_err("deleted save_telemetry_config must return NotFound");
            assert!(
                matches!(save_err, AppError::NotFound(_)),
                "D8a save_telemetry_config must return NotFound, got: {save_err:?}"
            );
            let flush_err = ctx
                .dispatch_raw(serde_json::json!({ "cmd": "flush_telemetry_now" }), Arc::clone(&sink))
                .await
                .expect_err("deleted flush_telemetry_now must return NotFound");
            assert!(
                matches!(flush_err, AppError::NotFound(_)),
                "D8a flush_telemetry_now must return NotFound, got: {flush_err:?}"
            );
        }
        assert_eq!(gw_hits.load(Ordering::SeqCst), 0, "deleted telemetry commands must not send any request");

        // D8a control: the NOEXP gateway draft issues exactly one directory request and succeeds.
        let mut control_draft = base_draft.clone();
        control_draft.gateway_base_url = DEFAULT_GATEWAY_URL.to_string();
        let control_res = ctx
            .dispatch(Command::TestGatewayConnection { config: control_draft.clone() }, Arc::clone(&sink))
            .await
            .expect("D8a control with the NOEXP gateway must succeed");
        assert_eq!(control_res[0]["id"], DEFAULT_MODEL_ID, "control must report the directory model: {control_res}");
        assert_eq!(gw_hits.load(Ordering::SeqCst), 1, "D8a control must hit the gateway exactly once");
        assert_eq!(gw_lines.lock().expect("lines")[0], "GET /v1/models HTTP/1.1");

        // D8b: the gateway answers HTTP 500 with a marker in its body.
        let err = ctx
            .dispatch(Command::TestGatewayConnection { config: control_draft }, Arc::clone(&sink))
            .await
            .expect_err("D8b HTTP 500 must return error");
        assert_eq!(gw_hits.load(Ordering::SeqCst), 2, "D8b request must reach the gateway once");
        let payload = err.to_payload();
        assert_eq!(
            payload.code, "NET-011",
            "D8b must return our coded gateway status error NET-011, got: {payload:?}"
        );
        assert!(
            payload.message.contains("500") || payload.detail.contains("500"),
            "D8b must include HTTP 500 status code, got: {payload:?}"
        );
        assert!(
            !payload.message.contains(marker) && !payload.detail.contains(marker),
            "D8b MUST NOT echo upstream error body marker back to client, got: {payload:?}"
        );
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
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind gateway");
        let address = listener.local_addr().expect("gateway address");
        let (gw_hits, _) = spawn_directory(listener, Vec::new());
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
            assert_eq!(err.code(), "NET-010", "named host {target} must be refused with NET-010, got: {err}");
        }
        assert_eq!(gw_hits.load(Ordering::SeqCst), 0, "refused named hosts must not send any request");
    });
}
