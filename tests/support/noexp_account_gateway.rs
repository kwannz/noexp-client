//! The NOEXP account gateway as a loopback protocol peer (AGENTS.md: an external party we cannot
//! run locally, replaced by a program that speaks its real protocol over a real socket). It
//! answers exactly the routes of sub2api `docs/noexp-client/contract.md` §3 that the client
//! uses, and checks every request the way the gateway does: registration redirect rules,
//! the authorize parameters, S256 PKCE on the exchange, no `Authorization` header on the token
//! endpoint, and `403 CLIENT_ORIGIN_DENIED` for any request carrying `Origin`.
//!
//! Include it next to the shared Responses fixture:
//! `#[path = ".../tests/support/responses.rs"] mod responses;` and
//! `#[path = ".../tests/support/noexp_account_gateway.rs"] mod noexp_account_gateway;`.
#![allow(dead_code)]
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::responses::{read, Request};
#[path = "noexp_account_bootstrap.rs"]
mod bootstrap;

/// What the user does on the consent page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consent {
    Approve,
    Deny,
    /// The user already has 10 App sign-ins: the consent request fails with 409 and the
    /// browser never returns to the client (contract §3.3).
    GrantLimit,
}

/// A one-off answer for a request to a path; answers for one path are used in order.
struct Scripted {
    status: &'static str,
    headers: Vec<(String, String)>,
    body: String,
}

struct CodeGrant {
    client_id: String,
    redirect_uri: String,
    challenge: String,
}

struct PausedResponse {
    arrived: tokio::sync::oneshot::Sender<()>,
    resume: tokio::sync::oneshot::Receiver<()>,
}

struct PeerState {
    origin: String,
    consent: Consent,
    clients: HashMap<String, Vec<String>>,
    codes: HashMap<String, CodeGrant>,
    issued: u32,
    refresh_tokens: Vec<String>,
    active_refresh: HashMap<String, String>,
    active_access: HashMap<String, String>,
    consumed_refresh: HashMap<String, String>,
    account: Value,
    bootstrap: bootstrap::BootstrapState,
    requests: Vec<String>,
    scripted: HashMap<String, VecDeque<Scripted>>,
    paused: HashMap<String, PausedResponse>,
    disconnected: HashSet<String>,
    protected_resource: Value,
    authorization_server: Value,
    access_lifetime: u64,
}

pub struct AccountGatewayPeer {
    pub addr: SocketAddr,
    state: Arc<Mutex<PeerState>>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Drop for AccountGatewayPeer {
    fn drop(&mut self) {
        if let Some(task) = self.task.lock().unwrap().take() {
            task.abort();
        }
    }
}

impl AccountGatewayPeer {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind account peer");
        let addr = listener.local_addr().expect("peer address");
        let origin = format!("http://{addr}");
        let state = Arc::new(Mutex::new(PeerState {
            protected_resource: json!({
                "resource": format!("{origin}/api/v1/client"),
                "authorization_servers": [origin],
                "scopes_supported": ["app"],
                "bearer_methods_supported": ["header"],
                "resource_name": "NOEXP App",
            }),
            authorization_server: json!({
                "issuer": origin,
                "authorization_endpoint": format!("{origin}/oauth/mcp/authorize"),
                "token_endpoint": format!("{origin}/api/v1/mcp/oauth/token"),
                "registration_endpoint": format!("{origin}/api/v1/mcp/oauth/register"),
                "revocation_endpoint": format!("{origin}/api/v1/mcp/oauth/revoke"),
                "response_types_supported": ["code"],
                "grant_types_supported": ["authorization_code", "refresh_token"],
                "code_challenge_methods_supported": ["S256"],
                "token_endpoint_auth_methods_supported": ["none"],
                "revocation_endpoint_auth_methods_supported": ["none"],
                "scopes_supported": ["mcp"],
            }),
            origin,
            consent: Consent::Approve,
            clients: HashMap::new(),
            codes: HashMap::new(),
            issued: 0,
            refresh_tokens: Vec::new(),
            bootstrap: bootstrap::BootstrapState::default(),
            active_refresh: HashMap::new(),
            active_access: HashMap::new(),
            consumed_refresh: HashMap::new(),
            account: json!({
                "balance": 0.0, "currency": "USD", "low_balance_threshold": null,
                "month": {"start": "2026-12-01T00:00:00+08:00", "end": "2027-01-01T00:00:00+08:00",
                    "timezone": "Asia/Shanghai", "as_of": "2026-12-02T00:00:00+08:00",
                    "requests": 0, "total_tokens": 0, "cost": 0.0, "actual_cost": 0.0},
                "beta_credit": {"status": "disabled", "amount": null, "granted_at": null},
                "app_group": null
            }),
            requests: Vec::new(),
            scripted: HashMap::new(),
            paused: HashMap::new(),
            disconnected: HashSet::new(),
            access_lifetime: 600,
        }));
        let task = serve(listener, Arc::clone(&state));
        Self {
            addr,
            state,
            task: Mutex::new(Some(task)),
        }
    }

