//! CTX-UX-01: compacting by hand (`/compact [instructions]` in the Composer and the compact
//! button, one command) follows pi `AgentSession.compact`: the instructions reach the summary
//! prompt as `Additional focus:`, `compaction:start` and `compaction:end` bracket the work, and
//! the end names the outcome — compacted, nothing to compact, cancelled or failed. Every request
//! goes to a local Responses peer over a real socket; the store is a real SQLite file.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kernel::{
    CompactionEndPayload, CompactionOutcome, CompactionReason, EventSink, MessageRole, RunEvent,
    Store,
};
use tokio::net::TcpListener;

use crate::tests::responses;

#[derive(Default)]
struct RecordingSink(Mutex<Vec<RunEvent>>);

impl EventSink for RecordingSink {
    fn emit(&self, event: RunEvent) {
        self.0.lock().expect("record event").push(event);
    }
}

impl RecordingSink {
    fn starts(&self) -> Vec<CompactionReason> {
        self.0
            .lock()
            .expect("events")
            .iter()
            .filter_map(|event| match event {
                RunEvent::CompactionStart(start) => Some(start.reason),
                _ => None,
            })
            .collect()
    }

    fn ends(&self) -> Vec<CompactionEndPayload> {
        self.0
            .lock()
            .expect("events")
            .iter()
            .filter_map(|event| match event {
                RunEvent::CompactionEnd(end) => Some(end.clone()),
                _ => None,
            })
            .collect()
    }
}

fn add(
    store: &store::SqliteStore,
    conv: &str,
    parent: Option<String>,
    role: MessageRole,
    text: &str,
) -> String {
    let model = (role == MessageRole::Assistant).then(|| kernel::DEFAULT_MODEL_ID.to_string());
    store
        .add_message_branch(conv, parent, role, model, text.into(), None, vec![], None)
        .expect("message")
        .id
}

fn three_turns(store: &store::SqliteStore) -> String {
    let conv = store
        .create_conversation(Some("Schema work".into()), None, None)
        .expect("conversation")
        .id;
    let u1 = add(
        store,
        &conv,
        None,
        MessageRole::User,
        &"Design the orders schema with a foreign key to users. ".repeat(20),
    );
    let a1 = add(
        store,
        &conv,
        Some(u1),
        MessageRole::Assistant,
        &"The orders table references users(id) and indexes created_at. ".repeat(20),
    );
    add(store, &conv, Some(a1), MessageRole::User, "Next?");
    conv
}

#[tokio::test]
async fn compact_instructions_reach_the_summary_prompt_between_start_and_end_events() {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback gateway");
    let address = listener.local_addr().expect("gateway address");
    let (requests, peer) = responses::scripted(
        listener,
        vec![responses::completed(
            "resp_summary",
            responses::message("## Goal\n- Orders schema with a users foreign key."),
        )],
    );
    let (_dir, store, runner) = super::setup_runner_with_gateway(address, 1, 10.0);
    let conv = three_turns(&store);
    let before = store.get_token_budget(&conv).expect("budget before");
    let sink = Arc::new(RecordingSink::default());

    let view = runner
        .compact_conversation_with_model(
            &conv,
            Some("  keep the foreign key decisions  "),
            sink.clone(),
        )
        .await
        .expect("manual compaction");
    peer.await.expect("gateway served the summary");

    let requests = requests.lock().expect("requests").clone();
    assert_eq!(requests.len(), 1);
    let prompt = requests[0]["input"][0]["content"][0]["text"]
        .as_str()
        .expect("summary prompt");
    assert!(
        prompt.ends_with("\n\nAdditional focus: keep the foreign key decisions"),
        "pi appends the instructions to the summary prompt: {prompt}"
    );
    assert_eq!(sink.starts(), vec![CompactionReason::Manual]);
    let ends = sink.ends();
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].conversation_id, conv);
    assert_eq!(ends[0].run_id, None);
    assert_eq!(ends[0].reason, CompactionReason::Manual);
    assert_eq!(ends[0].outcome, CompactionOutcome::Compacted);
    assert!(!ends[0].will_retry);
    assert_eq!(
        ends[0].saved_tokens,
        Some(
            before
                .total_context_tokens
                .saturating_sub(view.budget.total_context_tokens)
        )
    );
    assert!(ends[0].saved_tokens.unwrap_or(0) > 0);
    assert_eq!(ends[0].error_code, None);
}

