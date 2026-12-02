//! CTX-TRIG-01: the one compaction trigger at every check point of a root run, a sub-run and a
//! group member's turn, against a local gateway speaking the real Responses protocol.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::watch;

use kernel::{
    CompactionModelOverride, CompactionReserve, CompactionSettings, EventSink, GroupBot,
    MessageRole, ReasoningEffort, RunEvent, Store,
};
use store::SqliteStore;

use crate::run::context_gather::{wait_for_post_turn_compaction, COMPACTING_STATUS_DETAIL};
use crate::run::group_turn::BotTurn;
use crate::run::sub_run::SubRunSpec;
use crate::run::RunEngine;
use crate::tests::{message_request, responses, setup_runner_with_gateway};
use crate::tools::delegate::BuiltInRole;

const WINDOW: u32 = 1_050_000;
const LUNA: &str = "gpt-6-luna";

#[derive(Default)]
struct RecordingSink(Mutex<Vec<RunEvent>>);

impl EventSink for RecordingSink {
    fn emit(&self, event: RunEvent) {
        self.0.lock().expect("record event").push(event);
    }
}

impl RecordingSink {
    fn compacting_phases(&self) -> usize {
        self.0
            .lock()
            .expect("events")
            .iter()
            .filter(|event| matches!(event, RunEvent::Phase(p) if p.detail.as_deref() == Some(COMPACTING_STATUS_DETAIL)))
            .count()
    }

    /// `(reason, outcome, will_retry, saved_tokens > 0)` of every `compaction:end`, in order,
    /// after checking each one follows its `compaction:start` for the same run (CTX-UX-01).
    fn compaction_lifecycle(
        &self,
    ) -> Vec<(
        kernel::CompactionReason,
        kernel::CompactionOutcome,
        bool,
        bool,
    )> {
        let events = self.0.lock().expect("events");
        let mut open = None;
        let mut ended = Vec::new();
        for event in events.iter() {
            match event {
                RunEvent::CompactionStart(start) => {
                    assert!(open.is_none(), "one compaction at a time");
                    assert!(start.run_id.is_some(), "a run's compaction names the run");
                    open = Some((start.reason, start.run_id.clone(), start.will_retry));
                }
                RunEvent::CompactionEnd(end) => {
                    let (reason, run_id, announced_retry) =
                        open.take().expect("end follows its start");
                    assert_eq!((end.reason, end.run_id.clone()), (reason, run_id));
                    if end.outcome == kernel::CompactionOutcome::Compacted {
                        assert_eq!(
                            announced_retry, end.will_retry,
                            "the start says whether the request is sent again"
                        );
                    }
                    ended.push((
                        end.reason,
                        end.outcome,
                        end.will_retry,
                        end.saved_tokens.is_some_and(|saved| saved > 0),
                    ));
                }
                _ => {}
            }
        }
        assert!(open.is_none(), "every start has its end");
        ended
    }

    /// `(context_window, compaction_threshold)` of every usage update, the meter's two marks.
    fn usage_limits(&self) -> Vec<(Option<u64>, Option<u64>)> {
        self.0
            .lock()
            .expect("events")
            .iter()
            .filter_map(|event| match event {
                RunEvent::UsageUpdate(usage) => {
                    Some((usage.context_window, usage.compaction_threshold))
                }
                _ => None,
            })
            .collect()
    }
}

/// A completed response with `output` and the gateway's usage, whose total is `total` tokens.
pub(super) fn with_usage(id: &str, output: Value, total: u32) -> String {
    let event = json!({"type":"response.completed","response":{
        "id":id,"status":"completed","output":output,
        "usage":{"input_tokens":total - 20,"output_tokens":20,"total_tokens":total}}});
    format!("data: {event}\n\n")
}

fn call(call_id: &str, name: &str) -> Value {
    json!([{"type":"function_call","status":"completed","id":format!("fc_{call_id}"),
        "call_id":call_id,"name":name,"arguments":"{}"}])
}