    /// Stops listening: every connection to the peer's port is refused until `come_back`, so
    /// a request fails before anything is sent. The peer's grants and tokens are kept.
    pub async fn go_offline(&self) {
        let task = self.task.lock().unwrap().take();
        if let Some(task) = task {
            task.abort();
            let _ = task.await;
        }
    }

    /// Listens on the same port again with the same state.
    pub async fn come_back(&self) {
        let listener = TcpListener::bind(self.addr)
            .await
            .expect("rebind account peer");
        let task = serve(listener, Arc::clone(&self.state));
        *self.task.lock().unwrap() = Some(task);
    }

    /// The `expires_in` of access tokens issued from now on (the gateway's is 600).
    pub fn set_access_lifetime(&self, seconds: u64) {
        self.state.lock().unwrap().access_lifetime = seconds;
    }

    /// App sign-ins (grants) that still hold one of the user's slots: not revoked.
    pub fn live_grants(&self) -> usize {
        let peer = self.state.lock().unwrap();
        peer.active_refresh.values().collect::<HashSet<_>>().len()
    }

    pub fn origin(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn disconnect_next_response(&self, path: &str) {
        self.state
            .lock()
            .unwrap()
            .disconnected
            .insert(path.to_string());
    }

    /// Holds one actual HTTP response after its request has been processed (including token
    /// rotation), allowing the test to exercise disconnects and concurrent commands.
    pub fn hold_next(
        &self,
        path: &str,
    ) -> (
        tokio::sync::oneshot::Receiver<()>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (arrived, receiving) = tokio::sync::oneshot::channel();
        let (resume, waiting) = tokio::sync::oneshot::channel();
        self.state.lock().unwrap().paused.insert(
            path.to_string(),
            PausedResponse {
                arrived,
                resume: waiting,
            },
        );
        (receiving, resume)
    }

    pub fn edit_account(&self, edit: impl FnOnce(&mut Value)) {
        edit(&mut self.state.lock().unwrap().account);
    }

    pub fn set_consent(&self, consent: Consent) {
        self.state.lock().unwrap().consent = consent;
    }

    /// Edits the authorization server metadata document served from now on.
    pub fn edit_authorization_server(&self, edit: impl FnOnce(&mut Value)) {
        edit(&mut self.state.lock().unwrap().authorization_server);
    }

    /// Edits the protected resource metadata document served from now on.
    pub fn edit_protected_resource(&self, edit: impl FnOnce(&mut Value)) {
        edit(&mut self.state.lock().unwrap().protected_resource);
    }

    /// Answers the next request to `path` with `status`, `headers` and `body`, whatever it is.
    /// Calling it again before that request queues one more answer behind it.
    pub fn answer_next(
        &self,
        path: &str,
        status: &'static str,
        headers: &[(&str, &str)],
        body: &str,
    ) {
        self.state
            .lock()
            .unwrap()
            .scripted
            .entry(path.to_string())
            .or_default()
            .push_back(Scripted {
                status,
                headers: headers
                    .iter()
                    .map(|(n, v)| (n.to_string(), v.to_string()))
                    .collect(),
                body: body.to_string(),
            });
    }

    /// `METHOD /path` of every request received, in order (queries left out).
    pub fn requests(&self) -> Vec<String> {
        self.state.lock().unwrap().requests.clone()
    }

    /// Every refresh token this peer has issued.
    pub fn refresh_tokens(&self) -> Vec<String> {
        self.state.lock().unwrap().refresh_tokens.clone()
    }
}

fn serve(listener: TcpListener, serving: Arc<Mutex<PeerState>>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let (socket, request) = read(&listener).await;
            let answer = route(&serving, &request);
            let path = request
                .line
                .split(' ')
                .nth(1)
                .unwrap_or("")
                .split('?')
                .next()
                .unwrap_or("");
            if serving.lock().unwrap().disconnected.remove(path) {
                drop(socket);
                continue;
            }
            let paused = serving.lock().unwrap().paused.remove(path);
            if let Some(paused) = paused {
                let _ = paused.arrived.send(());
                let _ = paused.resume.await;
            }
            write_answer(socket, answer).await;
        }
    })
}

