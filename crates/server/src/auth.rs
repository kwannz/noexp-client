use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::header::{AUTHORIZATION, CACHE_CONTROL, COOKIE, ORIGIN, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::routes::ServerState;

pub const SESSION_COOKIE_NAME: &str = "noexp_session";
pub const CSRF_HEADER_NAME: &str = "x-noexp-csrf";
pub const REPORTER_HEADER_NAME: &str = "x-noexp-reporter";
pub const REPORTER_HEADER_VALUE: &str = "rust-v1";

#[derive(Debug)]
struct AuthState {
    bootstrap_token: Option<String>,
    access_code: String,
    sessions: HashMap<String, String>,
}

#[derive(Clone, Debug)]
pub struct AuthManager {
    inner: Arc<Mutex<AuthState>>,
    access_code: String,
}

impl AuthManager {
    pub fn new() -> (Self, String) {
        let bootstrap_token = generate_secret_token();
        let access_code = generate_access_code();
        let manager = Self {
            inner: Arc::new(Mutex::new(AuthState {
                bootstrap_token: Some(bootstrap_token.clone()),
                access_code: access_code.clone(),
                sessions: HashMap::new(),
            })),
            access_code,
        };
        (manager, bootstrap_token)
    }

    /// Session-scoped manual unlock code printed in the terminal so users can unlock
    /// standalone Web tabs when no session cookie is present.
    pub fn access_code(&self) -> &str {
        &self.access_code
    }

    /// Consumes the single-use `bootstrap_token` OR verifies the session-scoped `access_code`,
    /// creating a fresh `(session_id, csrf_token)` pair.
    pub fn exchange_bootstrap(&self, candidate: &str) -> Result<Option<(String, String)>, String> {
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Auth state lock poisoned".to_string())?;
        let matches_bootstrap = guard
            .bootstrap_token
            .as_deref()
            .is_some_and(|expected| constant_time_eq(expected.as_bytes(), trimmed.as_bytes()));
        let matches_access_code =
            constant_time_eq(guard.access_code.as_bytes(), trimmed.as_bytes());
        if !matches_bootstrap && !matches_access_code {
            return Ok(None);
        }
        if matches_bootstrap {
            // Single-use consumption: replay is rejected even if attempted immediately after.
            guard.bootstrap_token = None;
        }
        let session_id = generate_secret_token();
        let csrf_token = generate_secret_token();
        guard
            .sessions
            .insert(session_id.clone(), csrf_token.clone());
        Ok(Some((session_id, csrf_token)))
    }

    pub fn lookup_session_csrf(&self, session_id: &str) -> Result<Option<String>, String> {
        if session_id.is_empty() {
            return Ok(None);
        }
        let guard = self
            .inner
            .lock()
            .map_err(|_| "Auth state lock poisoned".to_string())?;
        for (stored_id, csrf) in &guard.sessions {
            if constant_time_eq(stored_id.as_bytes(), session_id.as_bytes()) {
                return Ok(Some(csrf.clone()));
            }
        }
        Ok(None)
    }

    /// Validates both the `HttpOnly` session cookie and the `X-Noexp-Csrf` header.
    pub fn verify_session_and_csrf(
        &self,
        headers: &HeaderMap,
    ) -> Result<(), (StatusCode, Json<Value>)> {
        let session_id = extract_cookie(headers, SESSION_COOKIE_NAME).ok_or_else(|| {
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
    /// - Browser requests (always carry `Origin`): MUST pass full `verify_session_and_csrf`;
    /// - Local non-browser clients (no `Origin` header, loopback-bound): accept
    ///   `Authorization: Bearer <access_code>`, `X-Noexp-Reporter: rust-v1`, or session+CSRF.
    pub fn verify_ingest_request(
        &self,
        headers: &HeaderMap,
    ) -> Result<(), (StatusCode, Json<Value>)> {
        let has_origin = headers.get(ORIGIN).is_some();
        if !has_origin {
            if self.verify_bearer_access_code(headers) {
                return Ok(());
            }
            let is_local_reporter = headers
                .get(REPORTER_HEADER_NAME)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.trim() == REPORTER_HEADER_VALUE);
            if is_local_reporter {
                return Ok(());
            }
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
    Json(payload): Json<ExchangeRequest>,
) -> Response {
    let exchanged = match state.auth.exchange_bootstrap(&payload.token) {
        Ok(Some(pair)) => pair,
        Ok(None) => {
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
    let cookie_str =
        format!("{SESSION_COOKIE_NAME}={session_id}; HttpOnly; SameSite=Strict; Path=/");
    let cookie_header = match HeaderValue::from_str(&cookie_str) {
        Ok(v) => v,
        Err(err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "code": "internal",
                    "message": format!("Failed to format session cookie: {err}")
                })),
            )
                .into_response();
        }
    };

    let mut resp = (StatusCode::OK, Json(SessionResponse { csrf_token })).into_response();
    resp.headers_mut().insert(SET_COOKIE, cookie_header);
    resp.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

pub async fn session_handler(
    State(state): State<ServerState>,
    headers: HeaderMap,
) -> Response {
    let Some(session_id) = extract_cookie(&headers, SESSION_COOKIE_NAME) else {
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
