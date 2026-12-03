//! 职责：本地环回 `pi` 模型网关代理（`ADR-018`），隔离上游凭据并桥接 `HttpModelClient`（WS 优先 + SSE 降级、`NET-050..062` 与 `NET-060` 有界重试）。
//! 边界与依赖：归属 `crates/net`，仅依赖 `kernel`（`CredentialProvider`、`pi` 契约）、`axum` 与同 crate `sse`，零 `store` 依赖。
//! 核心不变量/约束：仅绑定 `127.0.0.1:0`；严格校验 `Host`、拒收任何 `Origin`、常量时间比对单回合可吊销 Bearer 令牌；任何原始密钥绝不出现在响应、事件或日志中。

use std::convert::Infallible;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::Stream;
use kernel::pi::{GatewayCredentials, PiProxyEvent, PiProxyTokenGrant};
use kernel::{
    AppError, AppResult, CredentialProvider, ErrorClass, GlobalConfig, ModelClient,
    ModelStreamRequest, ReasoningEffort, StreamAttemptOutput,
};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot, watch};

use crate::sse::{
    is_bounded_rate_limit_retry, is_http_401_error, upstream_http_status, HttpModelClient,
    ResponsesSseEncoder,
};

const MAX_REQUEST_BODY_BYTES: usize = 32 * 1024 * 1024;
const MAX_BOUNDED_RATE_LIMIT_RETRIES: u32 = 3;

