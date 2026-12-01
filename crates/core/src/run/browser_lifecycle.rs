//! Browser HandOff / TakeOver / normal-end `finish_space` lifecycle hooks (Section 6.7 / R-09).

use kernel::{BrowserControlState, BrowserDriver, EventSink, HarnessEvent, HarnessPhase, Store};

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
    let mut took_over_any = false;
    for space in spaces
        .into_iter()
        .filter(|s| s.conversation_id.as_deref() == Some(conversation_id))
    {
        match browser.take_over_space(&space.space_id).await {
            Ok(updated) => {
                took_over_any = true;
                sink.emit(HarnessEvent::BrowserSpaceUpdated(updated));
                trace.record(
                    HarnessPhase::CompilingPrompt,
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
    let next_state = if took_over_any {
        BrowserControlState::Agent
    } else {
        BrowserControlState::Idle
    };
    if let Err(err) =
        store.update_conversation_browser_state(conversation_id, None, Some(next_state))
    {
        tracing::warn!(
            code = "BRW-034",
            conversation_id = %conversation_id,
            error = %err,
            "Failed to update conversation browser control state after take_over"
        );
    }
}

/// Releases noexp-created browser TaskSpaces when a root run completes normally (Section 6.7 / R-09).
/// Never called on errors, cancellations, or `HandedOff` endings.
pub(crate) async fn finish_conversation_browser_spaces_on_normal_end(
    store: &dyn Store,
    browser: &dyn BrowserDriver,
    conversation_id: &str,
    trace: &RunTraceRecorder<'_>,
) {
    let spaces = match browser.list_spaces().await {
        Ok(list) => list,
        Err(err) => {
            tracing::warn!(
                code = "BRW-035",
                conversation_id = %conversation_id,
                error = %err,
                "Failed to list browser spaces on normal run completion"
            );
            return;
        }
    };
    let mut finished_any = false;
    for space in spaces
        .into_iter()
        .filter(|s| s.conversation_id.as_deref() == Some(conversation_id))
    {
        match browser.finish_space(&space.space_id).await {
            Ok(true) => {
                finished_any = true;
                trace.record(
                    HarnessPhase::Completed,
                    0,
                    0,
                    0,
                    "browser_space_finished",
                    None,
                    format!("space_id={}", space.space_id),
                );
            }
            Ok(false) => {}
            Err(err) => {
                tracing::warn!(
                    code = "BRW-036",
                    conversation_id = %conversation_id,
                    space_id = %space.space_id,
                    error = %err,
                    "Failed to finish browser space on normal run completion"
                );
            }
        }
    }
    if finished_any {
        if let Err(err) = store.update_conversation_browser_state(
            conversation_id,
            None,
            Some(BrowserControlState::Idle),
        ) {
            tracing::warn!(
                code = "BRW-037",
                conversation_id = %conversation_id,
                error = %err,
                "Failed to reset conversation browser control state to Idle"
            );
        }
    }
}
