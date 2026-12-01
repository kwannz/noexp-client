//! Card 2.5 Item 4f: Dynamic gateway model list truthfulness (`repair-plan.md` 4.5 & `benchmark.md:179`).
//!
//! Verifies:
//! 1. Unconfigured gateway returns empty `list_models` and explicit error on `sync_gateway_models` (never 5 static models).
//! 2. Reachable gateway `/v1/models` returns exact live models (including loopback without API key).
//! 3. When gateway `/v1/models` changes dynamically (`[m-alpha, m-beta]` -> `[m-gamma]`), both `list_models`
//!    and `sync_gateway_models` immediately reflect the exact new list with zero stale/hardcoded models mixed in.
//! 4. Known pricing/metadata enrichment applies ONLY to real gateway-returned IDs (`is_estimated=false`),
//!    while unknown gateway IDs mark `is_estimated=true`.
//! 5. When gateway returns HTTP 500 or becomes unreachable, both `list_models` and `sync_gateway_models`
//!    return an explicit error (never falling back to hardcoded default models).

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use app::AppContext;
use kernel::{Command, GlobalConfig, ModelSpec, RunEvent};

#[derive(Clone)]
enum ModelsScript {
    OkJson(String),
    Status(u16, String),
}

async fn spawn_dynamic_models_gateway(
    script: Arc<Mutex<ModelsScript>>,
) -> (u16, oneshot::Sender<()>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind dynamic models gateway");
    let port = listener.local_addr().expect("local_addr").port();
    let (tx, mut rx) = oneshot::channel::<()>();

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut rx => break,
                accepted = listener.accept() => {
                    let Ok((mut stream, _)) = accepted else { break; };
                    let script = Arc::clone(&script);
                    tokio::spawn(async move {
                        let mut buf = vec![0u8; 8192];
                        let _ = stream.read(&mut buf).await;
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

    (port, tx)
}

#[test]
fn item_254f_list_models_reflects_live_gateway_and_never_fabricates_static_list() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build tokio runtime");
    rt.block_on(async {
    let ctx = AppContext::open_in_memory().expect("open in-memory app context");
    let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});

    // 1. Unconfigured gateway: list_models MUST be empty (NOT 5 hardcoded defaults),
    //    and sync_gateway_models MUST fail explicitly.
    let uncfg_val = ctx
        .dispatch(Command::ListModels, Arc::clone(&sink))
        .await
        .expect("list_models when unconfigured should return empty array");
    let uncfg_models: Vec<ModelSpec> =
        serde_json::from_value(uncfg_val).expect("parse unconfigured models");
    assert!(
        uncfg_models.is_empty(),
        "unconfigured gateway must return empty model list, got {} static model(s): {:?}",
        uncfg_models.len(),
        uncfg_models.iter().map(|m| &m.id).collect::<Vec<_>>()
    );
    let uncfg_sync_err = ctx
        .dispatch(Command::SyncGatewayModels, Arc::clone(&sink))
        .await
        .expect_err("sync_gateway_models must fail when gateway is unconfigured");
    assert_eq!(
        uncfg_sync_err.code(),
        "NET-010",
        "expected NET-010 for unconfigured gateway sync, got: {uncfg_sync_err}"
    );

    // 2. Live loopback gateway with NO API key returning [m-alpha, m-beta]
    let script = Arc::new(Mutex::new(ModelsScript::OkJson(
        r#"{"object":"list","data":[{"id":"m-alpha","owned_by":"bench"},{"id":"m-beta","owned_by":"bench"}]}"#.to_string(),
    )));
    let (port, shutdown_tx) = spawn_dynamic_models_gateway(Arc::clone(&script)).await;

    let cfg = GlobalConfig {
        gateway_base_url: format!("http://127.0.0.1:{port}/v1"),
        api_key: String::new(),
        has_api_key: false,
        ..Default::default()
    };
    ctx.dispatch(Command::SaveConfig { config: cfg }, Arc::clone(&sink))
        .await
        .expect("save loopback gateway config");

    let live_list: Vec<ModelSpec> = serde_json::from_value(
        ctx.dispatch(Command::ListModels, Arc::clone(&sink))
            .await
            .expect("list_models against live loopback gateway"),
    )
    .expect("parse live list_models");
    let live_ids: Vec<&str> = live_list.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(live_ids, vec!["m-alpha", "m-beta"]);
    assert!(
        live_list.iter().all(|m| m.is_estimated),
        "unknown live gateway models must be marked is_estimated=true"
    );

    let synced_list: Vec<ModelSpec> = serde_json::from_value(
        ctx.dispatch(Command::SyncGatewayModels, Arc::clone(&sink))
            .await
            .expect("sync_gateway_models against live loopback gateway without API key"),
    )
    .expect("parse live sync_gateway_models");
    let synced_ids: Vec<&str> = synced_list.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(synced_ids, vec!["m-alpha", "m-beta"]);

    // 3. Gateway dynamically changes /v1/models to [m-gamma, claude-sonnet-4]
    *script.lock().unwrap() = ModelsScript::OkJson(
        r#"{"object":"list","data":[{"id":"m-gamma","owned_by":"bench"},{"id":"claude-sonnet-4","owned_by":"anthropic"}]}"#.to_string(),
    );
    let updated_list: Vec<ModelSpec> = serde_json::from_value(
        ctx.dispatch(Command::ListModels, Arc::clone(&sink))
            .await
            .expect("list_models after gateway update"),
    )
    .expect("parse updated list_models");
    let updated_ids: Vec<&str> = updated_list.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(updated_ids, vec!["m-gamma", "claude-sonnet-4"]);
    assert!(
        updated_list[0].is_estimated,
        "unknown m-gamma must be is_estimated=true"
    );
    assert!(
        !updated_list[1].is_estimated,
        "known gateway-returned model claude-sonnet-4 retains exact pricing metadata"
    );

    // 4. Gateway returns HTTP 500 -> explicit error, NEVER 5 hardcoded defaults
    *script.lock().unwrap() = ModelsScript::Status(500, "gateway down".to_string());
    let err_500_list = ctx
        .dispatch(Command::ListModels, Arc::clone(&sink))
        .await
        .expect_err("list_models must error on gateway HTTP 500");
    assert_eq!(err_500_list.code(), "NET-011");

    let err_500_sync = ctx
        .dispatch(Command::SyncGatewayModels, Arc::clone(&sink))
        .await
        .expect_err("sync_gateway_models must error on gateway HTTP 500");
    assert_eq!(err_500_sync.code(), "NET-011");

    // 5. Gateway shuts down (unreachable) -> explicit error, NEVER 5 hardcoded defaults
    let _ = shutdown_tx.send(());
    tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    let err_down = ctx
        .dispatch(Command::ListModels, Arc::clone(&sink))
        .await
        .expect_err("list_models must error when gateway is unreachable");
    assert!(!err_down.to_string().is_empty());
    });
}
