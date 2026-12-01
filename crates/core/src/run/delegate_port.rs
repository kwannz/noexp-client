//! Layer 2 dependency-inversion port for `delegate` execution (Rule 3).
//!
//! `crates/core/src/run/` (Layer 2) defines this trait so it can invoke multi-agent
//! delegation implemented in `crates/core/src/orchestrate/` (Layer 3) without any
//! upward module import.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;

use kernel::{AppResult, EventSink};

/// Parameters passed from a parent run (Layer 2) to the Layer 3 `DelegateExecutor`.
#[derive(Clone)]
pub struct DelegateExecutionRequest {
    pub parent_run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub model_id: String,
    pub enable_thinking: bool,
    pub enable_browser: bool,
    pub parent_tainted_by_untrusted: bool,
    pub raw_arguments: String,
    pub parent_remaining_steps: u32,
    pub parent_remaining_duration: Duration,
    pub cancel_rx: watch::Receiver<bool>,
}

/// Port implemented by `crates/core/src/orchestrate/delegate_runner.rs` (Layer 3)
/// and injected into `RunEngine` at composition time.
pub trait DelegateExecutor: Send + Sync {
    fn execute_delegate<'a>(
        &'a self,
        req: DelegateExecutionRequest,
        sink: Arc<dyn EventSink>,
    ) -> Pin<Box<dyn Future<Output = AppResult<String>> + Send + 'a>>;
}
