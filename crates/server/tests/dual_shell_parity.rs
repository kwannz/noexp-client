//! Stage 7C Dual-Shell End-to-End Parity Test.
//!
//! Runs the exact same core scenario suite through BOTH shells:
//! 1. Desktop call layer (`AppContext::dispatch` directly, matching `crates/desktop/src/bridge.rs`), and
//! 2. HTTP shell (`crates/server` loopback Axum router with one-time token exchange,
//!    HttpOnly session cookie, `X-Noexp-Csrf`, `POST /api/command`, and `GET /api/events` SSE).
//!
//! Verifies identical observable outcomes across:
//! - Config save & S-04 API key redaction
//! - Streaming chat turn against a scripted local gateway & persisted conversation tree
//! - Guard rules (Fixed-rule exception rejection, Default exception, Ask/Deny user rule, Reset)
//! - Memory palace create, mount, remember & list
//! - Real Node MCP stdio demo plugin two-step enable & disable
//! - 7-subsystem Diagnose health probe report

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

use app::AppContext;
use kernel::{
    Command, Conversation, ConversationTreeView, DiagnoseReport, GlobalConfig, GuardRuleException,
    GuardRulesSnapshot, RunEvent, RunPhase, MemoryBackendKind, MemoryEntry, MemorySource,
    PalaceConfig, PluginManifest, PluginRecord, PluginStatus, RunStartedResponse,
    SendMessageRequest, UserGuardRule, UserRuleAction,
};
use serde_json::{json, Value};
use server::{start_server, ServerConfig, StartedServer};
use tempfile::{tempdir, TempDir};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;

#[derive(Debug, PartialEq, Eq)]
struct ParitySnapshot {
    api_key_redacted: bool,
    has_api_key: bool,
    api_key_hint: Option<String>,
    balance_usd_zero: bool,
    streamed_reasoning: String,
    streamed_delta: String,
    saw_completed_phase: bool,
    persisted_assistant_content: String,
    fixed_rule_rejected: bool,
    rule_counts_before_reset: (usize, usize),
    rule_counts_after_reset: (usize, usize),
    palace_memory_contents: Vec<String>,
    plugin_hash_len: usize,
    plugin_has_echo_tool: bool,
    plugin_enabled_status: PluginStatus,
    plugin_disabled_status: PluginStatus,
    diagnose_subsystems: Vec<String>,
}

struct RawHttpResponse {
    status: u16,
    headers: HashMap<String, String>,
    body: String,
}

async fn send_raw_http(
    port: u16,
    method: &str,
    path: &str,
    host_header: &str,
    extra_headers: &[(&str, &str)],
    body: Option<&str>,
) -> RawHttpResponse {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect to HTTP shell");
    let body_bytes = body.unwrap_or("").as_bytes();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host_header}\r\nConnection: close\r\n");
    if body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    for (k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    let mut full_req = req.into_bytes();
    full_req.extend_from_slice(body_bytes);
    stream.write_all(&full_req).await.expect("write HTTP req");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read HTTP resp");
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, body_part) = text
        .split_once("\r\n\r\n")
        .expect("HTTP response header/body split");
    let mut lines = head.lines();
    let status_line = lines.next().expect("HTTP status line");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .expect("HTTP status code")
        .parse::<u16>()
        .expect("numeric HTTP status");

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let decoded_body = if headers
        .get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"))
    {
        decode_chunked(body_part)
    } else {
        body_part.to_string()
    };

    RawHttpResponse {
        status,
        headers,
        body: decoded_body,
    }
}

fn decode_chunked(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    loop {
        let Some((len_hex, after_len)) = rest.split_once("\r\n") else {
            break;
        };
        let Ok(len) = usize::from_str_radix(len_hex.trim(), 16) else {
            break;
        };
        if len == 0 {
            break;
        }
        if after_len.len() < len {
            out.push_str(after_len);
            break;
        }
        out.push_str(&after_len[..len]);
        rest = after_len[len..].strip_prefix("\r\n").unwrap_or("");
    }
    out
}

