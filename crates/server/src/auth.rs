use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::rejection::JsonRejection;
use axum::extract::State;
use axum::http::header::{AUTHORIZATION, CACHE_CONTROL, COOKIE, ORIGIN, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::routes::ServerState;

pub(crate) const SESSION_COOKIE_PREFIX: &str = "noexp_session";
pub const CSRF_HEADER_NAME: &str = "x-noexp-csrf";
/// Per-process random reporter auth header replacing the legacy static `X-Noexp-Reporter`.
pub const REPORTER_TOKEN_HEADER: &str = "x-noexp-reporter-token";
pub const DEFAULT_MAX_SESSIONS: usize = 64;
pub const DEFAULT_SESSION_TTL: Duration = Duration::from_secs(24 * 60 * 60);
pub const DEFAULT_RATE_LIMIT_MAX_FAILURES: usize = 10;
pub const DEFAULT_RATE_LIMIT_WINDOW: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
struct SessionEntry {
    csrf_token: String,
    created_at: Instant,
    last_seen: Instant,
}

#[derive(Debug)]
struct AuthState {
    bootstrap_token: Option<String>,
    access_code: String,
    sessions: HashMap<String, SessionEntry>,
    failed_attempts: Vec<Instant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExchangeOutcome {
    Invalid,
    RateLimited,
}

#[derive(Clone, Debug)]
pub struct AuthManager {
    pub(crate) cookie_name: String,
    inner: Arc<Mutex<AuthState>>,
    access_code: String,
    reporter_token: String,
    session_ttl: Duration,
    max_sessions: usize,
    rate_limit_max_failures: usize,
    rate_limit_window: Duration,
}

impl AuthManager {
    pub fn new() -> (Self, String) {
        Self::with_reporter_token(generate_secret_token())
    }

    pub fn with_reporter_token(reporter_token: impl Into<String>) -> (Self, String) {
        Self::with_limits(
            DEFAULT_SESSION_TTL,
            DEFAULT_MAX_SESSIONS,
            DEFAULT_RATE_LIMIT_MAX_FAILURES,
            DEFAULT_RATE_LIMIT_WINDOW,
            reporter_token,
        )
    }

    pub fn with_limits(
        session_ttl: Duration,
        max_sessions: usize,
        rate_limit_max_failures: usize,
        rate_limit_window: Duration,
        reporter_token: impl Into<String>,
    ) -> (Self, String) {
        let bootstrap_token = generate_secret_token();
        let access_code = generate_access_code();
        let clean_reporter = {
            let s = reporter_token.into();
            if s.trim().is_empty() {
                generate_secret_token()
            } else {
                s
            }
        };
        let manager = Self {
            cookie_name: SESSION_COOKIE_PREFIX.to_owned(),
            inner: Arc::new(Mutex::new(AuthState {
                bootstrap_token: Some(bootstrap_token.clone()),
                access_code: access_code.clone(),
                sessions: HashMap::new(),
                failed_attempts: Vec::new(),
            })),
            access_code,
            reporter_token: clean_reporter,
            session_ttl,
            max_sessions: max_sessions.max(1),
            rate_limit_max_failures: rate_limit_max_failures.max(1),
            rate_limit_window,
        };
        (manager, bootstrap_token)
    }

    /// Session-scoped manual unlock code printed in the terminal for standalone Web auth.
    pub fn access_code(&self) -> &str {
        &self.access_code
    }

    /// Per-process random secret for local telemetry/feedback reporter authentication.
    pub fn reporter_token(&self) -> &str {
        &self.reporter_token
    }

    /// Consumes the single-use `bootstrap_token` OR verifies the session-scoped `access_code`,
    /// enforcing rate limiting, TTL pruning, and bounded session capacity.
    pub fn exchange_bootstrap(
        &self,
        candidate: &str,
    ) -> Result<Result<(String, String), ExchangeOutcome>, String> {
        let now = Instant::now();
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Auth state lock poisoned".to_string())?;

        guard
            .failed_attempts
            .retain(|ts| now.duration_since(*ts) < self.rate_limit_window);
        if guard.failed_attempts.len() >= self.rate_limit_max_failures {
            return Ok(Err(ExchangeOutcome::RateLimited));
        }

        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            guard.failed_attempts.push(now);
            return Ok(Err(ExchangeOutcome::Invalid));
        }

        let matches_bootstrap = guard
            .bootstrap_token
            .as_deref()
            .is_some_and(|expected| constant_time_eq(expected.as_bytes(), trimmed.as_bytes()));
        let matches_access_code =
            constant_time_eq(guard.access_code.as_bytes(), trimmed.as_bytes());
        if !matches_bootstrap && !matches_access_code {
            guard.failed_attempts.push(now);
            return Ok(Err(ExchangeOutcome::Invalid));
        }

        if matches_bootstrap {
            guard.bootstrap_token = None;
        }

        // Prune expired sessions and evict least-recently-seen entry when at capacity.
        let ttl = self.session_ttl;
        guard
            .sessions
            .retain(|_, entry| now.duration_since(entry.created_at) < ttl);
        while guard.sessions.len() >= self.max_sessions {
            let oldest_key = guard
                .sessions
                .iter()
                .min_by_key(|(_, entry)| entry.last_seen)
                .map(|(k, _)| k.clone());
            if let Some(key) = oldest_key {
                guard.sessions.remove(&key);
            } else {
                break;
            }
        }

        let session_id = generate_secret_token();
        let csrf_token = generate_secret_token();
        guard.sessions.insert(
            session_id.clone(),
            SessionEntry {
                csrf_token: csrf_token.clone(),
                created_at: now,
                last_seen: now,
            },
        );
        Ok(Ok((session_id, csrf_token)))
    }

    pub fn lookup_session_csrf(&self, session_id: &str) -> Result<Option<String>, String> {
        if session_id.is_empty() {
            return Ok(None);
        }
        let now = Instant::now();
        let ttl = self.session_ttl;
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Auth state lock poisoned".to_string())?;
        guard
            .sessions
            .retain(|_, entry| now.duration_since(entry.created_at) < ttl);

        let mut matched_key: Option<String> = None;
        for stored_id in guard.sessions.keys() {
            if constant_time_eq(stored_id.as_bytes(), session_id.as_bytes()) {
                matched_key = Some(stored_id.clone());
                break;
            }
        }
        if let Some(key) = matched_key {
            if let Some(entry) = guard.sessions.get_mut(&key) {
                entry.last_seen = now;
                return Ok(Some(entry.csrf_token.clone()));
            }
        }
        Ok(None)
    }

    /// Revokes an active session cookie (used by `POST /api/auth/logout`).
    pub fn revoke_session(&self, session_id: &str) -> Result<bool, String> {
        if session_id.is_empty() {
            return Ok(false);
        }
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Auth state lock poisoned".to_string())?;
        let target = guard
            .sessions
            .keys()
            .find(|k| constant_time_eq(k.as_bytes(), session_id.as_bytes()))
            .cloned();
        Ok(target.and_then(|k| guard.sessions.remove(&k)).is_some())
    }

    // integration-test-hook: crates/server/tests/http_shell.rs
    pub fn active_session_count(&self) -> usize {
        let now = Instant::now();
        let ttl = self.session_ttl;
        match self.inner.lock() {
            Ok(mut g) => {
                g.sessions
                    .retain(|_, entry| now.duration_since(entry.created_at) < ttl);
                g.sessions.len()
            }
            Err(p) => p.into_inner().sessions.len(),
        }
    }

    fn session_response(&self, session_id: Option<&str>, body: impl IntoResponse) -> Response {
        let (value, expiry) = match session_id {
            Some(id) => (id, ""),
            None => ("", "; Max-Age=0"),
        };
        let cookie = format!("{}={value}; HttpOnly; SameSite=Strict; Path=/{expiry}", self.cookie_name);
        let header = match HeaderValue::from_str(&cookie) {
            Ok(header) => header,
            Err(error) => return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "code": "internal", "message": format!("Failed to format session cookie: {error}") })),
            ).into_response(),
        };
        let mut response = body.into_response();
        response.headers_mut().insert(SET_COOKIE, header);
        response.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        response
    }

    /// Validates both the `HttpOnly` session cookie and the `X-Noexp-Csrf` header.
    pub fn verify_session_and_csrf(
        &self,
        headers: &HeaderMap,
    ) -> Result<(), (StatusCode, Json<Value>)> {
        let session_id = extract_cookie(headers, &self.cookie_name).ok_or_else(|| {
            (
                StatusCode::UNAUTHORIZED,
                Json(json!({
                    "code": "unauthorized",
                    "message": "Missing session cookie"
                })),
            )
        })?;

        let expected_csrf = self
            .lookup_session_csrf(&session_id)
            .map_err(|msg| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "code": "internal", "message": msg })),
                )
            })?
            .ok_or_else(|| {
                (
                    StatusCode::UNAUTHORIZED,
                    Json(json!({
                        "code": "unauthorized",
                        "message": "Invalid or expired session cookie"
                    })),
                )
            })?;

        let provided_csrf = headers
            .get(CSRF_HEADER_NAME)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| {
                (
                    StatusCode::FORBIDDEN,
                    Json(json!({
                        "code": "forbidden",
                        "message": "Missing X-Noexp-Csrf header"
                    })),
                )
            })?;

        if !constant_time_eq(expected_csrf.as_bytes(), provided_csrf.as_bytes()) {
            return Err((
                StatusCode::FORBIDDEN,
                Json(json!({
                    "code": "forbidden",
                    "message": "Invalid X-Noexp-Csrf header"
                })),
            ));
        }

        Ok(())
    }

    /// Constant-time check for `Authorization: Bearer <access_code>`.
    pub fn verify_bearer_access_code(&self, headers: &HeaderMap) -> bool {
        let Some(raw) = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok()) else {
            return false;
        };
        let Some(token) = raw
            .trim()
            .strip_prefix("Bearer ")
            .or_else(|| raw.trim().strip_prefix("bearer "))
        else {
            return false;
        };
        let candidate = token.trim();
        !candidate.is_empty()
            && constant_time_eq(self.access_code.as_bytes(), candidate.as_bytes())
    }

    /// Constant-time check for per-process random `X-Noexp-Reporter-Token`.
    pub fn verify_reporter_token(&self, headers: &HeaderMap) -> bool {
        let Some(candidate) = headers
            .get(REPORTER_TOKEN_HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|v| !v.is_empty())
        else {
            return false;
        };
        constant_time_eq(self.reporter_token.as_bytes(), candidate.as_bytes())
    }

    /// Auth guard for `GET /api/monitor/summary`: accepts session cookie + CSRF OR
    /// constant-time `Authorization: Bearer <access_code>`.
    pub fn verify_monitor_read(
        &self,
        headers: &HeaderMap,
    ) -> Result<(), (StatusCode, Json<Value>)> {
        if self.verify_bearer_access_code(headers) {
            return Ok(());
        }
        self.verify_session_and_csrf(headers)
    }

    /// Auth guard for `POST /api/telemetry/ingest` and `POST /api/feedback/ingest`:
    /// - Browser requests (carry `Origin`): MUST pass full `verify_session_and_csrf`;
    /// - Non-browser local/CLI clients (no `Origin`): MUST present constant-time
    ///   `Authorization: Bearer <access_code>`, per-process random `X-Noexp-Reporter-Token`,
    ///   or full session cookie + CSRF. Legacy static `X-Noexp-Reporter: rust-v1` is rejected!
    pub fn verify_ingest_request(
        &self,
        headers: &HeaderMap,
    ) -> Result<(), (StatusCode, Json<Value>)> {
        let has_origin = headers.get(ORIGIN).is_some();
        if !has_origin
            && (self.verify_bearer_access_code(headers) || self.verify_reporter_token(headers))
        {
            return Ok(());
        }
        self.verify_session_and_csrf(headers)
    }
}

