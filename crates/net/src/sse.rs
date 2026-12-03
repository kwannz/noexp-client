//! 职责：模型网关 HTTP 客户端（`HttpModelClient`）、非 2xx 响应错误组装、`Retry-After` 解析与按账户缓存键降级表。
//! 边界与依赖：归属 `crates/net`，仅依赖 `kernel`、`reqwest` 与同 crate 子模块。
//! 核心不变量/约束：重定向恒禁用以防凭据外泄；首字节超时严格有界；非 2xx 错误统一经 `unsuccessful_reply_error` 分类。

use crate::account::{AccountClient, GatewayOrigin};
use crate::catalog;
use crate::protocol::AttemptFailure;
use async_trait::async_trait;
use kernel::{
    AppError, AppResult, ErrorClass, GlobalConfig, ModelClient, ModelSpec, ModelStreamRequest,
    StreamAttemptError, StreamAttemptOutput,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::watch;

pub const DEFAULT_FIRST_BYTE_TIMEOUT: Duration = Duration::from_secs(60);
pub const MAX_FIRST_BYTE_TIMEOUT: Duration = DEFAULT_FIRST_BYTE_TIMEOUT;
pub const DEFAULT_CHUNK_IDLE_TIMEOUT: Duration = Duration::from_secs(90);

/// Gateway HTTP statuses worth another attempt: request timeout, rate limit and server errors.
pub(crate) fn is_retryable_status(status: u64) -> bool {
    matches!(status, 408 | 429 | 500..=599)
}

/// Parses an HTTP `Retry-After` header value as either delta-seconds (`"5"`, `"0.25"`)
/// or an IMF-fixdate HTTP-date (`"Wed, 21 Oct 2026 07:28:00 GMT"`). The value is the
/// server's own; the run engine caps how long it is willing to honour it.
pub fn parse_retry_after_header(raw: &str) -> Option<Duration> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    if let Ok(secs_f) = trimmed.parse::<f64>() {
        if secs_f.is_finite() && secs_f >= 0.0 {
            return Some(Duration::from_millis((secs_f * 1000.0).round() as u64));
        }
    }
    parse_http_date_delta(trimmed)
}

fn parse_http_date_delta(raw: &str) -> Option<Duration> {
    // IMF-fixdate: "Sun, 06 Nov 1994 08:49:37 GMT"
    let after_comma = raw
        .split_once(',')
        .map(|(_, rest)| rest.trim())
        .unwrap_or(raw);
    let parts: Vec<&str> = after_comma.split_whitespace().collect();
    if parts.len() < 5 || !parts[4].eq_ignore_ascii_case("GMT") {
        return None;
    }
    let day: i64 = parts[0].parse().ok()?;
    let month: i64 = match parts[1] {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let year: i64 = parts[2].parse().ok()?;
    let hms: Vec<&str> = parts[3].split(':').collect();
    if hms.len() != 3 {
        return None;
    }
    let hour: i64 = hms[0].parse().ok()?;
    let min: i64 = hms[1].parse().ok()?;
    let sec: i64 = hms[2].parse().ok()?;
    if !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&min)
        || !(0..=60).contains(&sec)
    {
        return None;
    }
    let target_secs = civil_to_unix_secs(year, month, day, hour, min, sec)?;
    let now_secs = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    let delta = target_secs.saturating_sub(now_secs).max(0) as u64;
    Some(Duration::from_secs(delta))
}

fn civil_to_unix_secs(
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    min: i64,
    sec: i64,
) -> Option<i64> {
    if year < 1970 {
        return None;
    }
    // Howard Hinnant's days-from-civil algorithm.
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m_adj = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * m_adj + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hour * 3_600 + min * 60 + sec)
}

/// Bounds a turn's first-byte wait, including compatibility retries, independently
/// of prompt size. Shorter caller-supplied deadlines remain intact (M4 / B9).
pub fn effective_first_byte_timeout(base: Duration) -> Duration {
    base.min(MAX_FIRST_BYTE_TIMEOUT)
}

/// How long an unsuccessful reply's body may take to arrive, and how much of it is kept.
const ERROR_BODY_WAIT: Duration = Duration::from_secs(5);
const ERROR_REASON_CHARS: usize = 600;

