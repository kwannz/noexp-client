//! CTX-SUM-01: compaction follows pi — the cut lands on a user message or an assistant reply,
//! a cut inside a turn summarises that turn's start separately, the summary uses pi's template
//! with the files read and modified, tool results are cut to 2000 characters, and a second
//! compaction updates the first summary so the model sees one. opencode's template check sends
//! one reminder; pi refuses a summary cut off by the output limit or one that calls a tool.
//! Every request goes to a local Responses peer over a real socket; the store is a real SQLite
//! file.

use std::sync::{Arc, Mutex};

use kernel::{MessageRole, RunItem, Store};
use serde_json::{json, Value};
use tokio::net::TcpListener;

use crate::run::RunEngine;
use crate::tests::responses;

struct Gateway {
    _dir: tempfile::TempDir,
    store: Arc<store::SqliteStore>,
    runner: RunEngine,
    requests: Arc<Mutex<Vec<Value>>>,
    peer: tokio::task::JoinHandle<()>,
}

async fn gateway(replies: Vec<String>) -> Gateway {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback gateway");
    let address = listener.local_addr().expect("gateway address");
    let (requests, peer) = responses::scripted(listener, replies);
    let (dir, store, runner) = super::setup_runner_with_gateway(address, 1, 10.0);
    Gateway {
        _dir: dir,
        store,
        runner,
        requests,
        peer,
    }
}

