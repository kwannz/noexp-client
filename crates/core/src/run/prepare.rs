//! Run preparation & background spawn helpers extracted from `runner.rs` (Rule 10).

use std::sync::Arc;
use std::time::Instant;

use tokio::sync::oneshot;
use uuid::Uuid;

use kernel::{
    AppError, AppResult, EventSink, MessageRole, ReasoningEffort, RetryMessageRequest,
    SendMessageRequest,
};

fn resolve_effective_reasoning(
    requested_effort: Option<ReasoningEffort>,
    requested_thinking: bool,
    conversation_effort: ReasoningEffort,
) -> (ReasoningEffort, bool) {
    let effort = requested_effort.unwrap_or_else(|| {
        if conversation_effort.is_thinking() {
            conversation_effort
        } else {
            ReasoningEffort::for_thinking(requested_thinking)
        }
    });
    (effort, effort.is_thinking())
}

use crate::prompt::text_gen::is_placeholder_title;
use crate::run::compaction_notice::refuse_reply_while_compacting_by_hand;
use crate::run::protocol_helpers::derive_conversation_title;
use crate::run::runner::{PreparedRun, RunEngine};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct RunStartedResponse {
    pub run_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub user_message_id: Option<String>,
    pub assistant_message_id: String,
}

/// Explicit RAII ordering gate for spawned runs (Card 3 / M13 #6).
/// Holds the spawned task at a zero-sleep `oneshot` barrier until the caller finishes
/// registering run metadata or dispatching the response, then releases immediately on
/// [`SpawnStartGate::release`] or `Drop`.
pub struct SpawnStartGate {
    tx: Option<oneshot::Sender<()>>,
}

impl SpawnStartGate {
    fn new(tx: oneshot::Sender<()>) -> Self {
        Self { tx: Some(tx) }
    }

    /// Explicitly signals the spawned run task to begin executing immediately.
    pub fn release(mut self) {
        if let Some(tx) = self.tx.take() {
            if tx.send(()).is_err() {
                tracing::debug!(
                    code = "RUN-021",
                    "Spawned run task dropped before start gate was released"
                );
            }
        }
    }
}

impl Drop for SpawnStartGate {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            if tx.send(()).is_err() {
                tracing::debug!(
                    code = "RUN-021",
                    "Spawned run task dropped before start gate auto-released"
                );
            }
        }
    }
}

impl RunEngine {
    /// Persists the user message + placeholder assistant node and registers the run so the
    /// caller can return `RunStartedResponse` immediately and drive `execute_run` asynchronously.
    pub fn prepare_send_message(
        &self,
        req: &SendMessageRequest,
    ) -> AppResult<(RunStartedResponse, PreparedRun)> {
        self.prepare_send_message_with_run_id(req, None)
    }

    pub(crate) fn prepare_send_message_with_run_id(
        &self,
        req: &SendMessageRequest,
        explicit_run_id: Option<String>,
    ) -> AppResult<(RunStartedResponse, PreparedRun)> {
        if req.content.trim().is_empty() && req.attachments.is_empty() {
            return Err(AppError::InvalidInput(
                "Message content or attachments must be provided".to_string(),
            ));
        }
        kernel::validate_message_attachments(&req.attachments)?;
        refuse_reply_while_compacting_by_hand(
            &self.compacting_conversations,
            &req.conversation_id,
        )?;

        let conv = self.store.get_conversation(&req.conversation_id)?;
        let resolved_model = req
            .model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| conv.active_model.clone());
        self.store.require_offered_model(&resolved_model)?;

        let resolved_skill = req.skill_id.clone().or_else(|| conv.skill_id.clone());

        let auto_title = if conv.root_message_id.is_none() && is_placeholder_title(&conv.title) {
            derive_conversation_title(&req.content)
        } else {
            None
        };

        if auto_title.is_some()
            || resolved_model != conv.active_model
            || resolved_skill != conv.skill_id
        {
            self.store.update_conversation_meta(
                &req.conversation_id,
                auto_title.as_deref(),
                Some(&resolved_model),
                Some(resolved_skill.as_deref()),
            )?;
        }