/// The body of an unsuccessful HTTP reply, waited for at most [`ERROR_BODY_WAIT`]. A body that
/// cannot be read is logged; the status alone is then reported.
async fn error_body(response: reqwest::Response) -> Option<bytes::Bytes> {
    match tokio::time::timeout(ERROR_BODY_WAIT, response.bytes()).await {
        Ok(Ok(bytes)) => Some(bytes),
        Ok(Err(error)) => {
            tracing::warn!(code = "NET-019", error = %error, "Could not read the gateway's error body");
            None
        }
        Err(_) => {
            tracing::warn!(
                code = "NET-019",
                "The gateway's error body did not arrive in time"
            );
            None
        }
    }
}

/// The reason an unsuccessful reply's body gives: the message of its JSON error envelope, else
/// its text, shortened, and the gateway refusal it names (GWA-ERR-01). The reason names overflows
/// (CTX-OVF-01) and tells the user what the gateway said.
fn error_body_reason(
    bytes: &[u8],
    retry_after: Option<Duration>,
) -> (
    Option<String>,
    Option<crate::gateway_refusal::Refusal>,
    bool,
) {
    let (text, refusal, rejected_cache_key) =
        match serde_json::from_slice::<serde_json::Value>(bytes) {
            Ok(value) => (
                crate::protocol::extract_json_error_message(&value)
                    .unwrap_or_else(|| value.to_string()),
                crate::gateway_refusal::recognise(&value, retry_after),
                crate::protocol::is_prompt_cache_key_rejected_json(&value),
            ),
            Err(_) => (String::from_utf8_lossy(bytes).into_owned(), None, false),
        };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return (None, refusal, rejected_cache_key);
    }
    let text = match text.char_indices().nth(ERROR_REASON_CHARS) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text,
    };
    (Some(text), refusal, rejected_cache_key)
}

/// The server's `Retry-After` on an unsuccessful reply, HTTP or WebSocket upgrade alike.
pub(crate) fn reply_retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_retry_after_header)
}

/// The attempt error for a gateway reply with an unsuccessful status, whichever transport got it
/// (`what` names it, e.g. "Gateway returned HTTP"): 408, 429 and 5xx are retried after the
/// server's `Retry-After` ([`is_retryable_status`]); an overflow is reported as one (CTX-OVF-01),
/// and a refusal the gateway names gets its own code (GWA-ERR-01).
pub(crate) fn unsuccessful_reply_error(
    what: &str,
    status_code: u16,
    retry_after: Option<Duration>,
    body: Option<&[u8]>,
) -> AttemptFailure {
    let retryable = is_retryable_status(u64::from(status_code));
    let retry_tag = match retry_after {
        Some(duration) => format_retry_after_tag(duration),
        None => String::new(),
    };
    let mut detail = format!("{what} {status_code}{retry_tag}");
    let (reason, refusal, body_rejected_cache_key) = body
        .map(|bytes| error_body_reason(bytes, retry_after))
        .unwrap_or((None, None, false));
    if let Some(reason) = &reason {
        detail.push_str(": ");
        detail.push_str(reason);
    }
    // pi: HTTP 413 is a request-size overflow whatever the body says.
    if status_code == 413
        || reason
            .as_deref()
            .is_some_and(crate::protocol::is_context_overflow_message)
    {
        return AttemptFailure::from(StreamAttemptError {
            error: crate::protocol::context_overflow_error(detail),
            retryable: false,
            upstream_response_class: Some(ErrorClass::UserFixable),
            retry_after: None,
            partial_content: String::new(),
            partial_reasoning: String::new(),
        });
    }
    if let Some(refusal) = refusal {
        // A refusal the user must fix is not retried even on 429 (a used-up quota or window).
        let retryable = retryable && refusal.class == ErrorClass::Transient;
        return AttemptFailure::from(StreamAttemptError {
            error: AppError::coded(refusal.code, refusal.class, detail).with_module(module_path!()),
            retryable,
            upstream_response_class: Some(refusal.class),
            retry_after: retry_after.filter(|_| retryable),
            partial_content: String::new(),
            partial_reasoning: String::new(),
        });
    }
    let client_error = (400..500).contains(&status_code);
    let rejected_prompt_cache_key =
        matches!(status_code, 400 | 422) && !retryable && body_rejected_cache_key;
    AttemptFailure {
        error: StreamAttemptError {
            error: AppError::Gateway(detail),
            retryable,
            upstream_response_class: Some(if client_error && !retryable {
                ErrorClass::UserFixable
            } else {
                ErrorClass::Transient
            }),
            retry_after,
            partial_content: String::new(),
            partial_reasoning: String::new(),
        },
        rejected_prompt_cache_key,
    }
}

