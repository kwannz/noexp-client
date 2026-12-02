use std::sync::{Arc, Mutex};

use kernel::{AppError, EventSink, RetryMessageRequest, RiskCategory, RunEvent, RunPhase, Store};
use store::SqliteStore;
use tokio::net::TcpListener;

use crate::tests::{message_request, responses};

#[tokio::test]
async fn responses_recovery_multiturn_context_and_retry_survive_sqlite_reopen() {
    use serde_json::json;

    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback listener");
    let address = listener.local_addr().expect("address");
    let gateway = tokio::spawn(async move {
        responses::serve(
            &listener,
            "500 Internal Server Error",
            "application/json",
            r#"{"error":{"message":"transient overload"}}"#,
        )
        .await;
        let reasoning = json!({"type":"response.reasoning_summary_text.delta",
            "output_index":0, "summary_index":0, "delta":"Owner and borrower"});
        let answer =
            responses::completed("resp_original", responses::message("Original explanation."));
        let request = responses::serve(
            &listener,
            "200 OK",
            "text/event-stream",
            &format!("data: {reasoning}\n\n{answer}"),
        )
        .await;
        assert_eq!(request.body["model"], kernel::DEFAULT_MODEL_ID);
        assert!(request.has_bearer);
        let title = responses::completed(
            "resp_title",
            responses::message(r#"{"title":"Ownership overview","needs_refinement":false}"#),
        );
        let auxiliary = responses::serve(&listener, "200 OK", "text/event-stream", &title).await;
        assert!(auxiliary.body["instructions"]
            .as_str()
            .expect("title instruction")
            .contains("GENERATE CONVERSATION TITLE"));
        assert!(auxiliary.body["input"]
            .to_string()
            .contains("Original explanation."));
        let followup =
            responses::completed("resp_followup", responses::message("Concise summary."));
        let turn_two = responses::serve(&listener, "200 OK", "text/event-stream", &followup).await;
        let history = turn_two.body["input"].as_array().expect("Responses input");
        assert!(history.iter().any(|item| item["role"] == "assistant"
            && item["content"]
                .to_string()
                .contains("Original explanation.")));
        assert!(history.iter().any(|item| item["role"] == "user"
            && item["content"]
                .to_string()
                .contains("Summarize that answer.")));
        let revised = responses::completed("resp_retry", responses::message("Second explanation."));
        let retry = responses::serve(&listener, "200 OK", "text/event-stream", &revised).await;
        assert_eq!(retry.body["model"], kernel::DEFAULT_MODEL_ID);
        assert_eq!(retry.body["reasoning"]["effort"], "xhigh");
        let retry_input = retry.body["input"].to_string();
        assert!(retry_input.contains("Explain ownership."));
        assert!(!retry_input.contains("Summarize that answer."));
    });

    let (directory, store, runner) = super::setup_runner_with_gateway(address, 1, 0.0);
    let chat = store
        .create_conversation(Some("New Chat".into()), None, None)
        .expect("create chat");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let captured = seen.clone();
    let title_ready = Arc::new(tokio::sync::Notify::new());
    let completed_title = title_ready.clone();
    let sink: Arc<dyn EventSink> = Arc::new(move |event| {
        if let RunEvent::ConversationTitleUpdated(ref title) = event {
            assert_eq!(title.title, "Ownership overview");
            completed_title.notify_one();
        }
        captured.lock().expect("events").push(event);
    });
    let mut first = message_request(&chat.id, "Explain ownership.");
    first.enable_thinking = true;
    let (original, prepared) = runner
        .prepare_send_message(&first)
        .expect("prepare original");
    assert_eq!(
        store
            .get_conversation(&chat.id)
            .expect("initial title")
            .title,
        "Explain ownership."
    );
    let out = runner
        .execute_run(prepared, sink.clone())
        .await
        .expect("retry transient failure");
    assert_eq!(out.content, "Original explanation.");
    assert_eq!(out.reasoning.as_deref(), Some("Owner and borrower"));
    tokio::time::timeout(std::time::Duration::from_secs(5), title_ready.notified())
        .await
        .expect("title refinement finished before next foreground turn");
    let (_, followup) = runner
        .prepare_send_message(&message_request(&chat.id, "Summarize that answer."))
        .expect("prepare followup");
    assert_eq!(
        runner
            .execute_run(followup, sink.clone())
            .await
            .expect("followup")
            .content,
        "Concise summary."
    );
    let (sibling, prepared) = runner
        .prepare_retry_message(&RetryMessageRequest {
            conversation_id: chat.id.clone(),
            target_assistant_id: original.assistant_message_id.clone(),
            model: kernel::DEFAULT_MODEL_ID.into(),
            enable_thinking: true,
            enable_browser: false,
            reasoning_effort: Some(kernel::ReasoningEffort::XHigh),
        })
        .expect("prepare sibling");
    assert_eq!(
        runner
            .execute_run(prepared, sink)
            .await
            .expect("retry branch")
            .content,
        "Second explanation."
    );
    let user = original.user_message_id.expect("original user node");
    let branched = store.get_tree_view(&chat.id).expect("branched tree");
    assert_eq!(branched.nodes[&user].children_ids.len(), 2);
    assert_eq!(
        branched.nodes[&user].active_child_id.as_deref(),
        Some(sibling.assistant_message_id.as_str())
    );
    store
        .switch_branch(&chat.id, &user, &original.assistant_message_id)
        .expect("restore original");
    gateway.await.expect("real gateway requests");
    let events = seen.lock().expect("events");
    assert!(events.iter().any(|event| matches!(event, RunEvent::Error(err) if err.retry_attempt == Some(1) && !err.terminal)));
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, RunEvent::Done(_)))
            .count(),
        3
    );
    drop(runner);
    drop(store);

    let reopened = SqliteStore::open_with_secret_mode(
        directory.path().join("core.db"),
        store::SecretBackendMode::File,
    )
    .expect("reopen the same SQLite database");
    let view = reopened
        .get_tree_view(&chat.id)
        .expect("persisted original branch");
    assert_eq!(view.conversation.title, "Ownership overview");
    assert_eq!(view.active_path.len(), 4);
    assert_eq!(view.active_path[1].content, "Original explanation.");
    assert_eq!(view.active_path[3].content, "Concise summary.");
    assert_eq!(
        view.nodes[&sibling.assistant_message_id].content,
        "Second explanation."
    );
}