/// Sets the settings that make `model` compact above `threshold` tokens of its 1,050,000 window.
pub(super) fn compact_above(
    store: &SqliteStore,
    model: &str,
    threshold: u32,
    keep_recent_tokens: u32,
) {
    let mut config = store.get_config().expect("config");
    config.compaction = CompactionSettings {
        keep_recent_tokens,
        model_overrides: vec![CompactionModelOverride {
            model_id: model.into(),
            reserve: CompactionReserve::Tokens(WINDOW - threshold),
        }],
        ..CompactionSettings::default()
    };
    store
        .save_config(&config)
        .expect("save compaction settings");
}

/// Keeps the newest user message, `[h3]` and the newest `[h2]` request verbatim, so the cut lands on
/// `[h2]`, a user message, and only `[h0]`/`[h1]` are summarised in one request (CTX-SUM-01: a
/// smaller amount would cut at the `[h3]` reply and summarise `[h2]` as a split turn).
const KEEP_PAST_LAST_TURN: u32 = 6_000;

/// Appends `count` alternating user/assistant messages of about `tokens` each, tagged `[h<i>]`.
fn history(store: &SqliteStore, conversation: &str, count: usize, tokens: usize) -> String {
    let mut parent = None;
    for index in 0..count {
        let role = if index % 2 == 0 {
            MessageRole::User
        } else {
            MessageRole::Assistant
        };
        let mut text = format!("[h{index}] ");
        while text.len() < tokens * 4 {
            text.push_str("abcd efgh ijkl mnop qrst uvwx yz01 2345 ");
        }
        text.truncate(tokens * 4);
        let node = store
            .add_message_branch(conversation, parent, role, None, text, None, vec![], None)
            .expect("history message");
        parent = Some(node.id);
    }
    parent.expect("at least one message")
}

async fn gateway(
    models: &[&str],
    replies: Vec<String>,
) -> (
    tempfile::TempDir,
    Arc<SqliteStore>,
    RunEngine,
    Arc<Mutex<Vec<Value>>>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("local model gateway");
    let (directory, store, runner) =
        setup_runner_with_gateway(listener.local_addr().expect("address"), 0, 0.0);
    let (requests, peer) =
        responses::scripted_with(listener, responses::directory(models), replies);
    (directory, store, runner, requests, peer)
}

fn input_text(request: &Value) -> String {
    request["input"].to_string()
}

/// ADR-018 defect #1: a batch of tool results that takes the context past the threshold is
/// compacted before the next request, which carries the summary and this run's own items.
#[tokio::test]
async fn a_tool_batch_past_the_threshold_compacts_before_the_next_request() {
    let (_dir, store, runner, requests, peer) = gateway(
        &[kernel::DEFAULT_MODEL_ID],
        vec![
            with_usage("resp_tools", call("call_big", "no_such_tool"), 31_000),
            responses::completed(
                "resp_summary",
                responses::message("## Goal\n- Earlier work."),
            ),
            responses::completed("resp_done", responses::message("Done after compaction.")),
        ],
    )
    .await;
    compact_above(
        &store,
        kernel::DEFAULT_MODEL_ID,
        30_000,
        KEEP_PAST_LAST_TURN,
    );
    let conversation = store
        .create_conversation(Some("Trigger".into()), None, None)
        .expect("conversation")
        .id;
    let parent = history(&store, &conversation, 4, 5_000);
    let mut request = message_request(&conversation, "Look it up.");
    request.parent_id = Some(parent);
    let (_, prepared) = runner.prepare_send_message(&request).expect("prepare");
    let sink = Arc::new(RecordingSink::default());
    let outcome = runner
        .execute_run(prepared, sink.clone())
        .await
        .expect("run compacts in its tool loop and finishes");
    assert_eq!(outcome.content, "Done after compaction.");
    peer.await.expect("gateway served every request");

    let requests = requests.lock().expect("requests").clone();
    assert_eq!(requests.len(), 3, "first request, compaction, next request");
    assert!(input_text(&requests[0]).contains("[h0]"));
    assert!(requests[1]["instructions"]
        .as_str()
        .expect("compactor instructions")
        .contains("context summarization assistant"));
    let next = input_text(&requests[2]);
    assert!(next.contains("COMPACTED CONTEXT SUMMARY"), "{next}");
    assert!(!next.contains("[h0]"), "older history is summarised");
    assert!(
        next.contains("Look it up."),
        "the newest message stays verbatim"
    );
    assert!(next.contains("call_big") && next.contains("Unknown tool 'no_such_tool'"));
    assert_eq!(
        store
            .list_compaction_segments(&conversation)
            .expect("segments")
            .len(),
        1
    );
    assert_eq!(sink.compacting_phases(), 1);
    assert_eq!(
        sink.compaction_lifecycle(),
        vec![(
            kernel::CompactionReason::Threshold,
            kernel::CompactionOutcome::Compacted,
            false,
            true
        )]
    );
    // The usage meter marks the threshold the run actually compacts at, not a fixed percentage.
    let limits = sink.usage_limits();
    assert!(!limits.is_empty());
    assert!(
        limits
            .iter()
            .all(|limit| *limit == (Some(u64::from(WINDOW)), Some(30_000))),
        "{limits:?}"
    );
}