/// One gateway account: its origin and the hash of its API key, as the WebSocket lane scopes it.
fn cache_key_account(origin: &str, api_key: &str) -> String {
    format!("{origin} {}", kernel::sha256_hex(api_key.trim().as_bytes()))
}

fn format_retry_after_tag(retry_after: Duration) -> String {
    let ms = retry_after.as_millis();
    if ms > 0 && ms.is_multiple_of(1000) {
        format!(" (retry-after: {}s)", ms / 1000)
    } else {
        format!(" (retry-after: {ms}ms)")
    }
}

pub(crate) fn is_bounded_rate_limit_retry(err: &StreamAttemptError) -> bool {
    err.retryable
        && err
            .retry_after
            .is_some_and(|wait| wait <= kernel::MAX_HONORED_RETRY_AFTER)
        && matches!(
            &err.error,
            AppError::Coded {
                class: ErrorClass::Transient,
                ..
            }
        )
}

pub(crate) fn is_http_401_error(err: &AppError) -> bool {
    err.detail().contains("HTTP 401")
}

pub(crate) fn upstream_http_status(err: &AppError) -> u16 {
    if err.code() == kernel::CONTEXT_OVERFLOW_CODE {
        return 413;
    }
    if let Some((_, rest)) = err.detail().split_once(" returned HTTP ") {
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(code) = digits.parse::<u16>() {
            if (400..=599).contains(&code) {
                return code;
            }
        }
    }
    match err.class() {
        ErrorClass::UserFixable => 400,
        ErrorClass::Transient => 502,
        ErrorClass::Bug => 500,
    }
}

/// The gateway accounts that refused `prompt_cache_key`, each named by [`cache_key_account`].
type RejectedAccounts = std::collections::HashSet<String>;

#[derive(Clone)]
pub struct HttpModelClient {
    client: reqwest::Client,
    pub(crate) sessions: crate::responses::Sessions,
    metadata: std::sync::Arc<tokio::sync::Mutex<Option<(String, Vec<ModelSpec>)>>>,
    pub(crate) first_byte_timeout: Duration,
    pub(crate) chunk_idle_timeout: Duration,
    /// The gateway accounts (origin and API-key hash) that refused `prompt_cache_key`
    /// (CTX-CACHE-01); another origin or key is asked again, so a refusal never outlives the
    /// account that sent it.
    cache_key_rejected: std::sync::Arc<std::sync::Mutex<RejectedAccounts>>,
    gateway: GatewayOrigin,
}

impl HttpModelClient {
    /// The chat models of the live directory for this key, read again when `refresh` is set or
    /// nothing is cached. A failed read clears the cache so no stale list outlives it.
    async fn directory(&self, config: &GlobalConfig, refresh: bool) -> AppResult<Vec<ModelSpec>> {
        let origin = self.origin(config)?;
        let key = kernel::sha256_hex(config.api_key.trim().as_bytes());
        let timeout =
            effective_first_byte_timeout(self.first_byte_timeout).min(Duration::from_secs(15));
        tokio::time::timeout(timeout, async {
            let mut metadata = self.metadata.lock().await;
            match &*metadata {
                Some((cached_key, models)) if !refresh && cached_key == &key => {
                    return Ok(models.clone())
                }
                Some(_) | None => {}
            }
            *metadata = None;
            let models = catalog::discover(&self.client, origin, config).await?;
            *metadata = Some((key, models.clone()));
            Ok(models)
        })
        .await
        .map_err(|_| {
            AppError::Gateway(format!(
                "Gateway first-byte timeout after {}ms while verifying model availability",
                timeout.as_millis()
            ))
        })?
    }

