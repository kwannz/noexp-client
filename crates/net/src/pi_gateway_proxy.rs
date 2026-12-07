//! 职责：本地环回 `pi` 模型网关代理（`ADR-018`），隔离上游凭据并桥接 `HttpModelClient`（WS 优先 + SSE 降级、`NET-050..062` 与 `NET-060` 有界重试）。
//! 边界与依赖：归属 `crates/net`，仅依赖 `kernel`（`CredentialProvider`、`pi` 契约）、`axum` 与同 crate `sse`，零 `store` 依赖。
//! 核心不变量/约束：仅绑定 `127.0.0.1:0`；严格校验 `Host`、拒收任何 `Origin`、常量时间比对单回合可吊销 Bearer 令牌；任何原始密钥绝不出现在响应、事件或日志中。

use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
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
use kernel::pi::{PiProxyEvent, PiProxyTokenGrant};
use kernel::{
    AppError, AppResult, CredentialProvider, ErrorClass, GlobalConfig, ModelClient,
    ModelProviderConfig, ModelStreamRequest, ProviderApiKind, StreamAttemptOutput,
    NOEXP_PROVIDER_ID,
};
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot, watch};

use crate::responses::request::{
    collect_secret_material, constant_time_eq, parse_responses_payload, scrub_secrets,
    ParsedResponsesRequest,
};
pub use crate::responses::{WsLaneKind, WsPoolKey, DEFAULT_WS_IDLE_TTL};
use crate::sse::{
    is_bounded_rate_limit_retry, is_http_401_error, upstream_http_status, HttpModelClient,
    ResponsesSseEncoder,
};

#[path = "pi_gateway_proxy_flow.rs"]
mod flow;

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
    pub provider_id: String,
    pub allowed_models: Vec<String>,
    pub prompt_cache_key: Option<String>,
    pub declared_tools: Vec<String>,
    pub cancel_rx: Option<watch::Receiver<bool>>,
}

struct ActiveRunSlot {
    slot_id: u64,
    grant: PiProxyTokenGrant,
    conversation_scope: String,
    provider_id: String,
    lane: WsLaneKind,
    prompt_cache_key: Option<String>,
    declared_tools: Vec<String>,
    allowed_models: RwLock<Vec<String>>,
    sideband_tx: mpsc::UnboundedSender<PiProxyEvent>,
    run_cancel_tx: watch::Sender<bool>,
    run_cancel_rx: watch::Receiver<bool>,
    revoked: AtomicBool,
}

