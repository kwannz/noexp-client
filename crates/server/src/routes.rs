use std::collections::VecDeque;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use axum::body::Body;
use axum::extract::rejection::QueryRejection;
use axum::extract::{ConnectInfo, FromRequest, Query, Request, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream;
use kernel::AppError;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::watch;

use app::{AppContext, SequencedStreamEvent};

use crate::auth::{logout_handler, session_handler, AuthManager};
use crate::middleware::{host_and_origin_guard, is_loopback_peer, HostOriginPolicy};
use crate::preview::preview_sandbox_handler;
use crate::routes_monitor::{
    feedback_ingest_handler, monitor_summary_handler, telemetry_ingest_handler,
};

const APP_SHELL_CSP: &str = "default-src 'self'; script-src 'self' 'sha256-Bjr0DTGMa4HZsmdT39lq+RuhO95SjVuV1/n6QFmBBg4='; style-src 'self' 'unsafe-inline'; font-src 'self' data:; img-src 'self' data: blob:; media-src 'self' blob:; connect-src 'self'; frame-src 'self' http://127.0.0.1:* http://localhost:* data: blob:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'";
const EVENT_KEEPALIVE_SECS: u64 = 15;
/// Written by `vite build` next to the bundle it produced (see `vite.config.ts`).
const DIST_BUILD_ID_FILE: &str = "build-id.txt";
/// Response header on `/api/events` naming the build of the bundle this server now serves.
const BUILD_HEADER: &str = "x-noexp-build";

#[derive(Clone)]
pub struct ServerState {
    pub(crate) ctx: AppContext,
    pub auth: AuthManager,
    /// True when the shell was started with `--lan` or a non-loopback `--bind`; reported by
    /// `GET /api/auth/session` so the Web UI shows its standing LAN notice (LAN-HARDEN-01).
    pub(crate) lan_enabled: bool,
    pub dist_dir: PathBuf,
    pub shutdown_rx: watch::Receiver<bool>,
}

pub(crate) fn build_router(state: ServerState, policy: HostOriginPolicy) -> Router {
    Router::new()
        .route("/api/auth/session", get(session_handler))
        .route("/api/auth/logout", post(logout_handler))
        .route(
            "/api/command",
            post(command_handler).layer(axum::extract::DefaultBodyLimit::max(
                6 * 5 * 1024 * 1024 + 65536,
            )),
        )
        .route("/api/events", get(events_handler))
        .route("/api/events/replay", get(replay_events_handler))
        .route("/api/telemetry/ingest", post(telemetry_ingest_handler))
        .route("/api/feedback/ingest", post(feedback_ingest_handler))
        .route("/api/monitor/summary", get(monitor_summary_handler))
        .route("/__preview_sandbox", get(preview_sandbox_handler))
        .method_not_allowed_fallback(method_not_allowed_handler)
        .fallback(static_dist_handler)
        .with_state(state)
        .layer(middleware::from_fn_with_state(
            policy,
            host_and_origin_guard,
        ))
}

pub(crate) fn json_error_response(
    status: StatusCode,
    code: &str,
    class: &str,
    message: impl Into<String>,
) -> Response {
    let msg = message.into();
    (
        status,
        Json(json!({
            "code": code,
            "class": class,
            "message": msg,
            "detail": msg,
            "causes": [],
            "runId": null,
            "sourceFile": null,
            "sourceLine": null
        })),
    )
        .into_response()
}

async fn method_not_allowed_handler() -> Response {
    json_error_response(
        StatusCode::METHOD_NOT_ALLOWED,
        "SRV-405",
        "user_fixable",
        "HTTP method not allowed for this endpoint",
    )
}

async fn command_handler(
    State(state): State<ServerState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
) -> Response {
    if let Err(auth_err) = state.auth.verify_session_and_csrf(request.headers()) {
        return auth_err.into_response();
    }

    let Json(raw_cmd) = match Json::<Value>::from_request(request, &state).await {
        Ok(parsed) => parsed,
        Err(rejection) => {
            return json_error_response(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "user_fixable",
                format!("Invalid command payload: {}", rejection.body_text()),
            );
        }
    };

    let sink = state.ctx.broadcast_sink();
    match state
        .ctx
        .dispatch_raw(raw_cmd, sink, is_loopback_peer(&peer))
        .await
    {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err(err) => app_error_response(err),
    }
}

#[derive(Debug, Default, Deserialize)]
struct EventsQuery {
    since_seq: Option<u64>,
    since_id: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
struct ReplayEventsQuery {
    run_id: Option<String>,
    since_seq: Option<u64>,
    since_id: Option<u64>,
}

fn parse_last_event_id(headers: &HeaderMap, query: &EventsQuery) -> Option<u64> {
    if let Some(raw) = headers.get("last-event-id") {
        if let Ok(text) = raw.to_str() {
            if let Ok(parsed) = text.trim().parse::<u64>() {
                return Some(parsed);
            }
        }
    }
    query.since_id.or(query.since_seq)
}

fn format_sse_sequenced_frame(item: &SequencedStreamEvent) -> String {
    match serde_json::to_string(&item.event) {
        Ok(json_line) => format!("id: {}\ndata: {json_line}\n\n", item.stream_id),
        Err(err) => format!(": serialize_error {err}\n\n"),
    }
}

async fn replay_events_handler(
    State(state): State<ServerState>,
    headers: HeaderMap,
    query_res: Result<Query<ReplayEventsQuery>, QueryRejection>,
) -> Response {
    if let Err(auth_err) = state.auth.verify_session_and_csrf(&headers) {
        return auth_err.into_response();
    }
    let Query(query) = match query_res {
        Ok(q) => q,
        Err(rej) => {
            return app_error_response(AppError::InvalidInput(format!(
                "Invalid replay query parameters: {}",
                rej.body_text()
            )));
        }
    };
    let batch = state
        .ctx
        .replay_events(query.run_id.as_deref(), query.since_seq, query.since_id);
    (StatusCode::OK, Json(batch)).into_response()
}

struct EventsStreamState {
    send_connected: bool,
    pending_resync: Option<u64>,
    backlog: VecDeque<SequencedStreamEvent>,
    last_sent_id: u64,
    rx: tokio::sync::broadcast::Receiver<SequencedStreamEvent>,
    shutdown_rx: watch::Receiver<bool>,
    keepalive: tokio::time::Interval,
}

async fn events_handler(
    State(state): State<ServerState>,
    headers: HeaderMap,
    query_res: Result<Query<EventsQuery>, QueryRejection>,
) -> Response {
    if let Err(auth_err) = state.auth.verify_session_and_csrf(&headers) {
        return auth_err.into_response();
    }
    let Query(query) = match query_res {
        Ok(q) => q,
        Err(rej) => {
            return app_error_response(AppError::InvalidInput(format!(
                "Invalid events query parameters: {}",
                rej.body_text()
            )));
        }
    };

    let served_build = read_dist_build_id(&state.dist_dir).await;
    let since_stream_id = parse_last_event_id(&headers, &query);
    let sub = state.ctx.subscribe_events_from(since_stream_id);
    let shutdown_rx = state.shutdown_rx.clone();
    let keepalive = tokio::time::interval(Duration::from_secs(EVENT_KEEPALIVE_SECS));
    let initial_state = EventsStreamState {
        send_connected: true,
        pending_resync: if sub.resync_required {
            Some(sub.head_stream_id)
        } else {
            None
        },
        backlog: VecDeque::from(sub.backlog),
        last_sent_id: if sub.resync_required {
            0
        } else {
            match since_stream_id {
                Some(id) => id,
                None => 0,
            }
        },
        rx: sub.rx,
        shutdown_rx,
        keepalive,
    };

    let event_stream = stream::unfold(initial_state, |mut st| async move {
        if *st.shutdown_rx.borrow() {
            return None;
        }
        if st.send_connected {
            // Flush headers immediately so `fetch()` resolves without waiting for the first run event.
            st.keepalive.tick().await;
            st.send_connected = false;
            return Some((Ok::<String, Infallible>(": connected\n\n".to_string()), st));
        }
        if let Some(head_stream_id) = st.pending_resync.take() {
            return Some((
                Ok::<String, Infallible>(format!(
                    "data: {{\"event\":\"system:resync\",\"payload\":{{\"reason\":\"gap_evicted\",\"headStreamId\":{head_stream_id}}}}}\n\n"
                )),
                st,
            ));
        }
        if let Some(item) = st.backlog.pop_front() {
            st.last_sent_id = st.last_sent_id.max(item.stream_id);
            return Some((
                Ok::<String, Infallible>(format_sse_sequenced_frame(&item)),
                st,
            ));
        }

        loop {
            tokio::select! {
                biased;
                changed = st.shutdown_rx.changed() => {
                    if changed.is_err() || *st.shutdown_rx.borrow() {
                        return None;
                    }
                }
                recv_res = st.rx.recv() => {
                    match recv_res {
                        Ok(item) => {
                            if item.stream_id <= st.last_sent_id {
                                continue;
                            }
                            st.last_sent_id = item.stream_id;
                            return Some((
                                Ok::<String, Infallible>(format_sse_sequenced_frame(&item)),
                                st,
                            ));
                        }
                        Err(RecvError::Lagged(skipped)) => {
                            return Some((
                                Ok::<String, Infallible>(format!(
                                    "data: {{\"event\":\"system:lagged\",\"payload\":{{\"skipped\":{skipped}}}}}\n\n"
                                )),
                                st,
                            ));
                        }
                        Err(RecvError::Closed) => return None,
                    }
                }
                _ = st.keepalive.tick() => {
                    return Some((
                        Ok::<String, Infallible>(": keepalive\n\n".to_string()),
                        st,
                    ));
                }
            }
        }
    });

    let mut resp = Response::new(Body::from_stream(event_stream));
    *resp.status_mut() = StatusCode::OK;
    let resp_headers = resp.headers_mut();
    resp_headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream; charset=utf-8"),
    );
    resp_headers.insert(
        CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-store"),
    );
    resp_headers.insert(
        axum::http::HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    if let Some(build) = served_build {
        resp_headers.insert(axum::http::HeaderName::from_static(BUILD_HEADER), build);
    }
    resp
}

/// The build identity of the bundle in `dist_dir`, read on every stream connect so a page left
/// open from an earlier build is told as soon as it reconnects. `None` when the directory holds
/// no `vite build` output (a dist written by hand, or none at all); the page then has nothing
/// to compare against.
async fn read_dist_build_id(dist_dir: &Path) -> Option<HeaderValue> {
    let path = dist_dir.join(DIST_BUILD_ID_FILE);
    let raw = match tokio::fs::read_to_string(&path).await {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => {
            tracing::warn!(path = %path.display(), error = %err, "dist build identity unreadable; pages cannot detect a stale bundle");
            return None;
        }
    };
    match HeaderValue::from_str(raw.trim()) {
        Ok(value) if !value.is_empty() => Some(value),
        _ => {
            tracing::warn!(path = %path.display(), "dist build identity is empty or not a header value; pages cannot detect a stale bundle");
            None
        }
    }
}

async fn static_dist_handler(
    method: Method,
    State(state): State<ServerState>,
    uri: Uri,
) -> Response {
    let raw_path = uri.path();
    if raw_path == "/api" || raw_path.starts_with("/api/") {
        return json_error_response(
            StatusCode::NOT_FOUND,
            "not_found",
            "user_fixable",
            format!("Unknown API route: {raw_path}"),
        );
    }
    if method != Method::GET && method != Method::HEAD {
        return method_not_allowed_handler().await;
    }

    let Ok(canonical_root) = tokio::fs::canonicalize(&state.dist_dir).await else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({
                "code": "not_found",
                "message": "Frontend dist directory is not built"
            })),
        )
            .into_response();
    };

    let rel = raw_path.trim_start_matches('/');
    let target = if rel.is_empty() {
        canonical_root.join("index.html")
    } else {
        let Some(safe_rel) = sanitize_relative_path(rel) else {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "code": "invalid_input", "message": "Invalid asset path" })),
            )
                .into_response();
        };
        let candidate = canonical_root.join(&safe_rel);
        if candidate.is_file() {
            candidate
        } else if Path::new(rel).extension().is_none() {
            canonical_root.join("index.html")
        } else {
            return (StatusCode::NOT_FOUND, "Not Found").into_response();
        }
    };

    let Ok(canonical_target) = tokio::fs::canonicalize(&target).await else {
        return (StatusCode::NOT_FOUND, "Not Found").into_response();
    };
    if !canonical_target.starts_with(&canonical_root) {
        return (StatusCode::FORBIDDEN, "Forbidden").into_response();
    }

    let Ok(bytes) = tokio::fs::read(&canonical_target).await else {
        return (StatusCode::NOT_FOUND, "Not Found").into_response();
    };

    let mime = content_type_for_path(&canonical_target);
    let mut resp = (StatusCode::OK, bytes).into_response();
    resp.headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(mime));
    resp.headers_mut()
        .insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if mime.starts_with("text/html") {
        resp.headers_mut().insert(
            CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(APP_SHELL_CSP),
        );
        resp.headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    }
    resp
}

