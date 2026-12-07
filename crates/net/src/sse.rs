//! 职责：模型网关 HTTP 客户端（`HttpModelClient`）、非 2xx 响应错误组装、`Retry-After` 解析与按账户缓存键降级表。
//! 边界与依赖：归属 `crates/net`，仅依赖 `kernel`、`reqwest` 与同 crate 子模块。
//! 核心不变量/约束：重定向恒禁用以防凭据外泄；首字节超时严格有界；非 2xx 错误统一经 `unsuccessful_reply_error` 分类。

use crate::account::{AccountClient, GatewayOrigin};
use crate::catalog;
pub use crate::catalog::{CatalogPersistence, DEFAULT_CATALOG_SWR_TTL};
use crate::protocol::AttemptFailure;
use async_trait::async_trait;
use bytes::Bytes;
use futures_util::future::join_all;
use kernel::{
    AppError, AppResult, ErrorClass, GlobalConfig, ModelClient, ModelSpec, ModelStreamRequest,
    StreamAttemptError, StreamAttemptOutput,
};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::watch;

pub const DEFAULT_FIRST_BYTE_TIMEOUT: Duration = Duration::from_secs(60);
pub const MAX_FIRST_BYTE_TIMEOUT: Duration = DEFAULT_FIRST_BYTE_TIMEOUT;
pub const DEFAULT_CHUNK_IDLE_TIMEOUT: Duration = Duration::from_secs(90);
const ERROR_BODY_WAIT: Duration = Duration::from_secs(5);
const ERROR_REASON_CHARS: usize = 600;

type CatalogFetch = (Option<String>, AppResult<Vec<ModelSpec>>);

pub(crate) fn is_retryable_status(status: u64) -> bool {
    matches!(status, 408 | 429 | 500..=599)
}

/// Parses an HTTP `Retry-After` header value as delta-seconds (`"5"`, `"0.25"`).
pub fn parse_retry_after_header(raw: &str) -> Option<Duration> {
    let trimmed = raw.trim();
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    let secs_f = trimmed.parse::<f64>().ok()?;
    (secs_f.is_finite() && secs_f >= 0.0)
        .then(|| Duration::from_millis((secs_f * 1000.0).round() as u64))
}

pub fn effective_first_byte_timeout(base: Duration) -> Duration {
    base.min(MAX_FIRST_BYTE_TIMEOUT)
}

fn attempt_err(
    error: AppError,
    retryable: bool,
    upstream_response_class: Option<ErrorClass>,
    retry_after: Option<Duration>,
) -> StreamAttemptError {
    StreamAttemptError {
        error,
        retryable,
        upstream_response_class,
        retry_after,
        partial_content: String::new(),
        partial_reasoning: String::new(),
    }
}

