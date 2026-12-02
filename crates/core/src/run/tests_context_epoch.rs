//! CTX-ACCT-01: a request's usage measures the context that was compiled and sent, so it is
//! stamped with the context epoch read before the prompt was assembled. A context change made
//! while the request streams (a mute, or a compaction saved by the previous run's detached
//! post-turn compaction) leaves that usage stale.

use std::sync::Arc;

use kernel::{CompactionLevel, EventSink, MessageRole, RunEvent, Store};
use store::SqliteStore;
use tokio::net::TcpListener;

use crate::tests::{responses, setup_runner_with_gateway, terra_directory};

struct NullSink;

impl EventSink for NullSink {
    fn emit(&self, _event: RunEvent) {}
}

/// What changes the context while the gateway is still answering.
enum MidStreamEdit {
    MuteEarlierMessage,
    SaveCompactionSegment,
}

/// Runs one reply whose gateway (a loopback peer on a real socket) applies `edit` to the store
/// after it has received the request and before it answers with usage 4020. Returns the stored
/// budget's reported context afterwards.
async fn reported_context_after_mid_stream(edit: MidStreamEdit) -> Option<u32> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("local model gateway");
    let (_directory, store, runner) =
        setup_runner_with_gateway(listener.local_addr().expect("address"), 0, 0.0);
    let conversation = store
        .create_conversation(Some("Epoch test".into()), None, None)
        .expect("conversation")
        .id;
    let earlier_user = store
        .add_message_branch(
            &conversation,
            None,
            MessageRole::User,
            None,
            "An earlier question".into(),
            None,
            vec![],
            None,
        )
        .expect("earlier question");
    let earlier_reply = store
        .add_message_branch(
            &conversation,
            Some(earlier_user.id.clone()),
            MessageRole::Assistant,
            None,
            "An earlier answer".into(),
            None,
            vec![],
            None,
        )
        .expect("earlier answer");

    let peer_store: Arc<SqliteStore> = Arc::clone(&store);
    let peer_conversation = conversation.clone();
    let gateway = tokio::spawn(async move {
        let (socket, _request) = responses::accept_with(&listener, &terra_directory()).await;
        match edit {
            MidStreamEdit::MuteEarlierMessage => {
                peer_store
                    .set_message_muted(&peer_conversation, &earlier_user.id, true)
                    .expect("mute while streaming");
            }
            MidStreamEdit::SaveCompactionSegment => {
                peer_store
                    .save_compaction_segment(&kernel::CompactionSegment {
                        id: String::new(),
                        conversation_id: peer_conversation.clone(),
                        level: CompactionLevel::Summary,
                        start_message_id: earlier_user.id.clone(),
                        end_message_id: earlier_reply.id.clone(),
                        message_count: 2,
                        original_tokens: 10,
                        compacted_tokens: 4,
                        saved_tokens: 6,
                        summary_text: "Asked earlier; answered earlier.".into(),
                        restored: false,
                        created_at: String::new(),
                    })
                    .expect("compaction saved while streaming");
            }
        }
        let event = serde_json::json!({"type":"response.completed","response":{
            "id":"resp_epoch","status":"completed","output":responses::message("Done."),
            "usage":{"input_tokens":4000,"output_tokens":20,"total_tokens":4020}
        }});
        responses::reply(
            socket,
            "200 OK",
            "text/event-stream",
            &format!("data: {event}\n\n"),
        )
        .await;
    });

    let request = crate::tests::message_request(&conversation, "A new question");
    let (_, work) = runner.prepare_send_message(&request).expect("prepare run");
    runner
        .execute_run(work, Arc::new(NullSink))
        .await
        .expect("run");
    gateway.await.expect("gateway peer");
    store
        .get_token_budget(&conversation)
        .expect("stored budget")
        .reported_context_tokens
}

#[tokio::test]
async fn usage_of_a_request_streamed_across_a_mute_does_not_anchor_the_count() {
    assert_eq!(
        reported_context_after_mid_stream(MidStreamEdit::MuteEarlierMessage).await,
        None,
        "the request measured the context from before the mute"
    );
}

#[tokio::test]
async fn usage_of_a_request_streamed_across_a_saved_compaction_does_not_anchor_the_count() {
    assert_eq!(
        reported_context_after_mid_stream(MidStreamEdit::SaveCompactionSegment).await,
        None,
        "the request measured the context from before the compaction"
    );
}

#[tokio::test]
async fn usage_of_a_request_with_no_context_change_anchors_the_count() {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("local model gateway");
    let (_directory, store, runner) =
        setup_runner_with_gateway(listener.local_addr().expect("address"), 0, 0.0);
    let conversation = store
        .create_conversation(Some("Epoch test".into()), None, None)
        .expect("conversation")
        .id;
    let gateway = tokio::spawn(async move {
        let (socket, _request) = responses::accept_with(&listener, &terra_directory()).await;
        let event = serde_json::json!({"type":"response.completed","response":{
            "id":"resp_epoch","status":"completed","output":responses::message("Done."),
            "usage":{"input_tokens":4000,"output_tokens":20,"total_tokens":4020}
        }});
        responses::reply(
            socket,
            "200 OK",
            "text/event-stream",
            &format!("data: {event}\n\n"),
        )
        .await;
    });
    let request = crate::tests::message_request(&conversation, "A new question");
    let (_, work) = runner.prepare_send_message(&request).expect("prepare run");
    runner
        .execute_run(work, Arc::new(NullSink))
        .await
        .expect("run");
    gateway.await.expect("gateway peer");
    assert_eq!(
        store
            .get_token_budget(&conversation)
            .expect("stored budget")
            .reported_context_tokens,
        Some(4020)
    );
}
