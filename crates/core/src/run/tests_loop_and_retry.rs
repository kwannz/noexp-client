use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kernel::{AppError, Conversation, EventSink, RunEvent, RunPhase};
use serde_json::{json, Value};
use store::SqliteStore;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;

use crate::run::RunEngine;
use crate::tests::{message_request, responses, setup_runner_with_gateway, tool_output};

struct LocalRun {
    dir: tempfile::TempDir,
    store: Arc<SqliteStore>,
    runner: RunEngine,
    chat: Conversation,
    listener: TcpListener,
}

impl LocalRun {
    async fn open(retries: u32) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("loopback gateway");
        let (dir, store, runner) =
            setup_runner_with_gateway(listener.local_addr().expect("address"), retries, 0.0);
        let host = drivers::LocalWorkspaceHost::with_data_dir(dir.path().join("workspace-driver"));
        let runner = runner
            .with_workspace_host(Arc::new(host))
            .with_data_dir(dir.path().to_owned())
            .with_retry_base_backoff(Duration::from_millis(5));
        let ws = dir.path().join("workspace");
        std::fs::create_dir(&ws).expect("isolated workspace");
        std::fs::write(ws.join("marker.txt"), "REAL-WORKSPACE-MARKER").expect("real document");
        let new_chat = store
            .create_conversation(Some("Run lifecycle test".into()), None, None)
            .expect("chat");
        let chat = store
            .update_conversation_workspace(
                &new_chat.id,
                ws.canonicalize().expect("bound root").to_str(),
                None,
                None,
            )
            .expect("bind real directory");
        Self {
            dir,
            store,
            runner,
            chat,
            listener,
        }
    }
}

fn with_tool(id: &str, name: &str, args: Value, text: &str) -> String {
    let mut output = Vec::new();
    if !text.is_empty() {
        output.extend(
            responses::message(text)
                .as_array()
                .expect("message item")
                .iter()
                .cloned(),
        );
    }
    output.push(
        json!({"type":"function_call","id":format!("fc_{id}"),"call_id":id,"name":name,
        "arguments":args.to_string(),"status":"completed"}),
    );
    responses::completed("resp_tool", Value::Array(output))
}

#[tokio::test]
async fn terminal_panic_recovery_keeps_the_last_completed_turn_and_records_one_failure() {
    for completed_turn in [false, true] {
        let LocalRun {
            dir: _dir,
            store,
            runner,
            chat,
            listener,
        } = LocalRun::open(0).await;
        let peer = tokio::spawn(async move {
            if completed_turn {
                let first = with_tool(
                    "call_read",
                    "workspace_read_file",
                    json!({"path":"marker.txt"}),
                    "Turn 1 verified output.",
                );
                responses::serve(&listener, "200 OK", "text/event-stream", &first).await;
            }
            let wire = "data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"content_index\":0,\"delta\":\"fault-point\"}\n\n";
            let request = responses::serve(&listener, "200 OK", "text/event-stream", wire).await;
            if completed_turn {
                assert!(tool_output(&request, "call_read").contains("REAL-WORKSPACE-MARKER"));
            }
        });
        let events = Arc::new(Mutex::new(Vec::new()));
        let captured = events.clone();
        let sink: Arc<dyn EventSink> = Arc::new(move |event| {
            if matches!(&event, RunEvent::Delta(d) if d.delta == "fault-point") {
                panic!("subscriber failed on an actual gateway delta");
            }
            captured.lock().expect("events").push(event);
        });
        let (started, work) = runner
            .prepare_send_message(&message_request(&chat.id, "Read data."))
            .expect("prepare");
        let err = runner
            .execute_run(work, sink)
            .await
            .expect_err("catch subscriber panic");
        assert!(matches!(err, AppError::Bug { ref code, .. } if code == "RUN-900"));
        peer.await.expect("real upstream");
        let events = events.lock().expect("recorded events");
        let phases: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                RunEvent::Phase(p)
                    if matches!(
                        p.phase,
                        RunPhase::Completed | RunPhase::Cancelled | RunPhase::Failed
                    ) =>
                {
                    Some(p.phase)
                }
                _ => None,
            })
            .collect();
        assert_eq!(phases, [RunPhase::Failed]);
        let terminal_errors: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                RunEvent::Error(error) if error.terminal => Some(error.error_code.as_deref()),
                _ => None,
            })
            .collect();
        assert_eq!(terminal_errors, [Some("RUN-900")]);
        let traces = store
            .list_run_trace(Some(&started.run_id), None, 200)
            .expect("panic traces");
        assert!(traces.iter().any(
            |t| t.event == "run_panic_recovered" && t.error_code.as_deref() == Some("RUN-900")
        ));
        if completed_turn {
            let saved = store
                .get_message_node(&started.assistant_message_id)
                .expect("persisted prior turn");
            assert_eq!(saved.content, "Turn 1 verified output.");
        }
    }
}

