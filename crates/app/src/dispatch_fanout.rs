//! AppContext dispatch methods for R15 Prompt Fanout / Multi-Model Parallel Comparison
//! (`crates/app/src/dispatch_fanout.rs`).

use std::sync::Arc;

use kernel::{AppResult, EventSink, FanoutSessionView};

use crate::wiring::AppContext;

impl AppContext {
    pub async fn start_prompt_fanout(
        &self,
        conversation_id: &str,
        prompt: &str,
        targets: &[String],
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        self.fanout
            .start_prompt_fanout(&self.runner, conversation_id, prompt, targets, sink)
            .await
    }

    pub fn get_fanout_session(
        &self,
        session_id: Option<&str>,
        conversation_id: Option<&str>,
    ) -> AppResult<Option<FanoutSessionView>> {
        self.fanout
            .get_fanout_session(&self.runner, session_id, conversation_id)
    }

    pub async fn merge_fanout_branch(
        &self,
        session_id: &str,
        branch_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        self.fanout
            .merge_fanout_branch(&self.runner, session_id, branch_id, sink)
            .await
    }

    pub async fn discard_fanout(
        &self,
        session_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        self.fanout
            .discard_fanout(&self.runner, session_id, sink)
            .await
    }
}