fn is_transient_ws_scope(scope: &str, lane: &WsLaneKind) -> bool {
    scope.starts_with("anon-run:")
        || matches!(lane, WsLaneKind::Compaction)
        || matches!(lane, WsLaneKind::Side(tag) if tag.starts_with("sub:"))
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
        let mut to_evict: Vec<(String, WsLaneKind)> = Vec::new();
        let mut removed = false;
        {
            let mut guard = write_lock(&self.active_runs);
            guard.retain(|slot| {
                if !pred(slot) {
                    return true;
                }
                slot.revoked.store(true, Ordering::Release);
                slot.run_cancel_tx.send_replace(true);
                if is_transient_ws_scope(&slot.conversation_scope, &slot.lane) {
                    to_evict.push((slot.conversation_scope.clone(), slot.lane.clone()));
                }
                removed = true;
                false
            });
        }
        if !to_evict.is_empty() {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                let sessions = self.model_client.sessions.clone();
                handle.spawn(async move {
                    for (conv, lane) in to_evict {
                        sessions.evict_conversation_lane(&conv, Some(&lane)).await;
                    }
                });
            }
        }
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

    // integration-test-hook: crates/net/tests/pi_gateway_proxy.rs pins allowed model IDs per run slot
    pub fn restrict_models(&self, allowed_models: Vec<String>) {
        let guard = read_lock(&self.state.active_runs);
        if let Some(slot) = guard.iter().find(|s| s.slot_id == self.slot_id) {
            *write_lock(&slot.allowed_models) = allowed_models;
        }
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

type ShutdownVec = Mutex<Vec<oneshot::Sender<()>>>;

struct ProxyInner {
    local_addr: SocketAddr,
    uds_dir: Option<PathBuf>,
    uds_path: Option<PathBuf>,
    state: Arc<ProxyState>,
    shutdowns: ShutdownVec,
}

impl ProxyInner {
    fn stop_all(&self) {
        for tx in lock_mutex(&self.shutdowns).drain(..) {
            let _closed = tx.send(());
        }
        if let Some(ref dir) = self.uds_dir {
            let _rm = std::fs::remove_dir_all(dir);
        }
    }
}

impl Drop for ProxyInner {
    fn drop(&mut self) {
        self.stop_all();
    }
}

#[cfg(unix)]
fn bind_proxy_uds_listener() -> AppResult<(PathBuf, PathBuf, tokio::net::UnixListener)> {
    use std::os::unix::fs::PermissionsExt;
    let base = std::env::temp_dir();
    let root = if base.as_os_str().len() <= 64 {
        base
    } else {
        PathBuf::from("/tmp")
    };
    let dir = root.join(format!(
        "nxpgw-{}",
        &uuid::Uuid::new_v4().simple().to_string()[..12]
    ));
    std::fs::create_dir_all(&dir)
        .map_err(|e| proxy_err(ErrorClass::Transient, format!("Create proxy UDS dir: {e}")))?;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).map_err(|e| {
        proxy_err(
            ErrorClass::Transient,
            format!("Chmod 0700 proxy UDS dir: {e}"),
        )
    })?;
    let sock_path = dir.join("p.sock");
    let listener = tokio::net::UnixListener::bind(&sock_path)
        .map_err(|e| proxy_err(ErrorClass::Transient, format!("Bind proxy UDS: {e}")))?;
    std::fs::set_permissions(&sock_path, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| proxy_err(ErrorClass::Transient, format!("Chmod 0600 proxy UDS: {e}")))?;
    Ok((dir, sock_path, listener))
}

/// Single-instance loopback HTTP/UDS proxy forwarding `pi` `/v1/responses` and `/v1/models` traffic.
#[derive(Clone)]
pub struct PiGatewayProxy {
    inner: Arc<ProxyInner>,
}

