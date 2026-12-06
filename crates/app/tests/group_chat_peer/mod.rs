//! GC-01: the loopback Responses peer and round harness shared by the group chat tests.
//! The peer speaks real HTTP/SSE over a loopback socket; the noexp code under test does not know
//! it is not the gateway. Each test binary uses a subset of it.
#![allow(dead_code)]
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Notify};

use app::Command;
use kernel::{
    EventSink, GroupBot, GroupMessageRequest, GroupMode, GroupRoundPayload, GroupRoundStarted,
    GroupTurnEnd, ReasoningEffort, RunEvent,
};

#[derive(Default)]
pub(crate) struct Gateway {
    pub(crate) directory: Mutex<Vec<&'static str>>,
    pub(crate) requests: Mutex<Vec<Value>>,
    pub(crate) moderator: Mutex<VecDeque<String>>,
    pub(crate) failing: Mutex<Vec<&'static str>>,
    pub(crate) hold: Mutex<Option<(&'static str, Arc<Notify>)>>,
    pub(crate) together: Mutex<Option<Arc<tokio::sync::Barrier>>>,
    /// (model, tool name, JSON arguments): the model's next fresh turn calls that tool once.
    pub(crate) tool_calls: Mutex<Vec<(&'static str, &'static str, String)>>,
}

pub(crate) async fn read_request(socket: TcpStream) -> (BufReader<TcpStream>, String, Value) {
    let mut reader = BufReader::new(socket);
    let mut line = String::new();
    reader.read_line(&mut line).await.expect("request line");
    let target = line.trim_end().to_owned();
    let mut length = 0;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).await.expect("header");
        if header == "\r\n" {
            break;
        }
        if let Some((name, value)) = header.trim_end().split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().expect("length");
            }
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).await.expect("body");
    let value = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).expect("JSON body")
    };
    (reader, target, value)
}

pub(crate) async fn respond(reader: BufReader<TcpStream>, status: &str, mime: &str, body: &str) {
    let mut socket = reader.into_inner();
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    let _written = socket.write_all(head.as_bytes()).await;
    let _body = socket.write_all(body.as_bytes()).await;
}

pub(crate) fn completed(text: &str, usage: Option<Value>) -> String {
    let item = json!({"type":"message","id":"msg","role":"assistant","status":"completed",
        "content":[{"type":"output_text","text":text,"annotations":[]}]});
    let mut response = json!({"id":"resp","status":"completed","output":[item]});
    if let Some(usage) = usage {
        response["usage"] = usage;
    }
    let event = json!({"type":"response.completed","response":response});
    format!("data: {event}\n\n")
}

pub(crate) fn serve(listener: TcpListener, gateway: Arc<Gateway>) {
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                break;
            };
            let gateway = Arc::clone(&gateway);
            tokio::spawn(async move {
                let (reader, target, body) = read_request(socket).await;
                if target == "GET /v1/models HTTP/1.1" {
                    let rows: Vec<Value> = gateway
                        .directory
                        .lock()
                        .unwrap()
                        .iter()
                        .map(|id| json!({"id": id}))
                        .collect();
                    return respond(
                        reader,
                        "200 OK",
                        "application/json",
                        &json!({"data": rows}).to_string(),
                    )
                    .await;
                }
                assert_eq!(target, "POST /v1/responses HTTP/1.1");
                gateway.requests.lock().unwrap().push(body.clone());
                let model = body["model"].as_str().expect("model").to_owned();
                if body["instructions"]
                    .as_str()
                    .unwrap_or("")
                    .contains("You moderate a group chat")
                {
                    let decision = gateway
                        .moderator
                        .lock()
                        .unwrap()
                        .pop_front()
                        .expect("scripted moderator decision");
                    return respond(
                        reader,
                        "200 OK",
                        "text/event-stream",
                        &completed(
                            &decision,
                            Some(json!({"input_tokens":12,"output_tokens":3,"total_tokens":15})),
                        ),
                    )
                    .await;
                }
                let barrier = gateway.together.lock().unwrap().clone();
                if let Some(barrier) = barrier {
                    barrier.wait().await;
                }
                let hold = gateway.hold.lock().unwrap().clone();
                if let Some((held, release)) = hold {
                    if held == model {
                        release.notified().await;
                    }
                }
                // A request that follows this run's own tool output ends with it; earlier
                // replies' calls and outputs come before their text (CTX-ITEMS-01).
                let answering_tool = body["input"].as_array().is_some_and(|items| {
                    items
                        .last()
                        .is_some_and(|item| item["type"] == "function_call_output")
                });
                let scripted = if answering_tool {
                    None
                } else {
                    let mut calls = gateway.tool_calls.lock().unwrap();
                    calls
                        .iter()
                        .position(|(scripted_model, _, _)| *scripted_model == model)
                        .map(|at| calls.remove(at))
                };
                if let Some((_, name, arguments)) = scripted {
                    let item = json!({"type":"function_call","status":"completed","id":format!("fc_{name}"),"call_id":format!("call_{name}"),"name":name,"arguments":arguments});
                    let event = json!({"type":"response.completed","response":{"id":"resp_tool","status":"completed","output":[item]}});
                    return respond(
                        reader,
                        "200 OK",
                        "text/event-stream",
                        &format!("data: {event}\n\n"),
                    )
                    .await;
                }
                if gateway.failing.lock().unwrap().contains(&model.as_str()) {
                    return respond(
                        reader,
                        "500 Internal Server Error",
                        "application/json",
                        r#"{"error":{"message":"upstream failed"}}"#,
                    )
                    .await;
                }
                respond(
                    reader,
                    "200 OK",
                    "text/event-stream",
                    &completed(&format!("reply from {model}"), None),
                )
                .await;
            });
        }
    });
}

