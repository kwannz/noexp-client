pub mod context;
pub mod guard;
pub mod prompt;
pub mod run;
pub mod tools;

#[cfg(test)]
mod tests;

pub use context::{
    calculate_token_budget, calculate_token_budget_with_extras, mmr_select, offload_large_output,
    rrf_fuse, DEFAULT_RRF_K,
};
pub use guard::{
    assess_browser_actions, assess_ssh_command, format_action_log_safe, summarize_actions_for_log,
    ApprovalGate, AskGate, AskOutcome,
};
pub use prompt::{
    compile_prompt, compile_prompt_with_rag, compile_prompt_with_segments, enhance_prompt_local,
    enhance_prompt_via_gateway, CompiledMessage, CompiledPrompt,
};
pub use run::{
    HarnessRunner, LoopGuard, PreparedRun, RunOutcome, DEFAULT_LOOP_MAX_REPEAT_SIGNATURE,
    DEFAULT_LOOP_MAX_STEPS, MAX_SELF_HEAL_RETRIES,
};
pub use tools::ssh_manager::{SshManager, DEFAULT_SSH_TIMEOUT_SECS};
pub use tools::ssh_trust::{request_trust_host_and_persist, HostKeyChallenge};