    pub fn production() -> AppResult<Self> {
        crate::ensure_rustls_provider();
        let resolver =
            crate::outbound::PinnedResolver::new(crate::outbound::system_dns_lookup(), false);
        // One client for the model API and the account API: credentials never follow a
        // redirect, no cookie store or Origin header is ever attached, and resolved IPs are
        // validated and pinned against private/IMDS/Teredo/site-local rebinding (CE-12).
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .proxy(crate::proxy::for_reqwest())
            .dns_resolver(resolver)
            .build()
            .map_err(|error| {
                AppError::Gateway(format!("Cannot initialize the model transport: {error}"))
            })?;
        Ok(Self {
            client,
            sessions: crate::responses::Sessions::new(),
            metadata: Default::default(),
            first_byte_timeout: DEFAULT_FIRST_BYTE_TIMEOUT,
            chunk_idle_timeout: DEFAULT_CHUNK_IDLE_TIMEOUT,
            cache_key_rejected: Default::default(),
            gateway: GatewayOrigin::production(),
        })
    }

    /// Clones this model client with extra sensitive gateway headers attached for both HTTP and
    /// WebSocket transports while sharing session lanes, directory cache and cache-key state.
    pub(crate) fn with_extra_headers(&self, extra_headers: &[(String, String)]) -> AppResult<Self> {
        if extra_headers.is_empty() {
            return Ok(self.clone());
        }
        crate::ensure_rustls_provider();
        let mut headers = reqwest::header::HeaderMap::new();
        for (name, value) in extra_headers {
            let hdr_name = reqwest::header::HeaderName::from_bytes(name.trim().as_bytes())
                .map_err(|_| AppError::InvalidInput("Invalid gateway extra header name".into()))?;
            let mut hdr_val = reqwest::header::HeaderValue::from_str(value.trim())
                .map_err(|_| AppError::InvalidInput("Invalid gateway extra header value".into()))?;
            hdr_val.set_sensitive(true);
            headers.insert(hdr_name, hdr_val);
        }
        let resolver =
            crate::outbound::PinnedResolver::new(crate::outbound::system_dns_lookup(), false);
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .proxy(crate::proxy::for_reqwest())
            .dns_resolver(resolver)
            .default_headers(headers)
            .build()
            .map_err(|error| {
                AppError::Gateway(format!("Cannot initialize the model transport: {error}"))
            })?;
        Ok(Self {
            client,
            sessions: self.sessions.with_extra_headers(extra_headers.to_vec()),
            metadata: std::sync::Arc::clone(&self.metadata),
            first_byte_timeout: self.first_byte_timeout,
            chunk_idle_timeout: self.chunk_idle_timeout,
            cache_key_rejected: std::sync::Arc::clone(&self.cache_key_rejected),
            gateway: self.gateway.clone(),
        })
    }

    /// Resolves `(effective_client, effective_gateway_base_url)` for `PiGatewayProxy`, supporting
    /// loopback test-gateway URLs in `GatewayCredentials.base_url` when `test-gateway` + test mode
    /// are active while enforcing `NET-010` on any foreign origin.
    pub(crate) fn for_proxy_credentials(
        &self,
        base_url: &str,
        extra_headers: &[(String, String)],
    ) -> AppResult<(Self, String)> {
        let client = self.with_extra_headers(extra_headers)?;
        #[cfg(any(test, feature = "test-gateway"))]
        let client = {
            let mut client = client;
            let normalized = base_url.trim().trim_end_matches('/');
            if client.gateway.is_loopback() && normalized == client.gateway.models_base() {
                return Ok((client, kernel::DEFAULT_GATEWAY_URL.to_owned()));
            }
            if !client.gateway.is_loopback()
                && (cfg!(test) || kernel::env::TEST_MODE.get()?)
                && normalized.starts_with("http://")
            {
                if let Ok(parsed) = reqwest::Url::parse(normalized) {
                    if parsed.path().trim_end_matches('/') == "/v1" {
                        if let (Some(host), Some(port)) =
                            (parsed.host_str(), parsed.port_or_known_default())
                        {
                            if let Ok(ip) = host
                                .trim_start_matches('[')
                                .trim_end_matches(']')
                                .parse::<std::net::IpAddr>()
                            {
                                if ip.is_loopback() {
                                    let addr = std::net::SocketAddr::new(ip, port);
                                    client.first_byte_timeout = Duration::from_millis(
                                        kernel::env::TEST_GATEWAY_FIRST_BYTE_MS.get()?,
                                    );
                                    client.gateway = GatewayOrigin::loopback(addr);
                                    return Ok((client, kernel::DEFAULT_GATEWAY_URL.to_owned()));
                                }
                            }
                        }
                    }
                }
            }
            client
        };
        Ok((client, base_url.to_owned()))
    }