pub(crate) fn bot(id: &str, name: &str, model: &str) -> GroupBot {
    GroupBot {
        id: id.into(),
        name: name.into(),
        model_id: model.into(),
        role: None,
        reasoning_effort: ReasoningEffort::Default,
        palace_id: None,
    }
}

pub(crate) struct Harness {
    pub(crate) ctx: app::AppContext,
    pub(crate) gateway: Arc<Gateway>,
    pub(crate) conversation: String,
    pub(crate) events: mpsc::UnboundedReceiver<RunEvent>,
    pub(crate) sink: Arc<dyn EventSink>,
}

impl Harness {
    pub(crate) async fn send(
        &mut self,
        content: &str,
        mode: GroupMode,
    ) -> (GroupRoundStarted, GroupRoundPayload) {
        self.gateway.requests.lock().unwrap().clear();
        let req = GroupMessageRequest {
            conversation_id: self.conversation.clone(),
            content: content.into(),
            mode,
            attachments: Vec::new(),
        };
        let started: GroupRoundStarted = serde_json::from_value(
            self.ctx
                .dispatch(Command::SendGroupMessage { req }, Arc::clone(&self.sink))
                .await
                .expect("round starts"),
        )
        .expect("started");
        (started, self.round().await)
    }

    pub(crate) async fn round(&mut self) -> GroupRoundPayload {
        tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                if let Some(RunEvent::GroupRound(payload)) = self.events.recv().await {
                    return payload;
                }
            }
        })
        .await
        .expect("round finished")
    }

    pub(crate) fn models(&self) -> Vec<String> {
        self.gateway
            .requests
            .lock()
            .unwrap()
            .iter()
            .map(|body| body["model"].as_str().unwrap().to_owned())
            .collect()
    }

    pub(crate) fn request_for(&self, model: &str) -> Value {
        self.gateway
            .requests
            .lock()
            .unwrap()
            .iter()
            .find(|body| body["model"] == model)
            .cloned()
            .expect("request for model")
    }
}

pub(crate) fn input_text(body: &Value) -> Vec<(String, String)> {
    body["input"]
        .as_array()
        .expect("input")
        .iter()
        .map(|item| {
            let text = item["content"]
                .as_array()
                .map(|parts| {
                    parts
                        .iter()
                        .filter_map(|part| part["text"].as_str())
                        .collect::<String>()
                })
                .unwrap_or_default();
            (item["role"].as_str().unwrap_or("").to_owned(), text)
        })
        .collect()
}

pub(crate) fn ends(payload: &GroupRoundPayload) -> Vec<(String, GroupTurnEnd)> {
    payload
        .turns
        .iter()
        .map(|turn| (turn.bot_id.clone(), turn.end.clone()))
        .collect()
}

pub(crate) fn tool_names(body: &Value) -> Vec<String> {
    body["tools"]
        .as_array()
        .map(|tools| {
            tools
                .iter()
                .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}
