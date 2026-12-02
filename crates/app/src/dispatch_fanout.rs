//! AppContext dispatch methods for R15 Prompt Fanout / Multi-Model Parallel Comparison
//! (`crates/app/src/dispatch_fanout.rs`).

use std::sync::Arc;

use kernel::{AppResult, EventSink, FanoutSessionView, RunEvent};

use crate::background_tracker::BackgroundTaskTracker;
use crate::wiring::AppContext;

struct FanoutTrackedSink {
    tracker: Arc<BackgroundTaskTracker>,
    inner: Arc<dyn EventSink>,
}

impl EventSink for FanoutTrackedSink {
    fn emit(&self, event: RunEvent) {
        if let RunEvent::BackgroundTaskUpdated(ref info) = event {
            if let Some(core::tools::routed_task_id::RoutedTaskId::Fanout(_)) =
                core::tools::routed_task_id::RoutedTaskId::parse(&info.task_id)
            {
                self.tracker.record_external_task(info.clone());
            }
        }
        self.inner.emit(event);
    }
}

impl AppContext {
    fn wrap_fanout_sink(&self, sink: Arc<dyn EventSink>) -> Arc<dyn EventSink> {
        Arc::new(FanoutTrackedSink {
            tracker: Arc::clone(&self.background_tracker),
            inner: sink,
        })
    }

    pub async fn start_prompt_fanout(
        &self,
        conversation_id: &str,
        prompt: &str,
        targets: &[String],
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        let tracked = self.wrap_fanout_sink(sink);
        self.fanout
            .start_prompt_fanout(&self.runner, conversation_id, prompt, targets, tracked)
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
        let tracked = self.wrap_fanout_sink(sink);
        self.fanout
            .merge_fanout_branch(&self.runner, session_id, branch_id, tracked)
            .await
    }

    pub async fn discard_fanout(
        &self,
        session_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        let tracked = self.wrap_fanout_sink(sink);
        self.fanout
            .discard_fanout(&self.runner, session_id, tracked)
            .await
    }
}
