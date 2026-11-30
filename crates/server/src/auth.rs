use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::header::{CACHE_CONTROL, COOKIE, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::routes::ServerState;

pub const SESSION_COOKIE_NAME: &str = "noexp_session";
pub const CSRF_HEADER_NAME: &str = "x-noexp-csrf";

#[derive(Debug)]
struct AuthState {
    bootstrap_token: Option<String>,
    sessions: HashMap<String, String>,
}

#[derive(Clone, Debug)]
pub struct AuthManager {
    inner: Arc<Mutex<AuthState>>,
}

impl AuthManager {
    pub fn new() -> (Self, String) {
        let bootstrap_token = generate_secret_token();
        let manager = Self {
            inner: Arc::new(Mutex::new(AuthState {
                bootstrap_token: Some(bootstrap_token.clone()),
                sessions: HashMap::new(),
            })),
        };
        (manager, bootstrap_token)
    }

    /// Consumes the single-use bootstrap token and creates a new `(session_id, csrf_token)` pair.
    pub fn exchange_bootstrap(&self, candidate: &str) -> Result<Option<(String, String)>, String> {
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Auth state lock poisoned".to_string())?;
        let matches = guard
            .bootstrap_token
            .as_deref()
            .is_some_and(|expected| constant_time_eq(expected.as_bytes(), trimmed.as_bytes()));
        if !matches {
            return Ok(None);
        }
        // Single-use consumption: replay is rejected even if attempted immediately after.
        guard.bootstrap_token = None;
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
