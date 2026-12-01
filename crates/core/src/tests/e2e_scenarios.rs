// Stage 0 end-to-end scenario safety net.
//
// Drives the real `RunEngine`, `TreeEngine`, `SqliteStore`, `AskGate`,
// `SshManager`, and `BrowserDriver` against a local scripted fake HTTP gateway.
// Covers the 5 core scenarios required before any Stage 1-7 refactoring:
// 1. Conversation (multi-turn streaming, think tags, tree persistence)
// 2. Retry (transient 500 self-heal retry + sibling model retry branch)
// 3. Cancellation (mid-stream cancel persists partial text and emits terminal event)
// 4. Approval (high-risk action approved -> executes; rejected -> halts without executing)
// 5. Tool calling (multi-step browser + SSH agentic loop feeding outputs back to model)

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

use drivers::MockBrowserDriver;
use kernel::BrowserDriver;
use kernel::AppError;
use crate::guard::AskGate;
use kernel::{EventSink, RunEvent};
use crate::run::RunEngine;
use kernel::{
    GlobalConfig, RunPhase, RetryMessageRequest, RiskCategory, SendMessageRequest,
    SshHostConfig,
};
use drivers::MockSshExecutor;
use kernel::{SshDriver, SshRawOutput, Store};
use crate::tools::SshManager;
use store::SqliteStore;

#[derive(Debug, Clone)]
struct CapturedRequest {
    request_line: String,
    body: String,
}

enum ScriptedResponse {
    Sse {
        frames: Vec<String>,
        hold_after_frame: Option<(usize, Arc<Notify>)>,
    },
    Json {
        status_line: &'static str,
        body: String,
    },
}

struct ScriptedGateway {
    base_url: String,
    requests: Arc<Mutex<Vec<CapturedRequest>>>,
    handle: tokio::task::JoinHandle<()>,
}

impl ScriptedGateway {
    async fn start(responses: Vec<ScriptedResponse>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind fake gateway");
        let addr = listener.local_addr().expect("gateway addr");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let requests_bg = Arc::clone(&requests);
        let mut queue = VecDeque::from(responses);

        let handle = tokio::spawn(async move {
            while let Some(step) = queue.pop_front() {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let raw = read_http_request(&mut socket).await;
                let request_line = raw.lines().next().unwrap_or("").to_string();
                let body = raw
                    .split_once("\r\n\r\n")
                    .map(|(_, b)| b.to_string())
                    .unwrap_or_default();
                requests_bg
                    .lock()
                    .expect("lock requests")
                    .push(CapturedRequest { request_line, body });

                match step {
                    ScriptedResponse::Json { status_line, body } => {
                        let resp = format!(
                            "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = socket.write_all(resp.as_bytes()).await;
                        let _ = socket.flush().await;
                    }
                    ScriptedResponse::Sse {
                        frames,
                        hold_after_frame,
                    } => {
                        let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
                        if socket.write_all(headers.as_bytes()).await.is_err() {
                            continue;
                        }
                        for (idx, frame) in frames.iter().enumerate() {
                            let chunk = format!("{:x}\r\n{}\r\n", frame.len(), frame);
                            if socket.write_all(chunk.as_bytes()).await.is_err() {
                                break;
                            }
                            if socket.flush().await.is_err() {
                                break;
                            }
                            if let Some((hold_idx, ref notify)) = hold_after_frame {
                                if idx == hold_idx {
                                    notify.notified().await;
                                }
                            }
                        }
                        let _ = socket.write_all(b"0\r\n\r\n").await;
                        let _ = socket.flush().await;
                    }
                }
            }
        });

        Self {
            base_url: format!("http://{addr}/v1"),
            requests,
            handle,
        }
    }

    fn captured_requests(&self) -> Vec<CapturedRequest> {
        self.requests.lock().expect("lock requests").clone()
    }

    async fn finish(self) {
        self.handle.await.expect("fake gateway task join");
    }
}

async fn read_http_request(socket: &mut TcpStream) -> String {
    let mut buf = vec![0_u8; 131_072];
    let mut total = 0;
    loop {
        let n = socket.read(&mut buf[total..]).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        total += n;
        let text = String::from_utf8_lossy(&buf[..total]);
        if let Some(header_end) = text.find("\r\n\r\n") {
            let headers = &text[..header_end];
            let content_len = headers
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .and_then(|v| v.trim().parse::<usize>().ok())
                })
                .unwrap_or(0);
            if total >= header_end + 4 + content_len {
                break;
            }
        }
        if total == buf.len() {
            break;
        }
    }
    String::from_utf8_lossy(&buf[..total]).to_string()
}

