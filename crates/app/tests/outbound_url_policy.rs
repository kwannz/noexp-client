//! D8a / D8b outbound URL policy and upstream error redaction tests.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use app::AppContext;
use kernel::{AppError, Command, GlobalConfig, RunEvent, RunTraceEvent};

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
        let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});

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

fn spawn_local_dns_server(
    records: Vec<(&'static str, std::net::IpAddr)>,
) -> (
    std::net::SocketAddr,
    Arc<AtomicUsize>,
    Arc<std::sync::atomic::AtomicBool>,
    thread::JoinHandle<()>,
) {
    use std::net::UdpSocket;

    let socket = UdpSocket::bind("127.0.0.1:0").expect("bind local DNS udp");
    socket
        .set_read_timeout(Some(Duration::from_millis(50)))
        .expect("set read timeout");
    let addr = socket.local_addr().expect("dns addr");
    let queries = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let queries_c = Arc::clone(&queries);
    let stop_c = Arc::clone(&stop);

    let handle = thread::spawn(move || {
        let mut buf = [0u8; 512];
        while !stop_c.load(Ordering::SeqCst) {
            let Ok((len, peer)) = socket.recv_from(&mut buf) else {
                continue;
            };
            if len < 12 {
                continue;
            }
            queries_c.fetch_add(1, Ordering::SeqCst);
            // Parse single DNS question name
            let mut pos = 12usize;
            let mut labels = Vec::new();
            while pos < len && buf[pos] != 0 {
                let l = buf[pos] as usize;
                pos += 1;
                if pos + l > len {
                    break;
                }
                labels.push(String::from_utf8_lossy(&buf[pos..pos + l]).to_ascii_lowercase());
                pos += l;
            }
            if pos + 5 > len {
                continue;
            }
            let qend = pos + 5;
            let qtype = u16::from_be_bytes([buf[pos + 1], buf[pos + 2]]);
            let qname = labels.join(".");

            let mut matching: Vec<std::net::IpAddr> = Vec::new();
            for (name, ip) in &records {
                if *name == qname {
                    match (qtype, ip) {
                        (1, std::net::IpAddr::V4(_)) | (28, std::net::IpAddr::V6(_)) => {
                            matching.push(*ip);
                        }
                        _ => {}
                    }
                }
            }

            let mut resp = Vec::with_capacity(128);
            resp.extend_from_slice(&buf[0..2]); // ID
            resp.extend_from_slice(&[0x81, 0x80]); // Standard response, no error
            resp.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT
            resp.extend_from_slice(&(matching.len() as u16).to_be_bytes()); // ANCOUNT
            resp.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT
            resp.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT
            resp.extend_from_slice(&buf[12..qend]); // Question section

            for ip in matching {
                resp.extend_from_slice(&[0xc0, 0x0c]); // Name pointer to offset 12
                match ip {
                    std::net::IpAddr::V4(v4) => {
                        resp.extend_from_slice(&1u16.to_be_bytes()); // TYPE A
                        resp.extend_from_slice(&1u16.to_be_bytes()); // CLASS IN
                        resp.extend_from_slice(&60u32.to_be_bytes()); // TTL
                        resp.extend_from_slice(&4u16.to_be_bytes()); // RDLENGTH
                        resp.extend_from_slice(&v4.octets());
                    }
                    std::net::IpAddr::V6(v6) => {
                        resp.extend_from_slice(&28u16.to_be_bytes()); // TYPE AAAA
                        resp.extend_from_slice(&1u16.to_be_bytes()); // CLASS IN
                        resp.extend_from_slice(&60u32.to_be_bytes()); // TTL
                        resp.extend_from_slice(&16u16.to_be_bytes()); // RDLENGTH
                        resp.extend_from_slice(&v6.octets());
                    }
                }
            }
            let _ = socket.send_to(&resp, peer);
        }
    });

    (addr, queries, stop, handle)
}

#[test]
fn dns_resolved_blocked_ips_return_net041_without_connecting_canary() {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    struct EnvGuard {
        prev: Option<String>,
    }
    impl Drop for EnvGuard {
        fn drop(&mut self) {
            match &self.prev {
                Some(v) => std::env::set_var("NOEXP_DNS_SERVER", v),
                None => std::env::remove_var("NOEXP_DNS_SERVER"),
            }
        }
    }

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let (dns_addr, dns_queries, dns_stop, dns_handle) = spawn_local_dns_server(vec![
            ("loopback.policy.test", IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))),
            ("private.policy.test", IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))),
            ("lan.policy.test", IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10))),
            ("linklocal.policy.test", IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254))),
            ("ipv6loop.policy.test", IpAddr::V6(Ipv6Addr::LOCALHOST)),
        ]);

        let _env = EnvGuard {
            prev: std::env::var("NOEXP_DNS_SERVER").ok(),
        };
        std::env::set_var("NOEXP_DNS_SERVER", dns_addr.to_string());

        let ctx = AppContext::open_in_memory().expect("in-memory AppContext");
        let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});
        let (canary_port, canary_hits, _canary_handle) =
            spawn_canary_server("127.0.0.1:0").expect("bind canary");

        let mut draft = ctx.get_config().expect("get config");
        draft.api_key = "sk-test-dns-policy".to_string();
        draft.has_api_key = false;

        for target in [
            format!("http://loopback.policy.test:{canary_port}/v1"),
            "http://private.policy.test/v1".to_string(),
            "http://lan.policy.test/v1".to_string(),
            "http://linklocal.policy.test/latest/meta-data/".to_string(),
            format!("http://ipv6loop.policy.test:{canary_port}/v1"),
        ] {
            let mut d = draft.clone();
            d.gateway_base_url = target.clone();
            let err = ctx
                .dispatch(Command::TestGatewayConnection { config: d }, Arc::clone(&sink))
                .await
                .expect_err(&format!("DNS-resolved blocked target {target} must be rejected"));
            assert_eq!(
                err.code(),
                "NET-041",
                "DNS-resolved blocked target {target} must return NET-041, got: {err}"
            );
        }

        assert_eq!(
            canary_hits.load(Ordering::SeqCst),
            0,
            "canary server must receive 0 connections for DNS-blocked domain"
        );
        assert!(
            dns_queries.load(Ordering::SeqCst) >= 5,
            "local DNS server must have been queried for all test domains"
        );

        dns_stop.store(true, Ordering::SeqCst);
        let _ = dns_handle.join();
    });
}
