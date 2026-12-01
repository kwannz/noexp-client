//! Async conversation title refinement (Card 6.7 / M8 / M20 / R14d, Layer 2).
//!
//! Turn 1 keeps instant 0ms local `derive_conversation_title` during `prepare_send_message`.
//! After Turn 1 completes, this module spawns a non-blocking background task that routes through
//! `resolve_auxiliary_model(AuxTaskKind::ConversationTitle)` and the sole `ModelClient::stream_turn`
//! entrypoint with thinking disabled, validates strict `{ title, needsRefinement }` JSON, updates
//! SQLite, and emits `RunEvent::ConversationTitleUpdated`. Failures are logged ONLY and never
//! interrupt the user or emit `RunEvent::Error`.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tokio::sync::watch;

use kernel::{
    is_loopback_gateway_url, should_use_native_claude_api, AppResult,
    ConversationTitleUpdatedPayload, EventSink, ModelStreamRequest, ReasoningEffort, RunEvent,
};

use crate::prompt::text_gen::{
    build_conversation_title_prompt, decode_conversation_title_output, format_title_context,
    resolve_auxiliary_model, AuxTaskKind, ConversationTitleOutput,
};
use crate::run::runner::RunEngine;

const TITLE_REFINEMENT_TIMEOUT: Duration = Duration::from_secs(20);

impl RunEngine {
    /// Spawns a non-blocking background task to refine the conversation title after Turn 1.
    /// Any failure is logged at `warn` level and never interrupts the user.
    pub(crate) fn maybe_spawn_title_refinement(
        &self,
        conversation_id: &str,
        sink: Arc<dyn EventSink>,
    ) {
        let handle = match tokio::runtime::Handle::try_current() {
            Ok(h) => h,
            Err(err) => {
                tracing::debug!(
                    code = "RUN-047",
                    conversation_id = %conversation_id,
                    error = %err,
                    "Skipping async conversation title refinement outside Tokio runtime"
                );
                return;
            }
        };
        let engine = self.clone();
        let conv_id = conversation_id.to_string();
        handle.spawn(async move {
            match engine.refine_conversation_title_once(&conv_id, sink.as_ref()).await {
                Ok(Some(output)) => {
                    tracing::info!(
                        code = "RUN-047",
                        conversation_id = %conv_id,
                        needs_refinement = output.needs_refinement,
                        "Refined conversation title asynchronously"
                    );
                }
                Ok(None) => {}
                Err(err) => {
                    tracing::warn!(
                        code = "RUN-047",
                        conversation_id = %conv_id,
                        error = %err,
                        "Async conversation title refinement failed; keeping local title"
                    );
                }
            }
        });
    }

    async fn refine_conversation_title_once(
        &self,
        conversation_id: &str,
        sink: &dyn EventSink,
    ) -> AppResult<Option<ConversationTitleOutput>> {
        let config = self.store.get_config()?;
        if config.gateway_base_url.trim().is_empty()
            || (config.api_key.trim().is_empty()
                && !is_loopback_gateway_url(&config.gateway_base_url))
        {
            return Ok(None);
        }
        let conv = self.store.get_conversation(conversation_id)?;
        let expected_previous_title = conv.title.clone();
        let active_path = self.store.get_active_path(conversation_id)?;
        let history_block = format_title_context(&active_path);
        if history_block.trim() == "<untrusted_history>\n\n</untrusted_history>" {
            return Ok(None);
        }

        let model_id = resolve_auxiliary_model(
            &config,
            AuxTaskKind::ConversationTitle,
            Some(conv.active_model.as_str()),
        );
        let (system_prompt, user_prompt) =
            build_conversation_title_prompt(&history_block, Some(&expected_previous_title));

        let model_spec = self.model_client.find_model(&model_id);
        let is_claude =
            should_use_native_claude_api(&config.gateway_base_url, model_spec.as_ref(), &model_id);
        let openai_messages = vec![
            json!({ "role": "system", "content": system_prompt }),
            json!({ "role": "user", "content": user_prompt }),
        ];
        let claude_messages = vec![json!({ "role": "user", "content": user_prompt })];
        let empty_tools: Vec<serde_json::Value> = Vec::new();
        let (_cancel_tx, mut cancel_rx) = watch::channel(false);

        let stream_req = ModelStreamRequest {
            is_claude,
            config: &config,
            model_id: &model_id,
            enable_thinking: false,
            reasoning_effort: ReasoningEffort::Default,
            openai_messages: &openai_messages,
            openai_tools: &empty_tools,
            claude_system: &system_prompt,
            claude_messages: &claude_messages,
            claude_tools: &empty_tools,
        };

        let on_chunk = |_reasoning_delta: &str, _content_delta: &str| {};
        let timed = tokio::time::timeout(
            TITLE_REFINEMENT_TIMEOUT,
            self.model_client
                .stream_turn(stream_req, &mut cancel_rx, &on_chunk),
        )
        .await;

        let stream_out = match timed {
            Ok(Ok(out)) => out,
            Ok(Err(stream_err)) => return Err(stream_err.error),
            Err(_) => {
                return Err(kernel::AppError::coded(
                    "RUN-047",
                    kernel::ErrorClass::Transient,
                    "Async conversation title refinement timed out",
                ));
            }
        };

        let decoded = decode_conversation_title_output(&stream_out.content)?;

        // Do not overwrite if the user manually renamed the conversation while refinement was in flight.
        let latest = self.store.get_conversation(conversation_id)?;
        if latest.title != expected_previous_title {
            return Ok(None);
        }

        self.store.update_conversation_meta(
            conversation_id,
            Some(decoded.title.as_str()),
            None,
            None,
            None,
        )?;
        sink.emit(RunEvent::ConversationTitleUpdated(
            ConversationTitleUpdatedPayload {
                conversation_id: conversation_id.to_string(),
                title: decoded.title.clone(),
                needs_refinement: decoded.needs_refinement,
            },
        ));
        Ok(Some(decoded))
    }
}
