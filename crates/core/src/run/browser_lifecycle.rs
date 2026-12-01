//! Browser HandOff / TakeOver lifecycle hooks (Section 6.7 / R-09 / M14).
//!
//! Per M14 (Card 4.1), a conversation's browsing TaskSpace persists across replies;
//! normal root-run completion NEVER closes the space. Closing occurs ONLY on explicit
//! user close (`release_browser_space`), conversation delete, app exit, or explicit
//! `finish_space`.

use kernel::{BrowserControlState, BrowserDriver, EventSink, RunEvent, RunPhase, Store};

use crate::run::events::RunTraceRecorder;

/// If the conversation previously handed off browser control (`BrowserControlState::HandedOff`),
/// explicitly calls `take_over_space` at the start of the new turn to reclaim control (Section 6.7 / R-09).
pub(crate) async fn resume_handed_off_browser_if_needed(
    store: &dyn Store,
    browser: &dyn BrowserDriver,
    conversation_id: &str,
    browser_control_state: BrowserControlState,
    trace: &RunTraceRecorder<'_>,
    sink: &dyn EventSink,
) {
    if browser_control_state != BrowserControlState::HandedOff {
        return;
    }
    let spaces = match browser.list_spaces().await {
        Ok(list) => list,
        Err(err) => {
            tracing::warn!(
                code = "BRW-032",
                conversation_id = %conversation_id,
                error = %err,
                "Failed to list browser spaces while resuming HandedOff conversation"
            );
            return;
        }
    };
    let mut took_over_space_id: Option<String> = None;
    for space in spaces
        .into_iter()
        .filter(|s| s.conversation_id.as_deref() == Some(conversation_id))
    {
        match browser.take_over_space(&space.space_id).await {
            Ok(updated) => {
                took_over_space_id = Some(updated.space_id.clone());
                sink.emit(RunEvent::BrowserSpaceUpdated(updated));
                trace.record(
                    RunPhase::CompilingPrompt,
                    0,
                    0,
                    0,
                    "browser_take_over",
                    None,
                    format!("space_id={}", space.space_id),
                );
            }
            Err(err) => {
                tracing::warn!(
                    code = "BRW-033",
                    conversation_id = %conversation_id,
                    space_id = %space.space_id,
                    error = %err,
                    "take_over_space failed when resuming HandedOff browser space"
                );
            }
        }
    }
    let (next_state, space_update) = match took_over_space_id.as_deref() {
        Some(sid) => (BrowserControlState::Agent, Some(Some(sid))),
        None => (BrowserControlState::Idle, Some(None)),
    };
    if let Err(err) = store.update_conversation_browser_state(
        conversation_id,
        None,
        Some(next_state),
        space_update,
    ) {
        tracing::warn!(
            code = "BRW-034",
            conversation_id = %conversation_id,
            error = %err,
            "Failed to update conversation browser control state after take_over"
        );
    }
}