#[tokio::test]
async fn declined_tool_persists_delivered_text_and_reasoning_without_creating_the_file() {
    let LocalRun {
        dir,
        store,
        runner,
        chat,
        listener,
    } = LocalRun::open(0).await;
    let peer = tokio::spawn(async move {
        let call = with_tool(
            "call_write",
            "workspace_write_file",
            json!({"path":"declined.txt","content":"declined write"}),
            "Verified the draft before writing.",
        );
        let reasoning = json!({"type":"response.reasoning_summary_text.delta",
            "output_index":1,"summary_index":0,"delta":"Needs approval."});
        responses::serve(
            &listener,
            "200 OK",
            "text/event-stream",
            &format!("data: {reasoning}\n\n{call}"),
        )
        .await;
    });
    let approvals = runner.approvals.clone();
    let resolved = Arc::new(Mutex::new(Vec::new()));
    let answers = resolved.clone();
    let sink: Arc<dyn EventSink> = Arc::new(move |event| match event {
        RunEvent::AskRequired(ask) => {
            assert!(ask
                .actions_preview
                .iter()
                .any(|action| action.contains("declined.txt")));
            approvals
                .resolve_approval(&ask.request_id, false, None)
                .expect("decline exactly this write");
        }
        RunEvent::AskResolved(ask) => answers.lock().expect("resolutions").push(ask.approved),
        _ => {}
    });
    let (started, work) = runner
        .prepare_send_message(&message_request(&chat.id, "Write the approved draft."))
        .expect("prepare");
    let err = runner
        .execute_run(work, sink)
        .await
        .expect_err("approval rejection");
    assert!(matches!(err, AppError::ApprovalRejected(_)));
    peer.await.expect("upstream");
    let saved = store
        .get_message_node(&started.assistant_message_id)
        .expect("stored partial");
    assert_eq!(saved.content, "Verified the draft before writing.");
    assert_eq!(saved.reasoning.as_deref(), Some("Needs approval."));
    assert_eq!(*resolved.lock().expect("decisions"), [false]);
    assert!(!dir.path().join("workspace/declined.txt").exists());
}

#[tokio::test]
async fn cancellation_interrupts_a_real_five_second_retry_after() {
    let LocalRun {
        dir: _dir,
        store,
        runner,
        chat,
        listener,
    } = LocalRun::open(1).await;
    let peer = tokio::spawn(async move {
        let (mut socket, _) = responses::accept(&listener).await;
        socket.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 5\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await.expect("real Retry-After header");
        drop(socket);
        assert!(
            tokio::time::timeout(Duration::from_millis(200), listener.accept())
                .await
                .is_err(),
            "no new connection during the cancelled backoff"
        );
    });
    let sleeping = Arc::new(tokio::sync::Notify::new());
    let started_backoff = sleeping.clone();
    let events = Arc::new(Mutex::new(Vec::new()));
    let captured = events.clone();
    let sink: Arc<dyn EventSink> = Arc::new(move |event| {
        if matches!(&event, RunEvent::Phase(p) if p.phase == RunPhase::SelfHealing) {
            started_backoff.notify_one();
        }
        captured.lock().expect("events").push(event);
    });
    let (started, work) = runner
        .prepare_send_message(&message_request(&chat.id, "Stop during the retry delay."))
        .expect("prepare");
    let cancel = async {
        sleeping.notified().await;
        tokio::time::sleep(Duration::from_millis(40)).await;
        let at = Instant::now();
        assert!(runner.cancel_run(&started.run_id));
        at
    };
    let (result, cancelled_at) = tokio::time::timeout(Duration::from_secs(2), async {
        tokio::join!(runner.execute_run(work, sink), cancel)
    })
    .await
    .expect("cancel reached the waiting run");
    assert!(result.expect("orderly cancellation").cancelled);
    assert!(cancelled_at.elapsed() < Duration::from_millis(600));
    let trace = store
        .list_run_trace(Some(&started.run_id), None, 100)
        .expect("retry trace");
    assert!(trace
        .iter()
        .any(|e| e.event == "attempt_retry" && e.summary.contains("5000ms")));
    assert!(events
        .lock()
        .expect("events")
        .iter()
        .any(|e| matches!(e, RunEvent::Phase(p) if p.phase == RunPhase::Cancelled)));
    peer.await.expect("single request");
}

