use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, State};
use axum::http::header::{CACHE_CONTROL, COOKIE, ORIGIN, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use kernel::constant_time_eq;
use serde::Serialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::routes::ServerState;

pub(crate) const SESSION_COOKIE_PREFIX: &str = "noexp_session";
pub const CSRF_HEADER_NAME: &str = "x-noexp-csrf";
/// Per-process random reporter auth header replacing the legacy static `X-Noexp-Reporter`.
pub const REPORTER_TOKEN_HEADER: &str = "x-noexp-reporter-token";
pub const DEFAULT_MAX_SESSIONS: usize = 64;
pub const DEFAULT_SESSION_TTL: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone)]
struct SessionEntry {
    csrf_token: String,
    created_at: Instant,
    last_seen: Instant,
}

#[derive(Debug)]
struct AuthState {
    sessions: HashMap<String, SessionEntry>,
}

#[derive(Clone, Debug)]
pub struct AuthManager {
    pub(crate) cookie_name: String,
    inner: Arc<Mutex<AuthState>>,
    reporter_token: String,
    session_ttl: Duration,
    max_sessions: usize,
}

impl AuthManager {
    pub fn new() -> Self {
        Self::with_reporter_token(generate_secret_token())
    }

    pub fn with_reporter_token(reporter_token: impl Into<String>) -> Self {
        Self::with_limits(DEFAULT_SESSION_TTL, DEFAULT_MAX_SESSIONS, reporter_token)
    }

    /// ADR-011: no access code or one-time token; sessions are issued on request.
    pub fn with_limits(
        session_ttl: Duration,
        max_sessions: usize,
        reporter_token: impl Into<String>,
    ) -> Self {
        let clean_reporter = {
            let s = reporter_token.into();
            if s.trim().is_empty() {
                generate_secret_token()
            } else {
                s
            }
        };
        Self {
            cookie_name: SESSION_COOKIE_PREFIX.to_owned(),
            inner: Arc::new(Mutex::new(AuthState {
                sessions: HashMap::new(),
            })),
            reporter_token: clean_reporter,
            session_ttl,
            max_sessions: max_sessions.max(1),
        }
    }

    /// Per-process random secret for local telemetry/feedback reporter authentication.
    pub fn reporter_token(&self) -> &str {
        &self.reporter_token
    }

    /// Issues a new session (ADR-011), pruning expired sessions and evicting the
    /// least-recently-seen one when at capacity.
    pub fn issue_session(&self) -> Result<(String, String), String> {
        let now = Instant::now();
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Auth state lock poisoned".to_string())?;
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
        Ok((session_id, csrf_token))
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
        let cookie = format!(
            "{}={value}; HttpOnly; SameSite=Strict; Path=/{expiry}",
            self.cookie_name
        );
        let header = match HeaderValue::from_str(&cookie) {
            Ok(header) => header,
            Err(error) => return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "code": "internal", "message": format!("Failed to format session cookie: {error}") })),
            ).into_response(),
        };
        let mut response = body.into_response();
        response.headers_mut().insert(SET_COOKIE, header);
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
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

    /// Auth guard for `POST /api/telemetry/ingest` and `POST /api/feedback/ingest`:
    /// - Browser requests (carry `Origin`): MUST pass full `verify_session_and_csrf`;
    /// - Non-browser local/CLI clients (no `Origin`): MUST present the per-process random
    ///   `X-Noexp-Reporter-Token` or full session cookie + CSRF. Legacy static `X-Noexp-Reporter: rust-v1` is rejected!
    pub fn verify_ingest_request(
        &self,
        headers: &HeaderMap,
    ) -> Result<(), (StatusCode, Json<Value>)> {
        let has_origin = headers.get(ORIGIN).is_some();
        if !has_origin && self.verify_reporter_token(headers) {
            return Ok(());
        }
        self.verify_session_and_csrf(headers)
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionResponse {
    pub csrf_token: String,
    /// LAN-HARDEN-01: true when this shell is reachable from the local network, where anyone
    /// who opens it is issued a session without signing in (ADR-011).
    pub lan_mode: bool,
    /// ACCT-SIGNIN-01: true when this page's TCP peer is this machine, the only place a NOEXP
    /// sign-in can finish (its callback port is loopback). LAN devices enter a key manually.
    pub loopback_peer: bool,
}

/// `GET /api/auth/session`: returns the CSRF token of a valid session cookie, or issues a
/// new session when there is none (ADR-011: no access code or unlock step).
pub async fn session_handler(
    State(state): State<ServerState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let loopback_peer = crate::middleware::is_loopback_peer(&peer);
    if let Some(session_id) = extract_cookie(&headers, &state.auth.cookie_name) {
        match state.auth.lookup_session_csrf(&session_id) {
            Ok(Some(csrf_token)) => {
                let mut resp = (
                    StatusCode::OK,
                    Json(SessionResponse {
                        csrf_token,
                        lan_mode: state.lan_enabled,
                        loopback_peer,
                    }),
                )
                    .into_response();
                resp.headers_mut()
                    .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
                return resp;
            }
            Ok(None) => {}
            Err(msg) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "code": "internal", "message": msg })),
                )
                    .into_response()
            }
        }
    }
    match state.auth.issue_session() {
        Ok((session_id, csrf_token)) => state.auth.session_response(
            Some(&session_id),
            Json(SessionResponse {
                csrf_token,
                lan_mode: state.lan_enabled,
                loopback_peer,
            }),
        ),
        Err(msg) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "code": "internal", "message": msg })),
        )
            .into_response(),
    }
}

pub async fn logout_handler(State(state): State<ServerState>, headers: HeaderMap) -> Response {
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
    state
        .auth
        .session_response(None, Json(json!({ "ok": true })))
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