fn lock_mutex<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn read_lock<T>(rw: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    rw.read().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn write_lock<T>(rw: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    rw.write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Per-run registration parameters supplied by `app::pi::runtime` when issuing a bearer grant.
#[derive(Debug, Clone, Default)]
pub struct PiProxyRunSpec {
    pub run_id: String,
    pub conversation_id: String,
    pub prompt_cache_key: Option<String>,
    pub declared_tools: Vec<String>,
    pub cancel_rx: Option<watch::Receiver<bool>>,
}

struct ActiveRunSlot {
    slot_id: u64,
    grant: PiProxyTokenGrant,
    prompt_cache_key: Option<String>,
    declared_tools: Vec<String>,
    sideband_tx: mpsc::UnboundedSender<PiProxyEvent>,
    run_cancel_tx: watch::Sender<bool>,
    run_cancel_rx: watch::Receiver<bool>,
    revoked: AtomicBool,
}

struct ProxyState {
    port: u16,
    model_client: HttpModelClient,
    credentials: Arc<dyn CredentialProvider>,
    next_slot_id: AtomicU64,
    active_runs: RwLock<Vec<Arc<ActiveRunSlot>>>,
}

impl ProxyState {
    fn revoke_matching(&self, pred: impl Fn(&ActiveRunSlot) -> bool) -> bool {
        let mut guard = write_lock(&self.active_runs);
        let mut removed = false;
        guard.retain(|slot| {
            if !pred(slot) {
                return true;
            }
            slot.revoked.store(true, Ordering::Release);
            slot.run_cancel_tx.send_replace(true);
            removed = true;
            false
        });
        removed
    }

    fn authenticate_bearer(&self, candidate: &str) -> Option<Arc<ActiveRunSlot>> {
        let guard = read_lock(&self.active_runs);
        let mut matched: Option<Arc<ActiveRunSlot>> = None;
        for slot in guard.iter() {
            let eq = constant_time_eq(candidate.as_bytes(), slot.grant.token.as_bytes());
            if eq && !slot.revoked.load(Ordering::Acquire) && matched.is_none() {
                matched = Some(Arc::clone(slot));
            }
        }
        matched
    }
}

/// RAII lease for one active `pi` run's loopback proxy bearer token; revokes automatically on drop.
pub struct PiProxyRunLease {
    state: Arc<ProxyState>,
    slot_id: u64,
    grant: PiProxyTokenGrant,
}

impl PiProxyRunLease {
    // integration-test-hook: consumed by app::pi::runtime in Wave 3B and crates/net/tests/pi_gateway_proxy.rs
    pub fn grant(&self) -> &PiProxyTokenGrant {
        &self.grant
    }

    pub fn revoke(&self) -> bool {
        self.state.revoke_matching(|s| s.slot_id == self.slot_id)
    }
}

impl Drop for PiProxyRunLease {
    fn drop(&mut self) {
        let _revoked = self.revoke();
    }
}

struct ProxyInner {
    local_addr: SocketAddr,
    state: Arc<ProxyState>,
    shutdown_tx: Mutex<Option<oneshot::Sender<()>>>,
}

impl ProxyInner {
    fn trigger_shutdown(&self) {
        if let Some(tx) = lock_mutex(&self.shutdown_tx).take() {
            let _closed = tx.send(());
        }
    }
}

impl Drop for ProxyInner {
    fn drop(&mut self) {
        self.trigger_shutdown();
    }
}

/// Single-instance loopback HTTP proxy forwarding `pi` `/v1/responses` and `/v1/models` traffic
/// through `HttpModelClient` with `CredentialProvider`-managed credentials (`ADR-018`).
#[derive(Clone)]
pub struct PiGatewayProxy {
    inner: Arc<ProxyInner>,
}

type RunGrantTuple = (
    PiProxyTokenGrant,
    PiProxyRunLease,
    mpsc::UnboundedReceiver<PiProxyEvent>,
);

impl PiGatewayProxy {
    pub async fn new(credentials: Arc<dyn CredentialProvider>) -> AppResult<Self> {
        Self::bind(HttpModelClient::production()?, credentials).await
    }

    pub async fn bind(
        model_client: HttpModelClient,
        credentials: Arc<dyn CredentialProvider>,
    ) -> AppResult<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| proxy_err(ErrorClass::Transient, format!("Bind 127.0.0.1:0: {e}")))?;
        let local_addr = listener
            .local_addr()
            .map_err(|e| proxy_err(ErrorClass::Transient, format!("Local addr: {e}")))?;
        if !local_addr.ip().is_loopback() {
            return Err(proxy_err(ErrorClass::Bug, "Non-loopback bind".into()));
        }
        let state = Arc::new(ProxyState {
            port: local_addr.port(),
            model_client,
            credentials,
            next_slot_id: AtomicU64::new(1),
            active_runs: RwLock::new(Vec::new()),
        });
        let guard = middleware::from_fn_with_state(Arc::clone(&state), enforce_security);
        let app = Router::new()
            .route("/v1/responses", post(handle_responses))
            .route("/v1/models", get(handle_models))
            .fallback(handle_not_found)
            .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY_BYTES))
            .with_state(Arc::clone(&state))
            .layer(guard);
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
        tokio::spawn(async move {
            let graceful = async move { drop(shutdown_rx.await) };
            if let Err(err) = axum::serve(listener, app)
                .with_graceful_shutdown(graceful)
                .await
            {
                tracing::warn!("pi loopback gateway proxy listener error: {err}");
            }
        });
        let shutdown_tx = Mutex::new(Some(shutdown_tx));
        Ok(Self {
            inner: Arc::new(ProxyInner {
                local_addr,
                state,
                shutdown_tx,
            }),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.inner.local_addr
    }

    pub fn port(&self) -> u16 {
        self.local_addr().port()
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port())
    }

    // integration-test-hook: consumed by app::pi::runtime in Wave 3B and crates/net/tests/pi_gateway_proxy.rs
    pub fn issue_run_grant(&self, spec: PiProxyRunSpec) -> AppResult<RunGrantTuple> {
        let token = generate_run_bearer_token()?;
        let run_id = match spec.run_id.trim() {
            "" => uuid::Uuid::new_v4().to_string(),
            trimmed => trimmed.to_owned(),
        };
        let grant = PiProxyTokenGrant {
            token,
            base_url: self.base_url(),
            run_id,
        };
        let conv = spec.conversation_id.trim();
        let prompt_cache_key = spec
            .prompt_cache_key
            .filter(|k| !k.trim().is_empty())
            .or_else(|| (!conv.is_empty()).then(|| conv.to_owned()));
        let (sideband_tx, sideband_rx) = mpsc::unbounded_channel();
        let (run_cancel_tx, run_cancel_rx) = watch::channel(false);
        if let Some(mut parent_cancel) = spec.cancel_rx {
            if *parent_cancel.borrow() {
                run_cancel_tx.send_replace(true);
            } else {
                let tx = run_cancel_tx.clone();
                tokio::spawn(async move {
                    if parent_cancel.wait_for(|c| *c).await.is_ok() {
                        tx.send_replace(true);
                    }
                });
            }
        }
        let slot_id = self
            .inner
            .state
            .next_slot_id
            .fetch_add(1, Ordering::Relaxed);
        let slot = Arc::new(ActiveRunSlot {
            slot_id,
            grant: grant.clone(),
            prompt_cache_key,
            declared_tools: spec.declared_tools,
            sideband_tx,
            run_cancel_tx,
            run_cancel_rx,
            revoked: AtomicBool::new(false),
        });
        write_lock(&self.inner.state.active_runs).push(slot);
        let state = Arc::clone(&self.inner.state);
        let lease = PiProxyRunLease {
            state,
            slot_id,
            grant: grant.clone(),
        };
        Ok((grant, lease, sideband_rx))
    }

    // integration-test-hook: consumed by app::pi::runtime in Wave 3B and crates/net/tests/pi_gateway_proxy.rs
    pub fn revoke_run(&self, run_id: &str) -> bool {
        self.inner
            .state
            .revoke_matching(|s| s.grant.run_id == run_id)
    }

    // integration-test-hook: consumed by app::pi::runtime in Wave 3B and crates/net/tests/pi_gateway_proxy.rs
    pub fn shutdown(&self) {
        self.inner.trigger_shutdown();
    }
}