#[tokio::test]
async fn a_conversation_with_nothing_older_reports_nothing_to_compact_without_a_request() {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback gateway");
    let address = listener.local_addr().expect("gateway address");
    let (requests, _peer) = responses::scripted(listener, Vec::new());
    let (_dir, store, runner) = super::setup_runner_with_gateway(address, 1, 10.0);
    let conv = store
        .create_conversation(Some("Fresh".into()), None, None)
        .expect("conversation")
        .id;
    add(&store, &conv, None, MessageRole::User, "Hello");
    let sink = Arc::new(RecordingSink::default());

    let err = runner
        .compact_conversation_with_model(&conv, None, sink.clone())
        .await
        .expect_err("nothing to compact");
    assert_eq!(err.code(), "CTX-026", "{err}");
    assert!(requests.lock().expect("requests").is_empty());
    let ends = sink.ends();
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].outcome, CompactionOutcome::NothingToCompact);
    assert_eq!(ends[0].error_code.as_deref(), Some("CTX-026"));
    assert_eq!(ends[0].saved_tokens, None);
}

#[tokio::test]
async fn a_refused_summary_reports_failed_with_its_code() {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback gateway");
    let address = listener.local_addr().expect("gateway address");
    let (_requests, peer) = responses::scripted(
        listener,
        vec![responses::tool_call("call_x", "workspace_read_file", "{}")],
    );
    let (_dir, store, runner) = super::setup_runner_with_gateway(address, 1, 10.0);
    let conv = three_turns(&store);
    let sink = Arc::new(RecordingSink::default());

    let err = runner
        .compact_conversation_with_model(&conv, None, sink.clone())
        .await
        .expect_err("summary refused");
    peer.await.expect("gateway");
    assert_eq!(err.code(), "CTX-024");
    let ends = sink.ends();
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].outcome, CompactionOutcome::Failed);
    assert_eq!(ends[0].error_code.as_deref(), Some("CTX-024"));
    assert!(ends[0]
        .message
        .as_deref()
        .is_some_and(|m| m.contains("attempted to call a tool")));
    assert!(store
        .list_compaction_segments(&conv)
        .expect("segments")
        .is_empty());
}

#[tokio::test]
async fn cancelling_stops_the_summary_request() {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback gateway");
    let address = listener.local_addr().expect("gateway address");
    let (_dir, store, runner) = super::setup_runner_with_gateway(address, 1, 10.0);
    let runner = Arc::new(runner);
    let conv = three_turns(&store);
    let sink = Arc::new(RecordingSink::default());
    let (task, peer) = hold_manual_compaction_with(&runner, &conv, listener, sink.clone()).await;

    assert!(runner.cancel_compaction(&conv));
    let result = tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("cancel ends the compaction promptly")
        .expect("compaction task");
    let err = result.expect_err("cancelled");
    assert!(matches!(err, kernel::AppError::Cancelled(_)), "{err}");
    peer.abort();

    assert_eq!(sink.starts(), vec![CompactionReason::Manual]);
    let ends = sink.ends();
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].outcome, CompactionOutcome::Cancelled);
    assert_eq!(ends[0].error_code, None);
    assert!(store
        .list_compaction_segments(&conv)
        .expect("segments")
        .is_empty());
    assert!(
        !runner.cancel_compaction(&conv),
        "nothing left to cancel once it ended"
    );
}