fn setup_harness(
    gateway_base_url: String,
    max_retries: u32,
) -> (
    Arc<SqliteStore>,
    Arc<AskGate>,
    Arc<MockSshExecutor>,
    Arc<SshManager>,
    RunEngine,
) {
    let store = Arc::new(SqliteStore::open_in_memory().expect("in-memory sqlite"));
    let cfg = GlobalConfig {
        gateway_base_url,
        api_key: "sk-e2e-scripted-key".to_string(),
        global_user_rules: "Be accurate and concise.".to_string(),
        balance_usd: 25.0,
        default_model: "gpt-4.1".to_string(),
        max_self_heal_retries: max_retries,
        ..GlobalConfig::default()
    };
    store.save_config(&cfg).expect("save config");
        let browser: Arc<dyn BrowserDriver> = Arc::new(MockBrowserDriver::default());
    let approvals = Arc::new(AskGate::new());
    let mock_ssh = Arc::new(MockSshExecutor::new());
    let ssh = Arc::new(SshManager::new(Arc::clone(&store) as Arc<dyn kernel::Store>,
        mock_ssh.clone() as Arc<dyn SshDriver>,
    ));
    let runner = RunEngine::new(Arc::new(net::HttpModelClient::default()) as Arc<dyn kernel::ModelClient>, Arc::clone(&store) as Arc<dyn kernel::Store>, browser, Arc::clone(&approvals), Arc::clone(&ssh));
    (store, approvals, mock_ssh, ssh, runner)
}

fn openai_sse_frame(delta_json: &str) -> String {
    format!("data: {{\"choices\":[{{\"delta\":{delta_json}}}]}}\n\n")
}

