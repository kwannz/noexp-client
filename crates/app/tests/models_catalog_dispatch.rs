//! GW-01: actual directory availability and metadata remain distinct from fixed product support.
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use kernel::{ ModelSpec, RunEvent, DEFAULT_MODEL_ID};
use app::Command;
mod support;
#[path = "../../../tests/support/responses.rs"]
mod responses;

/// The real-shaped directory listing `ids`, with Terra's `display_name` set to `name` and any
/// `extra` fields merged into Terra's entry.
fn directory(ids: &[&str], name: &str, extra: serde_json::Value) -> String {
    let mut body: serde_json::Value = serde_json::from_str(&responses::directory(ids)).expect("directory");
    for entry in body["data"].as_array_mut().expect("entries") {
        if entry["id"] == DEFAULT_MODEL_ID {
            entry["display_name"] = name.into();
            for (key, value) in extra.as_object().expect("extra fields") {
                entry[key] = value.clone();
            }
        }
    }
    body.to_string()
}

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
fn model_directory_exposes_only_available_terra_and_its_current_metadata() {
    tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime").block_on(async {
    let dir = tempfile::tempdir().expect("isolated application");
    let script = Arc::new(Mutex::new(ModelsScript::OkJson(
        directory(&["foreign-model", DEFAULT_MODEL_ID], "Terra first", serde_json::json!({})),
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
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, DEFAULT_MODEL_ID);
        assert_eq!(models[0].name, "Terra first");
        // The real directory carries no window: Terra's is the figure NOEXP publishes.
        assert_eq!(models[0].context_window, Some(1_050_000));
        assert!(!models[0].is_estimated);
        assert_eq!(models[0].input_price_per_1k, None);
        assert_eq!(models[0].output_price_per_1k, None);
        assert_eq!(models[0].billing_multiplier, None);
    }

    *script.lock().expect("script") = ModelsScript::OkJson(directory(&[DEFAULT_MODEL_ID], "Terra renamed",
        serde_json::json!({"input_price_per_1k":0.003,"output_price_per_1k":0.009,"billing_multiplier":1.2})));
    let updated: Vec<ModelSpec> = serde_json::from_value(ctx.dispatch(Command::ListModels, sink.clone())
        .await.expect("updated metadata")).expect("models");
    assert_eq!(updated[0].name, "Terra renamed");
    assert_eq!(updated[0].context_window, Some(1_050_000));
    assert_eq!(updated[0].input_price_per_1k, Some(0.003));
    assert_eq!(updated[0].output_price_per_1k, Some(0.009));
    assert_eq!(updated[0].billing_multiplier, Some(1.2));

    *script.lock().expect("script") = ModelsScript::OkJson(responses::directory(&[DEFAULT_MODEL_ID]));
    let plain: Vec<ModelSpec> = serde_json::from_value(ctx.dispatch(Command::SyncGatewayModels, sink.clone())
        .await.expect("real-shaped directory")).expect("models");
    assert_eq!(plain[0].context_window, Some(1_050_000));
    assert!(!plain[0].is_estimated);
    assert_eq!(plain[0].input_price_per_1k, None);

    for (response, code) in [
        (ModelsScript::OkJson(responses::directory(&["foreign-model"])), "NET-011"),
        (ModelsScript::Status(500, "gateway unavailable".into()), "NET-012"),
    ] {
        *script.lock().expect("script") = response;
        for command in [Command::ListModels, Command::SyncGatewayModels] {
            assert_eq!(ctx.dispatch(command, sink.clone()).await.expect_err("no stale Terra fallback").code(), code);
        }
    }
    shutdown.send(()).expect("stop directory listener");
    server.await.expect("directory listener stopped");
    assert!(ctx.dispatch(Command::ListModels, sink).await.is_err(), "unreachable directory must be explicit");
    });
}
