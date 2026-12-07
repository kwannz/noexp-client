//! 职责：管理 `/v1/responses` 的作用域隔离持久 WebSocket 连接池（`WsPoolKey`）、HTTP 代理 `CONNECT` 隧道、增量续接与升级降级。
//! 边界与依赖：归属 `crates/net/src/responses`，依赖 `kernel`、`tokio-tungstenite`、`crate::outbound`、`crate::proxy` 与同级模块。
//! 核心不变量/约束：严格按 `(origin, api_key_hash, conversation_id, lane)` 隔离池项；异常/取消/关闭即刻失效丢弃连接；空闲超期自动驱逐，绝不跨会话或跨密钥串用。

use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use futures_util::{SinkExt, StreamExt};
use kernel::{
    sha256_hex, AppError, ErrorClass, ModelStreamRequest, ReasoningEffort, StreamAttemptOutput,
};
use serde::Serialize;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{watch, Mutex};
use tokio_tungstenite::{
    client_async_tls_with_config,
    tungstenite::{self, client::IntoClientRequest, protocol::WebSocketConfig, Message},
    MaybeTlsStream, WebSocketStream,
};

use super::{
    events::{Accumulator, OnDelta},
    request::CreateResponse,
    wait, Wait, MAX_EVENT_BYTES,
};
use crate::protocol::AttemptFailure;

#[path = "websocket_policy.rs"]
mod policy;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

const MAX_PROXY_REPLY: usize = 8 * 1024;
pub const DEFAULT_WS_IDLE_TTL: Duration = Duration::from_secs(300);
const MAX_POOLED_WS_LANES: usize = 64;

#[derive(Debug)]
struct WsCloseDiagnostic {
    code: Option<u16>,
    reason: String,
    progress_events: u64,
    reused_socket: bool,
    proxy_active: bool,
}

#[derive(Debug)]
enum WsCloseDisposition {
    FallbackToHttp {
        code: &'static str,
        notice: String,
        mark_lane_http_only: bool,
    },
    RetryFreshSocket,
    TerminalUserFixable {
        message: String,
    },
    MidStreamInterrupted {
        message: String,
    },
}

#[cfg(test)]
#[path = "../../tests/ws_live_fix/policy.rs"]
mod close_policy_tests;

/// Logical WebSocket sub-lane within a conversation so auxiliary, compaction, and sub-agent calls
/// never clobber the main conversation's `previous_response_id` continuation chain (`CE-11`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum WsLaneKind {
    Main,
    Auxiliary,
    Compaction,
    Side(String),
}

impl WsLaneKind {
    pub(crate) fn from_request(req: &ModelStreamRequest<'_>) -> Self {
        if req.prompt_cache_key.is_none()
            && req.on_notice.is_none()
            && req.on_accepted.is_none()
            && req.tools.is_empty()
            && req.reasoning_effort == ReasoningEffort::Default
        {
            Self::Auxiliary
        } else {
            Self::Main
        }
    }
}

/// Strict 4-tuple WebSocket pool key preventing cross-origin, cross-credential, cross-conversation,
/// and cross-lane socket or `previous_response_id` reuse.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WsPoolKey {
    pub origin: String,
    pub api_key_hash: String,
    pub conversation_id: String,
    pub lane: WsLaneKind,
}

impl WsPoolKey {
    pub fn new(
        origin: &str,
        api_key: &str,
        extra_headers: &[(String, String)],
        conversation_id: &str,
        lane: WsLaneKind,
    ) -> Self {
        let norm_origin = origin.trim().trim_end_matches('/').to_ascii_lowercase();
        let mut cred_buf = Vec::with_capacity(api_key.len() + 64);
        cred_buf.extend_from_slice(api_key.trim().as_bytes());
        if !extra_headers.is_empty() {
            let mut sorted: Vec<(&str, &str)> = extra_headers
                .iter()
                .map(|(k, v)| (k.trim(), v.trim()))
                .collect();
            sorted.sort_unstable_by(|a, b| {
                a.0.to_ascii_lowercase()
                    .cmp(&b.0.to_ascii_lowercase())
                    .then_with(|| a.1.cmp(b.1))
            });
            for (k, v) in sorted {
                cred_buf.push(0x1f);
                cred_buf.extend_from_slice(k.to_ascii_lowercase().as_bytes());
                cred_buf.push(b':');
                cred_buf.extend_from_slice(v.as_bytes());
            }
        }
        Self {
            origin: norm_origin,
            api_key_hash: sha256_hex(&cred_buf),
            conversation_id: conversation_id.trim().to_owned(),
            lane,
        }
    }
}

