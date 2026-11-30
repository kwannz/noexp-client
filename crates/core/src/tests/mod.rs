use std::sync::Arc;

use tokio::io::AsyncReadExt;

use drivers::{MockBrowserDriver, MockSshExecutor};
use kernel::{BrowserDriver, GlobalConfig, ModelClient, SshDriver, Store};
use net::HttpModelClient;
use store::SqliteStore;

use crate::guard::ApprovalGate;
use crate::run::HarnessRunner;
use crate::tools::SshManager;

mod agentic;
mod e2e_scenarios;
mod streaming;
mod unit;

pub(super) fn setup_runner_with_gateway(
    gateway_url: String,
    max_retries: u32,
    balance_usd: f64,
) -> (Arc<SqliteStore>, HarnessRunner) {
    let sqlite = Arc::new(SqliteStore::open_in_memory().expect("in-memory sqlite"));
    let config = GlobalConfig {
        gateway_base_url: gateway_url,
        api_key: "sk-test-gateway-key".to_string(),
        global_user_rules: "Be concise and cite facts.".to_string(),
        balance_usd,
        default_model: "gpt-4.1".to_string(),
        max_self_heal_retries: max_retries,
        ..GlobalConfig::default()
    };
    sqlite.save_config(&config).expect("save config");
    let store: Arc<dyn Store> = sqlite.clone();
    let model_client: Arc<dyn ModelClient> = Arc::new(HttpModelClient::default());
    let browser: Arc<dyn BrowserDriver> = Arc::new(MockBrowserDriver::default());
    let approvals = Arc::new(ApprovalGate::new());
    let ssh = Arc::new(SshManager::new(
        Arc::clone(&store),
        Arc::new(MockSshExecutor::new()) as Arc<dyn SshDriver>,
    ));
    let runner = HarnessRunner::new(model_client, store, browser, approvals, ssh);
    (sqlite, runner)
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