/// With automatic compaction off the same tool loop never compacts (pi `enabled: false`).
#[tokio::test]
async fn with_automatic_compaction_off_the_tool_loop_does_not_compact() {
    let (_dir, store, runner, requests, peer) = gateway(
        &[kernel::DEFAULT_MODEL_ID],
        vec![
            with_usage("resp_tools", call("call_big", "no_such_tool"), 31_000),
            responses::completed("resp_done", responses::message("Done without compaction.")),
        ],
    )
    .await;
    compact_above(
        &store,
        kernel::DEFAULT_MODEL_ID,
        30_000,
        KEEP_PAST_LAST_TURN,
    );
    let mut config = store.get_config().expect("config");
    config.compaction.enabled = false;
    store.save_config(&config).expect("turn compaction off");
    let conversation = store
        .create_conversation(Some("Off".into()), None, None)
        .expect("conversation")
        .id;
    let parent = history(&store, &conversation, 4, 5_000);
    let mut request = message_request(&conversation, "Look it up.");
    request.parent_id = Some(parent);
    let (_, prepared) = runner.prepare_send_message(&request).expect("prepare");
    let sink = Arc::new(RecordingSink::default());
    let outcome = runner
        .execute_run(prepared, sink.clone())
        .await
        .expect("run");
    assert_eq!(outcome.content, "Done without compaction.");
    // The window is known but nothing compacts on its own, so the meter has no threshold to mark.
    let limits = sink.usage_limits();
    assert!(!limits.is_empty());
    assert!(
        limits
            .iter()
            .all(|limit| *limit == (Some(u64::from(WINDOW)), None)),
        "{limits:?}"
    );
    peer.await.expect("gateway served every request");
    let requests = requests.lock().expect("requests").clone();
    assert_eq!(requests.len(), 2);
    assert!(input_text(&requests[1]).contains("[h0]"));
    assert!(store
        .list_compaction_segments(&conversation)
        .expect("segments")
        .is_empty());
}

fn sub_run_spec(conversation: &str, brief: String) -> (watch::Sender<bool>, SubRunSpec) {
    let (cancel, cancel_rx) = watch::channel(false);
    (
        cancel,
        SubRunSpec {
            run_id: "sub-trigger".into(),
            parent_run_id: "parent-trigger".into(),
            conversation_id: conversation.into(),
            role: BuiltInRole::Researcher,
            custom_role: None,
            task_brief: brief,
            model_id: kernel::DEFAULT_MODEL_ID.into(),
            enable_thinking: false,
            enable_browser: false,
            parent_tainted_by_untrusted: false,
            max_steps: 6,
            max_duration: Duration::from_secs(60),
            cancel_rx,
        },
    )
}

