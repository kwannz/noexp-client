//! GW-01: actual directory availability and metadata remain distinct from fixed product support.
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use kernel::{Command, ModelSpec, RunEvent, DEFAULT_MODEL_ID};
mod support;

#[derive(Clone)]
enum ModelsScript {
    OkJson(String),
    Status(u16, String),
}

async fn spawn_dynamic_models_gateway(
    script: Arc<Mutex<ModelsScript>>,
) -> (u16, oneshot::Sender<()>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind dynamic models gateway");
    let port = listener.local_addr().expect("local_addr").port();
    let (tx, mut rx) = oneshot::channel::<()>();

    let task = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut rx => break,
                accepted = listener.accept() => {
                    let Ok((mut stream, _)) = accepted else { break; };
                    let script = Arc::clone(&script);
                    tokio::spawn(async move {
                        let mut buf = vec![0u8; 8192];
                        let length = stream.read(&mut buf).await.expect("read actual model request");
                        let request = String::from_utf8_lossy(&buf[..length]);
                        assert!(request.starts_with("GET /v1/models HTTP/1.1\r\n"));
                        assert!(request.to_ascii_lowercase().contains("authorization: bearer local-fixture-only"));
                        let current = script.lock().unwrap().clone();
                        let (status_line, content_type, body) = match current {
                            ModelsScript::OkJson(json) => ("200 OK", "application/json", json),
                            ModelsScript::Status(code, text) => {
                                let line = match code {
                                    500 => "500 Internal Server Error",
                                    401 => "401 Unauthorized",
                                    _ => "502 Bad Gateway",
                                };
                                (line, "text/plain", text)
                            }
                        };
                        let resp = format!(
                            "HTTP/1.1 {status_line}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes()).await;
                    });
                }
            }
        }
    });

    (port, tx, task)
}

#[test]
fn model_directory_lists_every_reported_model_with_terra_first_and_current_metadata() {
    tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime").block_on(async {
    let dir = tempfile::tempdir().expect("isolated application");
    let script = Arc::new(Mutex::new(ModelsScript::OkJson(
        r#"{"data":[{"id":"gpt-6-luna","context_window":32000,"output_price_per_1k":0},{"id":"gpt-6.1-terra","context_window":64000},{"id":"gpt-6.2-astra"}]}"#.into(),
    )));
    let (port, shutdown, server) = spawn_dynamic_models_gateway(Arc::clone(&script)).await;
    let ctx = app::AppContext::open_with_secret_mode(dir.path().join("unconfigured.db"), app::SecretBackendMode::File).expect("unconfigured application");
    let sink: Arc<dyn kernel::EventSink> = Arc::new(|_event: RunEvent| {});
    let unconfigured: Vec<ModelSpec> = serde_json::from_value(ctx.dispatch(Command::ListModels, sink.clone())
        .await.expect("unconfigured list")).expect("model list");
    assert!(unconfigured.is_empty());
    assert_eq!(ctx.dispatch(Command::SyncGatewayModels, sink.clone()).await
        .expect_err("explicit synchronization requires a key").code(), "NET-010");
    drop(ctx);
    let ctx = support::context(dir.path(), ([127, 0, 0, 1], port).into(), "local-fixture-only");

    for command in [Command::ListModels, Command::SyncGatewayModels] {
        let models: Vec<ModelSpec> = serde_json::from_value(ctx.dispatch(command, sink.clone())
            .await.expect("actual directory response")).expect("models");
        let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
        assert_eq!(ids, [DEFAULT_MODEL_ID, "gpt-6-luna", "gpt-6.2-astra"]);
        assert_eq!(models[1].context_window, Some(32000));
        assert_eq!(models[1].output_price_per_1k, Some(0.0));
        assert_eq!(models[2].context_window, None);
        assert!(models[2].is_estimated);
        assert_eq!(models[0].context_window, Some(64000));
        assert!(!models[0].is_estimated);
        assert_eq!(models[0].input_price_per_1k, None);
        assert_eq!(models[0].output_price_per_1k, None);
        assert_eq!(models[0].billing_multiplier, None);
    }

    *script.lock().expect("script") = ModelsScript::OkJson(
        r#"{"data":[{"id":"gpt-6.1-terra","context_window":96000,"input_price_per_1k":0.003,"output_price_per_1k":0.009,"billing_multiplier":1.2}]}"#.into());
    let updated: Vec<ModelSpec> = serde_json::from_value(ctx.dispatch(Command::ListModels, sink.clone())
        .await.expect("updated metadata")).expect("models");
    assert_eq!(updated[0].context_window, Some(96000));
    assert_eq!(updated[0].input_price_per_1k, Some(0.003));
    assert_eq!(updated[0].output_price_per_1k, Some(0.009));
    assert_eq!(updated[0].billing_multiplier, Some(1.2));

    *script.lock().expect("script") = ModelsScript::OkJson(r#"{"data":[{"id":"gpt-6.1-terra"}]}"#.into());
    let unknown: Vec<ModelSpec> = serde_json::from_value(ctx.dispatch(Command::SyncGatewayModels, sink.clone())
        .await.expect("missing optional metadata")).expect("models");
    assert_eq!(unknown[0].context_window, None);
    assert!(unknown[0].is_estimated);
    assert_eq!(unknown[0].input_price_per_1k, None);

    for response in [
        ModelsScript::OkJson(r#"{"data":[{"id":"gpt-6-luna"}]}"#.into()),
        ModelsScript::OkJson(r#"{"data":[{"id":"gpt-6.1-terra"},{"id":"gpt-6-luna","input_price_per_1k":-1}]}"#.into()),
        ModelsScript::Status(500, "gateway unavailable".into()),
    ] {
        *script.lock().expect("script") = response;
        for command in [Command::ListModels, Command::SyncGatewayModels] {
            assert_eq!(ctx.dispatch(command, sink.clone()).await.expect_err("no stale Terra fallback").code(), "NET-011");
        }
    }
    shutdown.send(()).expect("stop directory listener");
    server.await.expect("directory listener stopped");
    assert!(ctx.dispatch(Command::ListModels, sink).await.is_err(), "unreachable directory must be explicit");
    });
}
