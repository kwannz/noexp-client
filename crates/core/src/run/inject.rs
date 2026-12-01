//! Unified run message injection (`crates/core/src/run/inject.rs`, Layer 2 — R11 / R6).
//!
//! Single canonical entry point `inject` shared by background command wake-ups (R11)
//! and mid-run queued user messages (Card 6 R6):
//! - When the target run (or conversation's active root run) is in progress, the message
//!   is queued and inserted into the active run loop before the next model turn (between
//!   tool batches, or before finalizing an active turn).
//! - When the conversation is idle, a new run is spawned automatically with the injected
//!   message.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use kernel::{AppError, AppResult, EventSink, RunPhase, SendMessageRequest};

use crate::run::events::RunTraceRecorder;
use crate::run::memory_recall::{
    is_untrusted_user_node, record_untrusted_snippet, UntrustedCorpusRegistry,
};
use crate::run::runner::RunEngine;

/// Message injected into an active run or used to wake an idle conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InjectedMessage {
    /// Logical origin label (e.g. `"system:background_cmd"` or `"user"`).
    pub source: String,
    /// Full message text delivered to the model.
    pub content: String,
}

impl InjectedMessage {
    pub fn system(source: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            content: content.into(),
        }
    }

    pub fn format_for_turn(&self) -> String {
        if self.source.starts_with("system:") {
            format!("[System Event ({})]\n{}", self.source, self.content)
        } else {
            self.content.clone()
        }
    }
}

/// Outcome returned by the unified `inject` entrypoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InjectOutcome {
    /// Conversation had an active run; message was queued for delivery before the next model turn.
    QueuedIntoActiveRun { run_id: String },
    /// Conversation was idle; a new run was started with the injected message.
    StartedNewRun {
        run_id: String,
        assistant_message_id: String,
    },
}

#[derive(Default)]
struct InjectState {
    active_by_conversation: HashMap<String, String>,
    queues_by_run: HashMap<String, VecDeque<InjectedMessage>>,
}

/// Thread-safe registry tracking active root runs per conversation and pending injected messages.
#[derive(Default)]
pub struct InjectRegistry {
    state: Mutex<InjectState>,
}

/// RAII guard unregistering a conversation's active root run from `InjectRegistry` on drop.
pub(crate) struct ActiveConversationRunGuard {
    registry: Arc<InjectRegistry>,
    conversation_id: String,
    run_id: String,
}

impl Drop for ActiveConversationRunGuard {
    fn drop(&mut self) {
        let mut guard = match self.registry.state.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let is_same = match guard.active_by_conversation.get(&self.conversation_id) {
            Some(current) => current == &self.run_id,
            None => false,
        };
        if is_same {
            guard.active_by_conversation.remove(&self.conversation_id);
        }
        guard.queues_by_run.remove(&self.run_id);
    }
}

impl InjectRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn register_active_run(
        self: &Arc<Self>,
        conversation_id: &str,
        run_id: &str,
    ) -> ActiveConversationRunGuard {
        let mut guard = match self.state.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard
            .active_by_conversation
            .insert(conversation_id.to_string(), run_id.to_string());
        guard
            .queues_by_run
            .entry(run_id.to_string())
            .or_insert_with(VecDeque::new);
        ActiveConversationRunGuard {
            registry: Arc::clone(self),
            conversation_id: conversation_id.to_string(),
            run_id: run_id.to_string(),
        }
    }

    pub fn active_run_for_conversation(&self, conversation_id: &str) -> Option<String> {
        let guard = match self.state.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.active_by_conversation.get(conversation_id).cloned()
    }

    pub fn enqueue_for_run(&self, run_id: &str, message: InjectedMessage) -> bool {
        let mut guard = match self.state.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        match guard.queues_by_run.get_mut(run_id) {
            Some(queue) => {
                queue.push_back(message);
                true
            }
            None => false,
        }
    }

    pub fn drain_for_run(&self, run_id: &str) -> Vec<InjectedMessage> {
        let mut guard = match self.state.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        match guard.queues_by_run.get_mut(run_id) {
            Some(queue) => queue.drain(..).collect(),
            None => Vec::new(),
        }
    }
}