/// ADR-018 G: a sub-run cannot compact its brief, so a brief past the threshold is refused
/// with a reason before any model request.
#[tokio::test]
async fn a_sub_run_whose_brief_passes_the_threshold_is_refused_before_any_request() {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("local model gateway");
    let (_dir, store, runner) =
        setup_runner_with_gateway(listener.local_addr().expect("address"), 0, 0.0);
    // The gateway is only asked for its model directory.
    let (requests, peer) = responses::queued(
        listener,
        vec![responses::Reply {
            status: "200 OK",
            mime: "application/json",
            body: responses::directory(&[kernel::DEFAULT_MODEL_ID]),
        }],
    );
    compact_above(&store, kernel::DEFAULT_MODEL_ID, 2_000, 2_000);
    let conversation = store
        .create_conversation(Some("Brief".into()), None, None)
        .expect("conversation")
        .id;
    let (_cancel, spec) = sub_run_spec(&conversation, "Investigate this. ".repeat(2_000));
    let err = runner
        .execute_sub_run(spec, Arc::new(RecordingSink::default()))
        .await
        .expect_err("brief over the threshold");
    assert_eq!(err.code(), "CTX-015");
    assert!(err.to_string().contains("Shorten the brief"), "{err}");
    peer.await.expect("directory served");
    let requests = requests.lock().expect("requests");
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].line, "GET /v1/models HTTP/1.1",
        "no model request"
    );
}

/// ADR-018 #7: the sub-run's tool loop uses the same check; with nothing stored to summarise it
/// stops calling tools and asks the sub-agent to report.
#[tokio::test]
async fn a_sub_run_past_the_threshold_after_its_tools_wraps_up_without_tools() {
    let (_dir, store, runner, requests, peer) = gateway(
        &[kernel::DEFAULT_MODEL_ID],
        vec![
            with_usage("resp_sub_tools", call("call_sub", "no_such_tool"), 40_000),
            responses::completed("resp_report", responses::message("Findings so far.")),
        ],
    )
    .await;
    compact_above(
        &store,
        kernel::DEFAULT_MODEL_ID,
        30_000,
        KEEP_PAST_LAST_TURN,
    );
    let conversation = store
        .create_conversation(Some("Sub".into()), None, None)
        .expect("conversation")
        .id;
    let (_cancel, spec) = sub_run_spec(&conversation, "Look into the build.".into());
    let sink = Arc::new(RecordingSink::default());
    let outcome = runner
        .execute_sub_run(spec, sink.clone())
        .await
        .expect("sub-run wraps up");
    assert_eq!(outcome.content, "Findings so far.");
    assert!(!outcome.cancelled);
    peer.await.expect("gateway served every request");
    let requests = requests.lock().expect("requests").clone();
    assert_eq!(requests.len(), 2);
    assert!(!requests[0]["tools"].as_array().expect("tools").is_empty());
    assert!(requests[1]["tools"].as_array().is_none_or(Vec::is_empty));
    assert!(input_text(&requests[1]).contains("stops calling tools"));
    assert!(sink.0.lock().expect("events").iter().any(
        |event| matches!(event, RunEvent::Phase(p) if p.detail.as_deref().is_some_and(|d| d.contains("stops calling tools")))
    ));
}