struct Answer {
    status: &'static str,
    headers: Vec<(String, String)>,
    body: String,
}

fn json_answer(status: &'static str, body: Value) -> Answer {
    Answer {
        status,
        headers: vec![("Cache-Control".into(), "no-store".into())],
        body: body.to_string(),
    }
}

fn oauth_error(status: &'static str, code: &str) -> Answer {
    json_answer(status, json!({"error": code, "error_description": code}))
}

async fn write_answer(mut socket: TcpStream, answer: Answer) {
    let content_type = if answer.body.is_empty() {
        "text/plain"
    } else {
        "application/json"
    };
    let mut head = format!(
        "HTTP/1.1 {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
        answer.status,
        answer.body.len()
    );
    for (name, value) in &answer.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let _ = socket.write_all(head.as_bytes()).await;
    let _ = socket.write_all(answer.body.as_bytes()).await;
    let _ = socket.shutdown().await;
}

/// `application/x-www-form-urlencoded` decoding, as the gateway's form parser does.
pub fn form_decode(raw: &str) -> Vec<(String, String)> {
    fn decode(text: &str) -> String {
        let bytes = text.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'+' => out.push(b' '),
                b'%' if i + 2 < bytes.len() => {
                    let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("zz");
                    match u8::from_str_radix(hex, 16) {
                        Ok(b) => {
                            out.push(b);
                            i += 2;
                        }
                        Err(_) => out.push(b'%'),
                    }
                }
                other => out.push(other),
            }
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }
    raw.split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(k), decode(v))
        })
        .collect()
}

