//! Layer 3 Multi-Agent Orchestration (`orchestrate`, Section 6.3).
//!
//! Strictly observes Rule 3 (`CORE_LAYER_ORDER = 3`): may depend downwards on `run`,
//! `tools`, `prompt`, `guard`, and `context`; lower layers never import `orchestrate`.

pub mod delegate_runner;
pub mod scheduler;

#[cfg(test)]
mod tests_stage6;

pub use delegate_runner::{
    clamp_sub_run_limits, collect_verified_evidence, wire_orchestrator, DefaultDelegateExecutor,
    DelegateInput, DelegateOutput, DelegateStatus, MAX_REWORK_ATTEMPTS,
};
pub use scheduler::{
    extract_resource_lock_key, is_rate_limit_error, run_indexed_batch, AdaptiveConcurrency,
    BatchToolScheduler, KeyedResourceLocks, DEFAULT_TOOL_CONCURRENCY, MIN_TOOL_CONCURRENCY,
};
