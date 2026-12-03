//! 职责：管理 `/v1/responses` 的持久 WebSocket 连接池、增量续接（`previous_response_id`）与升级降级。
//! 边界与依赖：归属 `crates/net/src/responses`，仅依赖 `kernel`、`tokio-tungstenite` 与同级 `events`/`request`/`sse`。
//! 核心不变量/约束：仅当模型、缓存键、指令、工具、推理档位、认证域及输入前缀完全一致时复用 `previous_response_id`；辅助任务通道与主对话通道严格隔离。

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use futures_util::{SinkExt, StreamExt};
use kernel::{ModelStreamRequest, ReasoningEffort, StreamAttemptOutput};
use serde::Serialize;
use serde_json::Value;
use tokio::net::TcpStream;
use tokio::sync::{watch, Mutex};
use tokio_tungstenite::{
    connect_async_with_config,
    tungstenite::{self, client::IntoClientRequest, protocol::WebSocketConfig, Message},
    MaybeTlsStream, WebSocketStream,
};

use super::{
    events::{Accumulator, OnDelta},
    request::CreateResponse,
    wait, Wait, MAX_EVENT_BYTES,
};
use crate::protocol::AttemptFailure;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

#[derive(Default, Clone)]
pub(crate) struct Sessions(Arc<Mutex<Vec<Arc<Lane>>>>);

#[derive(Clone, PartialEq, Eq)]
enum LaneScope {
    Keyed(String),
    Turn,
    Auxiliary,
}

impl LaneScope {
    fn from_request(req: &ModelStreamRequest<'_>) -> Self {
        if let Some(key) = req.prompt_cache_key {
            return Self::Keyed(key.to_owned());
        }
        if req.on_notice.is_none()
            && req.on_accepted.is_none()
            && req.tools.is_empty()
            && req.reasoning_effort == ReasoningEffort::Default
        {
            Self::Auxiliary
        } else {
            Self::Turn
        }
    }
}

struct Lane {
    owner: watch::Receiver<bool>,
    scope: LaneScope,
    state: Mutex<LaneState>,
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
    async fn lane(&self, owner: &watch::Receiver<bool>, scope: LaneScope) -> Arc<Lane> {
        let mut entries = self.0.lock().await;
        if let Some(lane) = entries
            .iter()
            .find(|entry| entry.owner.same_channel(owner) && entry.scope == scope)
        {
            return Arc::clone(lane);
        }
        let has_watcher = entries.iter().any(|entry| entry.owner.same_channel(owner));
        let lane = Arc::new(Lane {
            owner: owner.clone(),
            scope,
            state: Mutex::new(LaneState::default()),
        });
        entries.push(Arc::clone(&lane));
        if !has_watcher {
            let weak = Arc::downgrade(&self.0);
            let mut life = owner.clone();
            tokio::spawn(async move {
                // The run either cancels or drops its cancellation sender at teardown.
                let completed = life.wait_for(|cancelled| *cancelled).await;
                drop(completed);
                if let Some(entries) = weak.upgrade() {
                    entries
                        .lock()
                        .await
                        .retain(|entry| !entry.owner.same_channel(&life));
                }
            });
        }
        lane
    }
}

pub(super) enum Outcome {
    Finished(StreamAttemptOutput),
    UseHttp { notify: bool },
}

pub(super) async fn stream(
    sessions: &Sessions,
    req: &ModelStreamRequest<'_>,
    origin: &str,
    first: Instant,
    idle: Duration,
    cancel: &mut watch::Receiver<bool>,
    emit: OnDelta<'_>,
    send_cache_key: bool,
) -> Result<Outcome, AttemptFailure> {
    let deadline = tokio::time::Instant::from_std(first);
    let mut acc = Accumulator::new(req.on_accepted);
    if *cancel.borrow() {
        return Ok(Outcome::Finished(acc.finish(true)?));
    }
    let lane = sessions.lane(cancel, LaneScope::from_request(req)).await;
    let mut lane = match wait(lane.state.lock(), cancel, deadline).await {
        Wait::Ready(lane) => lane,
        Wait::Cancelled => return Ok(Outcome::Finished(acc.finish(true)?)),
        Wait::TimedOut => {
            return Err(acc
                .error("Timed out waiting for the Responses WebSocket")
                .into())
        }
    };
    if lane.http_only {
        return Ok(Outcome::UseHttp { notify: false });
    }
    let mut body = CreateResponse::new(req, send_cache_key);
    let full = body.input.clone();
    let scope = kernel::sha256_hex(req.config.api_key.as_bytes());
    if lane
        .previous
        .as_ref()
        .is_some_and(|prev| prev.auth_scope != scope)
    {
        lane.socket = None;
        lane.previous = None;
    }
    let mut socket = match lane.socket.take() {
        Some(socket) => socket,
        None => {
            lane.previous = None;
            let mut url = reqwest::Url::parse(origin)
                .map_err(|_| acc.error("Invalid Responses WebSocket origin"))?;
            let scheme = match url.scheme() {
                "https" => "wss",
                "http" => "ws",
                _other => return Err(acc.error("Invalid Responses WebSocket transport").into()),
            };
            url.set_scheme(scheme)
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
            let config = WebSocketConfig::default()
                .max_message_size(Some(MAX_EVENT_BYTES))
                .max_frame_size(Some(MAX_EVENT_BYTES));
            match wait(
                connect_async_with_config(request, Some(config), false),
                cancel,
                deadline,
            )
            .await
            {
                Wait::Ready(Ok((socket, _))) => socket,
                Wait::Ready(Err(tungstenite::Error::Http(reply)))
                    if matches!(reply.status().as_u16(), 404 | 405 | 426 | 501) =>
                {
                    lane.http_only = true;
                    return Ok(Outcome::UseHttp { notify: true });
                }
                Wait::Ready(Err(tungstenite::Error::Http(reply))) => {
                    return Err(crate::sse::unsuccessful_reply_error(
                        "Responses WebSocket upgrade returned HTTP",
                        reply.status().as_u16(),
                        crate::sse::reply_retry_after(reply.headers()),
                        reply.body().as_deref(),
                    ));
                }
                Wait::Ready(Err(_error)) => {
                    return Err(acc
                        .transport_error("Could not establish the Responses WebSocket")
                        .into())
                }
                Wait::Cancelled => return Ok(Outcome::Finished(acc.finish(true)?)),
                Wait::TimedOut => {
                    return Err(acc
                        .transport_error("Responses WebSocket upgrade timed out")
                        .into())
                }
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
            Wait::Ready(Err(_error)) => {
                return Err(acc
                    .error("Connection interrupted while sending Responses create")
                    .into())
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
                Wait::Ready(None | Some(Ok(Message::Close(_)))) => {
                    return Err(acc
                        .error("Responses WebSocket closed before completion")
                        .into())
                }
                Wait::Ready(Some(Err(_error))) => {
                    return Err(acc.error("Responses WebSocket interrupted").into())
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
                                    auth_scope: scope,
                                });
                            }
                            lane.socket = Some(socket);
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
                        Wait::TimedOut | Wait::Ready(Err(_)) => {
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