/// pi `AgentSession.compact` runs `await this.abort()` first, and `abort()` stops a running
/// compaction (`abortCompaction`): a second `/compact` stops the first and compacts itself.
#[tokio::test]
async fn a_second_compaction_by_hand_stops_the_first_and_compacts() {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback gateway");
    let address = listener.local_addr().expect("gateway address");
    let (_dir, store, runner) = super::setup_runner_with_gateway(address, 1, 10.0);
    let runner = Arc::new(runner);
    let conv = three_turns(&store);
    let first_sink = Arc::new(RecordingSink::default());
    let (first, held) =
        hold_manual_compaction_with(&runner, &conv, listener, first_sink.clone()).await;

    let second_sink = Arc::new(RecordingSink::default());
    let second = {
        let (runner, conv, sink) = (Arc::clone(&runner), conv.clone(), Arc::clone(&second_sink));
        tokio::spawn(async move {
            runner
                .compact_conversation_with_model(&conv, Some("schema only"), sink)
                .await
        })
    };
    let first_err = tokio::time::timeout(Duration::from_secs(5), first)
        .await
        .expect("the first compaction stops")
        .expect("first task")
        .expect_err("stopped by the second");
    assert!(
        matches!(first_err, kernel::AppError::Cancelled(_)),
        "{first_err}"
    );
    let listener = tokio::time::timeout(Duration::from_secs(5), held)
        .await
        .expect("the first summary request is dropped")
        .expect("first peer");
    let (socket, request) =
        tokio::time::timeout(Duration::from_secs(5), responses::accept(&listener))
            .await
            .expect("the second compaction sends its own summary request");
    assert!(request
        .body
        .to_string()
        .contains("Additional focus: schema only"));
    responses::reply(
        socket,
        "200 OK",
        "text/event-stream",
        &responses::completed(
            "resp_summary",
            responses::message("## Goal\n- Orders schema."),
        ),
    )
    .await;
    tokio::time::timeout(Duration::from_secs(5), second)
        .await
        .expect("second compaction ends")
        .expect("second task")
        .expect("second compaction compacts");

    assert_eq!(first_sink.ends()[0].outcome, CompactionOutcome::Cancelled);
    assert_eq!(second_sink.starts(), vec![CompactionReason::Manual]);
    assert_eq!(second_sink.ends()[0].outcome, CompactionOutcome::Compacted);
    assert_eq!(
        store
            .list_compaction_segments(&conv)
            .expect("segments")
            .len(),
        1
    );
}

/// Starts a compaction by hand whose summary request the loopback peer reads and holds
/// unanswered until the peer is aborted, and returns once that request arrived (the compaction
/// holds the conversation's slot). The peer hands its listener back if the held connection is
/// dropped by the client first.
async fn hold_manual_compaction_with(
    runner: &Arc<crate::run::RunEngine>,
    conv: &str,
    listener: TcpListener,
    sink: Arc<dyn EventSink>,
) -> (
    tokio::task::JoinHandle<kernel::AppResult<kernel::ConversationTreeView>>,
    tokio::task::JoinHandle<TcpListener>,
) {
    let (accepted_tx, accepted_rx) = tokio::sync::oneshot::channel();
    let peer = tokio::spawn(async move {
        let (mut socket, request) = responses::accept(&listener).await;
        accepted_tx.send(request.body).expect("report request");
        // Held until the client closes the connection (the compaction was stopped).
        let mut buf = [0_u8; 64];
        loop {
            match tokio::io::AsyncReadExt::read(&mut socket, &mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => continue,
            }
        }
        listener
    });
    let task = {
        let (runner, conv) = (Arc::clone(runner), conv.to_string());
        tokio::spawn(async move {
            runner
                .compact_conversation_with_model(&conv, None, sink)
                .await
        })
    };
    tokio::time::timeout(Duration::from_secs(5), accepted_rx)
        .await
        .expect("summary request sent")
        .expect("request body");
    (task, peer)
}

async fn hold_manual_compaction(
    runner: &Arc<crate::run::RunEngine>,
    conv: &str,
    listener: TcpListener,
) -> (
    tokio::task::JoinHandle<kernel::AppResult<kernel::ConversationTreeView>>,
    tokio::task::JoinHandle<TcpListener>,
) {
    hold_manual_compaction_with(runner, conv, listener, Arc::new(|_: RunEvent| {})).await
}

