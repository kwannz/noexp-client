//! 职责：`crates/app` 集成测试用例模块 `group_chat_memory`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! GC-01: group members keep their own memory palace and use tools by round mode, through the
//! real command path, SQLite and a loopback Responses peer.
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, Notify};

use crate::group_chat_peer::*;
use crate::support;
use app::Command;
use kernel::{
    EventSink, GroupBot, GroupMessageRequest, GroupMode, GroupStop, GroupTurnEnd, RunEvent,
};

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
    let ctx = support::context(&dir.path().join("data"), address, "local-fixture-only");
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
        for write in ["remember", "edit", "write", "bash", "delegate"] {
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
        .flat_map(|body| body["input"].as_array().cloned().unwrap().into_iter())
        .find(|item| item["type"] == "function_call_output")
        .expect("the refused call got a tool result");
    let refused_text = refused["output"].to_string();
    assert!(
        refused_text.contains("read-only") || refused_text.contains("not found"),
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
    h.ctx
        .dispatch(
            Command::SaveGroupBots {
                conversation_id: conversation.clone(),
                bots: again.clone(),
            },
            Arc::clone(&h.sink),
        )
        .await
        .expect("restore member tools before workspace write");

    // A named member writes a file in the conversation's workspace only after the user approves.
    let workspace = dir.path().join("project");
    std::fs::create_dir_all(&workspace).expect("workspace");
    h.ctx
        .store
        .update_conversation_workspace(&conversation, workspace.to_str(), None, None)
        .expect("bind workspace");
    h.ctx
        .store
        .update_conversation_permission(&conversation, kernel::PermissionMode::Collaborate)
        .expect("collaborate");
    h.gateway.tool_calls.lock().unwrap().push((
        "gpt-6.2-astra",
        "write",
        json!({"path": "plan.md", "content": "Step one"}).to_string(),
    ));
    let req = GroupMessageRequest {
        conversation_id: conversation.clone(),
        content: "Astra, write the plan".into(),
        mode: GroupMode::Mention {
            bots: vec!["a".into()],
        },
        attachments: Vec::new(),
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
        parallel_names.contains(&"read".to_owned()),
        "parallel members can read the workspace: {parallel_names:?}"
    );
    assert!(
        !parallel_names
            .iter()
            .any(|name| name == "write" || name == "edit"),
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
        attachments: Vec::new(),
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
        attachments: Vec::new(),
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