type SidebandRx = mpsc::UnboundedReceiver<PiProxyEvent>;
type RunGrantTuple = (PiProxyTokenGrant, PiProxyRunLease, SidebandRx);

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
        let mut shutdowns = Vec::with_capacity(2);
        let (tcp_tx, tcp_rx) = oneshot::channel::<()>();
        shutdowns.push(tcp_tx);
        let tcp_app = app.clone();
        tokio::spawn(async move {
            let graceful = async move { drop(tcp_rx.await) };
            if let Err(err) = axum::serve(listener, tcp_app)
                .with_graceful_shutdown(graceful)
                .await
            {
                tracing::warn!("pi loopback gateway proxy listener error: {err}");
            }
        });
        #[cfg(unix)]
        let (uds_dir, uds_path) = {
            let (dir, sock, uds_listener) = bind_proxy_uds_listener()?;
            let (uds_tx, uds_rx) = oneshot::channel::<()>();
            shutdowns.push(uds_tx);
            tokio::spawn(async move {
                let graceful = async move { drop(uds_rx.await) };
                if let Err(err) = axum::serve(uds_listener, app)
                    .with_graceful_shutdown(graceful)
                    .await
                {
                    tracing::warn!("pi UDS gateway proxy listener error: {err}");
                }
            });
            (Some(dir), Some(sock))
        };
        #[cfg(not(unix))]
        let (uds_dir, uds_path) = (None, None);

        let inner = ProxyInner {
            local_addr,
            uds_dir,
            uds_path,
            state,
            shutdowns: Mutex::new(shutdowns),
        };
        Ok(Self {
            inner: Arc::new(inner),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.inner.local_addr
    }

    pub fn port(&self) -> u16 {
        self.inner.local_addr.port()
    }

    pub fn unix_socket_path(&self) -> Option<&Path> {
        self.inner.uds_path.as_deref()
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port())
    }

    // integration-test-hook: consumed by app::pi::runtime in Wave 3B and crates/net/tests/pi_gateway_proxy.rs
    pub fn issue_run_grant(&self, spec: PiProxyRunSpec) -> AppResult<RunGrantTuple> {
        self.issue_scoped_run_grant(spec, WsLaneKind::Main)
    }

    pub fn issue_scoped_run_grant(
        &self,
        spec: PiProxyRunSpec,
        lane: WsLaneKind,
    ) -> AppResult<RunGrantTuple> {
        let token = generate_run_bearer_token()?;
        let trimmed = spec.run_id.trim();
        let run_id = if trimmed.is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            trimmed.to_owned()
        };
        let grant = PiProxyTokenGrant {
            token,
            base_url: self.base_url(),
            run_id: run_id.clone(),
        };
        let conv = spec.conversation_id.trim();
        let conversation_scope = if conv.is_empty() {
            format!("anon-run:{run_id}")
        } else {
            conv.to_owned()
        };
        let prompt_cache_key = spec
            .prompt_cache_key
            .filter(|k| !k.trim().is_empty())
            .or_else(|| (!conv.is_empty()).then(|| conv.to_owned()));
        let (sideband_tx, sideband_rx) = mpsc::unbounded_channel();
        let (run_cancel_tx, run_cancel_rx) = watch::channel(false);
        if let Some(mut parent) = spec.cancel_rx {
            if *parent.borrow() {
                run_cancel_tx.send_replace(true);
            } else {
                let tx = run_cancel_tx.clone();
                tokio::spawn(async move {
                    if parent.wait_for(|c| *c).await.is_ok() {
                        tx.send_replace(true);
                    }
                });
            }
        }
        let st = &self.inner.state;
        let slot_id = st.next_slot_id.fetch_add(1, Ordering::Relaxed);
        let provider_id = if spec.provider_id.trim().is_empty() {
            NOEXP_PROVIDER_ID.to_string()
        } else {
            spec.provider_id.trim().to_string()
        };
        let slot = Arc::new(ActiveRunSlot {
            slot_id,
            grant: grant.clone(),
            conversation_scope,
            provider_id,
            lane,
            prompt_cache_key,
            declared_tools: spec.declared_tools,
            allowed_models: RwLock::new(spec.allowed_models),
            sideband_tx,
            run_cancel_tx,
            run_cancel_rx,
            revoked: AtomicBool::new(false),
        });
        write_lock(&st.active_runs).push(slot);
        let lease = PiProxyRunLease {
            state: Arc::clone(st),
            slot_id,
            grant: grant.clone(),
        };
        Ok((grant, lease, sideband_rx))
    }

    // integration-test-hook: crates/net/tests/pi_gateway_proxy.rs inspects pooled WS lane count
    pub async fn pooled_ws_lane_count(&self) -> usize {
        self.inner
            .state
            .model_client
            .sessions
            .pooled_lane_count()
            .await
    }

    // integration-test-hook: crates/net/tests/pi_gateway_proxy.rs tests idle WS TTL eviction
    pub async fn set_ws_idle_ttl(&self, ttl: Duration) {
        self.inner
            .state
            .model_client
            .sessions
            .set_idle_ttl(ttl)
            .await;
    }

    // integration-test-hook: crates/net/tests/pi_gateway_proxy.rs tests explicit conversation WS eviction
    pub async fn evict_conversation_ws(&self, conversation_id: &str) {
        self.inner
            .state
            .model_client
            .sessions
            .evict_conversation_lane(conversation_id, None)
            .await;
    }

    // integration-test-hook: consumed by app::pi::runtime in Wave 3B and crates/net/tests/pi_gateway_proxy.rs
    pub fn revoke_run(&self, run_id: &str) -> bool {
        self.inner
            .state
            .revoke_matching(|s| s.grant.run_id == run_id)
    }

    // integration-test-hook: consumed by app::pi::runtime in Wave 3B and crates/net/tests/pi_gateway_proxy.rs
    pub fn shutdown(&self) {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let sessions = self.inner.state.model_client.sessions.clone();
            handle.spawn(async move { sessions.clear_all().await });
        }
        self.inner.stop_all();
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

