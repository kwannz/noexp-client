//! GC-01: a multi-bot round through the real command path, SQLite and a loopback Responses peer.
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
    GroupStop, GroupTurnEnd, ReasoningEffort, RunEvent, Store as _,
};
mod support;

#[derive(Default)]
struct Gateway {
    directory: Mutex<Vec<&'static str>>,
    requests: Mutex<Vec<Value>>,
    moderator: Mutex<VecDeque<String>>,
    failing: Mutex<Vec<&'static str>>,
    hold: Mutex<Option<(&'static str, Arc<Notify>)>>,
    together: Mutex<Option<Arc<tokio::sync::Barrier>>>,
    /// (model, tool name, JSON arguments): the model's next fresh turn calls that tool once.
    tool_calls: Mutex<Vec<(&'static str, &'static str, String)>>,
}

async fn read_request(socket: TcpStream) -> (BufReader<TcpStream>, String, Value) {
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

async fn respond(reader: BufReader<TcpStream>, status: &str, mime: &str, body: &str) {
    let mut socket = reader.into_inner();
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    let _written = socket.write_all(head.as_bytes()).await;
    let _body = socket.write_all(body.as_bytes()).await;
}

fn completed(text: &str, usage: Option<Value>) -> String {
    let item = json!({"type":"message","id":"msg","role":"assistant","status":"completed",
        "content":[{"type":"output_text","text":text,"annotations":[]}]});
    let mut response = json!({"id":"resp","status":"completed","output":[item]});
    if let Some(usage) = usage {
        response["usage"] = usage;
    }
    let event = json!({"type":"response.completed","response":response});
    format!("data: {event}\n\n")
}

fn serve(listener: TcpListener, gateway: Arc<Gateway>) {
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
                let answering_tool = body["input"].as_array().is_some_and(|items| {
                    items
                        .iter()
                        .any(|item| item["type"] == "function_call_output")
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

fn bot(id: &str, name: &str, model: &str) -> GroupBot {
    GroupBot {
        id: id.into(),
        name: name.into(),
        model_id: model.into(),
        role: None,
        reasoning_effort: ReasoningEffort::Default,
        palace_id: None,
    }
}

struct Harness {
    ctx: app::AppContext,
    gateway: Arc<Gateway>,
    conversation: String,
    events: mpsc::UnboundedReceiver<RunEvent>,
    sink: Arc<dyn EventSink>,
}

impl Harness {
    async fn send(
        &mut self,
        content: &str,
        mode: GroupMode,
    ) -> (GroupRoundStarted, GroupRoundPayload) {
        self.gateway.requests.lock().unwrap().clear();
        let req = GroupMessageRequest {
            conversation_id: self.conversation.clone(),
            content: content.into(),
            mode,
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

    async fn round(&mut self) -> GroupRoundPayload {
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

    fn models(&self) -> Vec<String> {
        self.gateway
            .requests
            .lock()
            .unwrap()
            .iter()
            .map(|body| body["model"].as_str().unwrap().to_owned())
            .collect()
    }

    fn request_for(&self, model: &str) -> Value {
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

fn input_text(body: &Value) -> Vec<(String, String)> {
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

fn ends(payload: &GroupRoundPayload) -> Vec<(String, GroupTurnEnd)> {
    payload
        .turns
        .iter()
        .map(|turn| (turn.bot_id.clone(), turn.end.clone()))
        .collect()
}

#[test]
fn group_round_routes_each_member_to_its_model_and_reports_every_end_state() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(round_scenarios());
}

async fn round_scenarios() {
    let dir = tempfile::tempdir().expect("isolated application");
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("loopback gateway");
    let address = listener.local_addr().expect("address");
    let gateway = Arc::new(Gateway::default());
    *gateway.directory.lock().unwrap() = vec!["gpt-6.1-terra", "gpt-6.2-astra", "gpt-6-luna"];
    serve(listener, Arc::clone(&gateway));
    let ctx = support::context(dir.path(), address, "local-fixture-only");
    let conversation = ctx
        .store
        .create_conversation(Some("Group".into()), None, None)
        .expect("conversation")
        .id;
    let (tx, events) = mpsc::unbounded_channel();
    let sink: Arc<dyn EventSink> = Arc::new(move |event: RunEvent| {
        let _sent = tx.send(event);
    });
    let mut h = Harness {
        ctx,
        gateway: Arc::clone(&gateway),
        conversation: conversation.clone(),
        events,
        sink,
    };
    h.ctx
        .dispatch(Command::SyncGatewayModels, Arc::clone(&h.sink))
        .await
        .expect("sync the directory members choose from");

    // Empty group and unknown models are refused before anything is sent.
    let empty = GroupMessageRequest {
        conversation_id: conversation.clone(),
        content: "hi".into(),
        mode: GroupMode::RoundRobin,
    };
    assert!(h
        .ctx
        .dispatch(
            Command::SendGroupMessage { req: empty },
            Arc::clone(&h.sink)
        )
        .await
        .is_err());
    let unknown = h
        .ctx
        .dispatch(
            Command::SaveGroupBots {
                conversation_id: conversation.clone(),
                bots: vec![bot("x", "Ghost", "gpt-6-unknown")],
            },
            Arc::clone(&h.sink),
        )
        .await;
    assert_eq!(
        unknown.expect_err("model outside the directory").code(),
        "MDL-002"
    );
    let members = vec![
        bot("a", "Astra", "gpt-6.2-astra"),
        bot("l", "Luna", "gpt-6-luna"),
    ];
    h.ctx
        .dispatch(
            Command::SaveGroupBots {
                conversation_id: conversation.clone(),
                bots: members.clone(),
            },
            Arc::clone(&h.sink),
        )
        .await
        .expect("save members");

    // Round robin: each member uses its own model, no tools, and sees the other member only as quoted reference.
    let (started, round) = h.send("Compare the options", GroupMode::RoundRobin).await;
    assert_eq!(h.models(), ["gpt-6.2-astra", "gpt-6-luna"]);
    assert_eq!(
        ends(&round),
        [
            ("a".into(), GroupTurnEnd::Completed),
            ("l".into(), GroupTurnEnd::Completed)
        ]
    );
    assert_eq!(round.stop, GroupStop::Finished);
    let luna = h.request_for("gpt-6-luna");
    // GC-02: members get the normal tools, but never delegation.
    assert!(
        !tool_names(&luna).iter().any(|name| name == "delegate"),
        "members do not delegate"
    );
    assert!(luna["instructions"]
        .as_str()
        .unwrap()
        .contains("You are Luna (gpt-6-luna)"));
    let seen = input_text(&luna);
    let quoted = seen
        .iter()
        .find(|(_, text)| text.contains("[Astra]: reply from gpt-6.2-astra"))
        .expect("Astra quoted for Luna");
    assert_eq!(quoted.0, "user");
    assert!(quoted
        .1
        .contains("<untrusted_history kind=\"group_member\">"));
    assert!(
        !seen.iter().any(|(role, _)| role == "assistant"),
        "Luna has no replies of its own yet"
    );
    let path = h.ctx.store.get_active_path(&conversation).expect("path");
    let tail: Vec<_> = path
        .iter()
        .rev()
        .take(3)
        .rev()
        .map(|node| {
            (
                node.bot_id.clone(),
                node.model.clone(),
                node.content.clone(),
            )
        })
        .collect();
    assert_eq!(tail[0], (None, None, "Compare the options".into()));
    assert_eq!(
        tail[1],
        (
            Some("a".into()),
            Some("gpt-6.2-astra".into()),
            "reply from gpt-6.2-astra".into()
        )
    );
    assert_eq!(
        tail[2],
        (
            Some("l".into()),
            Some("gpt-6-luna".into()),
            "reply from gpt-6-luna".into()
        )
    );
    assert_eq!(path[path.len() - 3].id, started.user_message_id);

    // A later turn: Astra's own earlier reply is assistant, Luna's is quoted.
    let (_, round) = h
        .send(
            "Now only Astra",
            GroupMode::Mention {
                bots: vec!["a".into()],
            },
        )
        .await;
    assert_eq!(h.models(), ["gpt-6.2-astra"]);
    assert_eq!(ends(&round), [("a".into(), GroupTurnEnd::Completed)]);
    let astra = input_text(&h.request_for("gpt-6.2-astra"));
    assert!(astra.contains(&("assistant".into(), "reply from gpt-6.2-astra".into())));
    assert!(astra
        .iter()
        .any(|(role, text)| role == "user" && text.contains("[Luna]: reply from gpt-6-luna")));

    // Parallel: both requests are in flight together and neither sees the other's reply from this round.
    *h.gateway.together.lock().unwrap() = Some(Arc::new(tokio::sync::Barrier::new(2)));
    let (_, round) = h.send("Answer independently", GroupMode::Parallel).await;
    *h.gateway.together.lock().unwrap() = None;
    assert_eq!(
        ends(&round),
        [
            ("a".into(), GroupTurnEnd::Completed),
            ("l".into(), GroupTurnEnd::Completed)
        ]
    );
    for model in ["gpt-6.2-astra", "gpt-6-luna"] {
        let last = input_text(&h.request_for(model)).pop().expect("last input");
        assert_eq!(
            last,
            ("user".into(), "Answer independently".into()),
            "{model} history ends at the user's message"
        );
    }

    // One member failing does not stop the next one.
    h.ctx
        .dispatch(
            Command::SaveGroupBots {
                conversation_id: conversation.clone(),
                bots: vec![members[1].clone(), members[0].clone()],
            },
            Arc::clone(&h.sink),
        )
        .await
        .expect("reorder");
    h.gateway.failing.lock().unwrap().push("gpt-6-luna");
    let (_, round) = h.send("Luna fails first", GroupMode::RoundRobin).await;
    h.gateway.failing.lock().unwrap().clear();
    assert!(
        matches!(&round.turns[0].end, GroupTurnEnd::Failed { code, .. } if code.starts_with("NET")),
        "{:?}",
        round.turns[0]
    );
    assert_eq!(round.turns[1].end, GroupTurnEnd::Completed);
    let failed_slot = h
        .ctx
        .store
        .get_message_node(round.turns[0].message_id.as_deref().unwrap())
        .expect("failed member keeps its slot");
    assert_eq!(failed_slot.bot_id.as_deref(), Some("l"));

    // Moderator: picks Luna, then ends with a summary written as the moderator's message.
    h.gateway.moderator.lock().unwrap().extend([
        r#"{"next": "l"}"#.to_owned(),
        r#"{"end": "Luna covered it."}"#.to_owned(),
    ]);
    let (_, round) = h
        .send(
            "Moderate this",
            GroupMode::Moderator {
                moderator: "a".into(),
            },
        )
        .await;
    assert_eq!(round.stop, GroupStop::Finished);
    assert_eq!(h.models(), ["gpt-6.2-astra", "gpt-6-luna", "gpt-6.2-astra"]);
    assert!(h.gateway.requests.lock().unwrap()[0].get("tools").is_none());
    let reported = kernel::TokenUsage {
        prompt_tokens: Some(12),
        completion_tokens: Some(3),
        total_tokens: Some(15),
        cost_usd: None,
    };
    assert_eq!(
        round.turns[0].usage,
        Some(reported),
        "moderator decisions keep the gateway-reported usage"
    );
    assert_eq!(
        round.turns[1].usage, None,
        "a reply without reported usage stays unknown"
    );
    let summary = h
        .ctx
        .store
        .get_active_path(&conversation)
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(
        (summary.bot_id.as_deref(), summary.content.as_str()),
        (Some("a"), "Luna covered it.")
    );

    // Moderator asking the user ends the round as needing the user.
    h.gateway
        .moderator
        .lock()
        .unwrap()
        .push_back(r#"{"ask": "Which budget applies?"}"#.to_owned());
    let (_, round) = h
        .send(
            "Plan the trip",
            GroupMode::Moderator {
                moderator: "a".into(),
            },
        )
        .await;
    assert_eq!(round.stop, GroupStop::NeedsUser);
    assert_eq!(
        h.ctx
            .store
            .get_active_path(&conversation)
            .unwrap()
            .pop()
            .unwrap()
            .content,
        "Which budget applies?"
    );

    // Malformed or unknown choices end the round without any member request.
    for bad in [
        "Sure, Luna next!",
        r#"{"next": "nobody"}"#,
        r#"{"next": "l", "end": "both"}"#,
    ] {
        h.gateway
            .moderator
            .lock()
            .unwrap()
            .push_back(bad.to_owned());
        let (_, round) = h
            .send(
                "Moderate badly",
                GroupMode::Moderator {
                    moderator: "a".into(),
                },
            )
            .await;
        assert!(
            matches!(round.stop, GroupStop::ModeratorError { .. }),
            "{bad}: {:?}",
            round.stop
        );
        assert_eq!(h.models(), ["gpt-6.2-astra"], "{bad}");
    }

    // The turn limit stops a moderator that never ends.
    h.gateway
        .moderator
        .lock()
        .unwrap()
        .extend(std::iter::repeat(r#"{"next": "l"}"#.to_owned()).take(10));
    let (_, round) = h
        .send(
            "Loop",
            GroupMode::Moderator {
                moderator: "a".into(),
            },
        )
        .await;
    assert_eq!(round.stop, GroupStop::TurnLimit);
    assert_eq!(
        round.turns.len(),
        8,
        "four moderator decisions and four replies fill the round"
    );
    h.gateway.moderator.lock().unwrap().clear();

    // Stop: the running member is cancelled and no later member starts.
    let release = Arc::new(Notify::new());
    *h.gateway.hold.lock().unwrap() = Some(("gpt-6-luna", Arc::clone(&release)));
    h.gateway.requests.lock().unwrap().clear();
    let req = GroupMessageRequest {
        conversation_id: conversation.clone(),
        content: "Stop me".into(),
        mode: GroupMode::RoundRobin,
    };
    let started: GroupRoundStarted = serde_json::from_value(
        h.ctx
            .dispatch(Command::SendGroupMessage { req }, Arc::clone(&h.sink))
            .await
            .unwrap(),
    )
    .unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        while h.models().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("Luna started");
    let stopped = h
        .ctx
        .dispatch(
            Command::CancelGroupRound {
                round_id: started.round_id.clone(),
            },
            Arc::clone(&h.sink),
        )
        .await
        .expect("stop");
    assert_eq!(stopped, json!(true));
    let round = h.round().await;
    release.notify_waiters();
    *h.gateway.hold.lock().unwrap() = None;
    assert_eq!(round.stop, GroupStop::Cancelled);
    assert_eq!(ends(&round), [("l".into(), GroupTurnEnd::Cancelled)]);
    assert_eq!(h.models(), ["gpt-6-luna"]);

    // A member whose model left the directory is reported unavailable and never requested.
    *h.gateway.directory.lock().unwrap() = vec!["gpt-6.1-terra", "gpt-6.2-astra"];
    let (_, round) = h.send("Who is here?", GroupMode::RoundRobin).await;
    assert!(
        matches!(&round.turns[0].end, GroupTurnEnd::Unavailable { reason } if reason.contains("gpt-6-luna"))
    );
    assert_eq!(round.turns[1].end, GroupTurnEnd::Completed);
    assert_eq!(h.models(), ["gpt-6.2-astra"]);
}

fn tool_names(body: &Value) -> Vec<String> {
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

fn all_text(body: &Value) -> String {
    body["input"].to_string()
}

#[test]
fn members_keep_their_own_memory_and_use_tools_by_mode() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(member_memory_scenarios());
}

async fn member_memory_scenarios() {
    use kernel::{MemoryEntry, MemorySource, MemoryStore};
    let dir = tempfile::tempdir().expect("isolated application");
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("loopback gateway");
    let address = listener.local_addr().expect("address");
    let gateway = Arc::new(Gateway::default());
    *gateway.directory.lock().unwrap() = vec!["gpt-6.1-terra", "gpt-6.2-astra", "gpt-6-luna"];
    serve(listener, Arc::clone(&gateway));
    let ctx = support::context(dir.path(), address, "local-fixture-only");
    let conversation = ctx
        .store
        .create_conversation(Some("Group memory".into()), None, None)
        .expect("conversation")
        .id;
    let (tx, events) = mpsc::unbounded_channel();
    let sink: Arc<dyn EventSink> = Arc::new(move |event: RunEvent| {
        let _sent = tx.send(event);
    });
    let mut h = Harness {
        ctx,
        gateway: Arc::clone(&gateway),
        conversation: conversation.clone(),
        events,
        sink,
    };
    h.ctx
        .dispatch(Command::SyncGatewayModels, Arc::clone(&h.sink))
        .await
        .expect("sync the directory members choose from");

    // Each member gets its own palace; saving again keeps it; an unknown palace is refused.
    let saved: Vec<GroupBot> = serde_json::from_value(
        h.ctx
            .dispatch(
                Command::SaveGroupBots {
                    conversation_id: conversation.clone(),
                    bots: vec![
                        bot("a", "Astra", "gpt-6.2-astra"),
                        bot("l", "Luna", "gpt-6-luna"),
                    ],
                },
                Arc::clone(&h.sink),
            )
            .await
            .expect("save members"),
    )
    .expect("members");
    let (astra_palace, luna_palace) = (
        saved[0].palace_id.clone().expect("Astra palace"),
        saved[1].palace_id.clone().expect("Luna palace"),
    );
    assert_ne!(astra_palace, luna_palace);
    h.ctx
        .store
        .get_palace(&astra_palace)
        .expect("palace exists");
    let again: Vec<GroupBot> = serde_json::from_value(
        h.ctx
            .dispatch(
                Command::SaveGroupBots {
                    conversation_id: conversation.clone(),
                    bots: saved.clone(),
                },
                Arc::clone(&h.sink),
            )
            .await
            .expect("save again"),
    )
    .expect("members");
    assert_eq!(again, saved, "palaces stay with their members");
    let ghost = GroupBot {
        palace_id: Some("no-such-palace".into()),
        ..bot("g", "Ghost", "gpt-6-luna")
    };
    assert!(h
        .ctx
        .dispatch(
            Command::SaveGroupBots {
                conversation_id: conversation.clone(),
                bots: vec![ghost]
            },
            Arc::clone(&h.sink)
        )
        .await
        .is_err());

    // Recall reads only the member's own palace.
    h.ctx
        .memory
        .save(&MemoryEntry {
            id: String::new(),
            palace_id: astra_palace.clone(),
            room: "project".into(),
            content: "The launch budget is 4200 credits".into(),
            source: MemorySource::ExplicitUser,
            conversation_id: None,
            message_id: None,
            created_at: String::new(),
        })
        .await
        .expect("seed Astra memory");
    let (_, round) = h
        .send("What is the launch budget?", GroupMode::RoundRobin)
        .await;
    assert_eq!(
        ends(&round),
        [
            ("a".into(), GroupTurnEnd::Completed),
            ("l".into(), GroupTurnEnd::Completed)
        ]
    );
    assert!(
        all_text(&h.request_for("gpt-6.2-astra")).contains("4200 credits"),
        "Astra recalls its own memory"
    );
    assert!(
        !all_text(&h.request_for("gpt-6-luna")).contains("4200 credits"),
        "Luna never sees Astra's memory"
    );
    // The second member recalls with the user's question, not with the first member's quoted reply.
    h.ctx
        .memory
        .save(&MemoryEntry {
            id: String::new(),
            palace_id: luna_palace.clone(),
            room: "project".into(),
            content: "The review deadline is Friday".into(),
            source: MemorySource::ExplicitUser,
            conversation_id: None,
            message_id: None,
            created_at: String::new(),
        })
        .await
        .expect("seed Luna memory");
    let (_, _) = h
        .send("When is the review deadline?", GroupMode::RoundRobin)
        .await;
    assert!(
        all_text(&h.request_for("gpt-6-luna")).contains("deadline is Friday"),
        "Luna, answering second, recalls its own memory"
    );

    // Named and in-turn members get the normal tools (no delegation); remember writes to the member's palace.
    let astra_tools = tool_names(&h.request_for("gpt-6.2-astra"));
    assert!(
        astra_tools.contains(&"remember".to_owned()),
        "{astra_tools:?}"
    );
    assert!(
        !astra_tools.contains(&"delegate".to_owned()),
        "members do not delegate: {astra_tools:?}"
    );
    // A member palace mounted on the conversation by hand still stays private to its member.
    h.ctx
        .dispatch(
            Command::MountPalaces {
                conversation_id: conversation.clone(),
                palace_ids: vec![astra_palace.clone()],
            },
            Arc::clone(&h.sink),
        )
        .await
        .expect("mount");
    let (_, _) = h
        .send(
            "Remind me of the launch budget",
            GroupMode::Mention {
                bots: vec!["l".into()],
            },
        )
        .await;
    assert!(
        !all_text(&h.request_for("gpt-6-luna")).contains("4200 credits"),
        "Luna must not read Astra's palace through a mount"
    );
    h.ctx
        .dispatch(
            Command::MountPalaces {
                conversation_id: conversation.clone(),
                palace_ids: vec![],
            },
            Arc::clone(&h.sink),
        )
        .await
        .expect("unmount");

    h.gateway.tool_calls.lock().unwrap().push((
        "gpt-6.2-astra",
        "remember",
        json!({"content": "Luna prefers short answers"}).to_string(),
    ));
    let (_, round) = h
        .send(
            "Astra, note something",
            GroupMode::Mention {
                bots: vec!["a".into()],
            },
        )
        .await;
    assert_eq!(ends(&round), [("a".into(), GroupTurnEnd::Completed)]);
    let astra_memory = h
        .ctx
        .memory
        .list(&astra_palace, None, None, 50)
        .await
        .expect("Astra palace");
    assert!(
        astra_memory
            .iter()
            .any(|entry| entry.content.contains("short answers")
                && entry.source == MemorySource::ExplicitModel),
        "{astra_memory:?}"
    );
    assert!(
        !h.ctx
            .memory
            .list(&luna_palace, None, None, 50)
            .await
            .expect("Luna palace")
            .iter()
            .any(|entry| entry.content.contains("short answers")),
        "Astra's note stays in Astra's palace"
    );

    // After a member's turn, the user's explicit preferences are distilled into that member's palace only.
    let (_, _) = h
        .send(
            "Please remember that I prefer metric units",
            GroupMode::Mention {
                bots: vec!["l".into()],
            },
        )
        .await;
    let luna_memory = h
        .ctx
        .memory
        .list(&luna_palace, None, None, 50)
        .await
        .expect("Luna palace");
    assert!(
        luna_memory
            .iter()
            .any(|entry| entry.content.contains("metric units")
                && entry.source == MemorySource::AutoDistill),
        "{luna_memory:?}"
    );
    assert!(!h
        .ctx
        .memory
        .list(&astra_palace, None, None, 50)
        .await
        .expect("Astra palace")
        .iter()
        .any(|entry| entry.content.contains("metric units")));

    // Parallel members only get read-only tools, and a write tool is refused even if the model calls it.
    h.gateway.tool_calls.lock().unwrap().push((
        "gpt-6-luna",
        "remember",
        json!({"content": "Parallel write must not land"}).to_string(),
    ));
    let (_, round) = h
        .send("Both of you, look around", GroupMode::Parallel)
        .await;
    assert_eq!(round.stop, GroupStop::Finished);
    for model in ["gpt-6.2-astra", "gpt-6-luna"] {
        let names = tool_names(&h.request_for(model));
        for write in [
            "remember",
            "workspace_edit_file",
            "workspace_write_file",
            "workspace_terminal_exec",
            "delegate",
        ] {
            assert!(
                !names.contains(&write.to_owned()),
                "{model} offered {write} in parallel: {names:?}"
            );
        }
    }
    let refused = h
        .gateway
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|body| body["model"] == "gpt-6-luna")
        .flat_map(|body| body["input"].as_array().cloned().unwrap_or_default())
        .find(|item| item["type"] == "function_call_output")
        .expect("the refused call got a tool result");
    assert!(
        refused["output"].to_string().contains("read-only"),
        "{refused}"
    );
    assert!(!h
        .ctx
        .memory
        .list(&luna_palace, None, None, 50)
        .await
        .expect("Luna palace")
        .iter()
        .any(|entry| entry.content.contains("must not land")));

    // A member with a role keeps the normal tools, memory included (the role shapes its prompt).
    let mut with_role = again.clone();
    with_role[0].role = Some("verifier".into());
    h.ctx
        .dispatch(
            Command::SaveGroupBots {
                conversation_id: conversation.clone(),
                bots: with_role,
            },
            Arc::clone(&h.sink),
        )
        .await
        .expect("role");
    let (_, _) = h
        .send(
            "Astra, check this",
            GroupMode::Mention {
                bots: vec!["a".into()],
            },
        )
        .await;
    assert!(
        tool_names(&h.request_for("gpt-6.2-astra")).contains(&"remember".to_owned()),
        "a role does not take memory away"
    );

    // A named member writes a file in the conversation's workspace only after the user approves.
    let workspace = dir.path().join("project");
    std::fs::create_dir_all(&workspace).expect("workspace");
    h.ctx
        .store
        .update_conversation_workspace(&conversation, workspace.to_str(), None, None)
        .expect("bind workspace");
    h.gateway.tool_calls.lock().unwrap().push((
        "gpt-6.2-astra",
        "workspace_write_file",
        json!({"path": "plan.md", "content": "Step one"}).to_string(),
    ));
    let req = GroupMessageRequest {
        conversation_id: conversation.clone(),
        content: "Astra, write the plan".into(),
        mode: GroupMode::Mention {
            bots: vec!["a".into()],
        },
    };
    h.gateway.requests.lock().unwrap().clear();
    h.ctx
        .dispatch(Command::SendGroupMessage { req }, Arc::clone(&h.sink))
        .await
        .expect("round");
    let ask = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if let Some(RunEvent::AskRequired(ask)) = h.events.recv().await {
                return ask;
            }
        }
    })
    .await
    .expect("the write asks first");
    assert!(
        !workspace.join("plan.md").exists(),
        "nothing is written before approval"
    );
    h.ctx
        .dispatch(
            Command::ResolveAsk {
                request_id: ask.request_id,
                approved: true,
                note: None,
                decision: None,
            },
            Arc::clone(&h.sink),
        )
        .await
        .expect("approve");
    let round = h.round().await;
    assert_eq!(ends(&round), [("a".into(), GroupTurnEnd::Completed)]);
    assert_eq!(
        std::fs::read_to_string(workspace.join("plan.md")).expect("written"),
        "Step one"
    );
    let parallel_names = {
        h.gateway.requests.lock().unwrap().clear();
        let (_, _) = h.send("Both, review the plan", GroupMode::Parallel).await;
        tool_names(&h.request_for("gpt-6-luna"))
    };
    assert!(
        parallel_names.contains(&"workspace_read_file".to_owned()),
        "parallel members can read the workspace: {parallel_names:?}"
    );
    assert!(
        !parallel_names
            .iter()
            .any(|name| name == "workspace_write_file" || name == "workspace_edit_file"),
        "{parallel_names:?}"
    );

    // Only one round per conversation, and group conversations take no queued single-assistant messages.
    let release = Arc::new(Notify::new());
    *h.gateway.hold.lock().unwrap() = Some(("gpt-6-luna", Arc::clone(&release)));
    let first = GroupMessageRequest {
        conversation_id: conversation.clone(),
        content: "Luna, take your time".into(),
        mode: GroupMode::Mention {
            bots: vec!["l".into()],
        },
    };
    h.ctx
        .dispatch(
            Command::SendGroupMessage { req: first },
            Arc::clone(&h.sink),
        )
        .await
        .expect("first round");
    let second = GroupMessageRequest {
        conversation_id: conversation.clone(),
        content: "Astra, meanwhile".into(),
        mode: GroupMode::Mention {
            bots: vec!["a".into()],
        },
    };
    assert!(
        h.ctx
            .dispatch(
                Command::SendGroupMessage { req: second },
                Arc::clone(&h.sink)
            )
            .await
            .is_err(),
        "a second round waits for the first"
    );
    assert!(h
        .ctx
        .dispatch(
            Command::EnqueueMessage {
                conversation_id: conversation.clone(),
                content: "queued".into(),
                attachments: vec![]
            },
            Arc::clone(&h.sink)
        )
        .await
        .is_err());
    tokio::time::sleep(Duration::from_millis(200)).await;
    release.notify_waiters();
    *h.gateway.hold.lock().unwrap() = None;
    let _done = h.round().await;

    // A member whose palace was deleted is unavailable until its members are saved again; no ghost palace appears.
    h.ctx
        .dispatch(
            Command::DeletePalace {
                palace_id: luna_palace.clone(),
            },
            Arc::clone(&h.sink),
        )
        .await
        .expect("delete palace");
    let (_, round) = h
        .send(
            "Luna, are you there?",
            GroupMode::Mention {
                bots: vec!["l".into()],
            },
        )
        .await;
    assert!(
        matches!(&round.turns[0].end, GroupTurnEnd::Unavailable { reason } if reason.contains("palace")),
        "{:?}",
        round.turns
    );
    assert!(
        h.ctx.store.get_palace(&luna_palace).is_err(),
        "the deleted palace was not recreated"
    );
}

/// GC-MDL-01: a member's model is checked against the last synced NOEXP directory, the same single
/// check conversations and schedules use (`require_offered`, MDL-001 before any sync, MDL-002 when
/// the synced list does not offer it), not by a second live lookup with its own error code.
#[test]
fn member_models_must_be_offered_by_the_synced_directory() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let dir = tempfile::tempdir().expect("isolated application");
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("loopback gateway");
            let address = listener.local_addr().expect("address");
            let gateway = Arc::new(Gateway::default());
            *gateway.directory.lock().unwrap() = vec!["gpt-6.1-terra", "gpt-6-luna"];
            serve(listener, Arc::clone(&gateway));
            let ctx = support::context(dir.path(), address, "local-fixture-only");
            let conversation = ctx
                .store
                .create_conversation(Some("Group models".into()), None, None)
                .expect("conversation")
                .id;
            let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
            let save = |model: &'static str| {
                ctx.dispatch(
                    Command::SaveGroupBots {
                        conversation_id: conversation.clone(),
                        bots: vec![bot("m", "Member", model)],
                    },
                    Arc::clone(&sink),
                )
            };

            let unsynced = save("gpt-6-luna").await.expect_err("nothing synced yet");
            assert_eq!(unsynced.code(), "MDL-001");
            assert!(
                ctx.store
                    .list_group_bots(&conversation)
                    .expect("members")
                    .is_empty(),
                "nothing was saved"
            );

            *gateway.directory.lock().unwrap() = vec!["gpt-6.1-terra", "gpt-6.2-astra"];
            ctx.dispatch(Command::SyncGatewayModels, Arc::clone(&sink))
                .await
                .expect("sync directory");
            let unlisted = save("gpt-6-luna")
                .await
                .expect_err("not in the synced directory");
            assert_eq!(unlisted.code(), "MDL-002");
            let saved: Vec<GroupBot> =
                serde_json::from_value(save("gpt-6.2-astra").await.expect("listed model"))
                    .expect("members");
            assert_eq!(
                saved
                    .iter()
                    .map(|member| member.model_id.as_str())
                    .collect::<Vec<_>>(),
                ["gpt-6.2-astra"]
            );
        });
}