    /// The NOEXP account API (OAuth sign-in) on the same gateway origin, sharing this client.
    pub fn account_client(&self) -> AccountClient {
        AccountClient::new(self.client.clone(), self.gateway.clone())
    }
    #[cfg(any(test, feature = "test-gateway"))]
    pub fn for_loopback(address: std::net::SocketAddr) -> AppResult<Self> {
        if !address.ip().is_loopback() {
            return Err(AppError::InvalidInput(
                "Test gateway must be loopback".into(),
            ));
        }
        let mut client = Self::production()?;
        client.first_byte_timeout =
            Duration::from_millis(kernel::env::TEST_GATEWAY_FIRST_BYTE_MS.get()?);
        client.gateway = GatewayOrigin::loopback(address);
        Ok(client)
    }
    fn origin(&self, config: &GlobalConfig) -> AppResult<&str> {
        if config.gateway_base_url.trim().trim_end_matches('/') != kernel::DEFAULT_GATEWAY_URL {
            return Err(AppError::coded(
                "NET-010",
                ErrorClass::UserFixable,
                "This application requires the configured NOEXP model gateway",
            ));
        }
        #[cfg(any(test, feature = "test-gateway"))]
        if self.gateway.is_loopback() {
            return Ok(self.gateway.models_base());
        }
        if config.api_key.trim().is_empty() {
            return Err(AppError::coded(
                "NET-010",
                ErrorClass::UserFixable,
                "Save a gateway API key to use the model",
            ));
        }
        Ok(self.gateway.models_base())
    }

    pub(crate) fn cache_key_rejected(&self, origin: &str, api_key: &str) -> bool {
        self.rejected_accounts()
            .contains(&cache_key_account(origin, api_key))
    }

    pub(crate) fn reject_cache_key(&self, origin: &str, api_key: &str) {
        self.rejected_accounts()
            .insert(cache_key_account(origin, api_key));
    }

    /// The set only ever gains whole entries, so one left by a panicking holder is still sound.
    fn rejected_accounts(&self) -> std::sync::MutexGuard<'_, RejectedAccounts> {
        self.cache_key_rejected
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn client(&self) -> &reqwest::Client {
        &self.client
    }

    pub(crate) async fn send_gateway_request(
        &self,
        req: reqwest::RequestBuilder,
        first_byte_timeout: Duration,
        cancel_rx: &mut watch::Receiver<bool>,
    ) -> Result<Option<reqwest::Response>, AttemptFailure> {
        if *cancel_rx.borrow() {
            return Ok(None);
        }
        let send_fut = req.send();
        tokio::pin!(send_fut);
        let sleep_fut = tokio::time::sleep(first_byte_timeout);
        tokio::pin!(sleep_fut);

        let send_result = loop {
            tokio::select! {
                biased;
                changed = cancel_rx.changed() => {
                    if changed.is_ok() && *cancel_rx.borrow() {
                        return Ok(None);
                    }
                    if changed.is_err() {
                        match tokio::time::timeout_at(sleep_fut.deadline(), &mut send_fut).await {
                            Ok(res) => break Ok(res),
                            Err(_) => break Err(()),
                        }
                    }
                }
                () = &mut sleep_fut => break Err(()),
                res = &mut send_fut => break Ok(res),
            }
        };

        let send_result = match send_result {
            Ok(res) => res,
            Err(()) => {
                return Err(AttemptFailure::from(StreamAttemptError {
                    error: AppError::Gateway(format!(
                        "Gateway first-byte timeout after {}ms",
                        first_byte_timeout.as_millis()
                    )),
                    // The turn has used its first-byte budget; a new attempt must not
                    // restart that budget and exceed the 70-second B9 bound.
                    retryable: false,
                    upstream_response_class: None,
                    retry_after: None,
                    partial_content: String::new(),
                    partial_reasoning: String::new(),
                }));
            }
        };

        let response = send_result.map_err(|e| {
            AttemptFailure::from(StreamAttemptError {
                error: AppError::Gateway(format!("Gateway request failed: {e}")),
                retryable: e.is_connect(),
                upstream_response_class: None,
                retry_after: None,
                partial_content: String::new(),
                partial_reasoning: String::new(),
            })
        })?;

        let status = response.status();
        if !status.is_success() {
            let retry_after = reply_retry_after(response.headers());
            let body = error_body(response).await;
            return Err(unsuccessful_reply_error(
                "Gateway returned HTTP",
                status.as_u16(),
                retry_after,
                body.as_deref(),
            ));
        }

        Ok(Some(response))
    }
}

