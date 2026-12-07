use super::*;

#[tokio::test]
async fn generation_requires_terra_from_the_current_key_directory() {
    let routes = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&routes);
    let (port, stop) = spawn_mock_http_server(false, move |request, mut socket| {
        let log = Arc::clone(&log);
        async move {
            log.lock().expect("request log").push(request.path.clone());
            match request.path.as_str() {
                "/v1/models" => {
                    write_response(
                        &mut socket,
                        "200 OK",
                        "application/json",
                        &gateway::directory(&["other"]),
                    )
                    .await
                }
                "/v1/responses" => {
                    write_response(
                        &mut socket,
                        "200 OK",
                        "application/json",
                        r#"{"id":"unexpected","status":"completed","output":[]}"#,
                    )
                    .await
                }
                _ => write_response(&mut socket, "404 Not Found", "application/json", "{}").await,
            }
        }
    })
    .await;
    let client =
        HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("test gateway");
    let config = GlobalConfig {
        gateway_transport: kernel::GatewayTransport::Http,
        ..GlobalConfig::default()
    };
    let (_live, mut cancel) = watch::channel(false);
    let error = client
        .stream_turn(
            ModelStreamRequest::auxiliary(&config, "", "summarize"),
            &mut cancel,
            &|_, _| {},
        )
        .await
        .expect_err("Terra absent from the real directory must reject this generation");
    assert_eq!(error.error.code(), "NET-100");
    assert_eq!(*routes.lock().expect("request log"), ["/v1/models"]);
    stop.send(()).expect("stop gateway");
}

#[tokio::test]
async fn cold_concurrent_calls_share_a_check_and_a_changed_key_gets_its_own_verdict() {
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let capture = Arc::clone(&recorded);
    let (port, stop) = spawn_mock_http_server(false, move |req, mut socket| {
        let capture = Arc::clone(&capture);
        async move {
            let alternate = req
                .headers
                .get("authorization")
                .is_some_and(|h| h == "Bearer second-fixture");
            capture
                .lock()
                .expect("routes")
                .push((req.path.clone(), alternate));
            let reply = if req.path == "/v1/models" {
                gateway::directory(if alternate { &[] } else { &[TERRA] })
            } else {
                r#"{"id":"one","status":"completed","output":[]}"#.to_string()
            };
            write_response(&mut socket, "200 OK", "application/json", &reply).await;
        }
    })
    .await;
    let client =
        HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("test gateway");
    let config = GlobalConfig {
        gateway_transport: kernel::GatewayTransport::Http,
        api_key: "first-fixture".into(),
        ..GlobalConfig::default()
    };
    let (_keep, mut c1) = watch::channel(false);
    let mut c2 = c1.clone();
    let (first, second) = tokio::join!(
        client.stream_turn(request(&config, &[], &[]), &mut c1, &|_, _| {}),
        client.stream_turn(request(&config, &[], &[]), &mut c2, &|_, _| {}),
    );
    first.expect("first generation");
    second.expect("second generation");
    let metadata = client
        .model_spec(&config, TERRA, false)
        .await
        .expect("confirmed model");
    // The real directory carries no window; NOEXP publishes Terra's.
    assert!(!metadata.is_estimated);
    assert_eq!(metadata.context_window, Some(1_050_000));
    let alternate = GlobalConfig {
        api_key: "second-fixture".into(),
        ..config
    };
    let error = client
        .stream_turn(request(&alternate, &[], &[]), &mut c1, &|_, _| {})
        .await
        .expect_err("separate key");
    assert_eq!(error.error.code(), "NET-099");
    let seen = recorded.lock().expect("routes");
    assert_eq!(
        seen.as_slice(),
        [
            ("/v1/models".into(), false),
            ("/v1/responses".into(), false),
            ("/v1/responses".into(), false),
            ("/v1/models".into(), true)
        ]
    );
    stop.send(()).expect("stop");
}

