use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use drivers::{EgoLiteConfig, EgoLiteDriver, SystemSshExecutor};
use kernel::{BrowserDriver, GlobalConfig, ModelClient, SshDriver, Store};
use net::HttpModelClient;
use store::SqliteStore;

use crate::guard::AskGate;
use crate::run::RunEngine;
use crate::tools::SshManager;

#[path = "../../../../tests/support/responses.rs"]
pub(crate) mod responses;
#[path = "../../../../tests/support/noexp_store.rs"]
pub(crate) mod noexp_store;

mod agentic;
mod e2e_scenarios;
mod streaming;
mod unit;

#[cfg(unix)]
#[path = "../../../../tests/support/local_sshd.rs"]
pub(crate) mod local_sshd;

pub(crate) fn tool_call(id: &str, name: &str, arguments: serde_json::Value) -> String {
    responses::completed(id, serde_json::json!([{
        "type":"function_call", "id":format!("fc_{id}"), "call_id":id,
        "name":name, "arguments":arguments.to_string(), "status":"completed",
    }]))
}

pub(crate) fn tool_output<'a>(request: &'a responses::Request, call: &str) -> &'a str {
    request.body["input"].as_array().expect("Responses input").iter()
        .find(|item| item["type"] == "function_call_output" && item["call_id"] == call)
        .expect("actual tool output")["output"].as_str().expect("output text")
}

pub(crate) fn message_request(conversation_id: &str, content: &str) -> kernel::SendMessageRequest {
    kernel::SendMessageRequest {
        conversation_id: conversation_id.into(),
        parent_id: None,
        content: content.into(),
        model: None,
        skill_id: None,
        attachments: Vec::new(),
        enable_thinking: false,
        enable_browser: false,
        reasoning_effort: None,
        direct_delegations: Vec::new(),
        preload_skills: Vec::new(),
    }
}

pub(crate) fn temporary_store() -> (tempfile::TempDir, SqliteStore) {
    let dir = tempfile::tempdir().expect("temporary application directory");
    let db = SqliteStore::open_with_secret_mode(dir.path().join("core.db"), store::SecretBackendMode::File)
        .expect("isolated SQLite and file credential backend");
    (dir, db)
}

pub(super) fn setup_runner_with_gateway(
    address: std::net::SocketAddr,
    max_retries: u32,
    balance_usd: f64,
) -> (tempfile::TempDir, Arc<SqliteStore>, RunEngine) {
    let (dir, db) = temporary_store();
    let sqlite = Arc::new(db);
    let config = GlobalConfig {
        gateway_transport: kernel::GatewayTransport::Http,
        api_key: "sk-test-gateway-key".to_string(),
        global_user_rules: "Be concise and cite facts.".to_string(),
        balance_usd,
        max_self_heal_retries: max_retries,
        ..GlobalConfig::default()
    };
    sqlite.save_config(&config).expect("save config");
    let store: Arc<dyn Store> = sqlite.clone();
    let model_client: Arc<dyn ModelClient> = Arc::new(HttpModelClient::for_loopback(address).expect("HTTP transport"));
    let browser: Arc<dyn BrowserDriver> = Arc::new(EgoLiteDriver::new(EgoLiteConfig {
        binary_path: Some(dir.path().join("unavailable-ego-browser")),
        ..EgoLiteConfig::test_isolated()
    }));
    let approvals = Arc::new(AskGate::new());
    std::fs::write(dir.path().join("ssh_config"), "Host *\n    HostName 127.0.0.1\n    Port 1\n    BatchMode yes\n").expect("isolated SSH config");
    let ssh = Arc::new(SshManager::new(
        Arc::clone(&store),
        Arc::new(SystemSshExecutor::new("ssh", 1, dir.path().join("ssh"), Some(dir.path().join("ssh_config")))) as Arc<dyn SshDriver>,
    ));
    let runner = RunEngine::new(model_client, store, browser, approvals, ssh);
    (dir, sqlite, runner)
}

pub(super) async fn read_http_request(socket: &mut tokio::net::TcpStream) -> String {
    let mut buf = vec![0_u8; 65_536];
    let mut total = 0;
    loop {
        let n = socket.read(&mut buf[total..]).await.expect("read req");
        if n == 0 {
            break;
        }
        total += n;
        let text = String::from_utf8_lossy(&buf[..total]);
        if let Some(header_end) = text.find("\r\n\r\n") {
            let headers = &text[..header_end];
            let content_len = headers
                .lines()
                .find_map(|l| {
                    let lower = l.to_ascii_lowercase();
                    lower
                        .strip_prefix("content-length:")
                        .and_then(|v| v.trim().parse::<usize>().ok())
                })
                .unwrap_or(0);
            if total >= header_end + 4 + content_len {
                break;
            }
        }
        if total == buf.len() {
            break;
        }
    }
    String::from_utf8_lossy(&buf[..total]).to_string()
}

pub(crate) async fn write_model_directory(socket: &mut tokio::net::TcpStream, window: Option<u32>) {
    let mut row = serde_json::json!({"id":kernel::DEFAULT_MODEL_ID});
    if let Some(window) = window {
        row["context_window"] = window.into();
    }
    let body = serde_json::json!({"data":[row]}).to_string();
    let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    socket.write_all(reply.as_bytes()).await.expect("directory reply");
}

async fn accept_generation(listener: &tokio::net::TcpListener) -> (tokio::net::TcpStream, String) {
    loop {
        let (mut socket, _) = listener.accept().await.expect("gateway connection");
        let request = read_http_request(&mut socket).await;
        if request.lines().next() == Some("GET /v1/models HTTP/1.1") {
            write_model_directory(&mut socket, Some(128_000)).await;
            continue;
        }
        assert_eq!(request.lines().next(), Some("POST /v1/responses HTTP/1.1"));
        return (socket, request);
    }
}

pub(crate) async fn loopback_model_spec() -> kernel::ModelSpec {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.expect("listen for model directory request");
    let address = listener.local_addr().expect("bound directory address");
    let peer = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("directory connection");
        let request = read_http_request(&mut socket).await;
        assert_eq!(request.lines().next(), Some("GET /v1/models HTTP/1.1"));
        write_model_directory(&mut socket, Some(128_000)).await;
    });
    let client = HttpModelClient::for_loopback(address).expect("directory client");
    let model = client.model_spec(&GlobalConfig::default(), false).await.expect("advertised Terra");
    peer.await.expect("directory server");
    model
}
