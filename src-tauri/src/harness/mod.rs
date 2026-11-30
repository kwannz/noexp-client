pub mod catalog;
pub mod events;
pub mod guardrails;
pub mod loop_guard;
pub mod protocol;
pub mod runner;
pub mod streaming;
pub mod think_tags;
pub mod tools;
#[cfg(test)]
mod tests;

pub use catalog::sync_gateway_models;
pub use events::{
    EventSink, HarnessDeltaPayload, HarnessDonePayload, HarnessErrorPayload, HarnessEvent,
    HarnessPhasePayload, HitlApprovalResolvedPayload, EVENT_BROWSER_SPACE_UPDATED,
    EVENT_HARNESS_DELTA, EVENT_HARNESS_DONE, EVENT_HARNESS_ERROR, EVENT_HARNESS_PHASE,
    EVENT_HARNESS_REASONING, EVENT_HITL_APPROVAL_REQUIRED, EVENT_HITL_APPROVAL_RESOLVED,
};
pub use loop_guard::{LoopGuard, DEFAULT_LOOP_MAX_REPEAT_SIGNATURE, DEFAULT_LOOP_MAX_STEPS};
pub use runner::{HarnessRunner, PreparedRun, RunOutcome};
pub use streaming::MAX_SELF_HEAL_RETRIES;
pub use think_tags::{ParsedChunk, ThinkStreamParser};