/// AGENTS.md (no silent downgrade): when the no-tools report request fails after the threshold
/// stop, the parent gets what was gathered plus a statement that the final report failed, and
/// the parent's view gets the same notice as a phase.
#[tokio::test]
async fn a_failed_wrap_up_report_is_stated_to_the_parent_and_the_user() {
    let failed = json!({"type":"response.failed","response":{"id":"resp_report","status":"failed",
        "error":{"code":"invalid_request_error","message":"wrap-up request rejected"}}});
    let (_dir, store, runner, requests, peer) = gateway(
        &[kernel::DEFAULT_MODEL_ID],
        vec![
            with_usage("resp_sub_tools", call("call_sub", "no_such_tool"), 40_000),
            format!("data: {failed}\n\n"),
        ],
    )
    .await;
    compact_above(
        &store,
        kernel::DEFAULT_MODEL_ID,
        30_000,
        KEEP_PAST_LAST_TURN,
    );
    let conversation = store
        .create_conversation(Some("Sub".into()), None, None)
        .expect("conversation")
        .id;
    let (_cancel, spec) = sub_run_spec(&conversation, "Look into the build.".into());
    let sink = Arc::new(RecordingSink::default());
    let outcome = runner
        .execute_sub_run(spec, sink.clone())
        .await
        .expect("sub-run still returns what it gathered");
    peer.await.expect("gateway served every request");
    assert_eq!(requests.lock().expect("requests").len(), 2);
    assert!(
        outcome.content.contains("final report failed")
            && outcome.content.contains("wrap-up request rejected"),
        "the parent is told the report failed: {:?}",
        outcome.content
    );
    assert!(sink.0.lock().expect("events").iter().any(
        |event| matches!(event, RunEvent::Phase(p) if p.detail.as_deref().is_some_and(|d| d.contains("final report failed")))
    ));
}

/// ADR-018 G: a group member's turn compacts against the window and reserve of the member's
/// own model, not the conversation's.
#[tokio::test]
async fn a_group_member_compacts_against_its_own_models_threshold() {
    let (_dir, store, runner, requests, peer) = gateway(
        &[kernel::DEFAULT_MODEL_ID, LUNA],
        vec![
            responses::completed("resp_summary", responses::message("## Goal\n- Earlier.")),
            responses::completed("resp_member", responses::message("Luna answers.")),
        ],
    )
    .await;
    // Terra keeps the default 892,500-token threshold; only Luna compacts above 20,000.
    compact_above(&store, LUNA, 20_000, 2_000);
    let conversation = store
        .create_conversation(Some("Group".into()), None, None)
        .expect("conversation")
        .id;
    let parent = history(&store, &conversation, 5, 6_000);
    let bot = GroupBot {
        id: "luna".into(),
        name: "Luna".into(),
        model_id: LUNA.into(),
        role: None,
        reasoning_effort: ReasoningEffort::Default,
        palace_id: None,
    };
    let prepared = runner
        .prepare_bot_reply(
            &conversation,
            &parent,
            BotTurn {
                bot: bot.clone(),
                roster: vec![bot],
                history_end: None,
                read_only: false,
                allowed_tools: None,
            },
        )
        .expect("member reply");
    let outcome = runner
        .execute_run(prepared, Arc::new(RecordingSink::default()))
        .await
        .expect("member turn");
    assert_eq!(outcome.content, "Luna answers.");
    peer.await.expect("gateway served every request");
    let requests = requests.lock().expect("requests").clone();
    assert_eq!(requests.len(), 2, "compaction, then the member's request");
    assert!(requests[0]["instructions"]
        .as_str()
        .expect("compactor instructions")
        .contains("context summarization assistant"));
    assert_eq!(requests[1]["model"], LUNA);
    assert!(!input_text(&requests[1]).contains("[h0]"));
    assert_eq!(
        store
            .list_compaction_segments(&conversation)
            .expect("segments")
            .len(),
        1
    );
}