fn forbidden(msg: &str) -> Response {
    json_error_response(StatusCode::FORBIDDEN, "NET-071", "user_fixable", msg)
}

fn unauthorized(msg: &str) -> Response {
    json_error_response(StatusCode::UNAUTHORIZED, "NET-072", "user_fixable", msg)
}

fn bad_request(msg: &str) -> Response {
    json_error_response(StatusCode::BAD_REQUEST, "NET-073", "user_fixable", msg)
}

#[allow(clippy::result_large_err)]
fn check_host_and_origin(headers: &HeaderMap, port: u16) -> Result<(), Response> {
    if headers.contains_key(header::ORIGIN) {
        return Err(forbidden("Origin header forbidden on loopback proxy"));
    }
    let mut hosts = headers.get_all(header::HOST).iter();
    let raw_host = hosts
        .next()
        .ok_or_else(|| forbidden("Missing Host header"))?;
    if hosts.next().is_some() {
        return Err(forbidden("Duplicate Host headers forbidden"));
    }
    let host_str = raw_host
        .to_str()
        .map_err(|_| forbidden("Malformed Host header"))?;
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
    let is_noexp = slot.provider_id == NOEXP_PROVIDER_ID;
    let creds = if is_noexp {
        state.credentials.resolve_gateway_credentials().await
    } else {
        state
            .credentials
            .resolve_provider_credentials(&slot.provider_id)
            .await
    }
    .map_err(|e| {
        let d = scrub_secrets(e.detail(), &[&slot.grant.token]);
        (e, d)
    })?;
    let secrets = collect_secret_material(&creds, &slot.grant.token);
    let refs: Vec<&str> = secrets.iter().map(String::as_str).collect();
    let (client, gw_base) = state
        .model_client
        .for_proxy_credentials(&creds.base_url, &creds.extra_headers)
        .map_err(|e| {
            let d = scrub_secrets(e.detail(), &refs);
            (e, d)
        })?;
    let raw_key = creds.api_key.expose().to_owned();
    let providers = if is_noexp {
        Vec::new()
    } else {
        vec![ModelProviderConfig {
            id: slot.provider_id.clone(),
            name: slot.provider_id.clone(),
            base_url: creds.base_url.clone(),
            api_kind: ProviderApiKind::OpenAiCompletions,
            enabled: true,
            api_key: raw_key.clone(),
            has_api_key: !raw_key.trim().is_empty(),
        }]
    };
    let cfg = GlobalConfig {
        gateway_base_url: gw_base,
        has_api_key: is_noexp && !raw_key.trim().is_empty(),
        api_key: if is_noexp { raw_key } else { String::new() },
        gateway_transport: creds.transport,
        providers,
        ..GlobalConfig::default()
    };
    Ok((
        client.with_ws_scope(slot.conversation_scope.clone(), slot.lane.clone()),
        cfg,
        secrets,
    ))
}