struct EphemeralChannelBinding {
    id: u64,
    owner: watch::Receiver<bool>,
}

struct PoolInner {
    lanes: HashMap<WsPoolKey, Arc<Lane>>,
    ephemeral_channels: Vec<EphemeralChannelBinding>,
    next_ephemeral_id: AtomicU64,
    idle_ttl: Duration,
}

#[derive(Clone)]
pub(crate) struct Sessions {
    pool: Arc<Mutex<PoolInner>>,
    proxy: Arc<crate::proxy::SystemProxy>,
    extra_headers: Arc<Vec<(String, String)>>,
}

impl Default for Sessions {
    fn default() -> Self {
        Self::new()
    }
}

struct Lane {
    state: Mutex<LaneState>,
    last_touched_ms: AtomicU64,
    created_anchor: Instant,
}

impl Lane {
    fn new(now: Instant) -> Self {
        Self {
            state: Mutex::new(LaneState::default()),
            last_touched_ms: AtomicU64::new(0),
            created_anchor: now,
        }
    }

    fn touch(&self) {
        let elapsed = u64::try_from(self.created_anchor.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.last_touched_ms.store(elapsed, Ordering::Release);
    }

    fn idle_duration(&self) -> Duration {
        let last_ms = self.last_touched_ms.load(Ordering::Acquire);
        let now_ms = u64::try_from(self.created_anchor.elapsed().as_millis()).unwrap_or(u64::MAX);
        Duration::from_millis(now_ms.saturating_sub(last_ms))
    }
}

#[derive(Default)]
struct LaneState {
    socket: Option<Socket>,
    previous: Option<Previous>,
    http_only: bool,
}

struct Previous {
    id: String,
    model: String,
    prompt_cache_key: Option<String>,
    cache_key_id: Option<String>,
    prefix: Vec<Value>,
    instructions: String,
    tools: Vec<Value>,
    effort: ReasoningEffort,
    auth_scope: String,
}

#[derive(Serialize)]
struct Create<'a> {
    #[serde(rename = "type")]
    event_type: &'static str,
    #[serde(flatten)]
    body: &'a CreateResponse,
}

impl Sessions {
    pub(crate) fn new() -> Self {
        Self {
            pool: Arc::new(Mutex::new(PoolInner {
                lanes: HashMap::new(),
                ephemeral_channels: Vec::new(),
                next_ephemeral_id: AtomicU64::new(1),
                idle_ttl: DEFAULT_WS_IDLE_TTL,
            })),
            proxy: Arc::new(crate::proxy::SystemProxy::read()),
            extra_headers: Arc::default(),
        }
    }

    pub(crate) fn with_extra_headers(&self, extra_headers: Vec<(String, String)>) -> Self {
        Self {
            pool: Arc::clone(&self.pool),
            proxy: Arc::clone(&self.proxy),
            extra_headers: Arc::new(extra_headers),
        }
    }

    pub(crate) async fn set_idle_ttl(&self, ttl: Duration) {
        self.pool.lock().await.idle_ttl = ttl;
    }

    pub(crate) async fn pooled_lane_count(&self) -> usize {
        let mut inner = self.pool.lock().await;
        Self::evict_stale_locked(&mut inner);
        inner
            .lanes
            .values()
            .filter(|lane| {
                lane.state
                    .try_lock()
                    .map_or(true, |g| g.socket.is_some() || g.http_only)
            })
            .count()
    }