fn summary(id: &str, text: &str) -> String {
    responses::completed(id, responses::message(text))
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

/// The text of every `input_text` of a request, in order.
fn input_text(request: &Value) -> String {
    request["input"]
        .as_array()
        .expect("input")
        .iter()
        .flat_map(|item| item["content"].as_array().cloned().unwrap_or_default())
        .filter_map(|part| part["text"].as_str().map(str::to_string))
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test]
async fn a_second_compaction_updates_the_first_summary_so_the_model_sees_one() {
    let gw = gateway(vec![
        summary("resp_sum_1", "## Goal\n- Index the users table."),
        summary("resp_sum_2", "## Goal\n- Index users and orders."),
    ])
    .await;
    let store = gw.store.as_ref();
    let conv = store
        .create_conversation(Some("Index work".into()), None, None)
        .expect("conversation")
        .id;
    let u1 = add(
        store,
        &conv,
        None,
        MessageRole::User,
        "Add an index for users",
    );
    let a1 = add(
        store,
        &conv,
        Some(u1.clone()),
        MessageRole::Assistant,
        "Added the users index.",
    );
    for item in [
        RunItem::FunctionCall {
            call_id: "call_read".into(),
            name: "workspace_read_file".into(),
            arguments: json!({"path": "src/db.rs"}).to_string(),
        },
        RunItem::FunctionCallOutput {
            call_id: "call_read".into(),
            output: "x".repeat(2_500),
        },
        RunItem::FunctionCall {
            call_id: "call_edit".into(),
            name: "workspace_edit_file".into(),
            arguments: json!({"path": "src/schema.sql", "old_string": "a", "new_string": "b"})
                .to_string(),
        },
        RunItem::FunctionCallOutput {
            call_id: "call_edit".into(),
            output: "edited".into(),
        },
    ] {
        store
            .append_run_item(&a1, "run-1", 1, &item)
            .expect("run item");
    }
    let u2 = add(
        store,
        &conv,
        Some(a1.clone()),
        MessageRole::User,
        "Now index orders",
    );

    gw.runner
        .compact_conversation_with_model(&conv, None, Arc::new(|_: kernel::RunEvent| {}))
        .await
        .expect("first compaction");
    let first = store.list_compaction_segments(&conv).expect("segments");
    assert_eq!(first.len(), 1);
    assert_eq!(
        (
            first[0].start_message_id.as_str(),
            first[0].end_message_id.as_str()
        ),
        (u1.as_str(), a1.as_str())
    );
    assert_eq!(
        first[0].summary_text,
        "## Goal\n- Index the users table.\n\n<read-files>\nsrc/db.rs\n</read-files>\n\n<modified-files>\nsrc/schema.sql\n</modified-files>"
    );

    let a2 = add(
        store,
        &conv,
        Some(u2.clone()),
        MessageRole::Assistant,
        "Added the orders index.",
    );
    let u3 = add(
        store,
        &conv,
        Some(a2.clone()),
        MessageRole::User,
        "Thanks, what next?",
    );
    let view = gw
        .runner
        .compact_conversation_with_model(&conv, None, Arc::new(|_: kernel::RunEvent| {}))
        .await
        .expect("second compaction");
    gw.peer.await.expect("gateway served both summaries");

    let requests = gw.requests.lock().expect("requests").clone();
    assert_eq!(requests.len(), 2, "one summary request per compaction");
    for request in &requests {
        assert!(request["instructions"]
            .as_str()
            .expect("instructions")
            .starts_with("You are a context summarization assistant."));
    }
    let first_prompt = input_text(&requests[0]);
    assert!(
        first_prompt.starts_with("<conversation>\n[User]: Add an index for users"),
        "{first_prompt}"
    );
    assert!(
        first_prompt.contains(r#"[Assistant tool calls]: workspace_read_file(path="src/db.rs")"#),
        "{first_prompt}"
    );
    assert!(
        first_prompt.contains("[Tool result]: ")
            && first_prompt.contains("\n\n[... 500 more characters truncated]")
    );
    assert!(
        !first_prompt.contains(&"x".repeat(2_001)),
        "tool result cut to 2000 characters"
    );
    assert!(!first_prompt.contains("<previous-summary>"));
    assert!(
        !first_prompt.contains("Now index orders"),
        "the kept message is not summarised"
    );

    let second_prompt = input_text(&requests[1]);
    assert!(
        second_prompt
            .contains("<previous-summary>\n## Goal\n- Index the users table.\n</previous-summary>"),
        "the previous summary is updated, its file lists taken off: {second_prompt}"
    );
    assert!(
        second_prompt.contains("[User]: Now index orders\n\n[Assistant]: Added the orders index.")
    );
    assert!(
        !second_prompt.contains("Add an index for users"),
        "already summarised"
    );
    assert!(second_prompt.contains("NEW conversation messages to incorporate"));

    let segments = store.list_compaction_segments(&conv).expect("segments");
    assert_eq!(segments.len(), 2, "the first segment stays restorable");
    let second = &segments[1];
    assert_eq!(
        (
            second.start_message_id.as_str(),
            second.end_message_id.as_str()
        ),
        (u1.as_str(), a2.as_str())
    );
    assert_eq!(second.message_count, 4);
    assert!(second
        .summary_text
        .starts_with("## Goal\n- Index users and orders."));
    assert!(second.summary_text.ends_with(
        "<read-files>\nsrc/db.rs\n</read-files>\n\n<modified-files>\nsrc/schema.sql\n</modified-files>"
    ));
    assert_eq!(
        view.budget.active_compactions_count, 1,
        "the model sees one summary"
    );
    assert_eq!(
        view.budget.superseded_compaction_ids,
        vec![segments[0].id.clone()]
    );
    assert_eq!(view.budget.summary_tokens, second.compacted_tokens);
    assert!(view.active_path.iter().any(|node| node.id == u3));

    // Restoring the newer summary brings the first one back into the context.
    store
        .set_compaction_segment_restored(&conv, &second.id, true)
        .expect("restore");
    let budget = store.get_token_budget(&conv).expect("budget");
    assert_eq!(budget.active_compactions_count, 1);
    assert!(budget.superseded_compaction_ids.is_empty());
    assert_eq!(budget.summary_tokens, segments[0].compacted_tokens);
}

#[tokio::test]
async fn a_cut_inside_a_turn_summarises_the_turn_start_separately() {
    let gw = gateway(vec![
        summary("resp_history", "## Goal\n- Earlier work."),
        summary("resp_prefix", "## Original Request\n- Explain the index."),
    ])
    .await;
    let store = gw.store.as_ref();
    let conv = store
        .create_conversation(Some("Split".into()), None, None)
        .expect("conversation")
        .id;
    let u1 = add(store, &conv, None, MessageRole::User, "Add an index");
    let a1 = add(
        store,
        &conv,
        Some(u1.clone()),
        MessageRole::Assistant,
        "Done.",
    );
    let u2 = add(
        store,
        &conv,
        Some(a1.clone()),
        MessageRole::User,
        "Explain the index",
    );
    let a2 = add(
        store,
        &conv,
        Some(u2),
        MessageRole::Assistant,
        "It covers email lookups.",
    );

    gw.runner
        .compact_conversation_with_model(&conv, None, Arc::new(|_: kernel::RunEvent| {}))
        .await
        .expect("compaction");
    gw.peer.await.expect("gateway served both summaries");

    let requests = gw.requests.lock().expect("requests").clone();
    assert_eq!(
        requests.len(),
        2,
        "history summary, then the turn prefix summary"
    );
    let history = input_text(&requests[0]);
    assert!(history.contains("[User]: Add an index\n\n[Assistant]: Done."));
    assert!(!history.contains("Explain the index"));
    let prefix = input_text(&requests[1]);
    assert!(
        prefix.starts_with("<conversation>\n[User]: Explain the index\n</conversation>\n\n"),
        "{prefix}"
    );
    assert!(prefix.contains("## Original Request"));
    assert!(
        !prefix.contains("email lookups"),
        "the kept reply is not summarised"
    );

    let segments = store.list_compaction_segments(&conv).expect("segments");
    assert_eq!(segments.len(), 1);
    assert_eq!(segments[0].end_message_id, {
        let view = store.get_tree_view(&conv).expect("view");
        view.active_path[2].id.clone()
    });
    assert_ne!(
        segments[0].end_message_id, a2,
        "the cut keeps the newest reply"
    );
    assert_eq!(
        segments[0].summary_text,
        "## Goal\n- Earlier work.\n\n---\n\n**Turn Context (split turn):**\n\n## Original Request\n- Explain the index."
    );
}

async fn conversation_to_compact(store: &store::SqliteStore) -> String {
    let conv = store
        .create_conversation(Some("Refused".into()), None, None)
        .expect("conversation")
        .id;
    let u1 = add(store, &conv, None, MessageRole::User, "Add an index");
    let a1 = add(store, &conv, Some(u1), MessageRole::Assistant, "Done.");
    add(store, &conv, Some(a1), MessageRole::User, "Next?");
    conv
}

#[tokio::test]
async fn a_summary_without_the_template_gets_one_reminder() {
    let gw = gateway(vec![
        summary("resp_prose", "We added an index."),
        summary("resp_fixed", "## Goal\n- Add an index."),
    ])
    .await;
    let conv = conversation_to_compact(gw.store.as_ref()).await;
    gw.runner
        .compact_conversation_with_model(&conv, None, Arc::new(|_: kernel::RunEvent| {}))
        .await
        .expect("the reminded summary is saved");
    gw.peer.await.expect("gateway");
    let requests = gw.requests.lock().expect("requests").clone();
    assert_eq!(requests.len(), 2);
    let input = requests[1]["input"].as_array().expect("input");
    // opencode resends the prompted request with only the reminder appended; the rejected
    // reply is not sent back.
    assert_eq!(input.len(), 2, "the prompt, then the reminder");
    assert_eq!(input[0], requests[0]["input"][0]);
    assert_eq!(input[1]["role"], "user");
    assert!(input[1]["content"][0]["text"]
        .as_str()
        .expect("reminder")
        .starts_with("The previous response did not fill in the required summary template."));
    let segments = gw.store.list_compaction_segments(&conv).expect("segments");
    assert_eq!(segments[0].summary_text, "## Goal\n- Add an index.");
}

async fn refused(replies: Vec<String>, requests_sent: usize, reason: &str) {
    let gw = gateway(replies).await;
    let conv = conversation_to_compact(gw.store.as_ref()).await;
    let err = gw
        .runner
        .compact_conversation_with_model(&conv, None, Arc::new(|_: kernel::RunEvent| {}))
        .await
        .expect_err("summary refused");
    assert_eq!(err.code(), "CTX-024", "{err}");
    assert!(err.to_string().contains(reason), "{err}");
    gw.peer.await.expect("gateway");
    assert_eq!(gw.requests.lock().expect("requests").len(), requests_sent);
    assert!(gw
        .store
        .list_compaction_segments(&conv)
        .expect("segments")
        .is_empty());
}

#[tokio::test]
async fn a_summary_that_misses_the_template_twice_is_not_saved() {
    refused(
        vec![
            summary("resp_1", "Prose."),
            summary("resp_2", "Still prose."),
        ],
        2,
        "Compaction summary did not match the required template",
    )
    .await;
}

#[tokio::test]
async fn a_summary_that_calls_a_tool_is_not_saved() {
    refused(
        vec![responses::tool_call("call_x", "workspace_read_file", "{}")],
        1,
        "Summarization attempted to call a tool",
    )
    .await;
}

#[tokio::test]
async fn a_summary_cut_off_by_the_output_limit_is_not_saved() {
    let incomplete = json!({"type":"response.incomplete","response":{"id":"resp_cut","status":"incomplete",
        "incomplete_details":{"reason":"max_output_tokens"},"output":responses::message("## Goal\n- Partial")}});
    refused(
        vec![
            format!("data: {incomplete}\n\n"),
            summary("resp_rest", " summary."),
        ],
        2,
        "Summarization failed: generation hit the token cap and the summary is incomplete",
    )
    .await;
}

fn text_file(id: &str, name: &str, base64: &str, size_bytes: u64) -> kernel::Attachment {
    kernel::Attachment {
        id: id.into(),
        kind: "file".into(),
        name: name.into(),
        mime_type: "text/plain".into(),
        data_url_or_path: format!("data:text/plain;base64,{base64}"),
        size_bytes,
    }
}

/// CREAO-INT-03: the model reads an attached text file with its message (CREAO-02), so the
/// summary of that turn reads it too, and a turn with only attachments is not left out.
#[tokio::test]
async fn an_attached_text_file_is_part_of_the_turn_the_summary_reads() {
    let gw = gateway(vec![summary(
        "resp_files",
        "## Goal\n- Index users and orders.",
    )])
    .await;
    let store = gw.store.as_ref();
    let conv = store
        .create_conversation(Some("Files".into()), None, None)
        .expect("conversation")
        .id;
    let u1 = store
        .add_message_branch(
            &conv,
            None,
            MessageRole::User,
            None,
            "Review this".into(),
            None,
            vec![text_file(
                "att-1",
                "users.md",
                "SW5kZXggdGhlIHVzZXJzIHRhYmxlIGJ5IGVtYWlsLg==",
                31,
            )],
            None,
        )
        .expect("message with a file")
        .id;
    let a1 = add(store, &conv, Some(u1), MessageRole::Assistant, "Done.");
    let u2 = store
        .add_message_branch(
            &conv,
            Some(a1),
            MessageRole::User,
            None,
            String::new(),
            None,
            vec![text_file(
                "att-2",
                "orders.md",
                "T3JkZXJzIG5lZWQgYSBjb21wb3NpdGUgaW5kZXgu",
                30,
            )],
            None,
        )
        .expect("message with only a file")
        .id;
    let a2 = add(store, &conv, Some(u2), MessageRole::Assistant, "Read it.");
    add(store, &conv, Some(a2), MessageRole::User, "Next?");

    gw.runner
        .compact_conversation_with_model(&conv, None, Arc::new(|_: kernel::RunEvent| {}))
        .await
        .expect("compaction");
    gw.peer.await.expect("gateway");
    let requests = gw.requests.lock().expect("requests").clone();
    assert_eq!(requests.len(), 1);
    let prompt = input_text(&requests[0]);
    assert!(
        prompt.contains(
            "[User]: Review this\n[Attachment users.md]\nIndex the users table by email.\n\n[Assistant]: Done."
        ),
        "{prompt}"
    );
    assert!(
        prompt.contains(
            "[User]: [Attachment orders.md]\nOrders need a composite index.\n\n[Assistant]: Read it."
        ),
        "{prompt}"
    );
}
