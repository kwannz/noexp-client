//! Layer 3 facade over the same-turn concurrency primitives (Section 6.3): the adaptive
//! concurrency cap and keyed resource locks that `run::tool_batch` schedules tool calls with.

pub use crate::run::concurrency::{
    is_rate_limit_error, AdaptiveConcurrency, KeyedResourceLocks, DEFAULT_TOOL_CONCURRENCY,
    MIN_TOOL_CONCURRENCY,
};