#[tokio::test]
async fn no_reply_starts_while_compacting_by_hand_and_one_starts_once_it_ends() {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback gateway");
    let address = listener.local_addr().expect("gateway address");
    let (_dir, store, runner) = super::setup_runner_with_gateway(address, 1, 10.0);
    let runner = Arc::new(runner);
    let conv = three_turns(&store);
    let reply = store
        .get_active_path(&conv)
        .expect("path")
        .into_iter()
        .find(|node| node.role == MessageRole::Assistant)
        .expect("assistant reply")
        .id;
    let (task, peer) = hold_manual_compaction(&runner, &conv, listener).await;
    let nodes_before = store.get_tree_view(&conv).expect("tree").nodes.len();

    let send = runner
        .prepare_send_message(&super::message_request(&conv, "Add an index"))
        .expect_err("a send waits for the compaction by hand");
    assert_eq!(send.code(), "CTX-029", "{send}");
    let retry = runner
        .prepare_retry_message(&kernel::RetryMessageRequest {
            conversation_id: conv.clone(),
            target_assistant_id: reply,
            model: kernel::DEFAULT_MODEL_ID.into(),
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None,
        })
        .expect_err("a retry waits for the compaction by hand");
    assert_eq!(retry.code(), "CTX-029", "{retry}");
    assert_eq!(
        store.get_tree_view(&conv).expect("tree").nodes.len(),
        nodes_before,
        "a refused start writes no message"
    );

    assert!(runner.cancel_compaction(&conv));
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("compaction ends")
        .expect("compaction task")
        .expect_err("cancelled");
    peer.abort();
    runner
        .prepare_send_message(&super::message_request(&conv, "Add an index"))
        .expect("a send starts once the compaction ended");
}

#[tokio::test]
async fn a_reply_prepared_before_a_compaction_by_hand_claimed_fails_without_a_request() {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback gateway");
    let address = listener.local_addr().expect("gateway address");
    let (_dir, store, runner) = super::setup_runner_with_gateway(address, 1, 10.0);
    let runner = Arc::new(runner);
    let conv = three_turns(&store);
    // Prepared (its messages written) but not yet running: the compaction does not see it yet.
    let (_started, prepared) = runner
        .prepare_send_message(&super::message_request(&conv, "Add an index"))
        .expect("prepared before the compaction");
    let (task, peer) = hold_manual_compaction(&runner, &conv, listener).await;

    let err = tokio::time::timeout(
        Duration::from_secs(5),
        runner.execute_run(prepared, Arc::new(|_: RunEvent| {})),
    )
    .await
    .expect("the run stops instead of sending a request beside the compaction")
    .expect_err("refused while compacting by hand");
    assert_eq!(err.code(), "CTX-029", "{err}");

    assert!(runner.cancel_compaction(&conv));
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("compaction ends")
        .expect("compaction task")
        .expect_err("cancelled");
    peer.abort();
}

fn two_turns(store: &store::SqliteStore) -> (String, String) {
    let conv = store
        .create_conversation(Some("Schema work".into()), None, None)
        .expect("conversation")
        .id;
    let u1 = add(
        store,
        &conv,
        None,
        MessageRole::User,
        &"Design the orders schema with a foreign key to users. ".repeat(20),
    );
    let a1 = add(
        store,
        &conv,
        Some(u1),
        MessageRole::Assistant,
        &"The orders table references users(id) and indexes created_at. ".repeat(20),
    );
    (conv, a1)
}

fn reply_to(conv: &str, parent: &str, content: &str) -> kernel::SendMessageRequest {
    kernel::SendMessageRequest {
        parent_id: Some(parent.to_string()),
        ..super::message_request(conv, content)
    }
}

