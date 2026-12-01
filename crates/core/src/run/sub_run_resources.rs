//! Sub-run owned resource handles & lifecycle tracking (Card 4.2 / M14).
//!
//! Keeps `sub_run.rs` well under the 1,000-line ceiling while enforcing:
//! - Non-copyable `OwnedPageHandle` (`!Copy`, `!Clone`) bound to `(run_id, space_id, page_label)`.
//! - `RunResourceRegistry` tracking every resource created by a `run_id` so run-end assertions
//!   verify `owned_resources(run_id) == 0` and clean up + log `RUN-060` defects if anything leaked.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use chrono::Utc;
use serde_json::{json, Value};
use tokio::sync::{watch, OwnedSemaphorePermit, Semaphore};
use uuid::Uuid;

use kernel::{
    AppError, AppResult, BrowserControlState, BrowserDriver, EventSink, RunEvent, RunPhase,
    RunPhasePayload, Store, StoredOutput, ToolCallRequest,
};

/// Non-copyable ownership handle for a single sub-run browser page inside a conversation's space.
/// Intentionally implements neither `Copy` nor `Clone` so only one holder owns a page at a time.
#[derive(Debug)]
pub struct OwnedPageHandle {
    run_id: String,
    space_id: String,
    page_label: String,
}

impl OwnedPageHandle {
    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    pub fn space_id(&self) -> &str {
        &self.space_id
    }

    pub fn page_label(&self) -> &str {
        &self.page_label
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OwnedPageRecord {
    space_id: String,
    page_label: String,
}

/// Tracks active resources owned by each run so run completion can assert zero leaked resources.
#[derive(Debug, Clone, Default)]
pub struct RunResourceRegistry {
    pages_by_run: Arc<Mutex<HashMap<String, Vec<OwnedPageRecord>>>>,
}

impl RunResourceRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock_pages(&self) -> std::sync::MutexGuard<'_, HashMap<String, Vec<OwnedPageRecord>>> {
        match self.pages_by_run.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub fn register_page(&self, run_id: &str, space_id: &str, page_label: &str) {
        let mut map = self.lock_pages();
        let entry = map.entry(run_id.to_string()).or_default();
        let rec = OwnedPageRecord {
            space_id: space_id.to_string(),
            page_label: page_label.to_string(),
        };
        if !entry.contains(&rec) {
            entry.push(rec);
        }
    }

    pub fn unregister_page(&self, run_id: &str, space_id: &str, page_label: &str) -> bool {
        let mut map = self.lock_pages();
        let removed = if let Some(list) = map.get_mut(run_id) {
            let before = list.len();
            list.retain(|r| !(r.space_id == space_id && r.page_label == page_label));
            let empty = list.is_empty();
            let changed = list.len() < before;
            if empty {
                map.remove(run_id);
            }
            changed
        } else {
            false
        };
        removed
    }

    /// Returns total number of tracked resources currently owned by `run_id`.
    pub fn owned_resources(&self, run_id: &str) -> usize {
        let map = self.lock_pages();
        match map.get(run_id) {
            Some(list) => list.len(),
            None => 0,
        }
    }

    /// Verifies `owned_resources(run_id) == 0` at run exit; if any leaked resources remain,
    /// logs a `RUN-060` defect and forcibly closes them. Returns the number of leaked resources found.
    pub async fn assert_and_cleanup_run_resources(
        &self,
        run_id: &str,
        browser: &dyn BrowserDriver,
    ) -> usize {
        if self.owned_resources(run_id) == 0 {
            return 0;
        }
        let leaked: Vec<OwnedPageRecord> = {
            let mut map = self.lock_pages();
            match map.remove(run_id) {
                Some(list) => list,
                None => Vec::new(),
            }
        };
        if leaked.is_empty() {
            return 0;
        }
        let leaked_count = leaked.len();
        tracing::error!(
            module = "RUN",
            code = "RUN-060",
            run_id = %run_id,
            leaked_count,
            "Run ended with non-zero owned resources; forcing cleanup"
        );
        for rec in leaked {
            if let Err(err) = browser.close_page(&rec.space_id, &rec.page_label).await {
                tracing::warn!(
                    module = "RUN",
                    code = "RUN-060",
                    run_id = %run_id,
                    space_id = %rec.space_id,
                    page_label = %rec.page_label,
                    error = %err,
                    "Failed closing leaked browser page during run-end cleanup"
                );
            }
        }
        leaked_count
    }
}

/// Resolves or allocates the conversation's persistent browsing space and allocates a fresh
/// per-sub-run page (`newPage()`) tracked in `RunResourceRegistry`.
pub(crate) async fn allocate_sub_run_page_for_conversation(
    store: &dyn Store,
    browser: &dyn BrowserDriver,
    registry: &RunResourceRegistry,
    run_id: &str,
    conversation_id: &str,
    sink: &dyn EventSink,
) -> AppResult<OwnedPageHandle> {
    let existing_spaces = match browser.list_spaces().await {
        Ok(list) => list,
        Err(err) => {
            tracing::warn!(
                code = "BRW-012",
                run_id = %run_id,
                error = %err,
                "Failed listing browser spaces before sub-run page allocation"
            );
            Vec::new()
        }
    };
    let (preferred_profile, persisted_space_id) = match store.get_conversation(conversation_id) {
        Ok(conv) => (conv.browser_profile_id, conv.browser_space_id),
        Err(err) => {
            tracing::warn!(
                code = "BRW-034",
                run_id = %run_id,
                conversation_id = %conversation_id,
                error = %err,
                "Failed reading conversation browser state before sub-run page allocation"
            );
            (None, None)
        }
    };

    let matched = persisted_space_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|sid| existing_spaces.iter().find(|s| s.space_id == sid))
        .or_else(|| {
            existing_spaces
                .iter()
                .find(|s| s.conversation_id.as_deref() == Some(conversation_id))
        });