enum ShellDriver {
    Desktop {
        _dir: TempDir,
        ctx: AppContext,
    },
    Http {
        _dir: TempDir,
        server: Option<StartedServer>,
        port: u16,
        host: String,
        origin: String,
        cookie: String,
        csrf: String,
    },
}

enum EventStreamHandle {
    Desktop(broadcast::Receiver<app::SequencedStreamEvent>),
    Http(BufReader<TcpStream>),
}

impl ShellDriver {
    async fn open_desktop() -> Self {
        let dir = tempdir().expect("desktop tempdir");
        let db_path = dir.path().join("desktop-parity.db");
        let ctx = AppContext::open(&db_path).expect("open desktop AppContext");
        Self::Desktop { _dir: dir, ctx }
    }

    async fn open_http() -> Self {
        let dir = tempdir().expect("http tempdir");
        let dist_dir = dir.path().join("dist");
        fs::create_dir_all(&dist_dir).expect("create dist dir");
        fs::write(
            dist_dir.join("index.html"),
            "<!doctype html><html><body>noexp</body></html>",
        )
        .expect("write dist index.html");

        let srv = start_server(ServerConfig {
            db_path: dir.path().join("http-parity.db"),
            dist_dir,
            port: 0,
            ..ServerConfig::default()
        })
        .await
        .expect("start HTTP shell");
        let port = srv.port();
        let host = format!("127.0.0.1:{port}");
        let origin = format!("http://127.0.0.1:{port}");

        let body = json!({ "token": srv.bootstrap_token() }).to_string();
        let resp = send_raw_http(
            port,
            "POST",
            "/api/auth/exchange",
            &host,
            &[("Origin", origin.as_str())],
            Some(&body),
        )
        .await;
        assert_eq!(resp.status, 200, "token exchange failed: {}", resp.body);
        let set_cookie = resp
            .headers
            .get("set-cookie")
            .expect("Set-Cookie header required");
        let cookie = set_cookie
            .split(';')
            .next()
            .expect("cookie pair")
            .trim()
            .to_string();
        let parsed: Value = serde_json::from_str(&resp.body).expect("exchange json");
        let csrf = parsed["csrfToken"]
            .as_str()
            .expect("csrfToken")
            .to_string();

        Self::Http {
            _dir: dir,
            server: Some(srv),
            port,
            host,
            origin,
            cookie,
            csrf,
        }
    }

    async fn invoke(&self, cmd: Command) -> Result<Value, String> {
        match self {
            Self::Desktop { ctx, .. } => {
                let sink = ctx.broadcast_sink();
                ctx.dispatch(cmd, sink)
                    .await
                    .map_err(|err| format!("{}: {}", err.code(), err))
            }
            Self::Http {
                port,
                host,
                origin,
                cookie,
                csrf,
                ..
            } => {
                let payload = serde_json::to_string(&cmd).expect("serialize Command");
                let headers = [
                    ("Origin", origin.as_str()),
                    ("Cookie", cookie.as_str()),
                    ("X-Noexp-Csrf", csrf.as_str()),
                ];
                let resp = send_raw_http(
                    *port,
                    "POST",
                    "/api/command",
                    host,
                    &headers,
                    Some(&payload),
                )
                .await;
                if resp.status == 200 {
                    Ok(serde_json::from_str(&resp.body).expect("parse 200 JSON"))
                } else {
                    Err(resp.body)
                }
            }
        }
    }

