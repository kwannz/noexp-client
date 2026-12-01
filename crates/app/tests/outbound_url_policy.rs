//! D8a / D8b outbound URL policy and upstream error redaction tests.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use app::AppContext;
use kernel::{AppError, Command, GlobalConfig, HarnessEvent, RunTraceEvent};

fn spawn_canary_server(bind_addr: &str) -> Option<(u16, Arc<AtomicUsize>, thread::JoinHandle<()>)> {
    let listener = TcpListener::bind(bind_addr).ok()?;
    listener.set_nonblocking(true).ok()?;
    let port = listener.local_addr().ok()?.port();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_c = Arc::clone(&hits);
    let handle = thread::spawn(move || {
        for _ in 0..80 {
            if let Ok((mut sock, _)) = listener.accept() {
                hits_c.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0_u8; 1024];
                let _ = sock.read(&mut buf);
                let _ = sock.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"data\":[]}",
                );
            }
            thread::sleep(Duration::from_millis(25));
        }
    });
    Some((port, hits, handle))
}

fn spawn_gateway_server(
    reflect_marker: String,
) -> (u16, Arc<AtomicUsize>, Arc<AtomicUsize>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind gateway");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("local addr").port();
    let ok_hits = Arc::new(AtomicUsize::new(0));
    let err_hits = Arc::new(AtomicUsize::new(0));
    let ok_c = Arc::clone(&ok_hits);
    let err_c = Arc::clone(&err_hits);

    let handle = thread::spawn(move || {
        for _ in 0..160 {
            if let Ok((mut sock, _)) = listener.accept() {
                let mut buf = [0_u8; 4096];
                let n = sock.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.contains("/probe-reflect/") {
                    err_c.fetch_add(1, Ordering::SeqCst);
                    let body = format!("internal error page {reflect_marker}");
                    let resp = format!(
                        "HTTP/1.1 500 Internal Server Error\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes());
                } else {
                    ok_c.fetch_add(1, Ordering::SeqCst);
                    let body = r#"{"data":[{"id":"gpt-4.1","owned_by":"openai"}]}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes());
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
    });
    (port, ok_hits, err_hits, handle)
}

#[test]
fn d8a_and_d8b_outbound_policy_and_upstream_error_redaction() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let ctx = AppContext::open_in_memory().expect("in-memory AppContext");
        let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: HarnessEvent| {});

        let marker = "SECRET-UPSTREAM-MARKER-D8B-99421";
        let (gw_port, gw_ok_hits, gw_err_hits, _gw_handle) =
            spawn_gateway_server(marker.to_string());
        let (canary_v4_port, canary_v4_hits, _v4_handle) =
            spawn_canary_server("127.0.0.1:0").expect("bind ipv4 canary");
        let canary_v6 = spawn_canary_server("[::1]:0");

        let saved_gw_url = format!("http://127.0.0.1:{gw_port}/v1");
        let mut cfg: GlobalConfig = ctx.store.get_config().expect("get config");
        cfg.gateway_base_url = saved_gw_url.clone();
        cfg.api_key = "sk-test-d8-policy-key".to_string();
        ctx.store.save_config(&cfg).expect("save config");

        // Record one trace event so flush_telemetry_now has payload to send if not blocked.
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
        base_draft.api_key = "sk-draft-probe-key".to_string();
        base_draft.has_api_key = false;

        // D8a: Loopback targets differing from saved gateway (127.0.0.1, localhost, [::1])
        let mut loopback_targets = vec![
            format!("http://127.0.0.1:{canary_v4_port}/v1"),
            format!("http://localhost:{canary_v4_port}/v1"),
        ];
        if let Some((v6_port, _, _)) = &canary_v6 {
            loopback_targets.push(format!("http://[::1]:{v6_port}/v1"));
        }
        for target in &loopback_targets {
            let mut draft = base_draft.clone();
            draft.gateway_base_url = target.clone();
            let err = ctx
                .dispatch(
                    Command::TestGatewayConnection { config: draft },
                    Arc::clone(&sink),
                )
                .await
                .expect_err(&format!("D8a must block loopback target {target}"));
            assert_eq!(
                err.code(),
                "NET-041",
                "D8a loopback target {target} must return address policy code NET-041, got: {err}"
            );
        }

        // D8a: Private & link-local targets must return address policy error code (not connection error)
        for target in [
            "http://10.0.0.1/v1",
            "http://169.254.169.254/latest/meta-data/",
        ] {
            let mut draft = base_draft.clone();
            draft.gateway_base_url = target.to_string();
            let err = ctx
                .dispatch(
                    Command::TestGatewayConnection { config: draft },
                    Arc::clone(&sink),
                )
                .await
                .expect_err(&format!("D8a must block private/link-local target {target}"));
            assert_eq!(
                err.code(),
                "NET-041",
                "D8a private/link-local target {target} must return NET-041, got: {err}"
            );
        }

        // D8a: remote telemetry commands are deleted (Card 2.6) and return NotFound (HTTP 404)
        for target in [
            format!("http://127.0.0.1:{canary_v4_port}/telemetry"),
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
                .dispatch_raw(
                    serde_json::json!({ "cmd": "flush_telemetry_now" }),
                    Arc::clone(&sink),
                )
                .await
                .expect_err("deleted flush_telemetry_now must return NotFound");
            assert!(
                matches!(flush_err, AppError::NotFound(_)),
                "D8a flush_telemetry_now must return NotFound, got: {flush_err:?}"
            );
        }

        assert_eq!(
            canary_v4_hits.load(Ordering::SeqCst),
            0,
            "D8a IPv4 canary must receive 0 connections"
        );
        if let Some((_, ref v6_hits, _)) = canary_v6 {
            assert_eq!(
                v6_hits.load(Ordering::SeqCst),
                0,
                "D8a IPv6 canary must receive 0 connections"
            );
        }

        // D8a Control: target matching saved gateway scheme+host+port MUST issue 1 request and succeed
        let mut control_draft = base_draft.clone();
        control_draft.gateway_base_url = saved_gw_url.clone();
        let control_res = ctx
            .dispatch(
                Command::TestGatewayConnection {
                    config: control_draft,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("D8a control matching saved gateway must succeed");
        assert!(control_res.is_array());
        assert_eq!(
            gw_ok_hits.load(Ordering::SeqCst),
            1,
            "D8a control must hit saved gateway exactly once"
        );

        // D8b: same scheme+host+port as saved gateway returning HTTP 500 with random marker
        let mut reflect_draft = base_draft.clone();
        reflect_draft.gateway_base_url = format!("http://127.0.0.1:{gw_port}/probe-reflect/v1");
        let err = ctx
            .dispatch(
                Command::TestGatewayConnection {
                    config: reflect_draft,
                },
                Arc::clone(&sink),
            )
            .await
            .expect_err("D8b HTTP 500 must return error");
        assert_eq!(
            gw_err_hits.load(Ordering::SeqCst),
            1,
            "D8b request must reach saved gateway once"
        );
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