    pub(crate) async fn evict_conversation_lane(
        &self,
        conversation_id: &str,
        lane_filter: Option<&WsLaneKind>,
    ) {
        let mut inner = self.pool.lock().await;
        inner.lanes.retain(|k, _| {
            !(k.conversation_id == conversation_id
                && lane_filter.is_none_or(|target| &k.lane == target))
        });
    }

    pub(crate) async fn clear_all(&self) {
        let mut inner = self.pool.lock().await;
        inner.lanes.clear();
        inner.ephemeral_channels.clear();
    }

    fn evict_stale_locked(inner: &mut PoolInner) {
        let ttl = inner.idle_ttl;
        inner.lanes.retain(|_, lane| {
            if lane.idle_duration() <= ttl {
                return true;
            }
            // Keep lanes actively locked by an in-flight turn.
            lane.state.try_lock().is_err()
        });
        while inner.lanes.len() > MAX_POOLED_WS_LANES {
            let victim = inner
                .lanes
                .iter()
                .filter(|(_, lane)| lane.state.try_lock().is_ok())
                .max_by_key(|(_, lane)| lane.idle_duration())
                .map(|(k, _)| k.clone());
            match victim {
                Some(k) => {
                    inner.lanes.remove(&k);
                }
                None => break,
            }
        }
    }

    async fn resolve_key(
        &self,
        origin: &str,
        req: &ModelStreamRequest<'_>,
        owner: &watch::Receiver<bool>,
        explicit_scope: Option<&(String, WsLaneKind)>,
    ) -> WsPoolKey {
        if let Some((conv_id, lane)) = explicit_scope {
            return WsPoolKey::new(
                origin,
                &req.config.api_key,
                &self.extra_headers,
                conv_id,
                lane.clone(),
            );
        }
        if let Some(cache_key) = req
            .prompt_cache_key
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let lane = if req.on_notice.is_none()
                && req.on_accepted.is_none()
                && req.tools.is_empty()
                && req.reasoning_effort == ReasoningEffort::Default
            {
                WsLaneKind::Auxiliary
            } else {
                WsLaneKind::Main
            };
            return WsPoolKey::new(
                origin,
                &req.config.api_key,
                &self.extra_headers,
                cache_key,
                lane,
            );
        }
        let chan_id = {
            let mut inner = self.pool.lock().await;
            if let Some(existing) = inner
                .ephemeral_channels
                .iter()
                .find(|b| b.owner.same_channel(owner))
            {
                existing.id
            } else {
                let id = inner.next_ephemeral_id.fetch_add(1, Ordering::Relaxed);
                inner.ephemeral_channels.push(EphemeralChannelBinding {
                    id,
                    owner: owner.clone(),
                });
                let weak = Arc::downgrade(&self.pool);
                let mut life = owner.clone();
                let prefix = format!("chan:{id}");
                tokio::spawn(async move {
                    drop(life.wait_for(|cancelled| *cancelled).await);
                    if let Some(pool) = weak.upgrade() {
                        let mut g = pool.lock().await;
                        g.ephemeral_channels.retain(|b| b.id != id);
                        g.lanes.retain(|k, _| k.conversation_id != prefix);
                    }
                });
                id
            }
        };
        WsPoolKey::new(
            origin,
            &req.config.api_key,
            &self.extra_headers,
            &format!("chan:{chan_id}"),
            WsLaneKind::from_request(req),
        )
    }

    async fn lane(&self, key: WsPoolKey) -> Arc<Lane> {
        let mut inner = self.pool.lock().await;
        Self::evict_stale_locked(&mut inner);
        let entry = inner
            .lanes
            .entry(key)
            .or_insert_with(|| Arc::new(Lane::new(Instant::now())));
        entry.touch();
        Arc::clone(entry)
    }
}

#[allow(clippy::large_enum_variant)]
enum Connect {
    Open(Socket),
    Unsupported,
    Cancelled,
}