async fn error_body(response: reqwest::Response) -> Option<Bytes> {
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

fn error_body_reason(
    bytes: &[u8],
    retry_after: Option<Duration>,
) -> (
    Option<String>,
    Option<crate::gateway_refusal::Refusal>,
    bool,
) {
    let (text, refusal, rejected_cache_key) = match serde_json::from_slice::<Value>(bytes) {
        Ok(val) => (
            crate::protocol::extract_json_error_message(&val).unwrap_or_else(|| val.to_string()),
            crate::gateway_refusal::recognise(&val, retry_after),
            crate::protocol::is_prompt_cache_key_rejected_json(&val),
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

pub(crate) fn reply_retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_retry_after_header)
}

pub(crate) fn unsuccessful_reply_error(
    what: &str,
    status_code: u16,
    retry_after: Option<Duration>,
    body: Option<&[u8]>,
) -> AttemptFailure {
    let retryable = is_retryable_status(u64::from(status_code));
    let retry_tag = retry_after.map_or_else(String::new, format_retry_after_tag);
    let mut detail = format!("{what} {status_code}{retry_tag}");
    let (reason, refusal, body_rejected_cache_key) = body
        .map(|bytes| error_body_reason(bytes, retry_after))
        .unwrap_or((None, None, false));
    if let Some(reason) = &reason {
        detail.push_str(": ");
        detail.push_str(reason);
    }
    if status_code == 413
        || reason
            .as_deref()
            .is_some_and(crate::protocol::is_context_overflow_message)
    {
        return AttemptFailure::from(attempt_err(
            crate::protocol::context_overflow_error(detail),
            false,
            Some(ErrorClass::UserFixable),
            None,
        ));
    }
    if let Some(refusal) = refusal {
        let retryable = retryable && refusal.class == ErrorClass::Transient;
        return AttemptFailure::from(attempt_err(
            AppError::coded(refusal.code, refusal.class, detail).with_module(module_path!()),
            retryable,
            Some(refusal.class),
            retry_after.filter(|_| retryable),
        ));
    }
    let client_err = (400..500).contains(&status_code) && !retryable;
    let cls = if client_err {
        ErrorClass::UserFixable
    } else {
        ErrorClass::Transient
    };
    AttemptFailure {
        error: attempt_err(AppError::Gateway(detail), retryable, Some(cls), retry_after),
        rejected_prompt_cache_key: matches!(status_code, 400 | 422)
            && !retryable
            && body_rejected_cache_key,
    }
}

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
            .is_some_and(|w| w <= kernel::MAX_HONORED_RETRY_AFTER)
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
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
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

fn build_http_client(headers: reqwest::header::HeaderMap) -> AppResult<reqwest::Client> {
    crate::ensure_rustls_provider();
    let resolver =
        crate::outbound::PinnedResolver::new(crate::outbound::system_dns_lookup(), false);
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .proxy(crate::proxy::for_reqwest())
        .dns_resolver(resolver)
        .default_headers(headers)
        .build()
        .map_err(|e| AppError::Gateway(format!("Cannot initialize the model transport: {e}")))
}

#[derive(Clone)]
pub struct HttpModelClient {
    client: reqwest::Client,
    pub(crate) sessions: crate::responses::Sessions,
    pub(crate) ws_scope: Option<(String, crate::responses::WsLaneKind)>,
    catalog_cache: catalog::CatalogSwrCache,
    pub(crate) first_byte_timeout: Duration,
    pub(crate) chunk_idle_timeout: Duration,
    cache_key_rejected: Arc<Mutex<HashSet<String>>>,
    gateway: GatewayOrigin,
}

impl HttpModelClient {
    fn noexp_configured(&self, config: &GlobalConfig) -> bool {
        if !config.api_key.trim().is_empty() {
            return true;
        }
        #[cfg(any(test, feature = "test-gateway"))]
        {
            self.gateway.is_loopback()
        }
        #[cfg(not(any(test, feature = "test-gateway")))]
        {
            false
        }
    }

    async fn directory(&self, config: &GlobalConfig, refresh: bool) -> AppResult<Arc<[ModelSpec]>> {
        let origin = self.origin(config)?;
        let timeout =
            effective_first_byte_timeout(self.first_byte_timeout).min(Duration::from_secs(15));
        self.catalog_cache
            .directory(&self.client, origin, config, refresh, timeout)
            .await
    }

    pub fn set_catalog_persistence(&self, persistence: Arc<dyn CatalogPersistence>) {
        self.catalog_cache.set_persistence(persistence);
    }

    // integration-test-hook: crates/app/tests/hotpath_speed_props.rs tests SWR expiration and background refresh
    pub fn set_catalog_swr_ttl(&self, ttl: Duration) {
        self.catalog_cache.set_swr_ttl(ttl);
    }

    pub(crate) fn with_ws_scope(
        &self,
        conversation_id: String,
        lane: crate::responses::WsLaneKind,
    ) -> Self {
        let mut out = self.clone();
        out.ws_scope = Some((conversation_id, lane));
        out
    }

    pub fn production() -> AppResult<Self> {
        Ok(Self {
            client: build_http_client(reqwest::header::HeaderMap::new())?,
            sessions: crate::responses::Sessions::new(),
            ws_scope: None,
            catalog_cache: catalog::CatalogSwrCache::new(),
            first_byte_timeout: DEFAULT_FIRST_BYTE_TIMEOUT,
            chunk_idle_timeout: DEFAULT_CHUNK_IDLE_TIMEOUT,
            cache_key_rejected: Arc::new(Mutex::new(HashSet::new())),
            gateway: GatewayOrigin::production(),
        })
    }

    pub(crate) fn with_extra_headers(&self, extra_headers: &[(String, String)]) -> AppResult<Self> {
        if extra_headers.is_empty() {
            return Ok(self.clone());
        }
        let mut headers = reqwest::header::HeaderMap::new();
        for (name, value) in extra_headers {
            let hdr_name = reqwest::header::HeaderName::from_bytes(name.trim().as_bytes())
                .map_err(|_| AppError::InvalidInput("Invalid gateway extra header name".into()))?;
            let mut hdr_val = reqwest::header::HeaderValue::from_str(value.trim())
                .map_err(|_| AppError::InvalidInput("Invalid gateway extra header value".into()))?;
            hdr_val.set_sensitive(true);
            headers.insert(hdr_name, hdr_val);
        }
        Ok(Self {
            client: build_http_client(headers)?,
            sessions: self.sessions.with_extra_headers(extra_headers.to_vec()),
            ws_scope: self.ws_scope.clone(),
            catalog_cache: self.catalog_cache.clone(),
            first_byte_timeout: self.first_byte_timeout,
            chunk_idle_timeout: self.chunk_idle_timeout,
            cache_key_rejected: Arc::clone(&self.cache_key_rejected),
            gateway: self.gateway.clone(),
        })
    }

    pub(crate) fn for_proxy_credentials(
        &self,
        base_url: &str,
        extra_headers: &[(String, String)],
    ) -> AppResult<(Self, String)> {
        let client = self.with_extra_headers(extra_headers)?;
        #[cfg(any(test, feature = "test-gateway"))]
        let client = {
            let mut client = client;
            let norm = base_url.trim().trim_end_matches('/');
            if client.gateway.is_loopback() && norm == client.gateway.models_base() {
                return Ok((client, kernel::DEFAULT_GATEWAY_URL.to_owned()));
            }
            let loopback_addr = (!client.gateway.is_loopback()
                && (cfg!(test) || kernel::env::TEST_MODE.get()?)
                && norm.starts_with("http://"))
            .then(|| reqwest::Url::parse(norm).ok())
            .flatten()
            .filter(|u| u.path().trim_end_matches('/') == "/v1")
            .and_then(|u| {
                let ip = u
                    .host_str()?
                    .trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .ok()?;
                let port = u.port_or_known_default()?;
                ip.is_loopback()
                    .then(|| std::net::SocketAddr::new(ip, port))
            });
            if let Some(addr) = loopback_addr {
                client.first_byte_timeout =
                    Duration::from_millis(kernel::env::TEST_GATEWAY_FIRST_BYTE_MS.get()?);
                client.gateway = GatewayOrigin::loopback(addr);
                return Ok((client, kernel::DEFAULT_GATEWAY_URL.to_owned()));
            }
            client
        };
        Ok((client, base_url.to_owned()))
    }

    pub fn account_client(&self) -> AccountClient {
        AccountClient::new(self.client.clone(), self.gateway.clone())
    }

    pub async fn generate_image(
        &self,
        config: &GlobalConfig,
        model: &str,
        prompt: &str,
    ) -> AppResult<crate::images::GeneratedImage> {
        let origin = self.origin(config)?;
        #[cfg(any(test, feature = "test-gateway"))]
        let allow_loopback = self.gateway.is_loopback();
        #[cfg(not(any(test, feature = "test-gateway")))]
        let allow_loopback = false;
        crate::images::generate_image(
            &self.client,
            origin,
            &config.api_key,
            model,
            prompt,
            allow_loopback,
        )
        .await
    }

    pub async fn submit_support_request(
        &self,
        input: &crate::support::SupportFeedbackInput,
    ) -> AppResult<crate::support::SupportUploadReceipt> {
        let endpoint = self.gateway.url("/api/v1/support/requests");
        crate::support::submit_support_request(&self.client, &endpoint, input).await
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

    fn rejected_accounts(&self) -> MutexGuard<'_, HashSet<String>> {
        self.cache_key_rejected
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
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
                        break tokio::time::timeout_at(sleep_fut.deadline(), &mut send_fut).await.map_err(|_| ());
                    }
                }
                () = &mut sleep_fut => break Err(()),
                res = &mut send_fut => break Ok(res),
            }
        };

        let response = send_result
            .map_err(|()| {
                AttemptFailure::from(attempt_err(
                    AppError::Gateway(format!(
                        "Gateway first-byte timeout after {}ms",
                        first_byte_timeout.as_millis()
                    )),
                    false,
                    None,
                    None,
                ))
            })?
            .map_err(|e| {
                AttemptFailure::from(attempt_err(
                    AppError::Gateway(format!("Gateway request failed: {e}")),
                    e.is_connect(),
                    None,
                    None,
                ))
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
        let target = kernel::resolve_model_target(req.config, req.model);
        if target.provider_id != kernel::NOEXP_PROVIDER_ID {
            let provider = crate::chat_completions::provider_for(req.config, &target.provider_id)
                .ok_or_else(|| {
                attempt_err(
                    AppError::coded(
                        "NET-010",
                        ErrorClass::UserFixable,
                        format!("Provider '{}' is not configured", target.provider_id),
                    ),
                    false,
                    None,
                    None,
                )
            })?;
            if provider.api_kind != kernel::ProviderApiKind::OpenAiCompletions {
                return Err(attempt_err(
                    AppError::coded(
                        "NET-010",
                        ErrorClass::UserFixable,
                        format!(
                            "Provider '{}' does not use the Chat Completions protocol",
                            target.provider_id
                        ),
                    ),
                    false,
                    None,
                    None,
                ));
            }
            return crate::chat_completions::stream(
                self, &req, &target, &provider, cancel_rx, on_parsed,
            )
            .await;
        }
        let origin = self
            .origin(req.config)
            .map_err(|e| attempt_err(e, false, None, None))?;
        if target.upstream_model_id == req.model {
            return crate::responses::stream(self, &req, origin, cancel_rx, on_parsed).await;
        }
        let adjusted = ModelStreamRequest {
            directory_wait: req.directory_wait,
            config: req.config,
            model: &target.upstream_model_id,
            instructions: req.instructions,
            input: req.input.clone(),
            tools: req.tools,
            reasoning_effort: req.reasoning_effort,
            on_accepted: req.on_accepted,
            on_notice: req.on_notice,
            prompt_cache_key: req.prompt_cache_key,
        };
        crate::responses::stream(self, &adjusted, origin, cancel_rx, on_parsed).await
    }

    async fn model_spec(
        &self,
        config: &GlobalConfig,
        model_id: &str,
        refresh: bool,
    ) -> AppResult<ModelSpec> {
        let target = kernel::resolve_model_target(config, model_id);
        if target.provider_id != kernel::NOEXP_PROVIDER_ID {
            let provider = config
                .providers
                .iter()
                .find(|provider| provider.id == target.provider_id)
                .cloned()
                .ok_or_else(|| {
                    AppError::coded(
                        "NET-011",
                        ErrorClass::UserFixable,
                        format!("Provider '{}' is not configured", target.provider_id),
                    )
                })?;
            if !provider.enabled {
                return Err(AppError::coded(
                    "NET-102",
                    ErrorClass::UserFixable,
                    format!("Provider '{}' is disabled", provider.id),
                ));
            }
            let models = self
                .catalog_cache
                .provider_directory(self.client(), &provider, refresh, self.first_byte_timeout)
                .await?;
            return catalog::find(&models, &target.canonical_model_id());
        }
        let models = self.directory(config, refresh).await?;
        catalog::find(&models, &target.upstream_model_id)
    }

    async fn sync_gateway_models(&self, config: &GlobalConfig) -> AppResult<Vec<ModelSpec>> {
        let mut tasks: Vec<Pin<Box<dyn Future<Output = CatalogFetch> + Send + '_>>> = Vec::new();
        if self.noexp_configured(config) {
            tasks.push(Box::pin(async move {
                (
                    None,
                    self.directory(config, true)
                        .await
                        .map(|models| models.to_vec()),
                )
            }));
        }
        for provider in config
            .providers
            .iter()
            .filter(|provider| provider.enabled && !provider.api_key.trim().is_empty())
        {
            let provider = provider.clone();
            let timeout = self.first_byte_timeout;
            tasks.push(Box::pin(async move {
                let result = match tokio::time::timeout(
                    timeout,
                    catalog::discover_provider(self.client(), &provider),
                )
                .await
                {
                    Ok(res) => res,
                    Err(_) => Err(AppError::Gateway(format!(
                        "Provider '{}' directory timed out after {}ms",
                        provider.id,
                        timeout.as_millis()
                    ))),
                };
                (Some(provider.id), result)
            }));
        }
        if tasks.is_empty() {
            return self
                .directory(config, true)
                .await
                .map(|models| models.to_vec());
        }
        let mut models = Vec::new();
        let mut first_error = None;
        for (source, result) in join_all(tasks).await {
            match result {
                Ok(mut fetched) => models.append(&mut fetched),
                Err(error) => {
                    tracing::warn!(
                        code = error.code(),
                        source = source.as_deref().unwrap_or("noexp"),
                        "Model directory source failed"
                    );
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
            }
        }
        if models.is_empty() {
            if let Some(error) = first_error {
                return Err(error);
            }
        }
        Ok(models)
    }
}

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
            .map_or(0, |d| d.as_secs());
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

    fn envelope(&self, id: &str, status: &str, output: Vec<Value>, usage: Option<Value>) -> Value {
        let mut obj = json!({
            "object": "response", "id": id, "created_at": self.created_at, "model": self.model,
            "status": status, "output": output, "error": Value::Null, "incomplete_details": Value::Null,
        });
        if let Some(u) = usage {
            obj["usage"] = u;
        }
        obj
    }

    fn frame(&mut self, event_type: &str, mut fields: Value) -> Bytes {
        let seq = self.seq_no;
        self.seq_no = self.seq_no.saturating_add(1);
        if let Some(map) = fields.as_object_mut() {
            map.insert("type".into(), Value::String(event_type.into()));
            map.insert("sequence_number".into(), Value::from(seq));
        }
        Bytes::from(format!("event: {event_type}\ndata: {fields}\n\n"))
    }

    fn item_frame(&mut self, done: bool, idx: u32, item: Value) -> Bytes {
        let ev = if done {
            "response.output_item.done"
        } else {
            "response.output_item.added"
        };
        self.frame(ev, json!({ "output_index": idx, "item": item }))
    }

    pub(crate) fn encode_start(&mut self) -> Option<Bytes> {
        (!std::mem::replace(&mut self.started, true)).then(|| {
            let init = self.envelope(&self.ids().0, "in_progress", Vec::new(), None);
            self.frame("response.created", json!({ "response": init }))
        })
    }

    pub(crate) fn encode_delta(&mut self, reasoning_delta: &str, text_delta: &str) -> Vec<Bytes> {
        let mut out = Vec::new();
        out.extend(self.encode_start());
        let (_, rs_id, msg_id) = self.ids();
        if !reasoning_delta.is_empty() && !self.rs_done {
            if !std::mem::replace(&mut self.rs_open, true) {
                out.push(self.item_frame(
                    false,
                    0,
                    json!({ "type": "reasoning", "id": rs_id, "summary": [] }),
                ));
            }
            self.reasoning.push_str(reasoning_delta);
            out.push(self.frame(
                "response.reasoning_summary_text.delta",
                json!({ "item_id": rs_id, "output_index": 0, "summary_index": 0, "delta": reasoning_delta }),
            ));
        }
        if !text_delta.is_empty() && !self.msg_done {
            out.extend(self.close_reasoning());
            let idx = u32::from(self.rs_open);
            if !self.msg_open {
                out.extend(self.open_message(idx));
            }
            self.text.push_str(text_delta);
            out.push(self.frame(
                "response.output_text.delta",
                json!({ "item_id": msg_id, "output_index": idx, "content_index": 0, "delta": text_delta }),
            ));
        }
        out
    }

    fn open_message(&mut self, idx: u32) -> Vec<Bytes> {
        self.msg_open = true;
        let msg_id = self.ids().2;
        let part = json!({ "type": "output_text", "text": "", "annotations": [] });
        vec![
            self.item_frame(false, idx, sse_msg(&msg_id, "in_progress", Vec::new())),
            self.frame(
                "response.content_part.added",
                json!({ "item_id": msg_id, "output_index": idx, "content_index": 0, "part": part }),
            ),
        ]
    }

    fn close_reasoning(&mut self) -> Vec<Bytes> {
        if !self.rs_open || std::mem::replace(&mut self.rs_done, true) {
            return Vec::new();
        }
        let (rs_id, text) = (self.ids().1, self.reasoning.clone());
        vec![
            self.frame(
                "response.reasoning_summary_text.done",
                json!({ "item_id": rs_id, "output_index": 0, "summary_index": 0, "text": text }),
            ),
            self.item_frame(true, 0, sse_rs(&rs_id, &text)),
        ]
    }

    pub(crate) fn encode_completed(
        &mut self,
        output: &StreamAttemptOutput,
        declared_tools: &[String],
    ) -> (Vec<Bytes>, Value) {
        let mut frames = Vec::new();
        frames.extend(self.encode_start());
        if let Some(rem) = output
            .reasoning
            .strip_prefix(&self.reasoning)
            .filter(|s| !s.is_empty())
        {
            frames.extend(self.encode_delta(rem, ""));
        }
        frames.extend(self.close_reasoning());
        if let Some(rem) = output
            .content
            .strip_prefix(&self.text)
            .filter(|s| !s.is_empty())
        {
            frames.extend(self.encode_delta("", rem));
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
            let (idx, full) = (u32::from(self.rs_open), self.text.clone());
            let part = json!({ "type": "output_text", "text": full, "annotations": [] });
            let item = sse_msg(&msg_id, "completed", vec![part.clone()]);
            frames.push(self.frame(
                "response.output_text.done",
                json!({ "item_id": msg_id, "output_index": idx, "content_index": 0, "text": full }),
            ));
            frames.push(self.frame(
                "response.content_part.done",
                json!({ "item_id": msg_id, "output_index": idx, "content_index": 0, "part": part }),
            ));
            frames.push(self.item_frame(true, idx, item.clone()));
            items.push(item);
        }
        for (i, call) in output.tool_calls.iter().enumerate() {
            let (idx, fc_id) = (items.len() as u32, format!("fc_{}_{i}", self.uid));
            let name = kernel::pi::normalize_legacy_tool_call(&call.name, declared_tools)
                .map_or_else(|| call.name.clone(), |b| b.as_str().to_owned());
            let done_fc = sse_fc(&fc_id, &call.id, &name, &call.arguments, "completed");
            frames.push(self.item_frame(
                false,
                idx,
                sse_fc(&fc_id, &call.id, &name, "", "in_progress"),
            ));
            frames.push(self.frame(
                "response.function_call_arguments.delta",
                json!({ "output_index": idx, "item_id": fc_id, "delta": call.arguments }),
            ));
            frames.push(self.frame(
                "response.function_call_arguments.done",
                json!({ "output_index": idx, "item_id": fc_id, "arguments": call.arguments }),
            ));
            frames.push(self.item_frame(true, idx, done_fc.clone()));
            items.push(done_fc);
        }
        let done = self.envelope(
            &resp_id,
            "completed",
            items,
            Some(sse_usage_json(&output.reported_usage)),
        );
        frames.push(self.frame("response.completed", json!({ "response": done })));
        (frames, done)
    }

    pub(crate) fn encode_error(&mut self, code: &str, detail: &str) -> Bytes {
        let payload = json!({ "code": code, "type": "server_error", "message": detail });
        self.frame("error", json!({ "error": payload }))
    }
}

fn sse_rs(id: &str, text: &str) -> Value {
    json!({ "type": "reasoning", "id": id, "summary": [{ "type": "summary_text", "text": text }] })
}
fn sse_msg(id: &str, status: &str, content: Vec<Value>) -> Value {
    json!({ "type": "message", "id": id, "role": "assistant", "status": status, "content": content })
}
fn sse_fc(id: &str, call_id: &str, name: &str, args: &str, status: &str) -> Value {
    json!({ "type": "function_call", "id": id, "call_id": call_id, "name": name, "arguments": args, "status": status })
}
fn sse_usage_json(u: &kernel::GatewayReportedUsage) -> Value {
    let (inp, out) = (
        u.prompt_tokens.unwrap_or(0),
        u.completion_tokens.unwrap_or(0),
    );
    json!({
        "input_tokens": inp, "output_tokens": out, "total_tokens": u.total_tokens.unwrap_or_else(|| inp.saturating_add(out)),
        "input_tokens_details": { "cached_tokens": u.cached_tokens.unwrap_or(0) },
        "output_tokens_details": { "reasoning_tokens": u.reasoning_tokens.unwrap_or(0) },
    })
}