#[tokio::test]
async fn first_generation_charges_the_real_directory_wait_to_its_first_byte_budget() {
    let (port, stop) = spawn_mock_http_server(false, |req, mut socket| async move {
        let (delay, body) = match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/v1/models") => (480, gateway::directory(&[TERRA])),
            ("POST", "/v1/responses") => (210, r#"{"id":"result","status":"completed","output":[]}"#.to_string()),
            other => panic!("unexpected request {other:?}"),
        };
        tokio::time::sleep(Duration::from_millis(delay)).await;
        let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len());
        // The first response socket closes when the shared deadline expires.
        let _ = tokio::io::AsyncWriteExt::write_all(&mut socket,response.as_bytes()).await;
    }).await;
    let mut client =
        HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("loopback");
    client.first_byte_timeout = Duration::from_millis(600);
    let config = GlobalConfig {
        gateway_transport: kernel::GatewayTransport::Http,
        ..GlobalConfig::default()
    };
    let started = std::time::Instant::now();
    client
        .model_spec(&config, TERRA, false)
        .await
        .expect("real directory row");
    let first = ModelStreamRequest {
        directory_wait: started.elapsed(),
        ..request(&config, &[], &[])
    };
    let (_keep, mut cancel) = watch::channel(false);
    let err = client
        .stream_turn(first, &mut cancel, &|_, _| {})
        .await
        .expect_err("directory and stream share the first byte budget");
    assert!(!err.retryable);
    assert!(
        matches!(&err.error, kernel::AppError::Gateway(message) if message.contains("first-byte timeout")),
        "{:?}",
        err.error
    );
    client
        .stream_turn(request(&config, &[], &[]), &mut cancel, &|_, _| {})
        .await
        .expect("warm turn has its complete budget");
    stop.send(()).expect("stop gateway");
}

#[tokio::test]
async fn user_can_cancel_while_the_model_directory_is_pending() {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback");
    let client =
        HttpModelClient::for_loopback(listener.local_addr().expect("address")).expect("transport");
    let (seen, request_seen) = tokio::sync::oneshot::channel();
    let (cancel, mut receiver) = watch::channel(false);
    let serve = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("directory connection");
        let req = http::read_http_request(&mut socket)
            .await
            .expect("directory request");
        assert_eq!(
            (req.method.as_str(), req.path.as_str()),
            ("GET", "/v1/models")
        );
        seen.send(()).expect("signal request");
        let mut byte = [0];
        use tokio::io::AsyncReadExt;
        assert_eq!(
            socket
                .read(&mut byte)
                .await
                .expect("directory closed after cancellation"),
            0
        );
    });
    let cancellation = tokio::spawn(async move {
        request_seen.await.expect("directory at peer");
        cancel.send(true).expect("cancel pending generation");
    });
    let config = GlobalConfig {
        gateway_transport: kernel::GatewayTransport::Http,
        ..GlobalConfig::default()
    };
    let output = tokio::time::timeout(
        Duration::from_secs(2),
        client.stream_turn(request(&config, &[], &[]), &mut receiver, &|_, _| {}),
    )
    .await
    .expect("prompt cancellation")
    .expect("cancelled outcome");
    assert!(output.cancelled);
    cancellation.await.expect("user action");
    tokio::time::timeout(Duration::from_secs(2), serve)
        .await
        .expect("socket closed")
        .expect("peer");
}

#[tokio::test]
async fn generation_sends_the_requested_directory_model_and_rejects_an_unlisted_one() {
    let bodies = Arc::new(Mutex::new(Vec::<Value>::new()));
    let log = Arc::clone(&bodies);
    let (port, stop) = spawn_mock_http_server(false, move |request, mut socket| {
        let log = Arc::clone(&log);
        async move {
            match request.path.as_str() {
                "/v1/models" => {
                    let directory = r#"{"data":[{"id":"gpt-6.1-terra"},{"id":"gpt-6-luna"}]}"#;
                    write_response(&mut socket, "200 OK", "application/json", directory).await
                }
                "/v1/responses" => {
                    log.lock()
                        .expect("body log")
                        .push(serde_json::from_str(&request.body).expect("request JSON"));
                    let done = r#"{"id":"resp_luna","status":"completed","output":[]}"#;
                    write_response(&mut socket, "200 OK", "application/json", done).await
                }
                _ => write_response(&mut socket, "404 Not Found", "application/json", "{}").await,
            }
        }
    })
    .await;
    let client =
        HttpModelClient::for_loopback(([127, 0, 0, 1], port).into()).expect("test gateway");
    let config = GlobalConfig {
        gateway_transport: kernel::GatewayTransport::Http,
        ..GlobalConfig::default()
    };
    let input = [json!({"role":"user","content":[{"type":"input_text","text":"hi"}]})];
    let (_live, mut cancel) = watch::channel(false);
    client
        .stream_turn(
            ModelStreamRequest {
                model: "gpt-6-luna",
                ..request(&config, &input, &[])
            },
            &mut cancel,
            &|_, _| {},
        )
        .await
        .expect("listed model generates");
    let error = client
        .stream_turn(
            ModelStreamRequest {
                model: "gpt-6-astra",
                ..request(&config, &input, &[])
            },
            &mut cancel,
            &|_, _| {},
        )
        .await
        .expect_err("a model absent from the directory must not be requested");
    assert_eq!(error.error.code(), "NET-100");
    let sent: Vec<String> = bodies
        .lock()
        .expect("body log")
        .iter()
        .map(|body| body["model"].as_str().expect("model").to_owned())
        .collect();
    assert_eq!(sent, ["gpt-6-luna"]);
    stop.send(()).expect("stop gateway");
}