enum OpenError {
    Unreachable,
    Refused(u16),
    Blocked(AppError),
    Handshake(tungstenite::Error),
}

async fn open_proxy_tunnel(
    proxy: &crate::proxy::MatchedProxy,
    target: &str,
) -> Result<TcpStream, OpenError> {
    let address = proxy.connect_authority().ok_or(OpenError::Unreachable)?;
    let mut stream = TcpStream::connect(&address)
        .await
        .map_err(|_| OpenError::Unreachable)?;
    let mut head = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n").into_bytes();
    if let Some(auth) = proxy.basic_auth() {
        head.extend_from_slice(b"Proxy-Authorization: ");
        head.extend_from_slice(auth.as_bytes());
        head.extend_from_slice(b"\r\n");
    }
    head.extend_from_slice(b"\r\n");
    stream
        .write_all(&head)
        .await
        .map_err(|_| OpenError::Unreachable)?;
    let mut reply = Vec::new();
    while !reply.ends_with(b"\r\n\r\n") {
        if reply.len() >= MAX_PROXY_REPLY {
            return Err(OpenError::Refused(0));
        }
        reply.push(stream.read_u8().await.map_err(|_| OpenError::Unreachable)?);
    }
    let status = std::str::from_utf8(&reply)
        .ok()
        .and_then(|text| text.strip_prefix("HTTP/1."))
        .and_then(|text| text.get(2..5))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or(OpenError::Refused(0))?;
    if !(200..300).contains(&status) {
        return Err(OpenError::Refused(status));
    }
    Ok(stream)
}

async fn connect_direct(target: &str, allow_loopback: bool) -> Result<TcpStream, OpenError> {
    let resolved: Vec<SocketAddr> = tokio::net::lookup_host(target)
        .await
        .map_err(|_| OpenError::Unreachable)?
        .collect();
    if resolved.is_empty() {
        return Err(OpenError::Unreachable);
    }
    let target_host = target
        .rsplit_once(':')
        .map(|(h, _)| h.trim_start_matches('[').trim_end_matches(']'))
        .unwrap_or(target);
    let target_is_ip_literal = target_host.parse::<std::net::IpAddr>().is_ok();
    for addr in &resolved {
        let ip = addr.ip();
        let is_loopback = match ip {
            std::net::IpAddr::V4(v4) => v4.is_loopback(),
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
            }
        };
        if !(allow_loopback && is_loopback) {
            let blocked_reason = if target_is_ip_literal {
                crate::outbound::check_blocked_ip(ip)
            } else {
                crate::outbound::check_blocked_resolved_ip(ip)
            };
            if let Some(reason) = blocked_reason {
                return Err(OpenError::Blocked(AppError::coded(
                    "NET-041",
                    ErrorClass::UserFixable,
                    format!(
                        "Blocked outbound request to internal/private destination '{ip}': {reason}"
                    ),
                )));
            }
        }
    }
    for addr in resolved {
        if let Ok(stream) = TcpStream::connect(addr).await {
            return Ok(stream);
        }
    }
    Err(OpenError::Unreachable)
}

