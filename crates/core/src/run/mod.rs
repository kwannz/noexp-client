mod agent_loop;
pub mod background_cmd;
pub(crate) mod batch_sink;
pub mod browser_lifecycle;
pub(crate) mod compaction_notice;
pub mod concurrency;
pub(crate) mod context_gather;
pub mod delegate_port;
pub mod direct_delegation;
pub mod events;
pub mod finalize;
pub mod grounding_gate;
pub(crate) mod group_turn;
pub mod hooks;
pub(crate) mod hooks_config;
pub mod inject;
pub(crate) mod latency;
pub mod limits;
pub mod loop_guard;
mod managed_workspace;
mod manual_compaction;
pub mod memory_recall;
mod overflow_recovery;
pub mod prepare;
pub mod protocol_helpers;
pub mod queue_dispatcher;
pub mod role_resolution;
mod run_compaction;
pub mod runner;
pub(crate) mod settling_runs;
pub mod streaming;
pub mod sub_run;
mod sub_run_loop;
pub mod sub_run_resources;
pub mod sub_run_worktree;
pub mod title_refinement;
pub mod tool_batch;
mod tool_dispatch;
mod turn_loop;
pub mod usage_tracker;
mod workspace_execution;
pub mod workspace_hooks;

pub use concurrency::{
    extract_resource_lock_key_scoped, is_rate_limit_error, run_indexed_batch_resilient,
    AdaptiveConcurrency, KeyedResourceLocks, ResourceLockScope, TrackedResourceLockGuard,
    DEFAULT_SUB_RUN_CONCURRENCY, DEFAULT_TOOL_CONCURRENCY, MIN_TOOL_CONCURRENCY,
};
pub use delegate_port::{DelegateExecutionRequest, DelegateExecutor};
pub use events::transition_run_phase;
pub use grounding_gate::{
    audit_completion_claims_with_mode, GroundingAuditResult, GroundingClaimKind, UngroundedClaim,
};
pub use limits::{
    compute_retry_backoff, DEFAULT_LOOP_MAX_REPEAT_SIGNATURE, DEFAULT_LOOP_MAX_STEPS,
    DEFAULT_RETRY_BASE_BACKOFF, DEFAULT_RETRY_MAX_BACKOFF, DEFAULT_RUN_MAX_DURATION,
    MAX_SELF_HEAL_RETRIES,
};
pub use loop_guard::LoopGuard;
pub use manual_compaction::{NotStopped, StoppedConversation, STOP_CONVERSATION_WAIT};
pub use runner::{PreparedRun, RunEngine, RunOutcome};
pub use sub_run::{SubRunOutcome, SubRunSpec};
pub use sub_run_resources::{OwnedPageHandle, RunResourceRegistry};
pub use sub_run_worktree::{role_needs_write_worktree, OwnedWorktreeHandle};

#[cfg(test)]
mod tests_browser_and_memory;
#[cfg(test)]
mod tests_compaction_trigger;
#[cfg(test)]
mod tests_compactor;
#[cfg(test)]
mod tests_computer_tools;
#[cfg(test)]
mod tests_context_epoch;
#[cfg(test)]
mod tests_context_overflow;
#[cfg(test)]
mod tests_events;
#[cfg(test)]
mod tests_loop_and_retry;
#[cfg(test)]
mod tests_prompt_cache;
#[cfg(test)]
mod tests_run_items;