#[derive(Debug, Deserialize)]
pub struct ExchangeRequest {
    pub token: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionResponse {
    pub csrf_token: String,
}

pub async fn exchange_handler(
    State(state): State<ServerState>,
    payload_res: Result<Json<ExchangeRequest>, JsonRejection>,
) -> Response {
    let Json(payload) = match payload_res {
        Ok(v) => v,
        Err(rej) => {
            return crate::routes::json_error_response(
                rej.status(),
                "invalid_input",
                "user_fixable",
                format!("Invalid auth exchange payload: {}", rej.body_text()),
            );
        }
    };
    let exchanged = match state.auth.exchange_bootstrap(&payload.token) {
        Ok(Ok(pair)) => pair,
        Ok(Err(ExchangeOutcome::RateLimited)) => {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({
                    "code": "rate_limited",
                    "message": "Too many failed unlock attempts; please wait before retrying"
                })),
            )
                .into_response();
        }
        Ok(Err(ExchangeOutcome::Invalid)) => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({
                    "code": "unauthorized",
                    "message": "Invalid or already consumed bootstrap token"
                })),
            )
                .into_response();
        }
        Err(msg) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "code": "internal", "message": msg })),
            )
                .into_response();
        }
    };

    let (session_id, csrf_token) = exchanged;
    state.auth.session_response(Some(&session_id), Json(SessionResponse { csrf_token }))
}