async fn connect_socket(
    sessions: &Sessions,
    req: &ModelStreamRequest<'_>,
    origin: &str,
    cancel: &mut watch::Receiver<bool>,
    deadline: tokio::time::Instant,
    acc: &Accumulator<'_>,
) -> Result<Connect, AttemptFailure> {
    let mut url =
        reqwest::Url::parse(origin).map_err(|_| acc.error("Invalid Responses WebSocket origin"))?;
    let target = match (url.host_str(), url.port_or_known_default()) {
        (Some(host), Some(port)) => format!("{host}:{port}"),
        _ => return Err(acc.error("Invalid Responses WebSocket origin").into()),
    };
    let allow_loopback = url.scheme() == "http"
        && url.host_str().is_some_and(|h| {
            let unbracketed = h.trim_start_matches('[').trim_end_matches(']');
            unbracketed == "localhost"
                || unbracketed
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        });
    let proxy = sessions.proxy.intercept(&url);
    if let Some(ref matched) = proxy {
        if matched.scheme() != "http" {
            tracing::warn!(
                scheme = matched.scheme(),
                "Configured proxy scheme does not carry WebSocket CONNECT; falling back to HTTP"
            );
            return Ok(Connect::Unsupported);
        }
    }
    let ws_scheme = match url.scheme() {
        "https" => "wss",
        "http" => "ws",
        _ => return Err(acc.error("Invalid Responses WebSocket transport").into()),
    };
    url.set_scheme(ws_scheme)
        .map_err(|_| acc.error("Cannot construct Responses WebSocket address"))?;
    url.set_path(&format!("{}/responses", url.path().trim_end_matches('/')));
    let mut request = url
        .as_str()
        .into_client_request()
        .map_err(|_| acc.error("Cannot create Responses WebSocket upgrade"))?;
    if !req.config.api_key.trim().is_empty() {
        let mut auth = tungstenite::http::HeaderValue::from_str(&format!(
            "Bearer {}",
            req.config.api_key.trim()
        ))
        .map_err(|_| acc.error("Invalid gateway authorization header"))?;
        auth.set_sensitive(true);
        request
            .headers_mut()
            .insert(tungstenite::http::header::AUTHORIZATION, auth);
    }
    for (name, value) in sessions.extra_headers.iter() {
        let hdr_name = tungstenite::http::HeaderName::from_bytes(name.trim().as_bytes())
            .map_err(|_| acc.error("Invalid gateway extra header name"))?;
        let mut hdr_val = tungstenite::http::HeaderValue::from_str(value.trim())
            .map_err(|_| acc.error("Invalid gateway extra header value"))?;
        hdr_val.set_sensitive(true);
        request.headers_mut().insert(hdr_name, hdr_val);
    }
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_EVENT_BYTES))
        .max_frame_size(Some(MAX_EVENT_BYTES));
    let open = async {
        crate::ensure_rustls_provider();
        let tcp = match &proxy {
            Some(matched) => open_proxy_tunnel(matched, &target).await?,
            None => connect_direct(&target, allow_loopback).await?,
        };
        client_async_tls_with_config(request, tcp, Some(config), None)
            .await
            .map_err(OpenError::Handshake)
    };
    match wait(open, cancel, deadline).await {
        Wait::Ready(Ok((socket, _))) => Ok(Connect::Open(socket)),
        Wait::Ready(Err(OpenError::Handshake(tungstenite::Error::Http(reply))))
            if matches!(reply.status().as_u16(), 404 | 405 | 426 | 501) =>
        {
            Ok(Connect::Unsupported)
        }
        Wait::Ready(Err(OpenError::Handshake(tungstenite::Error::Http(reply)))) => {
            Err(crate::sse::unsuccessful_reply_error(
                "Responses WebSocket upgrade returned HTTP",
                reply.status().as_u16(),
                crate::sse::reply_retry_after(reply.headers()),
                reply.body().as_deref(),
            ))
        }
        Wait::Ready(Err(OpenError::Blocked(error))) => {
            Err(AttemptFailure::from(kernel::StreamAttemptError {
                error,
                retryable: false,
                upstream_response_class: Some(ErrorClass::UserFixable),
                retry_after: None,
                partial_content: String::new(),
                partial_reasoning: String::new(),
            }))
        }
        Wait::Ready(Err(OpenError::Refused(0))) => Err(acc
            .transport_error(
                "The proxy did not answer the connection to the gateway as an HTTP proxy",
            )
            .into()),
        Wait::Ready(Err(OpenError::Refused(status))) => Err(acc
            .transport_error(&format!(
                "The proxy refused the connection to the gateway (HTTP {status})"
            ))
            .into()),
        Wait::Ready(Err(OpenError::Unreachable)) if proxy.is_some() => Err(acc
            .transport_error("Could not reach the gateway through the proxy")
            .into()),
        Wait::Ready(Err(OpenError::Unreachable | OpenError::Handshake(_))) => Err(acc
            .transport_error("Could not establish the Responses WebSocket")
            .into()),
        Wait::Cancelled => Ok(Connect::Cancelled),
        Wait::TimedOut => Err(acc
            .transport_error("Responses WebSocket upgrade timed out")
            .into()),
    }
}