/// The check after the run (pi `_checkCompaction` after `agent_end`): a reply whose reported
/// context ends past the threshold schedules exactly one compaction in the background, after
/// the run has already finished without one.
#[tokio::test]
async fn a_run_that_ends_past_the_threshold_compacts_once_in_the_background() {
    let (_dir, store, runner, requests, peer) = gateway(
        &[kernel::DEFAULT_MODEL_ID],
        vec![
            with_usage(
                "resp_done",
                responses::message("Answered before compaction."),
                31_000,
            ),
            responses::completed("resp_summary", responses::message("## Goal\n- Earlier.")),
        ],
    )
    .await;
    compact_above(
        &store,
        kernel::DEFAULT_MODEL_ID,
        30_000,
        KEEP_PAST_LAST_TURN,
    );
    let conversation = store
        .create_conversation(Some("After".into()), None, None)
        .expect("conversation")
        .id;
    let parent = history(&store, &conversation, 4, 5_000);
    let mut request = message_request(&conversation, "Answer it.");
    request.parent_id = Some(parent);
    let (_, prepared) = runner.prepare_send_message(&request).expect("prepare");
    let sink = Arc::new(RecordingSink::default());
    let outcome = runner
        .execute_run(prepared, sink.clone())
        .await
        .expect("run finishes before compacting");
    assert_eq!(outcome.content, "Answered before compaction.");
    assert_eq!(
        sink.compacting_phases(),
        0,
        "nothing compacted before the reply"
    );
    wait_for_post_turn_compaction(&runner.compacting_conversations, &conversation).await;
    tokio::time::timeout(Duration::from_secs(10), peer)
        .await
        .expect("the background compaction asked the gateway")
        .expect("gateway served every request");
    let requests = requests.lock().expect("requests").clone();
    assert_eq!(requests.len(), 2, "the reply, then one compaction");
    assert!(input_text(&requests[0]).contains("[h0]"));
    assert!(requests[1]["instructions"]
        .as_str()
        .expect("compactor instructions")
        .contains("context summarization assistant"));
    let mut segments = Vec::new();
    for _ in 0..100 {
        segments = store
            .list_compaction_segments(&conversation)
            .expect("segments");
        if !segments.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(segments.len(), 1, "exactly one background compaction");
    assert_eq!(
        sink.compaction_lifecycle(),
        vec![(
            kernel::CompactionReason::Threshold,
            kernel::CompactionOutcome::Compacted,
            false,
            true
        )],
        "the background compaction announces itself too"
    );
}

/// CTX-ITEMS-01: this run's function calls and tool outputs are stored with the reply and sent
/// again, so the check after the run counts them as the last request reported them.
#[tokio::test]
async fn the_check_after_the_run_counts_the_tool_items_the_next_request_carries() {
    // About 9,000 estimated tokens of arguments, stored with the reply and sent again.
    let arguments = json!({"q": "abcd ".repeat(7_200)}).to_string();
    let big_call = json!([{"type":"function_call","status":"completed","id":"fc_call_big",
        "call_id":"call_big","name":"no_such_tool","arguments":arguments}]);
    let (_dir, store, runner, requests, peer) = gateway(
        &[kernel::DEFAULT_MODEL_ID],
        vec![
            with_usage("resp_tools", big_call, 19_000),
            with_usage(
                "resp_done",
                responses::message("Done with the tool."),
                31_000,
            ),
            responses::completed("resp_summary", responses::message("## Goal\n- Earlier.")),
        ],
    )
    .await;
    // The reply carries about 9,000 tokens of items: keeping 16,000 reaches past it, `[h3]` and
    // `[h2]`, so the cut lands on the `[h2]` user message (CTX-SUM-01).
    compact_above(&store, kernel::DEFAULT_MODEL_ID, 30_000, 16_000);
    let conversation = store
        .create_conversation(Some("Items".into()), None, None)
        .expect("conversation")
        .id;
    let parent = history(&store, &conversation, 4, 5_000);
    let mut request = message_request(&conversation, "Look it up.");
    request.parent_id = Some(parent);
    let (_, prepared) = runner.prepare_send_message(&request).expect("prepare");
    let outcome = runner
        .execute_run(prepared, Arc::new(RecordingSink::default()))
        .await
        .expect("run");
    assert_eq!(outcome.content, "Done with the tool.");
    wait_for_post_turn_compaction(&runner.compacting_conversations, &conversation).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let served = requests.lock().expect("requests").clone();
    peer.abort();
    assert_eq!(
        served.len(),
        3,
        "the run's two requests, then the compaction"
    );
    assert!(served[2]["instructions"]
        .as_str()
        .expect("compactor instructions")
        .contains("context summarization assistant"));
    assert_eq!(
        store
            .list_compaction_segments(&conversation)
            .expect("segments")
            .len(),
        1
    );
}
