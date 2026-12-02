//! Layer 3 Multi-Agent Orchestration (`orchestrate`, Section 6.3).
//!
//! Strictly observes Rule 3 (`CORE_LAYER_ORDER = 3`): may depend downwards on `run`,
//! `tools`, `prompt`, `guard`, and `context`; lower layers never import `orchestrate`.

pub mod cron;
pub mod delegate_runner;
pub mod fanout;
pub mod group_chat;
pub mod scheduler;

#[cfg(test)]
mod tests_delegation;

pub use crate::tools::delegate::{
    BuiltInRole, DelegateRequest, DelegateResult, DelegateStatus, DelegateToolPayload, RoleLimits,
};
pub use cron::{
    compute_next_trigger, compute_next_trigger_rfc3339, validate_schedule_trigger, CronSchedule,
};
pub use delegate_runner::{
    collect_verified_evidence, compute_remaining_child_budget, wire_orchestrator,
    DefaultDelegateExecutor, MAX_REWORK_ATTEMPTS,
};
pub use fanout::FanoutController;
pub use scheduler::{
    extract_resource_lock_key, is_rate_limit_error, run_indexed_batch, AdaptiveConcurrency,
    KeyedResourceLocks, DEFAULT_TOOL_CONCURRENCY, MIN_TOOL_CONCURRENCY,
};
#[cfg(test)]
pub(crate) use scheduler::BatchToolScheduler;
