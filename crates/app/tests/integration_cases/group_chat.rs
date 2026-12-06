//! 职责：`crates/app` 集成测试用例模块 `group_chat`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! GC-01: a multi-bot round through the real command path, SQLite and a loopback Responses peer:
//! routing each member to its model, every turn end state, and the synced model directory check.
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, Notify};

use crate::group_chat_peer::*;
use crate::support;
use app::Command;
use kernel::{
    EventSink, GroupBot, GroupMessageRequest, GroupMode, GroupRoundStarted, GroupStop,
    GroupTurnEnd, RunEvent,
};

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
        attachments: Vec::new(),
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
        cached_tokens: None,
        reasoning_tokens: None,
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
        attachments: Vec::new(),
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