fn proxy_err(class: ErrorClass, detail: String) -> AppError {
    AppError::coded("NET-070", class, detail)
}

fn generate_run_bearer_token() -> AppResult<String> {
    let mut raw = [0_u8; 32];
    getrandom::fill(&mut raw)
        .map_err(|e| proxy_err(ErrorClass::Bug, format!("CSPRNG failed: {e}")))?;
    Ok(format!("noexp_rt_{}", kernel::sha256_hex(&raw)))
}

fn constant_time_eq(lhs: &[u8], rhs: &[u8]) -> bool {
    let mut diff = lhs.len() ^ rhs.len();
    for idx in 0..lhs.len().max(rhs.len()) {
        let a = lhs.get(idx).copied().unwrap_or(0);
        let b = rhs.get(idx).copied().unwrap_or(0);
        diff |= usize::from(a ^ b);
    }
    std::hint::black_box(diff) == 0
}

fn forbidden(msg: &str) -> Response {
    json_error_response(StatusCode::FORBIDDEN, "NET-071", "user_fixable", msg)
}

fn unauthorized(msg: &str) -> Response {
    json_error_response(StatusCode::UNAUTHORIZED, "NET-072", "user_fixable", msg)
}

fn bad_request(msg: &str) -> Response {
    json_error_response(StatusCode::BAD_REQUEST, "NET-073", "user_fixable", msg)
}

fn check_host_and_origin(headers: &HeaderMap, port: u16) -> Result<(), Response> {
    if headers.contains_key(header::ORIGIN) {
        return Err(forbidden("Origin header forbidden on loopback proxy"));
    }
    let mut hosts = headers.get_all(header::HOST).iter();
    let Some(raw_host) = hosts.next() else {
        return Err(forbidden("Missing Host header on loopback proxy"));
    };
    if hosts.next().is_some() {
        return Err(forbidden("Duplicate Host headers forbidden"));
    }
    let Ok(host_str) = raw_host.to_str() else {
        return Err(forbidden("Malformed Host header"));
    };
    let norm = host_str.trim().to_ascii_lowercase();
    if norm != format!("127.0.0.1:{port}") && norm != format!("localhost:{port}") {
        return Err(forbidden("Disallowed Host header on loopback proxy"));
    }
    Ok(())
}