    let space_id = match matched {
        Some(space) => space.space_id.clone(),
        None => {
            let allocated = browser
                .allocate_space_with_profile(Some(conversation_id.to_string()), preferred_profile)
                .await?;
            if let Err(err) = store.update_conversation_browser_state(
                conversation_id,
                None,
                Some(BrowserControlState::Agent),
                Some(Some(&allocated.space_id)),
            ) {
                tracing::warn!(
                    code = "BRW-034",
                    run_id = %run_id,
                    conversation_id = %conversation_id,
                    space_id = %allocated.space_id,
                    error = %err,
                    "Failed persisting conversation browser_space_id for sub-run"
                );
            }
            sink.emit(RunEvent::BrowserSpaceUpdated(allocated.clone()));
            allocated.space_id
        }
    };

    let page_label = browser.allocate_page(&space_id).await?;
    registry.register_page(run_id, &space_id, &page_label);
    Ok(OwnedPageHandle {
        run_id: run_id.to_string(),
        space_id,
        page_label,
    })
}

/// Deterministically closes a sub-run's owned page and unregisters it from `RunResourceRegistry`.
pub(crate) async fn release_sub_run_page(
    handle: OwnedPageHandle,
    browser: &dyn BrowserDriver,
    registry: &RunResourceRegistry,
) {
    if let Err(err) = browser.close_page(&handle.space_id, &handle.page_label).await {
        tracing::warn!(
            module = "BRW",
            code = "BRW-042",
            run_id = %handle.run_id,
            space_id = %handle.space_id,
            page_label = %handle.page_label,
            error = %err,
            "Failed closing sub-run browser page on exit"
        );
    }
    registry.unregister_page(&handle.run_id, &handle.space_id, &handle.page_label);
}

/// Acquires a dedicated sub-run execution slot (separate from per-turn tool-call slots)
/// while honoring immediate parent cancellation (M14 / Card 4.2).
pub(crate) async fn acquire_sub_run_slot(
    slots: &Arc<Semaphore>,
    cancel_rx: &mut watch::Receiver<bool>,
) -> AppResult<Option<OwnedSemaphorePermit>> {
    if *cancel_rx.borrow() {
        return Ok(None);
    }
    let sem = Arc::clone(slots);
    tokio::select! {
        biased;
        _ = async {
            while !*cancel_rx.borrow() {
                if cancel_rx.changed().await.is_err() {
                    std::future::pending::<()>().await;
                }
            }
        } => Ok(None),
        permit = sem.acquire_owned() => match permit {
            Ok(p) => Ok(Some(p)),
            Err(err) => Err(AppError::Internal(format!("Sub-run slot semaphore closed: {err}"))),
        }
    }
}

/// Persists a sub-run's tool output as a verifiable `StoredOutput` (`ref_sub_...`) so
/// evidence verification can prove every claimed finding came from stored tool output.
pub(crate) fn persist_sub_run_evidence_ref(
    store: &dyn Store,
    conversation_id: &str,
    sub_run_id: &str,
    tool_name: &str,
    raw: &str,
) -> Option<String> {
    if raw.trim().is_empty() {
        return None;
    }
    let short_id: String = Uuid::new_v4().to_string().chars().take(8).collect();
    let ref_id = format!("ref_sub_{short_id}");
    let preview: String = raw.chars().take(240).collect();
    let entry = StoredOutput {
        ref_id: ref_id.clone(),
        source: format!("sub_run:{sub_run_id}:{tool_name}"),
        preview,
        content: raw.to_string(),
        total_chars: raw.chars().count(),
        created_at: Utc::now().to_rfc3339(),
    };
    match store.save_stored_output_for_conversation(Some(conversation_id), &entry) {
        Ok(_saved) => Some(ref_id),
        Err(err) => {
            tracing::warn!(
                code = "RUN-016",
                sub_run_id = %sub_run_id,
                tool = %tool_name,
                error = %err,
                "Failed to persist sub-run tool evidence reference"
            );
            None
        }
    }
}