pub async fn session_handler(
    State(state): State<ServerState>,
    headers: HeaderMap,
) -> Response {
    let Some(session_id) = extract_cookie(&headers, &state.auth.cookie_name) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "code": "unauthorized",
                "message": "Missing session cookie"
            })),
        )
            .into_response();
    };

    match state.auth.lookup_session_csrf(&session_id) {
        Ok(Some(csrf_token)) => {
            let mut resp = (StatusCode::OK, Json(SessionResponse { csrf_token })).into_response();
            resp.headers_mut()
                .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
            resp
        }
        Ok(None) => (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "code": "unauthorized",
                "message": "Invalid or expired session cookie"
            })),
        )
            .into_response(),
        Err(msg) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "code": "internal", "message": msg })),
        )
            .into_response(),
    }
}

pub async fn logout_handler(
    State(state): State<ServerState>,
    headers: HeaderMap,
) -> Response {
    if let Err(auth_err) = state.auth.verify_session_and_csrf(&headers) {
        return auth_err.into_response();
    }
    if let Some(session_id) = extract_cookie(&headers, &state.auth.cookie_name) {
        if let Err(msg) = state.auth.revoke_session(&session_id) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "code": "internal", "message": msg })),
            )
                .into_response();
        }
    }
    state.auth.session_response(None, Json(json!({ "ok": true })))
}

pub fn extract_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    for header_val in headers.get_all(COOKIE) {
        let Ok(raw) = header_val.to_str() else {
            continue;
        };
        for part in raw.split(';') {
            let trimmed = part.trim();
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim() == name {
                    let val = v.trim();
                    if !val.is_empty() {
                        return Some(val.to_string());
                    }
                }
            }
        }
    }
    None
}

fn generate_secret_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

fn generate_access_code() -> String {
    let raw = Uuid::new_v4().simple().to_string();
    format!(
        "noexp-{}-{}-{}-{}",
        &raw[0..6],
        &raw[6..12],
        &raw[12..18],
        &raw[18..24]
    )
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0_u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}