async fn enforce_security(
    State(state): State<Arc<ProxyState>>,
    mut req: Request,
    next: Next,
) -> Response {
    if let Err(resp) = check_host_and_origin(req.headers(), state.port) {
        return resp;
    }
    let Some(slot) = extract_bearer_token(req.headers()).and_then(|t| state.authenticate_bearer(t))
    else {
        return unauthorized("Missing, invalid, or revoked run Bearer token");
    };
    req.extensions_mut().insert(slot);
    next.run(req).await
}

fn extract_bearer_token(headers: &HeaderMap) -> Option<&str> {
    let mut auths = headers.get_all(header::AUTHORIZATION).iter();
    let raw = auths.next()?.to_str().ok()?.trim();
    if auths.next().is_some() {
        return None;
    }
    let (scheme, rest) = raw.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("Bearer")
        .then(|| rest.trim())
        .filter(|t| !t.is_empty())
}

async fn handle_not_found() -> Response {
    json_error_response(
        StatusCode::NOT_FOUND,
        "NET-073",
        "user_fixable",
        "Not found",
    )
}

async fn prepare_upstream(
    state: &ProxyState,
    slot: &ActiveRunSlot,
) -> Result<(HttpModelClient, GlobalConfig, Vec<String>), (AppError, String)> {
    let creds = state
        .credentials
        .resolve_gateway_credentials()
        .await
        .map_err(|e| scrub_err_pair(e, &[&slot.grant.token]))?;
    let secrets = collect_secret_material(&creds, &slot.grant.token);
    let refs: Vec<&str> = secrets.iter().map(String::as_str).collect();
    let (client, gw_base) = state
        .model_client
        .for_proxy_credentials(&creds.base_url, &creds.extra_headers)
        .map_err(|e| scrub_err_pair(e, &refs))?;
    let raw_key = creds.api_key.expose().to_owned();
    let mut cfg = GlobalConfig::default();
    cfg.gateway_base_url = gw_base;
    cfg.has_api_key = !raw_key.trim().is_empty();
    cfg.api_key = raw_key;
    cfg.gateway_transport = creds.transport;
    Ok((client, cfg, secrets))
}

fn scrub_err_pair(err: AppError, secrets: &[&str]) -> (AppError, String) {
    let detail = scrub_secrets(err.detail(), secrets);
    (err, detail)
}

async fn handle_models(State(state): State<Arc<ProxyState>>, req: Request) -> Response {
    let Some(slot) = req.extensions().get::<Arc<ActiveRunSlot>>().cloned() else {
        return unauthorized("Missing authenticated run context");
    };
    let mut oauth_refreshed = false;
    loop {
        let (client, cfg, secrets) = match prepare_upstream(&state, &slot).await {
            Ok(ready) => ready,
            Err((e, detail)) => return app_error_response(&e, &detail),
        };
        let refs: Vec<&str> = secrets.iter().map(String::as_str).collect();
        match client.sync_gateway_models(&cfg).await {
            Ok(models) => {
                let data: Vec<Value> = models
                    .into_iter()
                    .map(|m| {
                        json!({
                            "id": m.id, "object": "model", "owned_by": m.provider,
                            "type": "model", "display_name": m.name
                        })
                    })
                    .collect();
                return (
                    StatusCode::OK,
                    Json(json!({ "object": "list", "data": data })),
                )
                    .into_response();
            }
            Err(e) if !oauth_refreshed && is_http_401_error(&e) => {
                oauth_refreshed = true;
                match state.credentials.refresh_oauth_if_needed().await {
                    Ok(true) => continue,
                    Ok(false) => {}
                    Err(refresh_err) => {
                        let msg = scrub_secrets(refresh_err.detail(), &refs);
                        tracing::warn!("OAuth refresh after /v1/models 401 failed: {msg}");
                    }
                }
                return app_error_response(&e, &scrub_secrets(e.detail(), &refs));
            }
            Err(e) => return app_error_response(&e, &scrub_secrets(e.detail(), &refs)),
        }
    }
}

#[derive(Deserialize)]
struct RawReasoningField {
    effort: Option<String>,
}

