//! 职责：HTTP 壳层会话 Cookie、双提交 CSRF 与每进程随机遥测上报令牌鉴权（`auth.rs`）。
//! 边界与依赖：归属 `crates/server`，仅依赖 `axum`、`kernel::constant_time_eq` 与标准库互斥锁。
//! 核心不变量/约束：所有令牌比较恒采用常量时间 `constant_time_eq`；会话容量有界（LRU 驱逐）且响应带 `Cache-Control: no-store`。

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
pub const REPORTER_TOKEN_HEADER: &str = "x-noexp-reporter-token";
pub const DEFAULT_MAX_SESSIONS: usize = 64;
pub const DEFAULT_SESSION_TTL: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone)]
struct SessionEntry {
    csrf_token: String,
    created_at: Instant,
    last_seen: Instant,
}

#[derive(Clone, Debug)]
pub struct AuthManager {
    pub(crate) cookie_name: String,
    inner: Arc<Mutex<HashMap<String, SessionEntry>>>,
    reporter_token: String,
    session_ttl: Duration,
    max_sessions: usize,
}

fn auth_err(status: StatusCode, code: &str, msg: impl Into<String>) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "code": code, "message": msg.into() })))
}

impl AuthManager {
    pub fn new() -> Self {
        Self::with_reporter_token(generate_secret_token())
    }

    pub fn with_reporter_token(reporter_token: impl Into<String>) -> Self {
        Self::with_limits(DEFAULT_SESSION_TTL, DEFAULT_MAX_SESSIONS, reporter_token)
    }

    pub fn with_limits(
        session_ttl: Duration,
        max_sessions: usize,
        reporter_token: impl Into<String>,
    ) -> Self {
        let s = reporter_token.into();
        let reporter_token = if s.trim().is_empty() {
            generate_secret_token()
        } else {
            s
        };
        Self {
            cookie_name: SESSION_COOKIE_PREFIX.to_owned(),
            inner: Arc::new(Mutex::new(HashMap::new())),
            reporter_token,
            session_ttl,
            max_sessions: max_sessions.max(1),
        }
    }

    pub fn reporter_token(&self) -> &str {
        &self.reporter_token
    }

    fn lock_sessions(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, HashMap<String, SessionEntry>>, String> {
        let now = Instant::now();
        let ttl = self.session_ttl;
        let mut g = self
            .inner
            .lock()
            .map_err(|_| "Auth state lock poisoned".to_string())?;
        g.retain(|_, e| now.duration_since(e.created_at) < ttl);
        Ok(g)
    }

    pub fn issue_session(&self) -> Result<(String, String), String> {
        let now = Instant::now();
        let mut sessions = self.lock_sessions()?;
        while sessions.len() >= self.max_sessions {
            let Some(oldest) = sessions
                .iter()
                .min_by_key(|(_, e)| e.last_seen)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            sessions.remove(&oldest);
        }
        let session_id = generate_secret_token();
        let csrf_token = generate_secret_token();
        sessions.insert(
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
        let mut sessions = self.lock_sessions()?;
        let matched = sessions
            .keys()
            .find(|k| constant_time_eq(k.as_bytes(), session_id.as_bytes()))
            .cloned();
        if let Some(key) = matched {
            if let Some(entry) = sessions.get_mut(&key) {
                entry.last_seen = now;
                return Ok(Some(entry.csrf_token.clone()));
            }
        }
        Ok(None)
    }

    pub fn revoke_session(&self, session_id: &str) -> Result<bool, String> {
        if session_id.is_empty() {
            return Ok(false);
        }
        let mut sessions = self
            .inner
            .lock()
            .map_err(|_| "Auth state lock poisoned".to_string())?;
        let matched = sessions
            .keys()
            .find(|k| constant_time_eq(k.as_bytes(), session_id.as_bytes()))
            .cloned();
        Ok(matched.and_then(|k| sessions.remove(&k)).is_some())
    }

    // integration-test-hook: crates/server/tests/http_shell.rs
    pub fn active_session_count(&self) -> usize {
        self.lock_sessions()
            .map(|g| g.len())
            .unwrap_or_else(|_| self.inner.lock().unwrap_or_else(|p| p.into_inner()).len())
    }

    fn session_response(&self, session_id: Option<&str>, body: impl IntoResponse) -> Response {
        let (value, expiry) = session_id.map_or(("", "; Max-Age=0"), |id| (id, ""));
        let cookie = format!(
            "{}={value}; HttpOnly; SameSite=Strict; Path=/{expiry}",
            self.cookie_name
        );
        let Ok(header) = HeaderValue::from_str(&cookie) else {
            return auth_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "Failed to format session cookie",
            )
            .into_response();
        };
        let mut response = body.into_response();
        response.headers_mut().insert(SET_COOKIE, header);
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        response
    }

    pub fn verify_session_and_csrf(
        &self,
        headers: &HeaderMap,
    ) -> Result<(), (StatusCode, Json<Value>)> {
        let session_id = extract_cookie(headers, &self.cookie_name).ok_or_else(|| {
            auth_err(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "Missing session cookie",
            )
        })?;
        let expected_csrf = self
            .lookup_session_csrf(&session_id)
            .map_err(|msg| auth_err(StatusCode::INTERNAL_SERVER_ERROR, "internal", msg))?
            .ok_or_else(|| {
                auth_err(
                    StatusCode::UNAUTHORIZED,
                    "unauthorized",
                    "Invalid or expired session cookie",
                )
            })?;
        let provided_csrf = headers
            .get(CSRF_HEADER_NAME)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| {
                auth_err(
                    StatusCode::FORBIDDEN,
                    "forbidden",
                    "Missing X-Noexp-Csrf header",
                )
            })?;
        if !constant_time_eq(expected_csrf.as_bytes(), provided_csrf.as_bytes()) {
            return Err(auth_err(
                StatusCode::FORBIDDEN,
                "forbidden",
                "Invalid X-Noexp-Csrf header",
            ));
        }
        Ok(())
    }

    pub fn verify_reporter_token(&self, headers: &HeaderMap) -> bool {
        headers
            .get(REPORTER_TOKEN_HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .is_some_and(|c| constant_time_eq(self.reporter_token.as_bytes(), c.as_bytes()))
    }

    pub fn verify_ingest_request(
        &self,
        headers: &HeaderMap,
    ) -> Result<(), (StatusCode, Json<Value>)> {
        if headers.get(ORIGIN).is_none() && self.verify_reporter_token(headers) {
            return Ok(());
        }
        self.verify_session_and_csrf(headers)
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionResponse {
    pub csrf_token: String,
    pub lan_mode: bool,
    pub loopback_peer: bool,
}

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
                return auth_err(StatusCode::INTERNAL_SERVER_ERROR, "internal", msg).into_response()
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
        Err(msg) => auth_err(StatusCode::INTERNAL_SERVER_ERROR, "internal", msg).into_response(),
    }
}

pub async fn logout_handler(State(state): State<ServerState>, headers: HeaderMap) -> Response {
    if let Err(err) = state.auth.verify_session_and_csrf(&headers) {
        return err.into_response();
    }
    if let Some(session_id) = extract_cookie(&headers, &state.auth.cookie_name) {
        if let Err(msg) = state.auth.revoke_session(&session_id) {
            return auth_err(StatusCode::INTERNAL_SERVER_ERROR, "internal", msg).into_response();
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
            if let Some((k, v)) = part.trim().split_once('=') {
                let val = v.trim();
                if k.trim() == name && !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

fn generate_secret_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}
