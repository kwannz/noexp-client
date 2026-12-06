//! 职责：验证 Orca 群聊角色/系统提示词/MCP 开关/附件透传、孤立 Bot 记忆宫殿自动清理与删除类 IPC（`delete_message_node`、`delete_feedback_report`）。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录、真实 SQLite 与环回 Responses 测试夹具。
//! 核心不变量/约束：运行中会话严禁删除消息节点；跨会话共享或已挂载的记忆宫殿严禁误删。

use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::sync::{mpsc, Notify};

use crate::group_chat_peer::*;
use crate::support;
use app::Command;
use kernel::{
    encode_bot_profile_meta, Attachment, BotProfileMeta, CustomRoleConfig, EventSink,
    FeedbackStatus, GroupBot, GroupMessageRequest, GroupMode, GroupRoundStarted, MessageRole,
    ReasoningEffort, RunEvent,
};

#[test]
fn group_chat_delete_feedback_and_message_node_guards() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let dir = tempfile::tempdir().expect("isolated dir");
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
            let address = listener.local_addr().expect("addr");
            let gateway = Arc::new(Gateway::default());
            *gateway.directory.lock().unwrap() = vec!["gpt-6.1-terra", "gpt-6.2-astra"];
            serve(listener, Arc::clone(&gateway));
            let ctx = support::context(dir.path(), address, "local-fixture-only");
            let (tx, mut events) = mpsc::unbounded_channel();
            let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
                let _ = tx.send(ev);
            });

            // 1. delete_feedback_report IPC
            let saved_fb = ctx
                .store
                .save_feedback(&store::FeedbackReport {
                    id: String::new(),
                    title: "Delete me".into(),
                    description: "Test report".into(),
                    error_code: None,
                    source_file: None,
                    source_line: None,
                    module_path: None,
                    run_id: None,
                    conversation_id: None,
                    tags: vec!["qa".into()],
                    status: FeedbackStatus::Open,
                    platform: "macos".into(),
                    app_version: "0.1.0".into(),
                    diagnostics_json: "{}".into(),
                    remote_ticket_id: None,
                    remote_status: None,
                    remote_error: None,
                    created_at: String::new(),
                    updated_at: String::new(),
                })
                .expect("save feedback");
            let deleted: bool = serde_json::from_value(
                ctx.dispatch(
                    Command::DeleteFeedbackReport {
                        id: saved_fb.id.clone(),
                    },
                    Arc::clone(&sink),
                )
                .await
                .expect("delete feedback"),
            )
            .expect("bool");
            assert!(deleted);
            assert!(ctx.store.get_feedback(&saved_fb.id).is_err());
            let deleted_again: bool = serde_json::from_value(
                ctx.dispatch(
                    Command::DeleteFeedbackReport { id: saved_fb.id },
                    Arc::clone(&sink),
                )
                .await
                .expect("idempotent delete"),
            )
            .expect("bool");
            assert!(!deleted_again);

            // 2. delete_message_node IPC: ownership check + active-turn guard + leaf delete
            ctx.dispatch(Command::SyncGatewayModels, Arc::clone(&sink))
                .await
                .expect("sync");
            let conv_a = ctx
                .store
                .create_conversation(Some("A".into()), None, None)
                .expect("conv a")
                .id;
            let conv_b = ctx
                .store
                .create_conversation(Some("B".into()), None, None)
                .expect("conv b")
                .id;
            let leaf = ctx
                .store
                .add_message_branch(
                    &conv_a,
                    None,
                    MessageRole::User,
                    None,
                    "hello".into(),
                    None,
                    Vec::new(),
                    None,
                )
                .expect("add msg");
            let wrong_conv = ctx
                .dispatch(
                    Command::DeleteMessageNode {
                        conversation_id: conv_b,
                        message_id: leaf.id.clone(),
                    },
                    Arc::clone(&sink),
                )
                .await;
            assert!(wrong_conv.is_err(), "cross-conversation delete must fail");

            ctx.dispatch(
                Command::SaveGroupBots {
                    conversation_id: conv_a.clone(),
                    bots: vec![bot("a", "Astra", "gpt-6.2-astra")],
                },
                Arc::clone(&sink),
            )
            .await
            .expect("save bot");

            let release = Arc::new(Notify::new());
            *gateway.hold.lock().unwrap() = Some(("gpt-6.2-astra", Arc::clone(&release)));
            let started: GroupRoundStarted = serde_json::from_value(
                ctx.dispatch(
                    Command::SendGroupMessage {
                        req: GroupMessageRequest {
                            conversation_id: conv_a.clone(),
                            content: "hold me".into(),
                            mode: GroupMode::RoundRobin,
                            attachments: Vec::new(),
                        },
                    },
                    Arc::clone(&sink),
                )
                .await
                .expect("start round"),
            )
            .expect("started");
            tokio::time::timeout(Duration::from_secs(10), async {
                while gateway.requests.lock().unwrap().is_empty() {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .expect("request arrived");
            let while_running = ctx
                .dispatch(
                    Command::DeleteMessageNode {
                        conversation_id: conv_a.clone(),
                        message_id: started.user_message_id.clone(),
                    },
                    Arc::clone(&sink),
                )
                .await;
            assert!(
                while_running.is_err(),
                "delete_message_node must reject while a turn is running"
            );

            release.notify_waiters();
            let round = tokio::time::timeout(Duration::from_secs(30), async {
                loop {
                    if let Some(RunEvent::GroupRound(p)) = events.recv().await {
                        return p;
                    }
                }
            })
            .await
            .expect("round done");
            let bot_msg_id = round.turns[0]
                .message_id
                .clone()
                .expect("assistant leaf id");
            let ok: bool = serde_json::from_value(
                ctx.dispatch(
                    Command::DeleteMessageNode {
                        conversation_id: conv_a.clone(),
                        message_id: bot_msg_id.clone(),
                    },
                    Arc::clone(&sink),
                )
                .await
                .expect("delete leaf after turn"),
            )
            .expect("bool");
            assert!(ok);
            let again: bool = serde_json::from_value(
                ctx.dispatch(
                    Command::DeleteMessageNode {
                        conversation_id: conv_a,
                        message_id: bot_msg_id,
                    },
                    Arc::clone(&sink),
                )
                .await
                .expect("delete missing"),
            )
            .expect("bool");
            assert!(!again);
        });
}