/// pi `AgentSession.compact` aborts the running reply before it compacts, and pi's `/compact`
/// does not wait for the reply to end; what was queued meanwhile is sent once the compaction
/// ends (pi `flushCompactionQueue` on `compaction_end`), not held behind a paused queue.
#[tokio::test]
async fn compacting_by_hand_stops_the_running_reply_then_sends_what_was_queued() {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback gateway");
    let address = listener.local_addr().expect("gateway address");
    let (_dir, store, runner) = super::setup_runner_with_gateway(address, 1, 10.0);
    let runner = Arc::new(runner);
    let (conv, a1) = two_turns(&store);
    let (_started, prepared) = runner
        .prepare_send_message(&reply_to(&conv, &a1, "Explain the index choice"))
        .expect("reply prepared");
    let run_sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
    let reply = tokio::spawn({
        let runner = Arc::clone(&runner);
        let sink = Arc::clone(&run_sink);
        async move { runner.execute_run(prepared, sink).await }
    });
    // The reply's request reaches the peer and is held unanswered: the reply is streaming.
    let (held_reply, reply_request) =
        tokio::time::timeout(Duration::from_secs(5), responses::accept(&listener))
            .await
            .expect("the reply sends its request");
    assert!(reply_request
        .body
        .to_string()
        .contains("Explain the index choice"));
    store
        .enqueue_message(&conv, "Add an index on user_id", &[])
        .expect("queued while the reply streams");

    let sink = Arc::new(RecordingSink::default());
    let compaction = tokio::spawn({
        let (runner, conv, sink) = (Arc::clone(&runner), conv.clone(), Arc::clone(&sink));
        async move {
            runner
                .compact_conversation_with_model(&conv, None, sink)
                .await
        }
    });
    let outcome = tokio::time::timeout(Duration::from_secs(5), reply)
        .await
        .expect("the compaction stops the reply")
        .expect("reply task")
        .expect("a stopped reply ends cancelled, not failed");
    assert!(outcome.cancelled);
    drop(held_reply);

    let (socket, summary_request) =
        tokio::time::timeout(Duration::from_secs(5), responses::accept(&listener))
            .await
            .expect("the compaction sends its summary request after the reply stopped");
    assert!(summary_request
        .body
        .to_string()
        .contains("orders table references users"));
    responses::reply(
        socket,
        "200 OK",
        "text/event-stream",
        &responses::completed(
            "resp_summary",
            responses::message("## Goal\n- Orders schema."),
        ),
    )
    .await;
    tokio::time::timeout(Duration::from_secs(5), compaction)
        .await
        .expect("compaction ends")
        .expect("compaction task")
        .expect("compacted");
    assert_eq!(sink.ends()[0].outcome, CompactionOutcome::Compacted);

    let (socket, queued_request) =
        tokio::time::timeout(Duration::from_secs(5), responses::accept(&listener))
            .await
            .expect("the queued message is sent once the compaction ended");
    assert!(queued_request
        .body
        .to_string()
        .contains("Add an index on user_id"));
    responses::reply(
        socket,
        "200 OK",
        "text/event-stream",
        &responses::completed("resp_queued", responses::message("Added.")),
    )
    .await;
    let queue = store.list_message_queue(&conv).expect("queue");
    assert!(!queue.paused, "{:?}", queue.pause_reason);
}

/// Input during a compaction by hand waits in the queue (pi `queueCompactionMessage`) instead of
/// being refused or pausing the queue, and is sent when the compaction ends, whatever its outcome.
#[tokio::test]
async fn a_message_queued_while_compacting_by_hand_waits_and_is_sent_when_it_ends() {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback gateway");
    let address = listener.local_addr().expect("gateway address");
    let (_dir, store, runner) = super::setup_runner_with_gateway(address, 1, 10.0);
    let runner = Arc::new(runner);
    let (conv, _a1) = two_turns(&store);
    let (task, peer) = hold_manual_compaction(&runner, &conv, listener).await;

    store
        .enqueue_message(&conv, "Add an index on user_id", &[])
        .expect("queued during the compaction");
    let sink: Arc<dyn EventSink> = Arc::new(|_: RunEvent| {});
    let snapshot =
        crate::run::queue_dispatcher::resume_message_queue(&runner, &conv, Arc::clone(&sink))
            .expect("resuming during the compaction is not an error");
    assert!(!snapshot.paused, "{:?}", snapshot.pause_reason);
    assert_eq!(snapshot.items.len(), 1);
    assert_eq!(
        snapshot.items[0].status,
        kernel::QueuedMessageStatus::Pending
    );
    assert!(!runner.is_conversation_active(&conv));

    assert!(runner.cancel_compaction(&conv));
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("compaction ends")
        .expect("compaction task")
        .expect_err("cancelled");
    let listener = peer.await.expect("peer hands back its listener");
    let (socket, queued_request) =
        tokio::time::timeout(Duration::from_secs(5), responses::accept(&listener))
            .await
            .expect("the queued message is sent once the compaction ended");
    assert!(queued_request
        .body
        .to_string()
        .contains("Add an index on user_id"));
    responses::reply(
        socket,
        "200 OK",
        "text/event-stream",
        &responses::completed("resp_queued", responses::message("Added.")),
    )
    .await;
}