#[async_trait]
impl ModelClient for HttpModelClient {
    async fn stream_turn(
        &self,
        req: ModelStreamRequest<'_>,
        cancel_rx: &mut watch::Receiver<bool>,
        on_parsed: &(dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync),
    ) -> Result<StreamAttemptOutput, StreamAttemptError> {
        let origin = self
            .origin(req.config)
            .map_err(|error| StreamAttemptError {
                error,
                retryable: false,
                upstream_response_class: None,
                retry_after: None,
                partial_content: String::new(),
                partial_reasoning: String::new(),
            })?;
        crate::responses::stream(self, &req, origin, cancel_rx, on_parsed).await
    }

    async fn model_spec(
        &self,
        config: &GlobalConfig,
        model_id: &str,
        refresh: bool,
    ) -> AppResult<ModelSpec> {
        let models = self.directory(config, refresh).await?;
        catalog::find(&models, model_id)
    }

    async fn sync_gateway_models(&self, config: &GlobalConfig) -> AppResult<Vec<ModelSpec>> {
        self.directory(config, true).await
    }
}

#[derive(serde::Serialize)]
struct WireResponse<'a> {
    object: &'static str,
    id: &'a str,
    created_at: u64,
    model: &'a str,
    status: &'static str,
    output: Vec<serde_json::Value>,
    error: Option<serde_json::Value>,
    incomplete_details: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    usage: Option<serde_json::Value>,
}

/// Stateful OpenAI `/v1/responses` SSE wire encoder shared by `pi_gateway_proxy`.
pub(crate) struct ResponsesSseEncoder {
    seq_no: u64,
    created_at: u64,
    uid: String,
    model: String,
    started: bool,
    rs_open: bool,
    rs_done: bool,
    msg_open: bool,
    msg_done: bool,
    reasoning: String,
    text: String,
}

impl ResponsesSseEncoder {
    pub(crate) fn new(model: &str) -> Self {
        let created_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Self {
            seq_no: 0,
            created_at,
            uid: uuid::Uuid::new_v4().simple().to_string(),
            model: model.to_owned(),
            started: false,
            rs_open: false,
            rs_done: false,
            msg_open: false,
            msg_done: false,
            reasoning: String::new(),
            text: String::new(),
        }
    }

    fn ids(&self) -> (String, String, String) {
        let u = &self.uid;
        (format!("resp_{u}"), format!("rs_{u}"), format!("msg_{u}"))
    }

    fn envelope(
        &self,
        id: &str,
        status: &'static str,
        output: Vec<serde_json::Value>,
        usage: Option<serde_json::Value>,
    ) -> serde_json::Value {
        serde_json::to_value(WireResponse {
            object: "response",
            id,
            created_at: self.created_at,
            model: &self.model,
            status,
            output,
            error: None,
            incomplete_details: None,
            usage,
        })
        .unwrap_or(serde_json::Value::Null)
    }

