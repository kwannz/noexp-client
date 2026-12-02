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
    let sink = RecordingSink::default();

    let view = runner
        .compact_conversation_with_model(&conv, Some("  keep the foreign key decisions  "), &sink)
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
    let sink = RecordingSink::default();

    let err = runner
        .compact_conversation_with_model(&conv, None, &sink)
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
    let sink = RecordingSink::default();

    let err = runner
        .compact_conversation_with_model(&conv, None, &sink)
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
async fn cancelling_stops_the_summary_request_and_a_second_compaction_is_refused_meanwhile() {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback gateway");
    let address = listener.local_addr().expect("gateway address");
    let (accepted_tx, accepted_rx) = tokio::sync::oneshot::channel();
    // The peer reads the summary request and holds the connection open without answering.
    let peer = tokio::spawn(async move {
        let (socket, request) = responses::accept(&listener).await;
        accepted_tx.send(request.body).expect("report request");
        tokio::time::sleep(Duration::from_secs(30)).await;
        drop(socket);
    });
    let (_dir, store, runner) = super::setup_runner_with_gateway(address, 1, 10.0);
    let runner = Arc::new(runner);
    let conv = three_turns(&store);
    let sink = Arc::new(RecordingSink::default());

    let task = {
        let (runner, conv, sink) = (Arc::clone(&runner), conv.clone(), Arc::clone(&sink));
        tokio::spawn(async move {
            runner
                .compact_conversation_with_model(&conv, None, sink.as_ref())
                .await
        })
    };
    tokio::time::timeout(Duration::from_secs(5), accepted_rx)
        .await
        .expect("summary request sent")
        .expect("request body");

    let other = RecordingSink::default();
    let busy = runner
        .compact_conversation_with_model(&conv, None, &other)
        .await
        .expect_err("one compaction per conversation at a time");
    assert_eq!(busy.code(), "CTX-025", "{busy}");
    assert!(other.0.lock().expect("events").is_empty());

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

/// Starts a compaction by hand whose summary request the loopback peer reads and never answers,
/// and returns once that request arrived (the compaction holds the conversation's slot).
async fn hold_manual_compaction(
    runner: &Arc<crate::run::RunEngine>,
    conv: &str,
    listener: TcpListener,
) -> (
    tokio::task::JoinHandle<kernel::AppResult<kernel::ConversationTreeView>>,
    tokio::task::JoinHandle<()>,
) {
    let (accepted_tx, accepted_rx) = tokio::sync::oneshot::channel();
    let peer = tokio::spawn(async move {
        let (socket, request) = responses::accept(&listener).await;
        accepted_tx.send(request.body).expect("report request");
        tokio::time::sleep(Duration::from_secs(30)).await;
        drop(socket);
    });
    let task = {
        let (runner, conv) = (Arc::clone(runner), conv.to_string());
        tokio::spawn(async move {
            runner
                .compact_conversation_with_model(&conv, None, &|_: RunEvent| {})
                .await
        })
    };
    tokio::time::timeout(Duration::from_secs(5), accepted_rx)
        .await
        .expect("summary request sent")
        .expect("request body");
    (task, peer)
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