/// Scenario 1: Multi-turn conversation with `<think>` reasoning, usage tracking,
/// auto-title, and SQLite active-path persistence.
#[tokio::test]
async fn scenario_conversation_multi_turn_streaming_and_persistence() {
    let gw = ScriptedGateway::start(vec![
        ScriptedResponse::Sse {
            frames: vec![
                openai_sse_frame(r#"{"content":"<think>Plan answer"}"#),
                openai_sse_frame(r#"{"content":"</think>Hello "}"#),
                "data: {\"choices\":[{\"delta\":{\"content\":\"from noexp!\"}}],\"usage\":{\"prompt_tokens\":120,\"completion_tokens\":30,\"total_tokens\":150}}\n\n".to_string(),
                "data: [DONE]\n\n".to_string(),
            ],
            hold_after_frame: None,
        },
        ScriptedResponse::Sse {
            frames: vec![
                openai_sse_frame(r#"{"content":"Turn two remembers turn one."}"#),
                "data: [DONE]\n\n".to_string(),
            ],
            hold_after_frame: None,
        },
    ])
    .await;

    let (store, _approvals, _mock_ssh, _ssh, runner) =
        setup_harness(gw.base_url.clone(), 1);
    let conv = store
        .create_conversation(Some("New Chat".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("create conversation");

    let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = Arc::clone(&events);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev| {
        events_sink.lock().expect("lock events").push(ev);
    });

    // Turn 1
    let (_, prepared1) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "Explain Rust ownership briefly".to_string(),
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            attachments: vec![],
            enable_thinking: true,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare turn 1");
    let out1 = runner
        .execute_run(prepared1, Arc::clone(&sink))
        .await
        .expect("turn 1 ok");

    assert_eq!(out1.reasoning.as_deref(), Some("Plan answer"));
    assert_eq!(out1.content, "Hello from noexp!");

    // Turn 2 (chained on active path)
    let (_, prepared2) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "Summarize that in one sentence".to_string(),
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare turn 2");
    let out2 = runner.execute_run(prepared2, sink).await.expect("turn 2 ok");
    assert_eq!(out2.content, "Turn two remembers turn one.");

    // Verify conversation title auto-derived and full 4-node tree persisted
    let view = store.get_tree_view(&conv.id).expect("tree view");
    assert_eq!(view.conversation.title, "Explain Rust ownership briefly");
    assert_eq!(view.active_path.len(), 4);
    assert_eq!(view.active_path[1].content, "Hello from noexp!");
    assert_eq!(view.active_path[3].content, "Turn two remembers turn one.");

    // Verify gateway turn 2 received turn 1 history
    let reqs = gw.captured_requests();
    assert_eq!(reqs.len(), 2);
    assert!(reqs[0].request_line.starts_with("POST /v1/chat/completions"));
    assert!(reqs[1].body.contains("Hello from noexp!"));
    assert!(reqs[1].body.contains("Summarize that in one sentence"));

    // Verify terminal Done events were emitted for both turns
    let evs = events.lock().expect("lock events");
    let done_count = evs
        .iter()
        .filter(|e| matches!(e, RunEvent::Done(_)))
        .count();
    assert_eq!(done_count, 2);

    gw.finish().await;
}

/// Scenario 2: Retry covers both (a) transient gateway 500 self-healing retry
/// and (b) user-triggered model retry creating a switchable sibling branch.
#[tokio::test]
async fn scenario_retry_transient_error_and_sibling_model_branch() {
    let gw = ScriptedGateway::start(vec![
        // Attempt 1 fails with transient 500
        ScriptedResponse::Json {
            status_line: "500 Internal Server Error",
            body: r#"{"error":{"message":"transient upstream overload"}}"#.to_string(),
        },
        // Attempt 2 recovers
        ScriptedResponse::Sse {
            frames: vec![
                openai_sse_frame(r#"{"content":"Recovered answer from GPT-4.1"}"#),
                "data: [DONE]\n\n".to_string(),
            ],
            hold_after_frame: None,
        },
        // Sibling retry with a different model
        ScriptedResponse::Sse {
            frames: vec![
                openai_sse_frame(r#"{"content":"Alternative answer from DeepSeek"}"#),
                "data: [DONE]\n\n".to_string(),
            ],
            hold_after_frame: None,
        },
    ])
    .await;

    let (store, _approvals, _mock_ssh, _ssh, runner) =
        setup_harness(gw.base_url.clone(), 2);
    let conv = store
        .create_conversation(Some("Retry Suite".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");

    let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = Arc::clone(&events);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev| {
        events_sink.lock().expect("lock events").push(ev);
    });

    // Part A: Transient 500 self-heal
    let (started1, prepared1) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "Give me a sorting algorithm".to_string(),
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare");
    let out1 = runner
        .execute_run(prepared1, Arc::clone(&sink))
        .await
        .expect("self-heal should recover");
    assert_eq!(out1.content, "Recovered answer from GPT-4.1");

    {
        let evs = events.lock().expect("lock events");
        assert!(
            evs.iter().any(|e| matches!(
                e,
                RunEvent::Error(err) if !err.terminal && err.retry_attempt == Some(1)
            )),
            "transient failure must emit non-terminal retry error event"
        );
    }

    // Part B: User retry with another model creates a sibling branch under the same user node
    let (started_retry, prepared_retry) = runner
        .prepare_retry_message(&RetryMessageRequest {
            conversation_id: conv.id.clone(),
            target_assistant_id: started1.assistant_message_id.clone(),
            model: "deepseek-r1".to_string(),
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None,
        })
        .expect("prepare retry");
    assert_ne!(
        started_retry.assistant_message_id,
        started1.assistant_message_id
    );

    let out_retry = runner
        .execute_run(prepared_retry, sink)
        .await
        .expect("sibling retry ok");
    assert_eq!(out_retry.content, "Alternative answer from DeepSeek");

    let view = store.get_tree_view(&conv.id).expect("tree view");
    let user_id = started1.user_message_id.expect("user message id");
    let user_node = view.nodes.get(&user_id).expect("user node");
    assert_eq!(user_node.children_ids.len(), 2);
    assert_eq!(
        user_node.active_child_id.as_deref(),
        Some(started_retry.assistant_message_id.as_str())
    );

    // Switching back to original branch restores GPT-4.1 reply
    let switched = store
        .switch_branch(&conv.id, &user_id, &started1.assistant_message_id)
        .expect("switch branch");
    assert_eq!(switched.active_path[1].content, "Recovered answer from GPT-4.1");

    let reqs = gw.captured_requests();
    assert_eq!(reqs.len(), 3);
    assert!(reqs[2].body.contains("deepseek-r1"));

    gw.finish().await;
}

/// Scenario 3: Mid-stream cancellation halts promptly, preserves partial content
/// in SQLite, and emits Cancelled phase + terminal Done event.
#[tokio::test]
async fn scenario_cancel_mid_stream_persists_partial_output() {
    let release_frame_2 = Arc::new(Notify::new());
    let gw = ScriptedGateway::start(vec![ScriptedResponse::Sse {
        frames: vec![
            openai_sse_frame(r#"{"content":"Partial streamed text "}"#),
            openai_sse_frame(r#"{"content":"that should never finish."}"#),
            "data: [DONE]\n\n".to_string(),
        ],
        hold_after_frame: Some((0, Arc::clone(&release_frame_2))),
    }])
    .await;

    let (store, _approvals, _mock_ssh, _ssh, runner) =
        setup_harness(gw.base_url.clone(), 0);
    let conv = store
        .create_conversation(Some("Cancel Suite".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");

    let (started, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "Write a long essay".to_string(),
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare");

    let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = Arc::clone(&events);
    let runner_cancel = runner.clone();
    let run_id_for_sink = started.run_id.clone();
    let release_for_sink = Arc::clone(&release_frame_2);

    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        let should_cancel = matches!(&ev, RunEvent::Delta(d) if !d.delta.is_empty());
        events_sink.lock().expect("lock events").push(ev);
        if should_cancel {
            runner_cancel.cancel_run(&run_id_for_sink);
            release_for_sink.notify_one();
        }
    });

    let outcome = runner
        .execute_run(prepared, sink)
        .await
        .expect("cancel resolves with partial outcome");

    assert!(outcome.cancelled, "outcome must be marked cancelled");
    assert!(
        outcome.content.contains("Partial streamed text"),
        "partial content must be retained"
    );

    let view = store.get_tree_view(&conv.id).expect("tree view");
    assert!(
        view.active_path[1].content.contains("Partial streamed text"),
        "partial content must be persisted in SQLite"
    );

    let evs = events.lock().expect("lock events");
    assert!(
        matches!(
            evs.last(),
            Some(RunEvent::Phase(p)) if p.phase == RunPhase::Cancelled
        ),
        "final event on mid-stream cancel must be Cancelled phase"
    );
    assert!(
        !evs.iter().any(|e| matches!(e, RunEvent::Error(_))),
        "user cancellation must not emit an error event"
    );

    gw.finish().await;
}

/// Scenario 4: Approval gate covers both (a) high-risk SSH approved -> executes and
/// finishes, and (b) high-risk browser payment rejected -> halts without executing.
#[tokio::test]
async fn scenario_approval_approved_and_rejected_flows() {
    // Part A: Approved high-risk SSH command
    {
        let gw = ScriptedGateway::start(vec![
            ScriptedResponse::Sse {
                frames: vec![
                    "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_approve_1\",\"type\":\"function\",\"function\":{\"name\":\"ssh_exec\",\"arguments\":\"{\\\"profile_id\\\":\\\"e2e-host\\\",\\\"command\\\":\\\"systemctl restart api\\\"}\"}}]}}]}\n\n".to_string(),
                    "data: [DONE]\n\n".to_string(),
                ],
                hold_after_frame: None,
            },
            ScriptedResponse::Sse {
                frames: vec![
                    openai_sse_frame(r#"{"content":"API restarted after user approval."}"#),
                    "data: [DONE]\n\n".to_string(),
                ],
                hold_after_frame: None,
            },
        ])
        .await;

        let (store, approvals, mock_ssh, ssh, runner) =
            setup_harness(gw.base_url.clone(), 0);
        store
            .save_ssh_profile(&SshHostConfig {
                id: "e2e-host".to_string(),
                alias: "e2e-host".to_string(),
                label: "E2E Host".to_string(),
                read_only_mode: true,
                updated_at: String::new(),
            })
            .expect("save ssh profile");
        ssh.connect_profile("e2e-host", true)
            .await
            .expect("connect ssh");
        mock_ssh.set_next_output(SshRawOutput {
            exit_code: 0,
            stdout: "restarted ok\n".to_string(),
            stderr: String::new(),
            duration_ms: 15,
        });

        let conv = store
            .create_conversation(Some("Approval Grant".to_string()), Some("gpt-4.1".to_string()), None)
            .expect("conv");

        let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let events_sink = Arc::clone(&events);
        let approvals_sink = Arc::clone(&approvals);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::AskRequired(ref req) = ev {
                assert_eq!(req.category, RiskCategory::HighRiskSsh);
                approvals_sink
                    .resolve_approval(&req.request_id, true, Some("approved in e2e".to_string()))
                    .expect("resolve approval");
            }
            events_sink.lock().expect("lock events").push(ev);
        });

        let (_, prepared) = runner
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conv.id,
                parent_id: None,
                content: "Restart api on e2e-host".to_string(),
                model: Some("gpt-4.1".to_string()),
                skill_id: None,
                attachments: vec![],
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
            })
            .expect("prepare");
        let outcome = runner.execute_run(prepared, sink).await.expect("approved ok");
        assert_eq!(outcome.content, "API restarted after user approval.");
        assert_eq!(mock_ssh.recorded_commands().len(), 1);
        assert!(approvals.list_pending().is_empty());

        let evs = events.lock().expect("lock events");
        assert!(evs.iter().any(|e| matches!(
            e,
            RunEvent::AskResolved(r) if r.approved
        )));
        assert!(evs.iter().any(|e| matches!(e, RunEvent::Done(_))));
        gw.finish().await;
    }

    // Part B: Rejected high-risk browser payment action halts before execution
    {
        let gw = ScriptedGateway::start(vec![ScriptedResponse::Sse {
            frames: vec![
                "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_reject_1\",\"type\":\"function\",\"function\":{\"name\":\"ego_browser_run\",\"arguments\":\"{\\\"actions\\\":[{\\\"type\\\":\\\"click\\\",\\\"selector\\\":\\\"#pay-now-btn\\\"}]}\"}}]}}]}\n\n".to_string(),
                "data: [DONE]\n\n".to_string(),
            ],
            hold_after_frame: None,
        }])
        .await;

        let (store, approvals, _mock_ssh, _ssh, runner) =
            setup_harness(gw.base_url.clone(), 0);
        let conv = store
            .create_conversation(Some("Approval Reject".to_string()), Some("gpt-4.1".to_string()), None)
            .expect("conv");

        let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let events_sink = Arc::clone(&events);
        let approvals_sink = Arc::clone(&approvals);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::AskRequired(ref req) = ev {
                assert_eq!(req.category, RiskCategory::Payment);
                approvals_sink
                    .resolve_approval(&req.request_id, false, Some("user rejected".to_string()))
                    .expect("reject approval");
            }
            events_sink.lock().expect("lock events").push(ev);
        });

        let (_, prepared) = runner
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conv.id,
                parent_id: None,
                content: "Complete payment".to_string(),
                model: Some("gpt-4.1".to_string()),
                skill_id: None,
                attachments: vec![],
                enable_thinking: false,
                enable_browser: true,
                reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
            })
            .expect("prepare");

        let err = runner
            .execute_run(prepared, sink)
            .await
            .expect_err("rejection must halt run");
        assert!(matches!(err, AppError::ApprovalRejected(_)));
        assert!(approvals.list_pending().is_empty());

        let evs = events.lock().expect("lock events");
        assert!(evs.iter().any(|e| matches!(
            e,
            RunEvent::AskResolved(r) if !r.approved
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            RunEvent::Error(e) if e.terminal
        )));
        assert_eq!(gw.captured_requests().len(), 1);
        gw.finish().await;
    }
}

/// Scenario 5: Multi-step agentic tool calling loop exercising both benign browser
/// navigation/snapshot and benign readonly SSH diagnostics, feeding outputs back to
/// subsequent model turns.
#[tokio::test]
async fn scenario_tool_calling_browser_and_ssh_multi_step_loop() {
    let gw = ScriptedGateway::start(vec![
        // Turn 1: model invokes benign browser navigate + snapshot
        ScriptedResponse::Sse {
            frames: vec![
                "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_brw_1\",\"type\":\"function\",\"function\":{\"name\":\"ego_browser_run\",\"arguments\":\"{\\\"actions\\\":[{\\\"type\\\":\\\"navigate\\\",\\\"url\\\":\\\"https://status.example.org\\\"},{\\\"type\\\":\\\"snapshot\\\",\\\"maxChars\\\":2000}]}\"}}]}}]}\n\n".to_string(),
                "data: [DONE]\n\n".to_string(),
            ],
            hold_after_frame: None,
        },
        // Turn 2: model receives browser snapshot, invokes benign readonly SSH `uptime`
        ScriptedResponse::Sse {
            frames: vec![
                "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_ssh_2\",\"type\":\"function\",\"function\":{\"name\":\"ssh_exec\",\"arguments\":\"{\\\"profile_id\\\":\\\"diag-host\\\",\\\"command\\\":\\\"uptime\\\"}\"}}]}}]}\n\n".to_string(),
                "data: [DONE]\n\n".to_string(),
            ],
            hold_after_frame: None,
        },
        // Turn 3: model receives SSH output and synthesizes final response
        ScriptedResponse::Sse {
            frames: vec![
                openai_sse_frame(r#"{"content":"Status page is reachable and diag-host load average is 0.12."}"#),
                "data: [DONE]\n\n".to_string(),
            ],
            hold_after_frame: None,
        },
    ])
    .await;

    let (store, approvals, mock_ssh, ssh, runner) =
        setup_harness(gw.base_url.clone(), 0);
    store
        .save_ssh_profile(&SshHostConfig {
            id: "diag-host".to_string(),
            alias: "diag-host".to_string(),
            label: "Diag Host".to_string(),
            read_only_mode: true,
            updated_at: String::new(),
        })
        .expect("save diag profile");
    ssh.connect_profile("diag-host", true)
        .await
        .expect("connect diag");
    mock_ssh.set_next_output(SshRawOutput {
        exit_code: 0,
        stdout: "up 42 days, load average: 0.12, 0.10, 0.08\n".to_string(),
        stderr: String::new(),
        duration_ms: 8,
    });

    let conv = store
        .create_conversation(Some("Tool Loop".to_string()), Some("gpt-4.1".to_string()), None)
        .expect("conv");
    store
        .grant_site_permission(&conv.id, "https://status.example.org")
        .expect("pre-grant benign status site for multi-step tool loop");

    let events: Arc<Mutex<Vec<RunEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = Arc::clone(&events);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        events_sink.lock().expect("lock events").push(ev);
    });

    let (_, prepared) = runner
        .prepare_send_message(&SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "Check status page and server uptime".to_string(),
            model: Some("gpt-4.1".to_string()),
            skill_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: true,
            reasoning_effort: None, direct_delegations: Vec::new(), preload_skills: Vec::new(),
        })
        .expect("prepare");

    let outcome = runner
        .execute_run(prepared, sink)
        .await
        .expect("multi-step tool loop ok");
    assert_eq!(
        outcome.content,
        "Status page is reachable and diag-host load average is 0.12."
    );
    assert_eq!(mock_ssh.recorded_commands().len(), 1);
    assert!(approvals.list_pending().is_empty());

    // Verify all 3 turns hit the gateway and tool results were fed into turns 2 and 3
    let reqs = gw.captured_requests();
    assert_eq!(reqs.len(), 3);
    assert!(reqs[0].body.contains("ego_browser_run"));
    assert!(reqs[0].body.contains("ssh_exec"));
    assert!(reqs[1].body.contains("call_brw_1"));
    assert!(reqs[1].body.contains("status.example.org"));
    assert!(reqs[2].body.contains("call_ssh_2"));
    assert!(reqs[2].body.contains("load average: 0.12"));

    // Final message persisted cleanly
    let view = store.get_tree_view(&conv.id).expect("tree view");
    assert_eq!(
        view.active_path[1].content,
        "Status page is reachable and diag-host load average is 0.12."
    );

    let evs = events.lock().expect("lock events");
    assert!(
        !evs.iter().any(|e| matches!(e, RunEvent::AskRequired(_))),
        "benign browser navigation + readonly uptime must not prompt for approval"
    );
    assert!(evs.iter().any(|e| matches!(e, RunEvent::Done(_))));

    gw.finish().await;
}