    fn frame(&mut self, event_type: &str, mut fields: serde_json::Value) -> bytes::Bytes {
        let seq = self.seq_no;
        self.seq_no = self.seq_no.saturating_add(1);
        if let Some(map) = fields.as_object_mut() {
            map.insert(
                "type".to_owned(),
                serde_json::Value::String(event_type.to_owned()),
            );
            map.insert("sequence_number".to_owned(), serde_json::Value::from(seq));
        }
        bytes::Bytes::from(format!("event: {event_type}\ndata: {fields}\n\n"))
    }

    fn item_frame(&mut self, done: bool, idx: u32, item: serde_json::Value) -> bytes::Bytes {
        let ev = if done {
            "response.output_item.done"
        } else {
            "response.output_item.added"
        };
        self.frame(ev, serde_json::json!({ "output_index": idx, "item": item }))
    }

    pub(crate) fn encode_start(&mut self) -> Option<bytes::Bytes> {
        if self.started {
            return None;
        }
        self.started = true;
        let (resp_id, _, _) = self.ids();
        let init = self.envelope(&resp_id, "in_progress", Vec::new(), None);
        Some(self.frame("response.created", serde_json::json!({ "response": init })))
    }

    pub(crate) fn encode_delta(
        &mut self,
        reasoning_delta: &str,
        text_delta: &str,
    ) -> Vec<bytes::Bytes> {
        let mut out = Vec::new();
        if let Some(start) = self.encode_start() {
            out.push(start);
        }
        let (_, rs_id, msg_id) = self.ids();
        if !reasoning_delta.is_empty() && !self.rs_done {
            if !self.rs_open {
                self.rs_open = true;
                let init = serde_json::json!({ "type": "reasoning", "id": rs_id, "summary": [] });
                out.push(self.item_frame(false, 0, init));
            }
            self.reasoning.push_str(reasoning_delta);
            let ev = serde_json::json!({
                "item_id": rs_id, "output_index": 0, "summary_index": 0, "delta": reasoning_delta
            });
            out.push(self.frame("response.reasoning_summary_text.delta", ev));
        }
        if !text_delta.is_empty() && !self.msg_done {
            out.extend(self.close_reasoning());
            let idx = u32::from(self.rs_open);
            if !self.msg_open {
                out.extend(self.open_message(idx));
            }
            self.text.push_str(text_delta);
            let ev = serde_json::json!({
                "item_id": msg_id, "output_index": idx, "content_index": 0, "delta": text_delta
            });
            out.push(self.frame("response.output_text.delta", ev));
        }
        out
    }

    fn open_message(&mut self, idx: u32) -> Vec<bytes::Bytes> {
        self.msg_open = true;
        let (_, _, msg_id) = self.ids();
        let item = sse_msg(&msg_id, "in_progress", Vec::new());
        let part = serde_json::json!({ "type": "output_text", "text": "", "annotations": [] });
        let p_ev = serde_json::json!({
            "item_id": msg_id, "output_index": idx, "content_index": 0, "part": part
        });
        vec![
            self.item_frame(false, idx, item),
            self.frame("response.content_part.added", p_ev),
        ]
    }

    fn close_reasoning(&mut self) -> Vec<bytes::Bytes> {
        if !self.rs_open || self.rs_done {
            return Vec::new();
        }
        self.rs_done = true;
        let (_, rs_id, _) = self.ids();
        let text = self.reasoning.clone();
        let d_ev = serde_json::json!({
            "item_id": rs_id, "output_index": 0, "summary_index": 0, "text": text
        });
        vec![
            self.frame("response.reasoning_summary_text.done", d_ev),
            self.item_frame(true, 0, sse_rs(&rs_id, &text)),
        ]
    }

