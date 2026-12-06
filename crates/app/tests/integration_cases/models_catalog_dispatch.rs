//! 职责：`crates/app` 集成测试用例模块 `models_catalog_dispatch`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! GW-01 / GW-MODELS: the product offers every chat model of the live NOEXP directory, and saved
//! settings and conversations may name only a model from the last successful sync.
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use crate::responses;
use crate::support;
use app::Command;
use kernel::{ModelSpec, RunEvent, DEFAULT_MODEL_ID};

/// The live NOEXP directory as observed on 2026-12-02: seven GPT-6 text models and three image models.
const LIVE_TEXT: [&str; 7] = [
    "gpt-6-luna",
    "gpt-6.1-terra",
    "gpt-6-sol",
    "gpt-6.1-sol",
    "gpt-6.2-sol",
    "gpt-6.2-astra",
    "gpt-6-astra",
];
const LIVE_IMAGE: [&str; 3] = [
    "gpt-image-2",
    "gpt-image-2.6-flare",
    "gpt-image-2.6-sunburst",
];

/// The real-shaped live directory, with Luna's `display_name` set to `name`.
fn live_directory(name: &str) -> String {
    let ids: Vec<&str> = LIVE_TEXT.iter().chain(LIVE_IMAGE.iter()).copied().collect();
    let mut body: serde_json::Value =
        serde_json::from_str(&responses::directory(&ids)).expect("directory");
    body["data"][0]["display_name"] = name.into();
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

async fn run(ctx: &app::AppContext, command: Command) -> kernel::AppResult<serde_json::Value> {
    let sink: Arc<dyn kernel::EventSink> = Arc::new(|_event: RunEvent| {});
    ctx.dispatch(command, sink).await
}

fn save_default(ctx: &app::AppContext, model: &str) -> Command {
    let mut config = ctx.get_config().expect("config");
    config.default_model = model.into();
    Command::SaveConfig { config }
}

fn create(model: Option<&str>) -> Command {
    Command::CreateConversation {
        title: None,
        active_model: model.map(Into::into),
        skill_id: None,
        workspace_root: None,
    }
}

#[test]
fn every_live_text_model_is_offered_and_only_synced_models_can_be_chosen() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let dir = tempfile::tempdir().expect("isolated application");
            let script = Arc::new(Mutex::new(ModelsScript::OkJson(live_directory(
                "GPT-6 Luna",
            ))));
            let (port, shutdown, server) = spawn_dynamic_models_gateway(Arc::clone(&script)).await;
            let ctx = app::AppContext::open_with_secret_mode(
                dir.path().join("unconfigured.db"),
                app::SecretBackendMode::File,
            )
            .expect("unconfigured application");
            let unconfigured: Vec<ModelSpec> = serde_json::from_value(
                run(&ctx, Command::ListModels)
                    .await
                    .expect("unconfigured list"),
            )
            .expect("model list");
            assert!(unconfigured.is_empty());
            assert_eq!(
                run(&ctx, Command::SyncGatewayModels)
                    .await
                    .expect_err("explicit synchronization requires a key")
                    .code(),
                "NET-010"
            );
            drop(ctx);
            let ctx = support::context(
                dir.path(),
                ([127, 0, 0, 1], port).into(),
                "local-fixture-only",
            );

            // Before any sync only the default model is accepted, and the error says to sync.
            for command in [save_default(&ctx, "gpt-6-luna"), create(Some("gpt-6-luna"))] {
                let error = run(&ctx, command)
                    .await
                    .expect_err("an unsynced directory cannot vouch for Luna");
                assert_eq!(error.code(), "MDL-001");
                assert!(error.to_string().contains("sync"), "{error}");
            }
            assert_eq!(
                ctx.get_config().expect("config").default_model,
                DEFAULT_MODEL_ID,
                "nothing was saved"
            );
            run(&ctx, create(Some(DEFAULT_MODEL_ID)))
                .await
                .expect("the default model needs no sync");

            let all_expected: Vec<&str> =
                LIVE_TEXT.iter().chain(LIVE_IMAGE.iter()).copied().collect();
            for command in [Command::ListModels, Command::SyncGatewayModels] {
                let models: Vec<ModelSpec> = serde_json::from_value(
                    run(&ctx, command).await.expect("actual directory response"),
                )
                .expect("models");
                assert_eq!(
                    models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
                    all_expected,
                    "all text and image models are offered"
                );
                assert_eq!(models[0].name, "GPT-6 Luna");
                // The real directory carries no window: every GPT-6 chat model uses the published window.
                assert!(models
                    .iter()
                    .filter(|m| m.kind == kernel::ModelKind::Chat)
                    .all(|m| m.context_window == Some(1_050_000) && !m.is_estimated));
                assert_eq!(
                    models
                        .iter()
                        .filter(|m| m.kind == kernel::ModelKind::Image)
                        .count(),
                    LIVE_IMAGE.len()
                );
            }

            let saved: kernel::GlobalConfig = serde_json::from_value(
                run(&ctx, save_default(&ctx, "gpt-6-luna"))
                    .await
                    .expect("a synced model can be the default"),
            )
            .expect("config");
            assert_eq!(saved.default_model, "gpt-6-luna");
            let inherited: kernel::Conversation = serde_json::from_value(
                run(&ctx, create(None))
                    .await
                    .expect("conversation on the default"),
            )
            .expect("conversation");
            assert_eq!(inherited.active_model, "gpt-6-luna");
            let chosen: kernel::Conversation = serde_json::from_value(
                run(&ctx, create(Some("gpt-6.2-astra")))
                    .await
                    .expect("conversation on Astra"),
            )
            .expect("conversation");
            assert_eq!(chosen.active_model, "gpt-6.2-astra");
            let switched: kernel::Conversation = serde_json::from_value(
                run(
                    &ctx,
                    Command::UpdateConversationModel {
                        conversation_id: chosen.id.clone(),
                        model: "gpt-6-sol".into(),
                    },
                )
                .await
                .expect("per-conversation model choice"),
            )
            .expect("conversation");
            assert_eq!(switched.active_model, "gpt-6-sol");

            for refused in ["tts-1", "gpt-9-unlisted"] {
                let error = run(
                    &ctx,
                    Command::UpdateConversationModel {
                        conversation_id: chosen.id.clone(),
                        model: refused.into(),
                    },
                )
                .await
                .expect_err("only synced chat models");
                assert_eq!(error.code(), "MDL-002", "{refused}");
                assert_eq!(
                    run(&ctx, save_default(&ctx, refused))
                        .await
                        .expect_err("not offered")
                        .code(),
                    "MDL-002"
                );
            }

            // A failed sync reaches the caller and leaves the last successful directory in force.
            for (response, code) in [
                (
                    ModelsScript::OkJson(responses::directory(&[
                        "tts-1",
                        "text-embedding-3-small",
                    ])),
                    "NET-011",
                ),
                (
                    ModelsScript::Status(500, "gateway unavailable".into()),
                    "NET-012",
                ),
            ] {
                *script.lock().expect("script") = response;
                for command in [Command::ListModels, Command::SyncGatewayModels] {
                    assert_eq!(
                        run(&ctx, command)
                            .await
                            .expect_err("no stale list served")
                            .code(),
                        code
                    );
                }
            }
            run(&ctx, create(Some("gpt-6-luna")))
                .await
                .expect("last synced directory still applies");

            *script.lock().expect("script") =
                ModelsScript::OkJson(responses::directory(&[DEFAULT_MODEL_ID]));
            run(&ctx, Command::SyncGatewayModels)
                .await
                .expect("narrower directory");
            assert_eq!(
                run(&ctx, create(Some("gpt-6-luna")))
                    .await
                    .expect_err("Luna left the directory")
                    .code(),
                "MDL-002"
            );
            shutdown.send(()).expect("stop directory listener");
            server.await.expect("directory listener stopped");
            assert!(
                run(&ctx, Command::ListModels).await.is_err(),
                "unreachable directory must be explicit"
            );
        });
}