#[derive(Deserialize)]
struct IncomingResponsesBody {
    model: Option<String>,
    instructions: Option<String>,
    input: Option<Value>,
    tools: Option<Value>,
    reasoning: Option<RawReasoningField>,
    reasoning_effort: Option<String>,
    prompt_cache_key: Option<String>,
    stream: Option<bool>,
}

struct ParsedResponsesRequest {
    model: String,
    instructions: String,
    input: Vec<Value>,
    tools: Vec<Value>,
    declared_tools: Vec<String>,
    reasoning_effort: ReasoningEffort,
    prompt_cache_key: Option<String>,
    stream: bool,
}

fn parse_responses_body(
    raw: &[u8],
    slot: &ActiveRunSlot,
) -> Result<ParsedResponsesRequest, Response> {
    let body: IncomingResponsesBody =
        serde_json::from_slice(raw).map_err(|_| bad_request("Invalid /v1/responses JSON body"))?;
    let model = body
        .model
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .ok_or_else(|| bad_request("Non-empty 'model' field required"))?
        .to_owned();
    let instructions = body.instructions.unwrap_or_else(String::new);
    let input = match body.input {
        Some(Value::Array(items)) => items,
        Some(Value::String(text)) => {
            vec![json!({ "role": "user", "content": [{ "type": "input_text", "text": text }] })]
        }
        _ => return Err(bad_request("Field 'input' must be an array or string")),
    };
    let (tools, declared_tools) = match body.tools {
        Some(Value::Array(arr)) => {
            let names = arr.iter().filter_map(extract_tool_name).collect();
            (arr, names)
        }
        Some(Value::Null) | None => (Vec::new(), slot.declared_tools.clone()),
        Some(_) => return Err(bad_request("Field 'tools' must be an array")),
    };
    let effort_raw = body
        .reasoning
        .and_then(|r| r.effort)
        .or(body.reasoning_effort);
    let reasoning_effort = parse_effort(effort_raw.as_deref());
    let prompt_cache_key = body
        .prompt_cache_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| slot.prompt_cache_key.clone());
    Ok(ParsedResponsesRequest {
        model,
        instructions,
        input,
        tools,
        declared_tools,
        reasoning_effort,
        prompt_cache_key,
        stream: body.stream.unwrap_or(true),
    })
}

fn parse_effort(raw: Option<&str>) -> ReasoningEffort {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("minimal" | "low") => ReasoningEffort::Low,
        Some("medium") => ReasoningEffort::Medium,
        Some("high") => ReasoningEffort::High,
        Some("xhigh") => ReasoningEffort::XHigh,
        Some("max") => ReasoningEffort::Max,
        _ => ReasoningEffort::Default,
    }
}