    async fn subscribe_events(&self) -> EventStreamHandle {
        match self {
            Self::Desktop { ctx, .. } => EventStreamHandle::Desktop(ctx.subscribe_events_from(None).rx),
            Self::Http {
                port,
                host,
                origin,
                cookie,
                csrf,
                ..
            } => {
                let mut stream = TcpStream::connect(("127.0.0.1", *port))
                    .await
                    .expect("connect /api/events");
                let req = format!(
                    "GET /api/events HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nCookie: {cookie}\r\nX-Noexp-Csrf: {csrf}\r\n\r\n"
                );
                stream.write_all(req.as_bytes()).await.expect("write SSE req");
                let mut reader = BufReader::new(stream);
                let mut status = String::new();
                reader.read_line(&mut status).await.expect("SSE status line");
                assert!(status.contains("200 OK"), "unexpected SSE status: {status}");
                loop {
                    let mut hdr = String::new();
                    reader.read_line(&mut hdr).await.expect("SSE hdr");
                    if hdr == "\r\n" || hdr.is_empty() {
                        break;
                    }
                }
                let connected = tokio::time::timeout(Duration::from_secs(2), async {
                    loop {
                        let mut line = String::new();
                        let n = reader.read_line(&mut line).await.expect("SSE connected");
                        if n == 0 {
                            return false;
                        }
                        if line.contains(": connected") {
                            return true;
                        }
                    }
                })
                .await
                .expect("SSE connect timeout");
                assert!(connected, "SSE stream did not emit : connected");
                EventStreamHandle::Http(reader)
            }
        }
    }

    async fn shutdown(mut self) {
        if let Self::Http { server, .. } = &mut self {
            if let Some(srv) = server.take() {
                srv.shutdown().await.expect("shutdown HTTP shell");
            }
        }
    }
}

impl EventStreamHandle {
    async fn collect_until_done(self, run_id: &str) -> Vec<RunEvent> {
        let mut events = Vec::new();
        match self {
            Self::Desktop(mut rx) => {
                tokio::time::timeout(Duration::from_secs(5), async {
                    loop {
                        match rx.recv().await {
                            Ok(sequenced) => {
                                let ev = sequenced.event;
                                let is_done = matches!(&ev, RunEvent::Done(p) if p.run_id == run_id);
                                events.push(ev);
                                if is_done {
                                    break;
                                }
                            }
                            Err(broadcast::error::RecvError::Lagged(_)) => continue,
                            Err(broadcast::error::RecvError::Closed) => break,
                        }
                    }
                })
                .await
                .expect("timeout waiting for desktop harness:done");
            }
            Self::Http(mut reader) => {
                tokio::time::timeout(Duration::from_secs(5), async {
                    loop {
                        let mut line = String::new();
                        let n = reader.read_line(&mut line).await.expect("read SSE line");
                        if n == 0 {
                            break;
                        }
                        if let Some(payload) = line.trim().strip_prefix("data: ") {
                            let ev: RunEvent =
                                serde_json::from_str(payload).expect("parse SSE RunEvent");
                            let is_done =
                                matches!(&ev, RunEvent::Done(p) if p.run_id == run_id);
                            events.push(ev);
                            if is_done {
                                break;
                            }
                        }
                    }
                })
                .await
                .expect("timeout waiting for HTTP SSE harness:done");
            }
        }
        events
    }
}

async fn spawn_scripted_gateway() -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind fake gateway");
    let addr = listener.local_addr().expect("gateway addr");
    let sse_body = concat!(
        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Parity plan\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"Dual shell reply OK!\"}}]}\n\n",
        "data: [DONE]\n\n"
    );
    let models_body = r#"{"data":[{"id":"gpt-4.1","object":"model"}]}"#;
    let handle = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let mut req_buf = vec![0u8; 8192];
            let Ok(read_n) = sock.read(&mut req_buf).await else {
                continue;
            };
            if read_n == 0 {
                continue;
            }
            let req_text = String::from_utf8_lossy(&req_buf[..read_n]);
            let resp = if req_text.starts_with("GET /v1/models") {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    models_body.len(),
                    models_body
                )
            } else {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    sse_body.len(),
                    sse_body
                )
            };
            if sock.write_all(resp.as_bytes()).await.is_err() {
                continue;
            }
        }
    });
    (format!("http://{addr}/v1"), handle)
}