pub(crate) struct AbortOnDrop(pub(crate) tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(crate) fn emit_sub_phase(
    sink: &dyn EventSink,
    run_id: &str,
    conversation_id: &str,
    phase: RunPhase,
    detail: Option<String>,
) {
    sink.emit(RunEvent::Phase(RunPhasePayload {
        run_id: run_id.to_string(),
        conversation_id: conversation_id.to_string(),
        message_id: format!("sub-msg-{run_id}"),
        phase,
        detail,
        seq: None,
        terminal: phase.is_terminal(),
    }));
}

pub(crate) fn append_assistant_tool_calls(
    is_claude: bool,
    content: &str,
    tool_calls: &[ToolCallRequest],
    openai_messages: &mut Vec<Value>,
    claude_messages: &mut Vec<Value>,
) {
    if is_claude {
        let mut assistant_blocks: Vec<Value> = Vec::new();
        if !content.is_empty() {
            assistant_blocks.push(json!({ "type": "text", "text": content }));
        }
        for tc in tool_calls {
            let input_val: Value = match serde_json::from_str(&tc.arguments) {
                Ok(v) => v,
                Err(_) => json!({}),
            };
            assistant_blocks.push(json!({
                "type": "tool_use",
                "id": tc.id,
                "name": tc.name,
                "input": input_val,
            }));
        }
        claude_messages.push(json!({ "role": "assistant", "content": assistant_blocks }));
    } else {
        let tc_json: Vec<Value> = tool_calls
            .iter()
            .map(|tc| {
                json!({
                    "id": tc.id,
                    "type": "function",
                    "function": { "name": tc.name, "arguments": tc.arguments }
                })
            })
            .collect();
        let content_val = if content.is_empty() {
            Value::Null
        } else {
            Value::String(content.to_string())
        };
        openai_messages.push(json!({
            "role": "assistant",
            "content": content_val,
            "tool_calls": tc_json,
        }));
    }
}

/// Forwards user-actionable events from sub-runs to the parent sink while suppressing
/// sub-run streaming deltas/done/error so the parent conversation bubble remains clean.
pub(crate) struct SubRunForwardingSink {
    pub(crate) inner: Arc<dyn EventSink>,
}

impl EventSink for SubRunForwardingSink {
    fn emit(&self, event: RunEvent) {
        match event {
            RunEvent::Phase(_)
            | RunEvent::BackgroundTaskUpdated(_)
            | RunEvent::AskRequired(_)
            | RunEvent::AskResolved(_)
            | RunEvent::BrowserSpaceUpdated(_)
            | RunEvent::SshStatusUpdated(_)
            | RunEvent::MemoryRemembered(_) => self.inner.emit(event),
            RunEvent::Reasoning(_)
            | RunEvent::Delta(_)
            | RunEvent::AttemptReset(_)
            | RunEvent::Done(_)
            | RunEvent::Error(_)
            | RunEvent::TerminalStreamChunk(_) => {}
        }
    }
}

/// Ensures the sub-run owns a dedicated browser page if the batch contains `ego_browser_run`,
/// returning `(Option<space_id>, Option<page_label>)` for lock-key derivation and tool routing.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn ensure_sub_run_page_for_batch(
    batch_uses_browser: bool,
    owned_page_slot: &Arc<Mutex<Option<OwnedPageHandle>>>,
    store: &dyn Store,
    browser: &dyn BrowserDriver,
    registry: &RunResourceRegistry,
    run_id: &str,
    conversation_id: &str,
    sink: &dyn EventSink,
) -> AppResult<(Option<String>, Option<String>)> {
    if batch_uses_browser {
        let needs_page = match owned_page_slot.lock() {
            Ok(g) => g.is_none(),
            Err(poisoned) => poisoned.into_inner().is_none(),
        };
        if needs_page {
            let handle = allocate_sub_run_page_for_conversation(
                store,
                browser,
                registry,
                run_id,
                conversation_id,
                sink,
            )
            .await?;
            let mut guard = match owned_page_slot.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            *guard = Some(handle);
        }
    }
    let guard = match owned_page_slot.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    Ok(match guard.as_ref() {
        Some(h) => (
            Some(h.space_id().to_string()),
            Some(h.page_label().to_string()),
        ),
        None => (None, None),
    })
}