#[test]
fn group_chat_orphan_bot_palace_cleanup_and_orca_wiring() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(async {
            let dir = tempfile::tempdir().expect("isolated dir");
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
            let address = listener.local_addr().expect("addr");
            let gateway = Arc::new(Gateway::default());
            *gateway.directory.lock().unwrap() =
                vec!["gpt-6.1-terra", "gpt-6.2-astra", "gpt-6-luna"];
            serve(listener, Arc::clone(&gateway));
            let ctx = support::context(dir.path(), address, "local-fixture-only");
            let (tx, events) = mpsc::unbounded_channel();
            let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
                let _ = tx.send(ev);
            });
            ctx.dispatch(Command::SyncGatewayModels, Arc::clone(&sink))
                .await
                .expect("sync");

            // 1. Orphan palace cleanup on save_group_bots & delete_conversation
            let conv1 = ctx
                .store
                .create_conversation(Some("G1".into()), None, None)
                .expect("conv1")
                .id;
            let conv2 = ctx
                .store
                .create_conversation(Some("G2".into()), None, None)
                .expect("conv2")
                .id;
            let saved1: Vec<GroupBot> = serde_json::from_value(
                ctx.dispatch(
                    Command::SaveGroupBots {
                        conversation_id: conv1.clone(),
                        bots: vec![
                            bot("a", "Astra", "gpt-6.2-astra"),
                            bot("b", "Luna", "gpt-6-luna"),
                        ],
                    },
                    Arc::clone(&sink),
                )
                .await
                .expect("save conv1"),
            )
            .expect("bots");
            let p_a = saved1[0].palace_id.clone().expect("p_a");
            let p_b = saved1[1].palace_id.clone().expect("p_b");
            let all_ids = ctx.store.list_all_group_bot_palace_ids().expect("ids");
            assert!(all_ids.contains(&p_a) && all_ids.contains(&p_b));

            // Share p_a into conv2 so removing conv1 must NOT delete p_a yet.
            let mut shared_bot = bot("a2", "Astra2", "gpt-6.2-astra");
            shared_bot.palace_id = Some(p_a.clone());
            ctx.dispatch(
                Command::SaveGroupBots {
                    conversation_id: conv2.clone(),
                    bots: vec![shared_bot],
                },
                Arc::clone(&sink),
            )
            .await
            .expect("save conv2");

            // Removing b from conv1 orphans p_b -> auto-deleted; p_a remains.
            ctx.dispatch(
                Command::SaveGroupBots {
                    conversation_id: conv1.clone(),
                    bots: vec![saved1[0].clone()],
                },
                Arc::clone(&sink),
            )
            .await
            .expect("remove b");
            assert!(
                ctx.store.get_palace(&p_b).is_err(),
                "orphaned bot palace p_b must be deleted"
            );
            assert!(ctx.store.get_palace(&p_a).is_ok(), "p_a still referenced");

            // Deleting conv1 keeps p_a because conv2 still references it.
            ctx.dispatch(
                Command::DeleteConversation {
                    conversation_id: conv1,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("delete conv1");
            assert!(
                ctx.store.get_palace(&p_a).is_ok(),
                "shared p_a must survive conv1 deletion"
            );

            // Deleting conv2 now orphans p_a -> auto-deleted.
            ctx.dispatch(
                Command::DeleteConversation {
                    conversation_id: conv2,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("delete conv2");
            assert!(
                ctx.store.get_palace(&p_a).is_err(),
                "p_a must be deleted once no group bot references it"
            );

            // 2. Orca role (system_prompt + allowed_tools), custom system_prompt, allow_mcp: false, and attachments
            let conv3 = ctx
                .store
                .create_conversation(Some("Orca Room".into()), None, None)
                .expect("conv3")
                .id;
            ctx.store
                .save_custom_role(&CustomRoleConfig {
                    id: "orca-auditor".into(),
                    name: "Orca Auditor".into(),
                    description: "Read-only auditor".into(),
                    system_prompt: "ROLE_PROMPT_SENTINEL".into(),
                    allowed_tools: vec!["read".into()],
                    max_tool_steps: 4,
                    max_duration_secs: 60,
                    updated_at: String::new(),
                })
                .expect("save custom role");
            let rich_bot = GroupBot {
                id: "aud".into(),
                name: "Auditor".into(),
                model_id: "gpt-6.2-astra".into(),
                role: encode_bot_profile_meta(&BotProfileMeta {
                    role: Some("orca-auditor".into()),
                    specialty: Some("Security".into()),
                    avatar_color: Some("cobalt".into()),
                    paused: false,
                    system_prompt: Some("BOT_CUSTOM_SENTINEL".into()),
                    allow_mcp: Some(false),
                    home_conversation_id: Some("home-conv-1".into()),
                    bot_key: Some("bot-key-1".into()),
                }),
                reasoning_effort: ReasoningEffort::Default,
                palace_id: None,
            };
            ctx.dispatch(
                Command::SaveGroupBots {
                    conversation_id: conv3.clone(),
                    bots: vec![rich_bot],
                },
                Arc::clone(&sink),
            )
            .await
            .expect("save rich bot");

            let mut h = Harness {
                ctx,
                gateway: Arc::clone(&gateway),
                conversation: conv3.clone(),
                events,
                sink,
            };
            let text_att = Attachment {
                id: "att-text-1".into(),
                kind: "file".into(),
                name: "notes.txt".into(),
                mime_type: "text/plain".into(),
                data_url_or_path: "data:text/plain;base64,QVRUX1RFWFRfU0VOVElORUw=".into(),
                size_bytes: 17,
            };
            // 1x1 transparent PNG
            let img_att = Attachment {
                id: "att-img-1".into(),
                kind: "image".into(),
                name: "dot.png".into(),
                mime_type: "image/png".into(),
                data_url_or_path: "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=".into(),
                size_bytes: 68,
            };
            h.gateway.requests.lock().unwrap().clear();
            let started: GroupRoundStarted = serde_json::from_value(
                h.ctx
                    .dispatch(
                        Command::SendGroupMessage {
                            req: GroupMessageRequest {
                                conversation_id: conv3.clone(),
                                content: "Inspect attached".into(),
                                mode: GroupMode::RoundRobin,
                                attachments: vec![text_att.clone(), img_att.clone()],
                            },
                        },
                        Arc::clone(&h.sink),
                    )
                    .await
                    .expect("send with attachments"),
            )
            .expect("started");
            let _round = h.round().await;

            // User node persisted attachments
            let user_node = h
                .ctx
                .store
                .get_message_node(&started.user_message_id)
                .expect("user node");
            assert_eq!(user_node.attachments.len(), 2);

            // Gateway request received role prompt, custom bot prompt, restricted tools, and attachments
            let req = h.request_for("gpt-6.2-astra");
            let serialized = req.to_string();
            assert!(
                serialized.contains("ROLE_PROMPT_SENTINEL"),
                "role system_prompt must be injected"
            );
            assert!(
                serialized.contains("BOT_CUSTOM_SENTINEL"),
                "bot meta system_prompt must be injected"
            );
            assert!(
                serialized.contains("ATT_TEXT_SENTINEL"),
                "text attachment must be injected into prompt"
            );
            assert!(
                serialized.contains("input_image") || serialized.contains("image/png"),
                "image attachment must be forwarded to model"
            );
            let tools = tool_names(&req);
            assert!(tools.contains(&"read".to_owned()), "read must be allowed: {tools:?}");
            assert!(
                !tools.iter().any(|t| t == "write" || t == "edit" || t == "bash"),
                "disallowed tools must be excluded by role: {tools:?}"
            );
        });
}