        let requested_parent_id = req
            .parent_id
            .as_deref()
            .map(str::trim)
            .filter(|pid| !pid.is_empty());
        let effective_parent_id = match requested_parent_id {
            Some(pid) => match self.store.get_message_node(pid) {
                Ok(_) => Some(pid.to_string()),
                Err(AppError::NotFound(_)) => {
                    tracing::info!(
                        code = "RUN-018",
                        conversation_id = %req.conversation_id,
                        stale_parent_id = %pid,
                        "Requested parent_id no longer exists (cleaned up empty placeholder); attaching to active path tip"
                    );
                    if conv.root_message_id.is_some() {
                        let active_path = self.store.get_active_path(&req.conversation_id)?;
                        active_path.last().map(|node| node.id.clone())
                    } else {
                        None
                    }
                }
                Err(err) => return Err(err),
            },
            None => {
                if conv.root_message_id.is_some() {
                    let active_path = self.store.get_active_path(&req.conversation_id)?;
                    active_path.last().map(|node| node.id.clone())
                } else {
                    None
                }
            }
        };

        let user_node = self.store.add_message_branch(
            &req.conversation_id,
            effective_parent_id,
            MessageRole::User,
            None,
            req.content.clone(),
            None,
            req.attachments.clone(),
            None,
        )?;

        let assistant_node = self.store.add_message_branch(
            &req.conversation_id,
            Some(user_node.id.clone()),
            MessageRole::Assistant,
            Some(resolved_model.clone()),
            String::new(),
            None,
            Vec::new(),
            None,
        )?;

        let (effective_effort, effective_thinking) = resolve_effective_reasoning(
            req.reasoning_effort,
            req.enable_thinking,
            conv.reasoning_effort,
        );
        if let Some(explicit_effort) = req.reasoning_effort {
            if explicit_effort != conv.reasoning_effort {
                self.store
                    .update_conversation_reasoning_effort(&req.conversation_id, explicit_effort)?;
            }
        }

        let run_id = match explicit_run_id {
            Some(id) if !id.trim().is_empty() => id,
            Some(_) | None => Uuid::new_v4().to_string(),
        };
        let cancel_rx = self.register_run(&run_id)?;