async fn run_parity_suite(shell: &ShellDriver, gateway_base_url: &str) -> ParitySnapshot {
    // 1. Config save + S-04 API key redaction
    let initial_cfg: GlobalConfig = serde_json::from_value(
        shell.invoke(Command::GetConfig).await.expect("get_config"),
    )
    .expect("parse GlobalConfig");
    let mut cfg = initial_cfg;
    cfg.gateway_base_url = gateway_base_url.to_string();
    cfg.api_key = "sk-dual-shell-parity".to_string();
    cfg.global_user_rules = "Be concise.".to_string();
    cfg.default_model = "gpt-4.1".to_string();
    cfg.max_self_heal_retries = 1;

    let saved_cfg: GlobalConfig = serde_json::from_value(
        shell
            .invoke(Command::SaveConfig { config: cfg.clone() })
            .await
            .expect("save_config"),
    )
    .expect("parse saved config");

    // 2. Conversation + streaming chat turn + persisted tree
    let conv: Conversation = serde_json::from_value(
        shell
            .invoke(Command::CreateConversation {
                title: Some("Dual-Shell Parity".to_string()),
                active_model: Some("gpt-4.1".to_string()),
                skill_id: None,
            })
            .await
            .expect("create_conversation"),
    )
    .expect("parse Conversation");

    let events_handle = shell.subscribe_events().await;
    let started: RunStartedResponse = serde_json::from_value(
        shell
            .invoke(Command::SendMessage {
                req: SendMessageRequest {
                    conversation_id: conv.id.clone(),
                    parent_id: None,
                    content: "Hello parity".to_string(),
                    model: Some("gpt-4.1".to_string()),
                    skill_id: None,
                    attachments: Vec::new(),
                    enable_thinking: false,
                    enable_browser: false,
                    reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
                },
            })
            .await
            .expect("send_message"),
    )
    .expect("parse RunStartedResponse");

    let events = events_handle.collect_until_done(&started.run_id).await;
    let streamed_reasoning: String = events
        .iter()
        .filter_map(|e| match e {
            RunEvent::Reasoning(p) if p.run_id == started.run_id => Some(p.delta.as_str()),
            _ => None,
        })
        .collect();
    let streamed_delta: String = events
        .iter()
        .filter_map(|e| match e {
            RunEvent::Delta(p) if p.run_id == started.run_id => Some(p.delta.as_str()),
            _ => None,
        })
        .collect();
    let saw_completed_phase = events.iter().any(|e| {
        matches!(
            e,
            RunEvent::Phase(p) if p.run_id == started.run_id && p.phase == RunPhase::Completed
        )
    });

    let tree: ConversationTreeView = serde_json::from_value(
        shell
            .invoke(Command::GetConversationTree {
                conversation_id: conv.id.clone(),
            })
            .await
            .expect("get_conversation_tree"),
    )
    .expect("parse tree");
    let persisted_assistant_content = tree
        .active_path
        .get(1)
        .map(|m| m.content.clone())
        .expect("assistant reply in activePath");

    // 3. Guard rules: Fixed rule immutable, Default exception & Ask/Deny user rule, Reset
    let fixed_err = shell
        .invoke(Command::SaveRuleException {
            exception: GuardRuleException {
                id: String::new(),
                rule_id: "floor_payment_keyword".to_string(),
                scope: "https://shop.example".to_string(),
                note: "Cannot weaken fixed".to_string(),
                created_at: String::new(),
            },
        })
        .await;
    let fixed_rule_rejected = fixed_err.is_err();

    shell
        .invoke(Command::SaveRuleException {
            exception: GuardRuleException {
                id: String::new(),
                rule_id: "default_external_submit_keyword".to_string(),
                scope: "https://staging.example".to_string(),
                note: "Allowed staging".to_string(),
                created_at: String::new(),
            },
        })
        .await
        .expect("save default rule exception");
    shell
        .invoke(Command::SaveUserGuardRule {
            rule: UserGuardRule {
                id: String::new(),
                name: "Ask on rm".to_string(),
                target: "ssh".to_string(),
                pattern: "rm -rf".to_string(),
                action: UserRuleAction::Ask,
                enabled: true,
                updated_at: String::new(),
            },
        })
        .await
        .expect("save user guard rule");

    let snap_before: GuardRulesSnapshot = serde_json::from_value(
        shell.invoke(Command::ListGuardRules).await.expect("list rules"),
    )
    .expect("parse rules snapshot");
    let snap_after: GuardRulesSnapshot = serde_json::from_value(
        shell.invoke(Command::ResetGuardRules).await.expect("reset rules"),
    )
    .expect("parse reset rules snapshot");

    // 4. Memory palace create, mount, remember & list
    let palace_val = shell
        .invoke(Command::SavePalace {
            palace: PalaceConfig {
                id: "palace-parity".to_string(),
                name: "Parity Palace".to_string(),
                backend: MemoryBackendKind::default(),
                external_url: None,
                external_api_key: None,
                has_external_api_key: false,
                embedding_model: "text-embedding-3-small".to_string(),
                embedding_dim: 1536,
                chunk_size: 500,
                chunk_overlap: 50,
                keyword_only: true,
                updated_at: String::new(),
            },
        })
        .await
        .expect("save palace");
    let palace_id = palace_val["id"]
        .as_str()
        .expect("palace id")
        .to_string();

    shell
        .invoke(Command::MountPalaces {
            conversation_id: conv.id.clone(),
            palace_ids: vec![palace_id.clone()],
        })
        .await
        .expect("mount palace");
    shell
        .invoke(Command::RememberEntry {
            palace_id: palace_id.clone(),
            room: "notes".to_string(),
            content: "Dual shell shares one core".to_string(),
            conversation_id: Some(conv.id.clone()),
            message_id: None,
            source: MemorySource::ExplicitUser,
        })
        .await
        .expect("remember entry");
    let memories: Vec<MemoryEntry> = serde_json::from_value(
        shell
            .invoke(Command::ListMemories {
                palace_id,
                room: Some("notes".to_string()),
                query: None,
                limit: Some(10),
            })
            .await
            .expect("list memories"),
    )
    .expect("parse memories");
    let palace_memory_contents = memories.into_iter().map(|m| m.content).collect();

    // 5. Real Node MCP stdio demo plugin two-step enable + disable
    let demo_server = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("examples")
        .join("mcp-demo-plugin")
        .join("server.mjs");
    let demo_path = demo_server.to_string_lossy().to_string();
    let registered: PluginRecord = serde_json::from_value(
        shell
            .invoke(Command::RegisterPluginManifest {
                manifest: PluginManifest {
                    id: "parity-demo-mcp".to_string(),
                    name: "Parity Demo MCP".to_string(),
                    version: "0.1.0".to_string(),
                    description: "Demo stdio plugin".to_string(),
                    command: "node".to_string(),
                    args: vec![demo_path.clone()],
                    entry_path: demo_path,
                    env_allowlist: vec!["PATH".to_string()],
                    manifest_hash: String::new(),
                    entry_hash: String::new(),
                },
            })
            .await
            .expect("register plugin"),
    )
    .expect("parse registered plugin");

    let started_plugin: PluginRecord = serde_json::from_value(
        shell
            .invoke(Command::ApprovePluginStart {
                plugin_id: "parity-demo-mcp".to_string(),
            })
            .await
            .expect("approve plugin start"),
    )
    .expect("parse started plugin");

    let enabled_plugin: PluginRecord = serde_json::from_value(
        shell
            .invoke(Command::EnablePluginTools {
                plugin_id: "parity-demo-mcp".to_string(),
            })
            .await
            .expect("enable plugin tools"),
    )
    .expect("parse enabled plugin");

    let disabled_plugin: PluginRecord = serde_json::from_value(
        shell
            .invoke(Command::DisablePlugin {
                plugin_id: "parity-demo-mcp".to_string(),
            })
            .await
            .expect("disable plugin"),
    )
    .expect("parse disabled plugin");

    // 6. 7-subsystem Diagnose health probe report
    let diag: DiagnoseReport = serde_json::from_value(
        shell.invoke(Command::RunDiagnose).await.expect("run diagnose"),
    )
    .expect("parse DiagnoseReport");
    let diagnose_subsystems: Vec<String> =
        diag.items.into_iter().map(|i| i.subsystem).collect();

    // Clean up test API key so host keychain/fallback stays clean.
    let mut clear_cfg = cfg;
    clear_cfg.api_key = String::new();
    clear_cfg.has_api_key = false;
    shell
        .invoke(Command::SaveConfig { config: clear_cfg })
        .await
        .expect("clear test api key");

    ParitySnapshot {
        api_key_redacted: saved_cfg.api_key.is_empty(),
        has_api_key: saved_cfg.has_api_key,
        api_key_hint: saved_cfg.api_key_hint,
        balance_usd_zero: saved_cfg.balance_usd == 0.0,
        streamed_reasoning,
        streamed_delta,
        saw_completed_phase,
        persisted_assistant_content,
        fixed_rule_rejected,
        rule_counts_before_reset: (snap_before.exceptions.len(), snap_before.user_rules.len()),
        rule_counts_after_reset: (snap_after.exceptions.len(), snap_after.user_rules.len()),
        palace_memory_contents,
        plugin_hash_len: registered.manifest.entry_hash.len(),
        plugin_has_echo_tool: started_plugin.tools.iter().any(|t| t.name == "echo_text"),
        plugin_enabled_status: enabled_plugin.status,
        plugin_disabled_status: disabled_plugin.status,
        diagnose_subsystems,
    }
}