pub(super) enum Outcome {
    Finished(StreamAttemptOutput),
    UseHttp { notify: bool, accepted: bool },
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn stream(
    sessions: &Sessions,
    req: &ModelStreamRequest<'_>,
    origin: &str,
    first: Instant,
    idle: Duration,
    cancel: &mut watch::Receiver<bool>,
    emit: OnDelta<'_>,
    send_cache_key: bool,
    explicit_scope: Option<&(String, WsLaneKind)>,
) -> Result<Outcome, AttemptFailure> {
    let deadline = tokio::time::Instant::from_std(first);
    let mut acc = Accumulator::new(req.on_accepted);
    if *cancel.borrow() {
        return Ok(Outcome::Finished(acc.finish(true)?));
    }
    let pool_key = sessions
        .resolve_key(origin, req, cancel, explicit_scope)
        .await;
    let auth_scope = pool_key.api_key_hash.clone();
    let lane_arc = sessions.lane(pool_key).await;
    let mut lane = match wait(lane_arc.state.lock(), cancel, deadline).await {
        Wait::Ready(lane) => lane,
        Wait::Cancelled => return Ok(Outcome::Finished(acc.finish(true)?)),
        Wait::TimedOut => {
            return Err(acc
                .error("Timed out waiting for the Responses WebSocket")
                .into())
        }
    };
    lane_arc.touch();
    if lane.http_only {
        return Ok(Outcome::UseHttp {
            notify: false,
            accepted: false,
        });
    }
    let mut body = CreateResponse::new(req, send_cache_key);
    let full = body.input.clone();
    if lane
        .previous
        .as_ref()
        .is_some_and(|prev| prev.auth_scope != auth_scope)
    {
        lane.socket = None;
        lane.previous = None;
    }
    let reused_socket = lane.socket.is_some();
    let proxy = reqwest::Url::parse(origin)
        .ok()
        .and_then(|url| sessions.proxy.intercept(&url));
    let mut secrets: Vec<&str> = sessions
        .extra_headers
        .iter()
        .map(|(_, value)| value.as_str())
        .collect();
    secrets.push(&req.config.api_key);
    secrets.extend(proxy.as_ref().and_then(|p| p.basic_auth()));
    let diagnostic = |code, reason: &str, progress| {
        WsCloseDiagnostic::new(
            code,
            reason,
            progress,
            reused_socket,
            proxy.is_some(),
            &secrets,
        )
    };
    let mut socket = match lane.socket.take() {
        Some(socket) => socket,
        None => {
            lane.previous = None;
            match connect_socket(sessions, req, origin, cancel, deadline, &acc).await? {
                Connect::Open(socket) => socket,
                Connect::Unsupported => {
                    lane.http_only = true;
                    return Ok(Outcome::UseHttp {
                        notify: true,
                        accepted: false,
                    });
                }
                Connect::Cancelled => return Ok(Outcome::Finished(acc.finish(true)?)),
            }
        }
    };
    if let Some(previous) = lane.previous.take() {
        if previous.model == body.model
            && previous.prompt_cache_key == body.prompt_cache_key
            && previous.cache_key_id.as_deref() == req.prompt_cache_key
            && previous.instructions == body.instructions
            && previous.tools == body.tools
            && previous.effort == req.reasoning_effort
            && full.starts_with(&previous.prefix)
        {
            body.input = full[previous.prefix.len()..].to_vec();
            body.previous_response_id = Some(previous.id);
        }
    }
    let mut recovered = false;
    'create: loop {
        let frame = serde_json::to_string(&Create {
            event_type: "response.create",
            body: &body,
        })
        .map_err(|error| acc.error(format!("Cannot encode Responses request: {error}")))?;
        match wait(socket.send(Message::Text(frame.into())), cancel, deadline).await {
            Wait::Ready(Ok(())) => {}
            Wait::Ready(Err(error)) => {
                return diagnostic(
                    None,
                    &format!("Sending response.create failed: {error}"),
                    acc.output_progress,
                )
                .finish(&acc, &mut lane);
            }
            Wait::TimedOut => {
                return Err(acc
                    .transport_error("Sending Responses create timed out")
                    .into())
            }
            Wait::Cancelled => return Ok(Outcome::Finished(acc.finish(true)?)),
        }
        let mut next_deadline = deadline;
        loop {
            match wait(socket.next(), cancel, next_deadline).await {
                Wait::Cancelled => return Ok(Outcome::Finished(acc.finish(true)?)),
                Wait::TimedOut => {
                    return Err(acc
                        .transport_error("Responses WebSocket first-event or idle timeout")
                        .into())
                }
                Wait::Ready(None) => {
                    return diagnostic(None, "EOF before response.completed", acc.output_progress)
                        .finish(&acc, &mut lane);
                }
                Wait::Ready(Some(Ok(Message::Close(frame)))) => {
                    let code = frame.as_ref().map(|f| u16::from(f.code));
                    let reason = frame
                        .as_ref()
                        .map_or("Close frame without status", |f| f.reason.as_str());
                    return diagnostic(code, reason, acc.output_progress).finish(&acc, &mut lane);
                }
                Wait::Ready(Some(Err(error))) => {
                    return diagnostic(None, &error.to_string(), acc.output_progress)
                        .finish(&acc, &mut lane);
                }
                Wait::Ready(Some(Ok(Message::Text(text)))) => {
                    let before = acc.progress;
                    match acc.event(text.as_bytes(), emit) {
                        Ok(true) => {
                            let id = acc.response_id.take();
                            let output = acc.finish(false)?;
                            if let Some(id) = id {
                                let mut prefix = full;
                                prefix.extend(output.responses_output.iter().cloned());
                                lane.previous = Some(Previous {
                                    id,
                                    model: body.model,
                                    prompt_cache_key: body.prompt_cache_key,
                                    cache_key_id: req.prompt_cache_key.map(str::to_owned),
                                    prefix,
                                    instructions: body.instructions,
                                    tools: body.tools,
                                    effort: req.reasoning_effort,
                                    auth_scope,
                                });
                            }
                            lane.socket = Some(socket);
                            lane_arc.touch();
                            return Ok(Outcome::Finished(output));
                        }
                        Ok(false) => {
                            if acc.progress != before {
                                next_deadline = tokio::time::Instant::now() + idle;
                            }
                        }
                        Err(_error)
                            if acc.previous_missing
                                && body.previous_response_id.is_some()
                                && !recovered =>
                        {
                            let notice =
                                "Gateway response context expired. Resending the full input.";
                            tracing::warn!(code = "NET-016", notice);
                            if let Some(observer) = req.on_notice {
                                observer("NET-016", notice);
                            }
                            recovered = true;
                            body.previous_response_id = None;
                            body.input = full.clone();
                            acc = Accumulator::new(req.on_accepted);
                            continue 'create;
                        }
                        Err(error) => return Err(error),
                    }
                }
                Wait::Ready(Some(Ok(Message::Ping(_)))) => {
                    match wait(socket.flush(), cancel, next_deadline).await {
                        Wait::Ready(Ok(())) => {}
                        Wait::Cancelled => return Ok(Outcome::Finished(acc.finish(true)?)),
                        Wait::Ready(Err(error)) => {
                            return diagnostic(
                                None,
                                &format!("Sending pong failed: {error}"),
                                acc.output_progress,
                            )
                            .finish(&acc, &mut lane);
                        }
                        Wait::TimedOut => {
                            return Err(acc.error("Responses WebSocket pong failed").into())
                        }
                    }
                }
                Wait::Ready(Some(Ok(Message::Pong(_)))) => {}
                Wait::Ready(Some(Ok(Message::Binary(_) | Message::Frame(_)))) => {
                    return Err(acc.error("Unexpected binary Responses frame").into())
                }
            }
        }
    }
}