async fn try_refresh_oauth_once(
    state: &ProxyState,
    slot: &ActiveRunSlot,
    refreshed: &mut bool,
    err: &AppError,
    secret_refs: &[&str],
) -> bool {
    if slot.provider_id != NOEXP_PROVIDER_ID || *refreshed || !is_http_401_error(err) {
        return false;
    }
    *refreshed = true;
    state
        .credentials
        .refresh_oauth_if_needed()
        .await
        .unwrap_or_else(|re| {
            tracing::warn!(
                "OAuth refresh after 401 failed: {}",
                scrub_secrets(re.detail(), secret_refs)
            );
            false
        })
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
                let allowed = allowed_model_ids(&slot);
                let data: Vec<Value> = models
                    .into_iter()
                    .filter(|m| allowed.is_empty() || allowed.contains(&m.id))
                    .map(|m| json!({"id": m.id, "object": "model", "owned_by": m.provider, "type": "model", "display_name": m.name}))
                    .collect();
                return (
                    StatusCode::OK,
                    Json(json!({ "object": "list", "data": data })),
                )
                    .into_response();
            }
            Err(e)
                if try_refresh_oauth_once(&state, &slot, &mut oauth_refreshed, &e, &refs).await => {
            }
            Err(e) => return app_error_response(&e, &scrub_secrets(e.detail(), &refs)),
        }
    }
}

fn allowed_model_ids(slot: &ActiveRunSlot) -> Vec<String> {
    let mut allowed = read_lock(&slot.allowed_models).clone();
    if slot.provider_id != NOEXP_PROVIDER_ID {
        let prefix = format!("{}/", slot.provider_id);
        let mut prefixed = Vec::new();
        for model in &allowed {
            if !model.starts_with(&prefix) {
                prefixed.push(format!("{prefix}{model}"));
            }
        }
        allowed.extend(prefixed);
    }
    allowed
}

#[allow(clippy::result_large_err)]
fn parse_responses_body(
    raw: &[u8],
    slot: &ActiveRunSlot,
) -> Result<ParsedResponsesRequest, Response> {
    let allowed = allowed_model_ids(slot);
    let mut parsed = parse_responses_payload(
        raw,
        &slot.declared_tools,
        &allowed,
        slot.prompt_cache_key.as_deref(),
    )
    .map_err(bad_request)?;
    if slot.provider_id != NOEXP_PROVIDER_ID {
        let prefix = format!("{}/", slot.provider_id);
        if !parsed.model.starts_with(&prefix) {
            parsed.model = format!("{prefix}{}", parsed.model);
        }
    }
    Ok(parsed)
}

struct PreHeaderDisconnectGuard(Option<watch::Sender<bool>>);

impl Drop for PreHeaderDisconnectGuard {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            tx.send_replace(true);
        }
    }
}

#[allow(clippy::result_large_err)]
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
    let (req_cancel_tx, req_cancel_rx) = watch::channel(false);
    let mut pre_head_guard = PreHeaderDisconnectGuard(Some(req_cancel_tx.clone()));
    tokio::spawn(async move {
        flow::execute_turn_with_retries(state, slot, parsed, head_tx, req_cancel_tx, req_cancel_rx)
            .await
    });
    let resp = head_rx.await.unwrap_or_else(|_| cancelled_response());
    pre_head_guard.0 = None;
    Ok(resp)
}

fn cancelled_response() -> Response {
    json_error_response(
        StatusCode::SERVICE_UNAVAILABLE,
        "NET-070",
        "transient",
        "Run cancelled",
    )
}

fn app_error_response(err: &AppError, redacted_detail: &str) -> Response {
    let status = StatusCode::from_u16(upstream_http_status(err)).unwrap_or(StatusCode::BAD_GATEWAY);
    let kind = match err.class() {
        ErrorClass::UserFixable => "user_fixable",
        ErrorClass::Transient => "transient",
        ErrorClass::Bug => "bug",
    };
    json_error_response(status, err.code(), kind, redacted_detail)
}

fn json_error_response(status: StatusCode, code: &str, kind: &str, msg: &str) -> Response {
    (
        status,
        Json(json!({ "error": { "code": code, "type": kind, "message": msg } })),
    )
        .into_response()
}