        let response = RunStartedResponse {
            run_id: run_id.clone(),
            user_message_id: Some(user_node.id),
            assistant_message_id: assistant_node.id.clone(),
        };
        let prepared = PreparedRun {
            run_id,
            parent_run_id: None,
            role: None,
            conversation_id: req.conversation_id.clone(),
            assistant_message_id: assistant_node.id,
            model_id: resolved_model,
            skill_id: resolved_skill,
            enable_thinking: effective_thinking,
            reasoning_effort: effective_effort,
            enable_browser: req.enable_browser,
            direct_delegations: req.direct_delegations.clone(),
            preload_skills: req.preload_skills.clone(),
            should_refine_title: auto_title.is_some(),
            cancel_rx,
            pending_user_inputs: Vec::new(),
            bot_turn: None,
            directory_wait: std::time::Duration::ZERO,
            enqueued_at: Instant::now(),
            context_epoch: None,
        };
        Ok((response, prepared))
    }

    /// Creates a new sibling assistant branch under the target assistant message's parent
    /// (enabling `< 1/2 >` in-place model comparison) and registers the run.
    pub fn prepare_retry_message(
        &self,
        req: &RetryMessageRequest,
    ) -> AppResult<(RunStartedResponse, PreparedRun)> {
        refuse_reply_while_compacting_by_hand(
            &self.compacting_conversations,
            &req.conversation_id,
        )?;
        let model_clean = req.model.trim();
        self.store.require_offered_model(model_clean)?;

        let conv = self.store.get_conversation(&req.conversation_id)?;
        let target = self.store.get_message_node(&req.target_assistant_id)?;
        if target.conversation_id != req.conversation_id {
            return Err(AppError::InvalidInput(
                "Target assistant message does not belong to specified conversation".to_string(),
            ));
        }
        if target.role != MessageRole::Assistant {
            return Err(AppError::InvalidInput(
                "Target message for retry must be an assistant message".to_string(),
            ));
        }
        let parent_id = target.parent_id.ok_or_else(|| {
            AppError::InvalidInput("Target assistant message has no parent message".to_string())
        })?;

        if let Some(reference_end) = conv.context_end_message_id.as_deref() {
            let active_path = self.store.get_active_path(&conv.id)?;
            let preceding = crate::context::history_before_reply(
                self.store.as_ref(),
                &active_path,
                &target.id,
            )?;
            let history = crate::context::RunHistory::for_active_path(
                self.store.as_ref(),
                Some(reference_end),
                &preceding,
            )?;
            if !history
                .current
                .last()
                .is_some_and(|node| node.role == MessageRole::User && node.id == parent_id)
            {
                return Err(AppError::coded(
                    "CTX-013", kernel::ErrorClass::UserFixable,
                    "This reply belongs to the side chat reference. Send a new message in the side chat to act on it.",
                ));
            }
        }

        if model_clean != conv.active_model {
            self.store.update_conversation_meta(
                &req.conversation_id,
                None,
                Some(model_clean),
                None,
            )?;
        }

        let sibling = self.store.add_message_branch(
            &req.conversation_id,
            Some(parent_id),
            MessageRole::Assistant,
            Some(model_clean.to_string()),
            String::new(),
            None,
            Vec::new(),
            None,
        )?;

        let (effective_effort, effective_thinking) = resolve_effective_reasoning(
            req.reasoning_effort,
            req.enable_thinking,
            conv.reasoning_effort,
        );
        if let Some(explicit_effort) = req.reasoning_effort {
            if explicit_effort != conv.reasoning_effort {
                self.store
                    .update_conversation_reasoning_effort(&req.conversation_id, explicit_effort)?;
            }
        }

        let run_id = Uuid::new_v4().to_string();
        let cancel_rx = self.register_run(&run_id)?;

        let response = RunStartedResponse {
            run_id: run_id.clone(),
            user_message_id: None,
            assistant_message_id: sibling.id.clone(),
        };
        let prepared = PreparedRun {
            run_id,
            parent_run_id: None,
            role: None,
            conversation_id: req.conversation_id.clone(),
            assistant_message_id: sibling.id,
            model_id: model_clean.to_string(),
            skill_id: conv.skill_id,
            enable_thinking: effective_thinking,
            reasoning_effort: effective_effort,
            enable_browser: req.enable_browser,
            direct_delegations: Vec::new(),
            preload_skills: Vec::new(),
            should_refine_title: false,
            cancel_rx,
            pending_user_inputs: Vec::new(),
            bot_turn: None,
            directory_wait: std::time::Duration::ZERO,
            enqueued_at: Instant::now(),
            context_epoch: None,
        };
        Ok((response, prepared))
    }

    /// Spawns `send_message` behind an explicit zero-sleep [`SpawnStartGate`] so callers can
    /// finish binding run tracking state before the spawned task emits its first event.
    pub fn spawn_send_message_gated(
        &self,
        req: SendMessageRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<(RunStartedResponse, SpawnStartGate)> {
        self.spawn_send_message_with_run_id_gated(req, None, sink)
    }

    pub(crate) fn spawn_send_message_with_run_id_gated(
        &self,
        req: SendMessageRequest,
        explicit_run_id: Option<String>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<(RunStartedResponse, SpawnStartGate)> {
        let handle = tokio::runtime::Handle::try_current().map_err(|_| {
            AppError::Internal(
                "Tokio runtime is unavailable; spawn_send_message must be called inside an active Tokio runtime"
                    .to_string(),
            )
        })?;
        let (response, prepared) = match explicit_run_id {
            Some(rid) => self.prepare_send_message_with_run_id(&req, Some(rid))?,
            None => self.prepare_send_message(&req)?,
        };
        let (gate_tx, gate_rx) = oneshot::channel();
        let runner = self.clone();
        handle.spawn(runner.run_spawned(prepared, sink, gate_rx));
        Ok((response, SpawnStartGate::new(gate_tx)))
    }

    /// Spawns `send_message` execution on the Tokio runtime and returns `RunStartedResponse`
    /// immediately so Tauri IPC never blocks during streaming.
    pub fn spawn_send_message(
        &self,
        req: SendMessageRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RunStartedResponse> {
        let (response, gate) = self.spawn_send_message_gated(req, sink)?;
        gate.release();
        Ok(response)
    }

    /// Spawns `retry_message_with_model` behind an explicit zero-sleep [`SpawnStartGate`].
    pub fn spawn_retry_message_gated(
        &self,
        req: RetryMessageRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<(RunStartedResponse, SpawnStartGate)> {
        let handle = tokio::runtime::Handle::try_current().map_err(|_| {
            AppError::Internal(
                "Tokio runtime is unavailable; spawn_retry_message must be called inside an active Tokio runtime"
                    .to_string(),
            )
        })?;
        let (response, prepared) = self.prepare_retry_message(&req)?;
        let (gate_tx, gate_rx) = oneshot::channel();
        let runner = self.clone();
        handle.spawn(runner.run_spawned(prepared, sink, gate_rx));
        Ok((response, SpawnStartGate::new(gate_tx)))
    }

    /// Spawns `retry_message_with_model` execution on the Tokio runtime and returns immediately.
    #[cfg(test)]
    pub(crate) fn spawn_retry_message(
        &self,
        req: RetryMessageRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RunStartedResponse> {
        let (response, gate) = self.spawn_retry_message_gated(req, sink)?;
        gate.release();
        Ok(response)
    }
}