#[cfg(test)]
mod proxy_tunnel_tests {
    use super::*;
    use kernel::GlobalConfig;
    use serde_json::json;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn websocket_stream_tunnels_through_configured_http_proxy_with_basic_auth() {
        let ws_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind ws peer");
        let ws_port = ws_listener.local_addr().expect("ws addr").port();
        let ws_server = tokio::spawn(async move {
            let (tcp, _) = ws_listener.accept().await.expect("ws accept");
            let mut ws = tokio_tungstenite::accept_async(tcp)
                .await
                .expect("ws upgrade");
            let msg = ws
                .next()
                .await
                .expect("frame")
                .expect("text")
                .into_text()
                .expect("utf8");
            assert!(msg.contains("response.create") && msg.contains("tunneled-prompt"));
            let done = json!({
                "type": "response.completed",
                "response": {
                    "id": "resp_tun_1",
                    "status": "completed",
                    "output": [{"type": "message", "content": [{"type": "output_text", "text": "tunneled-ws-reply"}]}]
                }
            });
            ws.send(Message::Text(done.to_string().into()))
                .await
                .expect("send done");
            while let Some(Ok(_)) = ws.next().await {}
        });

        let proxy_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind proxy");
        let proxy_port = proxy_listener.local_addr().expect("proxy addr").port();
        let seen_connect = Arc::new(std::sync::Mutex::new(String::new()));
        let seen_clone = Arc::clone(&seen_connect);
        tokio::spawn(async move {
            let (mut client, _) = proxy_listener.accept().await.expect("proxy accept");
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(client.read_u8().await.expect("proxy head byte"));
            }
            *seen_clone.lock().expect("lock") = String::from_utf8(head).expect("ascii");
            let mut upstream = TcpStream::connect(("127.0.0.1", ws_port))
                .await
                .expect("upstream");
            client
                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await
                .expect("200");
            let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
        });