fn extract_tool_name(tool: &Value) -> Option<String> {
    tool.get("name")
        .and_then(Value::as_str)
        .or_else(|| tool.pointer("/function/name").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

async fn handle_responses(
    State(state): State<Arc<ProxyState>>,
    req: Request,
) -> Result<Response, Response> {
    let slot = req
        .extensions()
        .get::<Arc<ActiveRunSlot>>()
        .cloned()
        .ok_or_else(|| unauthorized("Missing authenticated run context"))?;
    let body_bytes = axum::body::to_bytes(req.into_body(), MAX_REQUEST_BODY_BYTES)
        .await
        .map_err(|_| {
            json_error_response(
                StatusCode::PAYLOAD_TOO_LARGE,
                "NET-073",
                "user_fixable",
                "Body too large",
            )
        })?;
    let parsed = parse_responses_body(&body_bytes, &slot)?;
    let (head_tx, head_rx) = oneshot::channel::<Response>();
    tokio::spawn(async move { execute_turn_with_retries(state, slot, parsed, head_tx).await });
    Ok(head_rx.await.unwrap_or_else(|_| cancelled_response()))
}

struct CancelOnDropStream {
    rx: mpsc::UnboundedReceiver<Result<Bytes, Infallible>>,
    completed: Arc<AtomicBool>,
    cancel_tx: watch::Sender<bool>,
}

impl Stream for CancelOnDropStream {
    type Item = Result<Bytes, Infallible>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.rx.poll_recv(cx)
    }
}

impl Drop for CancelOnDropStream {
    fn drop(&mut self) {
        if !self.completed.load(Ordering::Acquire) {
            self.cancel_tx.send_replace(true);
        }
    }
}

struct TurnResponder {
    stream_mode: bool,
    head_tx: Option<oneshot::Sender<Response>>,
    sse_tx: Option<mpsc::UnboundedSender<Result<Bytes, Infallible>>>,
    stream_completed: Arc<AtomicBool>,
    run_cancel_tx: watch::Sender<bool>,
    accepted: bool,
    encoder: ResponsesSseEncoder,
}

impl TurnResponder {
    fn new(
        stream_mode: bool,
        head_tx: oneshot::Sender<Response>,
        run_cancel_tx: watch::Sender<bool>,
        model: &str,
    ) -> Self {
        Self {
            stream_mode,
            head_tx: Some(head_tx),
            sse_tx: None,
            stream_completed: Arc::new(AtomicBool::new(false)),
            run_cancel_tx,
            accepted: false,
            encoder: ResponsesSseEncoder::new(model),
        }
    }

    fn ensure_open(&mut self) {
        if self.accepted {
            return;
        }
        self.accepted = true;
        if !self.stream_mode {
            return;
        }
        let Some(head_tx) = self.head_tx.take() else {
            return;
        };
        let (sse_tx, sse_rx) = mpsc::unbounded_channel();
        let body = CancelOnDropStream {
            rx: sse_rx,
            completed: Arc::clone(&self.stream_completed),
            cancel_tx: self.run_cancel_tx.clone(),
        };
        let mut resp = Response::new(Body::from_stream(body));
        *resp.status_mut() = StatusCode::OK;
        let ct = header::HeaderValue::from_static("text/event-stream; charset=utf-8");
        resp.headers_mut().insert(header::CONTENT_TYPE, ct);
        let cc = header::HeaderValue::from_static("no-cache");
        resp.headers_mut().insert(header::CACHE_CONTROL, cc);
        drop(head_tx.send(resp));
        if let Some(frame) = self.encoder.encode_start() {
            drop(sse_tx.send(Ok(frame)));
        }
        self.sse_tx = Some(sse_tx);
    }

    fn send_frames(&self, frames: Vec<Bytes>) {
        if let Some(ref tx) = self.sse_tx {
            for frame in frames {
                drop(tx.send(Ok(frame)));
            }
        }
    }

    fn on_delta(&mut self, reasoning_delta: &str, text_delta: &str) {
        self.ensure_open();
        let frames = self.encoder.encode_delta(reasoning_delta, text_delta);
        self.send_frames(frames);
    }

    fn finish_completed(&mut self, out: &StreamAttemptOutput, declared_tools: &[String]) {
        self.ensure_open();
        let (frames, done_json) = self.encoder.encode_completed(out, declared_tools);
        if !self.stream_mode {
            if let Some(tx) = self.head_tx.take() {
                drop(tx.send((StatusCode::OK, Json(done_json)).into_response()));
            }
            return;
        }
        self.send_frames(frames);
        self.stream_completed.store(true, Ordering::Release);
        self.sse_tx = None;
    }

    fn finish_error(&mut self, err: &AppError, detail: &str) {
        if let Some(tx) = self.head_tx.take() {
            drop(tx.send(app_error_response(err, detail)));
            return;
        }
        let frame = self.encoder.encode_error(err.code(), detail);
        self.send_frames(vec![frame]);
        self.stream_completed.store(true, Ordering::Release);
        self.sse_tx = None;
    }

    fn finish_cancelled(&mut self) {
        if let Some(tx) = self.head_tx.take() {
            drop(tx.send(cancelled_response()));
            return;
        }
        self.stream_completed.store(true, Ordering::Release);
        self.sse_tx = None;
    }
}

fn cancelled_response() -> Response {
    json_error_response(
        StatusCode::SERVICE_UNAVAILABLE,
        "NET-070",
        "transient",
        "Run cancelled",
    )
}

async fn execute_turn_with_retries(
    state: Arc<ProxyState>,
    slot: Arc<ActiveRunSlot>,
    parsed: ParsedResponsesRequest,
    initial_head_tx: oneshot::Sender<Response>,
) {
    let mut head_holder = Some(initial_head_tx);
    let mut retries_used: u32 = 0;
    let mut oauth_refreshed = false;
    loop {
        let Some(head_tx) = head_holder.take() else {
            return;
        };
        let (turn_client, config, secrets) = match prepare_upstream(&state, &slot).await {
            Ok(ready) => ready,
            Err((e, detail)) => {
                emit_terminal(&slot, e.code(), &detail, false);
                drop(head_tx.send(app_error_response(&e, &detail)));
                return;
            }
        };
        let secret_refs: Vec<&str> = secrets.iter().map(String::as_str).collect();
        let cancel_tx = slot.run_cancel_tx.clone();
        let responder = Mutex::new(TurnResponder::new(
            parsed.stream,
            head_tx,
            cancel_tx,
            &parsed.model,
        ));
        let on_accepted = || {
            lock_mutex(&responder).ensure_open();
            Ok(())
        };
        let on_delta = |r: &str, t: &str| lock_mutex(&responder).on_delta(r, t);
        let mut cancel_rx = slot.run_cancel_rx.clone();
        let model_req = ModelStreamRequest {
            directory_wait: Duration::ZERO,
            config: &config,
            model: &parsed.model,
            instructions: &parsed.instructions,
            input: parsed.input.as_slice().into(),
            tools: &parsed.tools,
            reasoning_effort: parsed.reasoning_effort,
            on_accepted: Some(&on_accepted),
            on_notice: None,
            prompt_cache_key: parsed.prompt_cache_key.as_deref(),
        };
        match turn_client
            .stream_turn(model_req, &mut cancel_rx, &on_delta)
            .await
        {
            Ok(out) if out.cancelled => return lock_mutex(&responder).finish_cancelled(),
            Ok(out) => {
                emit_sideband(&slot, PiProxyEvent::Usage(out.reported_usage));
                return lock_mutex(&responder).finish_completed(&out, &parsed.declared_tools);
            }
            Err(err) => {
                let (was_accepted, recovered_tx) = {
                    let mut g = lock_mutex(&responder);
                    let has_partial =
                        !err.partial_content.is_empty() || !err.partial_reasoning.is_empty();
                    let acc = g.accepted || has_partial;
                    let tx = if acc { None } else { g.head_tx.take() };
                    (acc, tx)
                };
                if !was_accepted {
                    let Some(tx) = recovered_tx else {
                        return;
                    };
                    if !oauth_refreshed && is_http_401_error(&err.error) {
                        oauth_refreshed = true;
                        match state.credentials.refresh_oauth_if_needed().await {
                            Ok(true) => {
                                head_holder = Some(tx);
                                continue;
                            }
                            Ok(false) => {}
                            Err(refresh_err) => {
                                let msg = scrub_secrets(refresh_err.detail(), &secret_refs);
                                tracing::warn!(
                                    "OAuth refresh after /v1/responses 401 failed: {msg}"
                                );
                            }
                        }
                    }
                    if retries_used < MAX_BOUNDED_RATE_LIMIT_RETRIES
                        && is_bounded_rate_limit_retry(&err)
                    {
                        retries_used += 1;
                        let code = err.error.code().to_owned();
                        let wait = err.retry_after.unwrap_or(Duration::ZERO);
                        let tr = PiProxyEvent::TransientError {
                            code: code.clone(),
                            retry_after: Some(wait),
                        };
                        emit_sideband(&slot, tr);
                        if !sleep_or_cancel(wait, &mut cancel_rx).await {
                            drop(tx.send(cancelled_response()));
                            return;
                        }
                        let rst = PiProxyEvent::AttemptReset {
                            attempt: retries_used + 1,
                            reason_code: code,
                        };
                        emit_sideband(&slot, rst);
                        head_holder = Some(tx);
                        continue;
                    }
                    let detail = scrub_secrets(err.error.detail(), &secret_refs);
                    emit_terminal(&slot, err.error.code(), &detail, false);
                    drop(tx.send(app_error_response(&err.error, &detail)));
                    return;
                }
                let detail = scrub_secrets(err.error.detail(), &secret_refs);
                emit_terminal(&slot, err.error.code(), &detail, true);
                return lock_mutex(&responder).finish_error(&err.error, &detail);
            }
        }
    }
}

fn collect_secret_material(creds: &GatewayCredentials, run_token: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in std::iter::once(creds.api_key.expose())
        .chain(creds.extra_headers.iter().map(|(_, v)| v.as_str()))
        .chain(std::iter::once(run_token))
    {
        if !raw.is_empty() {
            out.push(raw.to_owned());
        }
        let trimmed = raw.trim();
        if !trimmed.is_empty() && trimmed != raw {
            out.push(trimmed.to_owned());
        }
    }
    out.sort_by_key(|b| std::cmp::Reverse(b.len()));
    out.dedup();
    out
}

fn scrub_secrets(input: &str, secrets: &[&str]) -> String {
    let mut sanitized = input.to_owned();
    for &secret in secrets {
        if !secret.is_empty() && sanitized.contains(secret) {
            sanitized = sanitized.replace(secret, "[REDACTED]");
        }
    }
    sanitized
}

async fn sleep_or_cancel(duration: Duration, cancel_rx: &mut watch::Receiver<bool>) -> bool {
    if *cancel_rx.borrow() {
        return false;
    }
    if duration.is_zero() {
        tokio::task::yield_now().await;
        return !*cancel_rx.borrow();
    }
    let survived = tokio::select! {
        biased;
        cancelled = async { cancel_rx.wait_for(|c| *c).await.is_ok() } => !cancelled,
        () = tokio::time::sleep(duration) => true,
    };
    survived && !*cancel_rx.borrow()
}

fn emit_sideband(slot: &ActiveRunSlot, event: PiProxyEvent) {
    drop(slot.sideband_tx.send(event));
}

fn emit_terminal(slot: &ActiveRunSlot, code: &str, detail: &str, upstream_accepted: bool) {
    let ev = PiProxyEvent::TerminalError {
        code: code.to_owned(),
        detail: detail.to_owned(),
        upstream_accepted,
    };
    emit_sideband(slot, ev);
}

fn app_error_response(err: &AppError, redacted_detail: &str) -> Response {
    let status = StatusCode::from_u16(upstream_http_status(err)).unwrap_or(StatusCode::BAD_GATEWAY);
    let error_type = match err.class() {
        ErrorClass::UserFixable => "user_fixable",
        ErrorClass::Transient => "transient",
        ErrorClass::Bug => "bug",
    };
    json_error_response(status, err.code(), error_type, redacted_detail)
}

fn json_error_response(status: StatusCode, code: &str, kind: &str, msg: &str) -> Response {
    (
        status,
        Json(json!({ "error": { "code": code, "type": kind, "message": msg } })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_eq_and_secret_scrubbing_hold_across_mutations_and_prefixes() {
        let token = generate_run_bearer_token().expect("token");
        assert!(constant_time_eq(token.as_bytes(), token.as_bytes()));
        for idx in 0..token.len() {
            let mut m = token.clone().into_bytes();
            m[idx] ^= 0x01;
            assert!(!constant_time_eq(token.as_bytes(), &m));
        }
        let creds = GatewayCredentials {
            base_url: kernel::DEFAULT_GATEWAY_URL.to_owned(),
            api_key: kernel::Secret::new("sk-noexp-super-secret-long"),
            transport: kernel::GatewayTransport::Http,
            extra_headers: vec![("x-k".into(), "sk-noexp-super".into())],
        };
        let secrets = collect_secret_material(&creds, &token);
        let refs: Vec<&str> = secrets.iter().map(String::as_str).collect();
        let leaked = format!("Echo sk-noexp-super-secret-long {token} sk-noexp-super!");
        assert_eq!(
            scrub_secrets(&leaked, &refs),
            "Echo [REDACTED] [REDACTED] [REDACTED]!"
        );
    }
}