    pub(crate) fn encode_completed(
        &mut self,
        output: &StreamAttemptOutput,
        declared_tools: &[String],
    ) -> (Vec<bytes::Bytes>, serde_json::Value) {
        let mut frames = Vec::new();
        if let Some(start) = self.encode_start() {
            frames.push(start);
        }
        if let Some(rem) = output.reasoning.strip_prefix(&self.reasoning) {
            if !rem.is_empty() {
                frames.extend(self.encode_delta(rem, ""));
            }
        }
        frames.extend(self.close_reasoning());
        if let Some(rem) = output.content.strip_prefix(&self.text) {
            if !rem.is_empty() {
                frames.extend(self.encode_delta("", rem));
            }
        }
        if !self.msg_open && output.tool_calls.is_empty() {
            frames.extend(self.open_message(u32::from(self.rs_open)));
        }
        let (resp_id, rs_id, msg_id) = self.ids();
        let mut items = Vec::new();
        if self.rs_open {
            items.push(sse_rs(&rs_id, &self.reasoning));
        }
        if self.msg_open {
            self.msg_done = true;
            let idx = u32::from(self.rs_open);
            let full = self.text.clone();
            let part =
                serde_json::json!({ "type": "output_text", "text": full, "annotations": [] });
            let item = sse_msg(&msg_id, "completed", vec![part.clone()]);
            let t_done = serde_json::json!({
                "item_id": msg_id, "output_index": idx, "content_index": 0, "text": full
            });
            let p_done = serde_json::json!({
                "item_id": msg_id, "output_index": idx, "content_index": 0, "part": part
            });
            frames.push(self.frame("response.output_text.done", t_done));
            frames.push(self.frame("response.content_part.done", p_done));
            frames.push(self.item_frame(true, idx, item.clone()));
            items.push(item);
        }
        for (i, call) in output.tool_calls.iter().enumerate() {
            let idx = items.len() as u32;
            let fc_id = format!("fc_{}_{i}", self.uid);
            let name = kernel::pi::normalize_legacy_tool_call(&call.name, declared_tools)
                .map(|b| b.as_str().to_owned())
                .unwrap_or_else(|| call.name.clone());
            let done_fc = sse_fc(&fc_id, &call.id, &name, &call.arguments, "completed");
            frames.push(self.item_frame(
                false,
                idx,
                sse_fc(&fc_id, &call.id, &name, "", "in_progress"),
            ));
            let d_ev = serde_json::json!({ "output_index": idx, "item_id": fc_id, "delta": call.arguments });
            frames.push(self.frame("response.function_call_arguments.delta", d_ev));
            let f_ev = serde_json::json!({ "output_index": idx, "item_id": fc_id, "arguments": call.arguments });
            frames.push(self.frame("response.function_call_arguments.done", f_ev));
            frames.push(self.item_frame(true, idx, done_fc.clone()));
            items.push(done_fc);
        }
        let done = self.envelope(
            &resp_id,
            "completed",
            items,
            Some(sse_usage_json(&output.reported_usage)),
        );
        frames.push(self.frame(
            "response.completed",
            serde_json::json!({ "response": done }),
        ));
        (frames, done)
    }

    pub(crate) fn encode_error(&mut self, code: &str, detail: &str) -> bytes::Bytes {
        let payload =
            serde_json::json!({ "code": code, "type": "server_error", "message": detail });
        self.frame("error", serde_json::json!({ "error": payload }))
    }
}

fn sse_rs(id: &str, text: &str) -> serde_json::Value {
    serde_json::json!({ "type": "reasoning", "id": id, "summary": [{ "type": "summary_text", "text": text }] })
}

fn sse_msg(id: &str, status: &str, content: Vec<serde_json::Value>) -> serde_json::Value {
    serde_json::json!({ "type": "message", "id": id, "role": "assistant", "status": status, "content": content })
}

fn sse_fc(id: &str, call_id: &str, name: &str, args: &str, status: &str) -> serde_json::Value {
    serde_json::json!({ "type": "function_call", "id": id, "call_id": call_id, "name": name, "arguments": args, "status": status })
}

fn sse_usage_json(usage: &kernel::GatewayReportedUsage) -> serde_json::Value {
    let (inp, out) = (
        usage.prompt_tokens.unwrap_or(0),
        usage.completion_tokens.unwrap_or(0),
    );
    let total = usage
        .total_tokens
        .unwrap_or_else(|| inp.saturating_add(out));
    serde_json::json!({
        "input_tokens": inp, "output_tokens": out, "total_tokens": total,
        "input_tokens_details": { "cached_tokens": usage.cached_tokens.unwrap_or(0) },
        "output_tokens_details": { "reasoning_tokens": usage.reasoning_tokens.unwrap_or(0) }
    })
}