        let proxy_cfg = crate::proxy::SystemProxy::from_values(
            Some(&format!("http://wsuser:ws%20pass@127.0.0.1:{proxy_port}")),
            None,
            None,
            None,
        );
        let sessions = Sessions {
            pool: Sessions::new().pool,
            proxy: Arc::new(proxy_cfg),
            extra_headers: Arc::new(vec![("x-custom-gw".into(), "gw-val".into())]),
        };
        let mut config = GlobalConfig::default();
        config.api_key = "sk-ws-tunnel".into();
        let input = [json!({"role": "user", "content": "tunneled-prompt"})];
        let req = ModelStreamRequest {
            directory_wait: Duration::ZERO,
            config: &config,
            model: kernel::DEFAULT_MODEL_ID,
            instructions: "",
            input: input.as_slice().into(),
            tools: &[],
            reasoning_effort: ReasoningEffort::Default,
            on_accepted: None,
            on_notice: None,
            prompt_cache_key: None,
        };
        let (_tx, mut cancel) = watch::channel(false);
        let outcome = stream(
            &sessions,
            &req,
            &format!("http://198.51.100.1:{ws_port}/v1"),
            Instant::now() + Duration::from_secs(5),
            Duration::from_secs(5),
            &mut cancel,
            &|_, _| {},
            false,
            None,
        )
        .await
        .expect("tunneled ws stream");
        match outcome {
            Outcome::Finished(out) => assert_eq!(out.content, "tunneled-ws-reply"),
            Outcome::UseHttp { .. } => panic!("expected WebSocket tunnel, got HTTP fallback"),
        }
        drop(sessions);
        ws_server.await.expect("ws server join");
        let connect_head = seen_connect.lock().expect("lock").clone();
        assert!(connect_head.starts_with(&format!("CONNECT 198.51.100.1:{ws_port} HTTP/1.1\r\n")));
        assert!(connect_head.contains("Proxy-Authorization: Basic d3N1c2VyOndzIHBhc3M=\r\n"));
    }
}