#[tokio::test]
async fn second_turn_before_and_after_gateway_acceptance_preserves_the_correct_output() {
    for accepted in [false, true] {
        let LocalRun {
            dir: _dir,
            store,
            runner,
            chat,
            listener,
        } = LocalRun::open(1).await;
        let peer = tokio::spawn(async move {
            let first = with_tool(
                "call_read",
                "workspace_read_file",
                json!({"path":"marker.txt"}),
                "Turn 1 done. ",
            );
            responses::serve(&listener, "200 OK", "text/event-stream", &first).await;
            let error = json!({"type":"error","status":503,"error":{"code":"server_error","message":"upstream unavailable"}});
            let failed = if accepted {
                let partial = json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"Retained partial."});
                let events = format!("data: {partial}\n\ndata: {error}\n\n");
                responses::serve(&listener, "200 OK", "text/event-stream", &events).await
            } else {
                responses::serve(
                    &listener,
                    "503 Service Unavailable",
                    "application/json",
                    r#"{"error":{"message":"upstream unavailable"}}"#,
                )
                .await
            };
            assert!(tool_output(&failed, "call_read").contains("REAL-WORKSPACE-MARKER"));
            if accepted {
                assert!(
                    tokio::time::timeout(Duration::from_millis(200), listener.accept())
                        .await
                        .is_err(),
                    "an accepted turn cannot be replayed automatically"
                );
            } else {
                let final_reply =
                    responses::completed("resp_ok", responses::message("Turn 2 final answer."));
                let retry =
                    responses::serve(&listener, "200 OK", "text/event-stream", &final_reply).await;
                assert_eq!(failed.body["input"], retry.body["input"]);
            }
        });
        let events = Arc::new(Mutex::new(Vec::new()));
        let captured = events.clone();
        let (started, work) = runner
            .prepare_send_message(&message_request(&chat.id, "Read the marker then report."))
            .expect("prepare");
        let out = runner
            .execute_run(
                work,
                Arc::new(move |e| captured.lock().expect("events").push(e)),
            )
            .await;
        peer.await.expect("real retry boundary");
        let events = events.lock().expect("events");
        let resets: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                RunEvent::AttemptReset(p) => Some((p.turn, p.attempt)),
                _ => None,
            })
            .collect();
        let saved = store
            .get_message_node(&started.assistant_message_id)
            .expect("stored result");
        if accepted {
            assert!(out.is_err());
            assert!(resets.is_empty());
            assert_eq!(saved.content, "Turn 1 done. Retained partial.");
        } else {
            assert_eq!(resets, [(2, 1)]);
            assert_eq!(
                out.expect("recovered").content,
                "Turn 1 done. Turn 2 final answer."
            );
            assert_eq!(saved.content, "Turn 1 done. Turn 2 final answer.");
            let trace = store
                .list_run_trace(Some(&started.run_id), None, 200)
                .expect("chronological trace");
            assert!(trace.windows(2).all(|pair| pair[0].seq < pair[1].seq));
            for phase in [
                "compiling_prompt",
                "streaming",
                "executing_tool",
                "self_healing",
                "completed",
            ] {
                assert!(
                    trace.iter().any(|record| record.phase == phase),
                    "missing {phase}"
                );
            }
            assert_eq!(
                trace.last().expect("last recorded phase").phase,
                "completed"
            );
        }
    }
}

#[tokio::test]
async fn actual_repeated_tool_results_conclude_with_a_tool_less_wrap_up() {
    let LocalRun {
        dir: _dir,
        store,
        runner,
        chat,
        listener,
    } = LocalRun::open(0).await;
    let peer = tokio::spawn(async move {
        for (index, text) in ["Initial check complete. ", "", ""].into_iter().enumerate() {
            let call = with_tool(
                &format!("read_{index}"),
                "workspace_read_file",
                json!({"path":"marker.txt"}),
                text,
            );
            let req = responses::serve(&listener, "200 OK", "text/event-stream", &call).await;
            if index > 0 {
                assert!(tool_output(&req, &format!("read_{}", index - 1))
                    .contains("REAL-WORKSPACE-MARKER"));
            }
        }
        let wrap = responses::completed(
            "resp_wrap",
            responses::message("Limit reached: summarized findings so far."),
        );
        let request = responses::serve(&listener, "200 OK", "text/event-stream", &wrap).await;
        assert!(request
            .body
            .get("tools")
            .is_none_or(|tools| tools.as_array().expect("tool array").is_empty()));
        assert!(request.body["input"]
            .to_string()
            .contains("REAL-WORKSPACE-MARKER"));
    });
    let (started, work) = runner
        .prepare_send_message(&message_request(&chat.id, "Read the marker repeatedly."))
        .expect("prepare");
    let outcome = runner
        .execute_run(work, Arc::new(|_: RunEvent| {}))
        .await
        .expect("loop limit wrap-up");
    peer.await.expect("actual tool-less request");
    assert!(outcome.content.contains("Initial check complete."));
    assert!(outcome
        .content
        .contains("Limit reached: summarized findings so far."));
    assert_eq!(
        store
            .get_message_node(&started.assistant_message_id)
            .expect("saved")
            .content,
        outcome.content
    );
    assert!(store
        .list_run_trace(Some(&started.run_id), None, 200)
        .expect("trace")
        .iter()
        .any(|entry| entry.event == "loop_limit_wrap_up"));
}