fn sanitize_relative_path(rel: &str) -> Option<PathBuf> {
    if rel.contains('\0') || rel.contains('\\') {
        return None;
    }
    let mut out = PathBuf::new();
    for component in Path::new(rel).components() {
        match component {
            Component::Normal(seg) => out.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(out)
}

fn content_type_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html") | Some("htm") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

pub(crate) fn app_error_response(err: AppError) -> Response {
    let status = match &err {
        AppError::NotFound(_) => StatusCode::NOT_FOUND,
        AppError::InvalidInput(_) => StatusCode::BAD_REQUEST,
        AppError::ApprovalRejected(_) => StatusCode::FORBIDDEN,
        AppError::Cancelled(_) => StatusCode::CONFLICT,
        AppError::Coded { code, .. } if code == kernel::error::DRAFT_REVISION_CONFLICT => {
            StatusCode::CONFLICT
        }
        AppError::Gateway(_) | AppError::Browser(_) | AppError::Ssh(_) => StatusCode::BAD_GATEWAY,
        AppError::Coded {
            class: kernel::ErrorClass::UserFixable,
            ..
        } => StatusCode::BAD_REQUEST,
        AppError::Coded {
            class: kernel::ErrorClass::Transient,
            ..
        } => StatusCode::BAD_GATEWAY,
        AppError::Storage(_)
        | AppError::LoopBroken(_)
        | AppError::Internal(_)
        | AppError::Coded {
            class: kernel::ErrorClass::Bug,
            ..
        }
        | AppError::Bug { .. } => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(err)).into_response()
}