#[tokio::test]
async fn desktop_and_http_shells_produce_identical_end_to_end_outcomes() {
    let (gateway_url, gw_task) = spawn_scripted_gateway().await;

    let desktop = ShellDriver::open_desktop().await;
    let desktop_outcome = run_parity_suite(&desktop, &gateway_url).await;
    desktop.shutdown().await;

    let http = ShellDriver::open_http().await;
    let http_outcome = run_parity_suite(&http, &gateway_url).await;
    http.shutdown().await;

    gw_task.abort();

    // Verify all expected values explicitly first
    assert!(desktop_outcome.api_key_redacted);
    assert!(desktop_outcome.has_api_key);
    assert_eq!(desktop_outcome.api_key_hint.as_deref(), Some("sk-...rity"));
    assert!(desktop_outcome.balance_usd_zero);
    assert_eq!(desktop_outcome.streamed_reasoning, "Parity plan");
    assert_eq!(desktop_outcome.streamed_delta, "Dual shell reply OK!");
    assert!(desktop_outcome.saw_completed_phase);
    assert_eq!(
        desktop_outcome.persisted_assistant_content,
        "Dual shell reply OK!"
    );
    assert!(desktop_outcome.fixed_rule_rejected);
    assert_eq!(desktop_outcome.rule_counts_before_reset, (1, 1));
    assert_eq!(desktop_outcome.rule_counts_after_reset, (0, 0));
    assert_eq!(
        desktop_outcome.palace_memory_contents,
        vec!["Dual shell shares one core".to_string()]
    );
    assert_eq!(desktop_outcome.plugin_hash_len, 64);
    assert!(desktop_outcome.plugin_has_echo_tool);
    assert_eq!(desktop_outcome.plugin_enabled_status, PluginStatus::Enabled);
    assert_eq!(
        desktop_outcome.plugin_disabled_status,
        PluginStatus::Disabled
    );
    assert_eq!(desktop_outcome.diagnose_subsystems.len(), 7);
    assert!(
        !desktop_outcome
            .diagnose_subsystems
            .contains(&"external_cli".to_string()),
        "decorative external_cli probe must be absent (U20)"
    );

    // Core parity assertion: Desktop shell and HTTP shell are 100% behaviorally identical
    assert_eq!(
        desktop_outcome, http_outcome,
        "Desktop call layer and HTTP shell must produce identical outcomes"
    );
}