/// Unified `inject` entrypoint (M18 R11 / R6):
/// - If `run_id` (or the conversation's active root run) is active, queues `message` into
///   the active run loop so it is delivered before the next model turn (between tool batches).
/// - If the conversation is idle, triggers a new run with `message`.
pub fn inject(
    engine: &RunEngine,
    conversation_id: &str,
    run_id: Option<&str>,
    message: InjectedMessage,
    sink: Arc<dyn EventSink>,
) -> AppResult<InjectOutcome> {
    let clean_conv = conversation_id.trim();
    if clean_conv.is_empty() {
        return Err(AppError::InvalidInput(
            "inject requires a non-empty conversation_id".to_string(),
        ));
    }
    if message.content.trim().is_empty() {
        return Err(AppError::InvalidInput(
            "inject requires non-empty message content".to_string(),
        ));
    }

    let candidate_run_id = match run_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(explicit) => Some(explicit.to_string()),
        None => engine.injections.active_run_for_conversation(clean_conv),
    };

    if let Some(active_run_id) = candidate_run_id {
        if engine.injections.enqueue_for_run(&active_run_id, message.clone()) {
            tracing::info!(
                module = "RUN",
                code = "RUN-060",
                conversation_id = %clean_conv,
                run_id = %active_run_id,
                source = %message.source,
                "Queued injected message into active run"
            );
            return Ok(InjectOutcome::QueuedIntoActiveRun {
                run_id: active_run_id,
            });
        }
    }

    let conv = engine.store.get_conversation(clean_conv)?;
    let formatted_content = message.format_for_turn();
    let req = SendMessageRequest {
        conversation_id: clean_conv.to_string(),
        parent_id: None,
        content: formatted_content,
        model: Some(conv.active_model),
        skill_id: conv.skill_id,
        attachments: Vec::new(),
        enable_thinking: false,
        enable_browser: false,
        reasoning_effort: Some(conv.reasoning_effort), direct_delegations: Vec::new(), preload_skills: Vec::new(),
    };
    let (started, start_gate) = engine.spawn_send_message_gated(req, sink)?;
    start_gate.release();
    tracing::info!(
        module = "RUN",
        code = "RUN-061",
        conversation_id = %clean_conv,
        run_id = %started.run_id,
        source = %message.source,
        "Started new run via unified inject on idle conversation"
    );
    Ok(InjectOutcome::StartedNewRun {
        run_id: started.run_id,
        assistant_message_id: started.assistant_message_id,
    })
}

/// Drains any pending injected messages for `run_id` and appends them to the active
/// OpenAI / Claude message vectors before the next model turn. When `assistant_reply` is
/// non-empty (e.g. a text-only turn that is continuing because an injected message arrived),
/// records the assistant's reply first so provider turn alternation stays valid.
/// Returns `true` if at least one message was injected.
#[allow(clippy::too_many_arguments)]
pub(crate) fn drain_injected_into_messages(
    registry: &InjectRegistry,
    untrusted_corpus: &UntrustedCorpusRegistry,
    conversation_id: &str,
    run_id: &str,
    turn: u32,
    is_claude: bool,
    assistant_reply: Option<&str>,
    openai_messages: &mut Vec<Value>,
    claude_messages: &mut Vec<Value>,
    tainted_by_untrusted: &mut bool,
    untrusted_sources: &mut Vec<String>,
    trace: &RunTraceRecorder<'_>,
) -> bool {
    let drained = registry.drain_for_run(run_id);
    if drained.is_empty() {
        return false;
    }
    if let Some(reply) = assistant_reply.filter(|s| !s.trim().is_empty()) {
        if is_claude {
            claude_messages.push(json!({ "role": "assistant", "content": reply }));
        } else {
            openai_messages.push(json!({ "role": "assistant", "content": reply }));
        }
    }
    for msg in &drained {
        let formatted = msg.format_for_turn();
        if msg.source.starts_with("system:") || is_untrusted_user_node(&formatted) {
            *tainted_by_untrusted = true;
            record_untrusted_snippet(untrusted_corpus, conversation_id, &formatted);
            let clipped: String = formatted.trim().chars().take(8_000).collect();
            if !clipped.is_empty() {
                untrusted_sources.push(clipped);
            }
        }
        if is_claude {
            claude_messages.push(json!({
                "role": "user",
                "content": formatted,
            }));
        } else {
            openai_messages.push(json!({
                "role": "user",
                "content": formatted,
            }));
        }
        let preview: String = msg.content.chars().take(200).collect();
        trace.record(
            RunPhase::CompilingPrompt,
            turn,
            0,
            0,
            "inject_delivered",
            None,
            format!("source={} preview={preview}", msg.source),
        );
    }
    true
}