/// base64url without padding of SHA-256(`text`), via the kernel's digest.
fn s256(text: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let hex = kernel::sha256_hex(text.as_bytes());
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex digest"))
        .collect();
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0_u32, |acc, (i, b)| acc | (u32::from(*b) << (16 - 8 * i)));
        let chars = chunk.len() + 1;
        for i in 0..chars {
            out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

/// The contract's App redirect rule: http, 127.0.0.1 or [::1], an explicit port, no user
/// information or fragment.
fn app_redirect_allowed(uri: &str) -> bool {
    let Some(rest) = uri.strip_prefix("http://") else {
        return false;
    };
    if uri.contains('#') {
        return false;
    }
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.contains('@') {
        return false;
    }
    let port = if let Some(v6) = authority.strip_prefix("[::1]:") {
        v6
    } else if let Some(v4) = authority.strip_prefix("127.0.0.1:") {
        v4
    } else {
        return false;
    };
    port.parse::<u16>().is_ok_and(|p| p != 0)
}

fn route(state: &Arc<Mutex<PeerState>>, request: &Request) -> Answer {
    let mut parts = request.line.split(' ');
    let method = parts.next().unwrap_or_default().to_string();
    let target = parts.next().unwrap_or_default().to_string();
    let (path, query) = target.split_once('?').unwrap_or((target.as_str(), ""));
    let mut peer = state.lock().unwrap();
    peer.requests.push(format!("{method} {path}"));
    if request.headers.iter().any(|(name, _)| name == "origin") {
        return json_answer(
            "403 Forbidden",
            json!({"code": 403, "message": "Origin denied", "reason": "CLIENT_ORIGIN_DENIED"}),
        );
    }
    if let Some(scripted) = peer.scripted.get_mut(path).and_then(VecDeque::pop_front) {
        return Answer {
            status: scripted.status,
            headers: scripted.headers,
            body: scripted.body,
        };
    }
    let origin = peer.origin.clone();
    let resource = format!("{origin}/api/v1/client");
    match (method.as_str(), path) {
        ("GET", "/.well-known/oauth-protected-resource/api/v1/client") => {
            json_answer("200 OK", peer.protected_resource.clone())
        }
        ("GET", "/.well-known/oauth-authorization-server") => {
            json_answer("200 OK", peer.authorization_server.clone())
        }
        ("POST", "/api/v1/mcp/oauth/register") => {
            let body = &request.body;
            let redirects: Vec<String> = body["redirect_uris"]
                .as_array()
                .map(|uris| {
                    uris.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if body["token_endpoint_auth_method"] != "none"
                || redirects.is_empty()
                || !redirects.iter().all(|uri| app_redirect_allowed(uri))
            {
                return oauth_error("400 Bad Request", "invalid_request");
            }
            peer.issued += 1;
            let client_id = format!("mcp_client_{}", peer.issued);
            peer.clients.insert(client_id.clone(), redirects.clone());
            json_answer(
                "201 Created",
                json!({"client_id": client_id, "client_name": body["client_name"],
                    "token_endpoint_auth_method": "none", "redirect_uris": redirects,
                    "grant_types": body["grant_types"], "response_types": body["response_types"],
                    "client_id_issued_at": 1_767_225_600}),
            )
        }
        ("GET", "/oauth/mcp/authorize") => {
            let params: HashMap<String, String> = form_decode(query).into_iter().collect();
            let get = |name: &str| params.get(name).map(String::as_str).unwrap_or_default();
            let client_id = get("client_id");
            let redirect_uri = get("redirect_uri");
            let registered = peer
                .clients
                .get(client_id)
                .is_some_and(|uris| uris.iter().any(|uri| uri == redirect_uri));
            if get("response_type") != "code"
                || !registered
                || get("scope") != "app"
                || get("resource") != resource
                || get("code_challenge_method") != "S256"
                || get("code_challenge").is_empty()
                || get("state").is_empty()
            {
                return oauth_error("400 Bad Request", "invalid_request");
            }
            let location = match peer.consent {
                Consent::GrantLimit => {
                    return json_answer(
                        "409 Conflict",
                        json!({"code": 409, "message": "App sign-ins are full", "reason": "APP_GRANT_LIMIT"}),
                    )
                }
                Consent::Deny => {
                    format!("{redirect_uri}?error=access_denied&state={}", get("state"))
                }
                Consent::Approve => {
                    peer.issued += 1;
                    let code = format!("mcp_code_{}", peer.issued);
                    let grant = CodeGrant {
                        client_id: client_id.to_string(),
                        redirect_uri: redirect_uri.to_string(),
                        challenge: get("code_challenge").to_string(),
                    };
                    peer.codes.insert(code.clone(), grant);
                    format!("{redirect_uri}?code={code}&state={}", get("state"))
                }
            };
            Answer {
                status: "302 Found",
                headers: vec![("Location".into(), location)],
                body: String::new(),
            }
        }
        ("POST", "/api/v1/mcp/oauth/token") => {
            let is_form = request.headers.iter().any(|(n, v)| {
                n == "content-type" && v.starts_with("application/x-www-form-urlencoded")
            });
            if !is_form {
                return oauth_error("400 Bad Request", "invalid_request");
            }
            if request.authorization.is_some() {
                return oauth_error("400 Bad Request", "invalid_client");
            }
            let form: HashMap<String, String> =
                form_decode(&request.raw_body).into_iter().collect();
            let get = |name: &str| form.get(name).map(String::as_str).unwrap_or_default();
            if get("grant_type") == "refresh_token" {
                if get("resource") != resource || get("scope") != "app" {
                    return oauth_error("400 Bad Request", "invalid_target");
                }
                let token = get("refresh_token");
                let Some(owner) = peer.active_refresh.remove(token) else {
                    if let Some(owner) = peer.consumed_refresh.get(token).cloned() {
                        revoke_client(&mut peer, &owner);
                    }
                    return oauth_error("400 Bad Request", "invalid_grant");
                };
                if owner != get("client_id") {
                    return oauth_error("400 Bad Request", "invalid_grant");
                }
                peer.consumed_refresh
                    .insert(token.to_string(), owner.clone());
                return issue_tokens(&mut peer, &owner);
            }
            if get("grant_type") != "authorization_code" {
                return oauth_error("400 Bad Request", "unsupported_grant_type");
            }
            if get("resource") != resource {
                return oauth_error("400 Bad Request", "invalid_target");
            }
            let Some(grant) = peer.codes.remove(get("code")) else {
                return oauth_error("400 Bad Request", "invalid_grant");
            };
            if grant.client_id != get("client_id")
                || grant.redirect_uri != get("redirect_uri")
                || s256(get("code_verifier")) != grant.challenge
            {
                return oauth_error("400 Bad Request", "invalid_grant");
            }
            issue_tokens(&mut peer, &grant.client_id)
        }
        ("POST", "/api/v1/mcp/oauth/revoke") => {
            if request.authorization.is_some() {
                return oauth_error("400 Bad Request", "invalid_client");
            }
            let form: HashMap<String, String> =
                form_decode(&request.raw_body).into_iter().collect();
            let client = form
                .get("client_id")
                .map(String::as_str)
                .unwrap_or_default();
            let token = form.get("token").map(String::as_str).unwrap_or_default();
            // Like the gateway's RevokeToken, a refresh token already used (rotated) still names
            // its grant, so revoking it ends the whole grant.
            let owner = peer
                .active_refresh
                .get(token)
                .or_else(|| peer.active_access.get(token))
                .or_else(|| peer.consumed_refresh.get(token))
                .cloned();
            if owner.as_deref() == Some(client) {
                revoke_client(&mut peer, client);
            }
            json_answer("200 OK", json!({}))
        }
        ("POST", "/api/v1/client/bootstrap") => {
            let token = request
                .authorization
                .as_deref()
                .unwrap_or_default()
                .strip_prefix("Bearer ")
                .unwrap_or_default();
            if !peer.active_access.contains_key(token) {
                return json_answer(
                    "401 Unauthorized",
                    json!({"code":401,"reason":"INVALID_APP_TOKEN","message":"expired"}),
                );
            }
            let (status, body) = bootstrap::route(&mut peer.bootstrap, request);
            json_answer(status, body)
        }
        ("GET", "/api/v1/client/account") => {
            let token = request
                .authorization
                .as_deref()
                .unwrap_or_default()
                .strip_prefix("Bearer ")
                .unwrap_or_default();
            if !peer.active_access.contains_key(token) {
                return json_answer(
                    "401 Unauthorized",
                    json!({"code":401,"reason":"INVALID_APP_TOKEN","message":"expired"}),
                );
            }
            json_answer(
                "200 OK",
                json!({"code":0,"message":"success","data":peer.account}),
            )
        }
        _ => Answer {
            status: "404 Not Found",
            headers: Vec::new(),
            body: String::new(),
        },
    }
}

fn revoke_client(peer: &mut PeerState, client: &str) {
    peer.active_refresh.retain(|_, owner| owner != client);
    peer.active_access.retain(|_, owner| owner != client);
}

fn issue_tokens(peer: &mut PeerState, client: &str) -> Answer {
    peer.issued += 1;
    let access = format!("app_at_peer_{}", peer.issued);
    let refresh = format!("app_rt_peer_{}", peer.issued);
    peer.active_refresh
        .insert(refresh.clone(), client.to_string());
    peer.active_access
        .insert(access.clone(), client.to_string());
    peer.refresh_tokens.push(refresh.clone());
    json_answer(
        "200 OK",
        json!({"access_token":access,"refresh_token":refresh,
        "token_type":"Bearer","expires_in":peer.access_lifetime,"scope":"app"}),
    )
}

/// A response as a browser received it.
pub struct BrowserResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl BrowserResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Sends `request` (a complete HTTP/1.1 request head) to `addr` and reads the whole response.
pub async fn send_raw(addr: &str, request: &str) -> std::io::Result<BrowserResponse> {
    let mut stream = TcpStream::connect(addr).await?;
    stream.write_all(request.as_bytes()).await?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await?;
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text.as_str(), ""));
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(n, v)| (n.trim().to_string(), v.trim().to_string()))
        .collect();
    Ok(BrowserResponse {
        status,
        headers,
        body: body.to_string(),
    })
}

/// A browser's plain `GET` of an `http://host:port/path?query` URL.
pub async fn browser_get(url: &str) -> std::io::Result<BrowserResponse> {
    let rest = url.strip_prefix("http://").expect("loopback http URL");
    let (authority, target) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    send_raw(
        authority,
        &format!("GET {target} HTTP/1.1\r\nHost: {authority}\r\nAccept: text/html\r\nConnection: close\r\n\r\n"),
    )
    .await
}