#[cfg(unix)]
use crate::tests::{local_sshd, tool_call, tool_output};

#[cfg(unix)]
fn shell_path(path: &std::path::Path) -> String {
    format!(
        "'{}'",
        path.to_str()
            .expect("temporary path")
            .replace('\'', "'\\''")
    )
}

#[cfg(unix)]
#[tokio::test]
async fn ssh_approval_controls_real_loopback_write_and_stores_the_full_output() {
    use serde_json::{json, Value};

    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback gateway");
    let (dir, store, mut runner) =
        super::setup_runner_with_gateway(listener.local_addr().expect("address"), 0, 0.0);
    let sshd = local_sshd::LocalSshd::start(dir.path());
    let host = sshd.host();
    store
        .save_ssh_profile(&host)
        .expect("temporary SSH profile");
    runner.ssh = Arc::new(crate::tools::SshManager::new(
        store.clone(),
        Arc::new(sshd.executor()),
    ));
    runner
        .ssh
        .connect_profile(&host.id, true)
        .await
        .expect("connect test-owned OpenSSH");
    let fixture = dir.path().join("output");
    let large = format!(
        "{}END-OF-SSH-FIXTURE\n",
        "measured SSH output\n".repeat(450)
    );
    std::fs::write(&fixture, &large).expect("prepare oversized output");
    for approved in [false, true] {
        let chat = store
            .create_conversation(Some(format!("SSH approval {approved}")), None, None)
            .expect("separate approval scope");
        let marker = dir.path().join(format!("approved-{approved}"));
        let command = format!(
            "printf '%s\\n' approved > {} && cat {}",
            shell_path(&marker),
            shell_path(&fixture)
        );
        let call = tool_call(
            "call_ssh",
            "ssh_exec",
            json!({"profile_id":host.id, "command":command}),
        );
        let approvals = runner.approvals.clone();
        let events = Arc::new(Mutex::new(Vec::new()));
        let captured = events.clone();
        let sink: Arc<dyn EventSink> = Arc::new(move |event| {
            if let RunEvent::AskRequired(ref ask) = event {
                assert_eq!(ask.category, RiskCategory::HighRiskSsh);
                assert_eq!(
                    ask.rule_id.as_deref(),
                    Some("default_ssh_readonly_redirection")
                );
                approvals
                    .resolve_approval(&ask.request_id, approved, None)
                    .expect("explicit decision");
            }
            captured.lock().expect("events").push(event);
        });
        let flow = async {
            let (_, work) = runner
                .prepare_send_message(&message_request(&chat.id, "Run the local SSH fixture."))
                .expect("prepare SSH run");
            runner.execute_run(work, sink).await
        };
        let peer = async {
            let first = responses::serve(&listener, "200 OK", "text/event-stream", &call).await;
            assert!(first.body["tools"]
                .as_array()
                .expect("advertised tools")
                .iter()
                .any(|tool| tool["name"] == "ssh_exec"));
            if approved {
                let response =
                    responses::completed("resp_done", responses::message("Read the local file."));
                let second =
                    responses::serve(&listener, "200 OK", "text/event-stream", &response).await;
                let preview = tool_output(&second, "call_ssh");
                let (_, hint) = preview
                    .split_once(r#"call fetch_ref(""#)
                    .expect("offloaded tool result offers its reference");
                let (reference, _) = hint.split_once(r#"")"#).expect("complete reference hint");
                let stored = store
                    .get_stored_output_for_conversation(&chat.id, reference)
                    .expect("the model's reference resolves for this conversation");
                let output: Value =
                    serde_json::from_str(&stored.content).expect("complete SSH result");
                assert_eq!(output["exitCode"], 0);
                assert!(output["stdout"]
                    .as_str()
                    .expect("inline preview")
                    .contains("measured SSH output"));
                Some(
                    output["storedOutputId"]
                        .as_str()
                        .expect("offloaded reference")
                        .to_owned(),
                )
            } else {
                None
            }
        };
        let (result, stored) = tokio::time::timeout(std::time::Duration::from_secs(12), async {
            tokio::join!(flow, peer)
        })
        .await
        .expect("bounded SSH tool run");
        let observed = events.lock().expect("events");
        assert_eq!(
            observed
                .iter()
                .filter(|event| matches!(event, RunEvent::AskRequired(_)))
                .count(),
            1
        );
        assert!(observed
            .iter()
            .any(|event| matches!(event, RunEvent::AskResolved(ask) if ask.approved == approved)));
        assert!(observed.iter().any(|event| matches!(event, RunEvent::Phase(phase) if phase.phase == RunPhase::AwaitingApproval)));
        assert!(runner.approvals.list_pending().is_empty());
        if let Some(reference) = stored {
            assert_eq!(
                result.expect("approved run").content,
                "Read the local file."
            );
            assert_eq!(
                std::fs::read_to_string(marker).expect("SSH created the marker"),
                "approved\n"
            );
            let saved = store
                .get_stored_output_for_conversation(&chat.id, &reference)
                .expect("SQLite output");
            assert!(saved.content.ends_with(&large));
            assert!(observed
                .iter()
                .any(|event| matches!(event, RunEvent::Done(_))));
        } else {
            assert!(matches!(result, Err(AppError::ApprovalRejected(_))));
            assert!(!marker.exists());
            assert_eq!(
                store
                    .count_stored_outputs_for_conversation(&chat.id)
                    .expect("denied output count"),
                0
            );
            assert!(observed
                .iter()
                .any(|event| matches!(event, RunEvent::Error(error) if error.terminal)));
        }
    }
}

#[tokio::test]
async fn payment_denial_ends_at_the_guard_before_the_unavailable_browser_driver() {
    use crate::tools::browser_ssh::review::run_guarded_browser_actions;
    use kernel::BrowserAction;

    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback address");
    let (_dir, store, runner) =
        super::setup_runner_with_gateway(listener.local_addr().expect("address"), 0, 0.0);
    let chat = store
        .create_conversation(None, None, None)
        .expect("isolated conversation");
    let space = runner
        .browser
        .allocate_space(Some(chat.id.clone()))
        .await
        .expect("fresh logical space");
    let (_cancel_tx, mut cancel) = tokio::sync::watch::channel(false);
    let actions = [BrowserAction::Click {
        selector: "#pay-now-checkout".into(),
    }];
    for approved in [false, true] {
        let gate = runner.approvals.clone();
        let decisions = Arc::new(Mutex::new(Vec::new()));
        let seen = decisions.clone();
        let sink = move |event: RunEvent| {
            if let RunEvent::AskRequired(ask) = event {
                assert_eq!(ask.category, RiskCategory::Payment);
                gate.resolve_approval(&ask.request_id, approved, None)
                    .expect("payment decision");
            } else if let RunEvent::AskResolved(result) = event {
                seen.lock()
                    .expect("resolved decisions")
                    .push(result.approved);
            }
        };
        let err = run_guarded_browser_actions(
            store.as_ref(),
            runner.browser.as_ref(),
            &runner.approvals,
            "test-run",
            &chat.id,
            "test-message",
            &space.space_id,
            Some("about:blank"),
            None,
            &actions,
            false,
            true,
            &mut cancel,
            &sink,
        )
        .await
        .expect_err("no browser in this fixture");
        if approved {
            assert_eq!(
                err.code(),
                "BRW-001",
                "approved payment reaches the missing browser driver: {err}"
            );
            assert!(err.detail().contains("does not exist"), "{err}");
        } else {
            assert!(matches!(err, AppError::ApprovalRejected(_)));
        }
        assert_eq!(*decisions.lock().expect("decisions"), [approved]);
        assert!(runner.approvals.list_pending().is_empty());
    }
}

// Requires an explicitly selected test-owned, non-default browser profile. The actual gateway peer
// observes the result of the browser navigation before requesting a command from our local sshd.
#[cfg(unix)]
#[tokio::test]
#[ignore = "manual browser acceptance requires EGO_BROWSER_BIN and dedicated NOEXP_EGO_CONTRACT_PROFILE"]
async fn dedicated_browser_navigation_and_local_ssh_feed_a_single_responses_run() {
    use drivers::{EgoLiteConfig, EgoLiteDriver};
    use kernel::BrowserDriver;
    use serde_json::json;

    let binary = std::env::var_os("EGO_BROWSER_BIN").expect("explicit ego-browser binary");
    let profile = std::env::var("NOEXP_EGO_CONTRACT_PROFILE").expect("dedicated browser profile");
    let browser = Arc::new(EgoLiteDriver::new(EgoLiteConfig {
        binary_path: Some(binary.into()),
        ..EgoLiteConfig::test_isolated()
    }));
    let profiles = browser
        .list_profiles()
        .await
        .expect("query explicit browser service");
    let dedicated = profiles
        .iter()
        .find(|item| {
            item.name == "noexp-contract"
                && !item.is_default
                && (item.id == profile || item.name == profile)
        })
        .expect("non-default noexp-contract profile");

    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback gateway");
    let (dir, store, mut runner) =
        super::setup_runner_with_gateway(listener.local_addr().expect("bound address"), 0, 0.0);
    let sshd = local_sshd::LocalSshd::start(dir.path());
    let host = sshd.host();
    store
        .save_ssh_profile(&host)
        .expect("temporary SSH profile");
    runner.ssh = Arc::new(crate::tools::SshManager::new(
        store.clone(),
        Arc::new(sshd.executor()),
    ));
    runner
        .ssh
        .connect_profile(&host.id, true)
        .await
        .expect("temporary SSH connection");
    runner.browser = browser.clone();
    let chat = store
        .create_conversation(Some("Browser and local SSH".into()), None, None)
        .expect("manual isolated run");
    let space = browser
        .allocate_space_with_profile(Some(chat.id.clone()), Some(dedicated.id.clone()))
        .await
        .expect("allocate dedicated space");
    store
        .update_conversation_browser_state(
            &chat.id,
            Some(Some(&dedicated.id)),
            None,
            Some(Some(&space.space_id)),
        )
        .expect("attach dedicated browser profile and space");
    store
        .grant_site_permission(&chat.id, "https://example.com")
        .expect("grant the named public reading fixture");
    let mut send = message_request(
        &chat.id,
        "Read the example page and confirm the local SSH marker.",
    );
    send.enable_browser = true;
    let (_, prepared) = runner
        .prepare_send_message(&send)
        .expect("prepare browser & SSH run");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let captured = seen.clone();
    let sink: Arc<dyn EventSink> =
        Arc::new(move |event| captured.lock().expect("events").push(event));

    let mut peer = tokio::spawn(async move {
        let browse = tool_call(
            "call_page",
            "ego_browser_run",
            json!({"actions":[
                {"type":"navigate","url":"https://example.com"},{"type":"snapshot","max_chars":2400}
            ]}),
        );
        let initial = responses::serve(&listener, "200 OK", "text/event-stream", &browse).await;
        for name in ["ego_browser_run", "ssh_exec"] {
            assert!(initial.body["tools"]
                .as_array()
                .expect("tools")
                .iter()
                .any(|t| t["name"] == name));
        }
        let ssh = tool_call(
            "call_mark",
            "ssh_exec",
            json!({
                "profile_id":host.id, "command":"printf '%s' noexp-loopback-inspected"
            }),
        );
        let with_page = responses::serve(&listener, "200 OK", "text/event-stream", &ssh).await;
        assert!(tool_output(&with_page, "call_page").contains("Example Domain"));
        let done = responses::completed(
            "resp_done",
            responses::message("The page and SSH marker were read."),
        );
        let with_ssh = responses::serve(&listener, "200 OK", "text/event-stream", &done).await;
        assert!(tool_output(&with_ssh, "call_mark").contains("noexp-loopback-inspected"));
    });
    let result = tokio::time::timeout(std::time::Duration::from_secs(60), async {
        tokio::join!(runner.execute_run(prepared, sink), &mut peer)
    })
    .await;
    if result.is_err() {
        peer.abort();
        let _ = peer.await;
    }
    browser
        .release_space(&space.space_id)
        .await
        .expect("release this test-owned space");
    let (result, observation) = result.expect("bounded manual acceptance");
    observation.expect("real browser and SSH tool outputs");
    assert_eq!(
        result.expect("actual browser and SSH run").content,
        "The page and SSH marker were read."
    );
    assert_eq!(
        store
            .get_active_path(&chat.id)
            .expect("persisted final answer")
            .last()
            .expect("assistant")
            .content,
        "The page and SSH marker were read."
    );
    assert!(!seen
        .lock()
        .expect("events")
        .iter()
        .any(|e| matches!(e, RunEvent::AskRequired(_))));
}
