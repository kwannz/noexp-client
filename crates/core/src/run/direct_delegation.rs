//! M6 `@` Role Direct Delegation execution pipeline (Card 6.3, Layer 2).
//!
//! When `SendMessageRequest.direct_delegations` is non-empty:
//! 1. Bypasses the initial main-model call completely!
//! 2. Checks required Browser/SSH capabilities via `AskGate` BEFORE starting each sub-run.
//! 3. Runs delegations concurrently (cap = 3 via `tokio::sync::Semaphore`) through the existing
//!    `DelegateExecutor` pipeline (reusing Card 4 M8 v2 strict JSON role + Verifier; parse failure
//!    = failed delegation, NEVER treating raw text as success).
//! 4. Streams each finished delegation as a structured `DelegateCard` JSON block so the UI
//!    renders per-role progress cards with expandable traces.
//! 5. Invokes the main model ONCE (with no tools) solely to synthesize all cards into one concise reply.

use std::sync::Arc;
use std::time::Instant;

use serde_json::json;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use kernel::{
    AppError, AppResult, CapabilityKind, DirectDelegation, EventSink, GlobalConfig,
    RunDeltaPayload, RunEvent, RunPhase, TokenBudget,
};

use crate::prompt::templates::wrap_untrusted_block;
use crate::prompt::CompiledPrompt;
use crate::run::delegate_port::DelegateExecutionRequest;
use crate::run::events::{emit_phase, ReasoningTimer, RunTraceRecorder};
use crate::run::limits::{DEFAULT_LOOP_MAX_STEPS, MAX_SELF_HEAL_RETRIES};
use crate::run::runner::{PreparedRun, RunEngine, RunOutcome};
use crate::tools::delegate::{BuiltInRole, DelegateResult, DelegateStatus, DelegateToolPayload};
use crate::tools::request_capability::execute_request_capability_json;

pub const MAX_DIRECT_DELEGATION_CONCURRENCY: usize = 3;

/// Returns the capability required before starting a direct delegation for `role_id`, if any.
pub fn required_capability_for_role(role_id: &str) -> Option<CapabilityKind> {
    match BuiltInRole::from_str_name(role_id) {
        Some(BuiltInRole::Researcher | BuiltInRole::ResearchScientist) => {
            Some(CapabilityKind::Browser)
        }
        Some(BuiltInRole::Operator | BuiltInRole::OperationsSpecialist) => {
            Some(CapabilityKind::Ssh)
        }
        Some(
            BuiltInRole::SoftwareEngineer
            | BuiltInRole::Builder
            | BuiltInRole::Verifier
            | BuiltInRole::General,
        )
        | None => None,
    }
}

fn default_criteria_for_direct_role(role_id: &str) -> String {
    match BuiltInRole::from_str_name(role_id).and_then(|r| r.default_acceptance_criteria()) {
        Some(c) => c.to_string(),
        None => "Return strict M8 v2 JSON with summary and verifiable stored evidence refs matching the task.".to_string(),
    }
}

fn failed_payload(role_id: &str, status: DelegateStatus, reason: String) -> DelegateToolPayload {
    let role = match BuiltInRole::from_str_name(role_id) {
        Some(r) => r,
        None => BuiltInRole::General,
    };
    DelegateToolPayload {
        result: DelegateResult::new(status, reason, Vec::new()),
        role,
        child_run_id: String::new(),
        rework_attempts: 0,
        verified: Some(false),
        verification_feedback: None,
    }
}

async fn ensure_role_capability_before_start(
    engine: &RunEngine,
    prepared: &PreparedRun,
    role_id: &str,
    sink: &dyn EventSink,
) -> AppResult<()> {
    let Some(cap) = required_capability_for_role(role_id) else {
        return Ok(());
    };
    let granted = engine
        .store
        .list_conversation_capabilities(&prepared.conversation_id)?;
    if granted.iter().any(|c| c.capability == cap) {
        return Ok(());
    }
    let cap_str = match cap {
        CapabilityKind::Browser => "browser",
        CapabilityKind::Ssh => "ssh",
        CapabilityKind::Computer => "computer",
    };
    let args = json!({
        "capability": cap_str,
        "reason": format!("Direct delegation to @{role_id} requires {cap_str} capability"),
    });
    let mut cancel_rx = prepared.cancel_rx.clone();
    emit_phase(
        sink,
        prepared,
        RunPhase::AwaitingApproval,
        Some(format!("Confirm enabling {cap_str} for @{role_id}")),
    );
    let _granted = execute_request_capability_json(
        false, // Direct delegation only requests Browser or SSH.
        engine.store.as_ref(),
        engine.approvals.as_ref(),
        Some(&prepared.run_id),
        &prepared.conversation_id,
        args,
        Some(&mut cancel_rx),
        sink,
    )
    .await?;
    Ok(())
}

impl RunEngine {
    /// Executes M6 `direct_delegations` bypassing the initial main-model call, running each
    /// delegation concurrently (max 3) via `DelegateExecutor`, streaming delegate cards, and
    /// invoking the main model ONCE solely to synthesize the completed cards.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn execute_direct_delegations_run(
        &self,
        prepared: &mut PreparedRun,
        config: &GlobalConfig,
        context_window: u32,
        window_is_estimated: bool,
        trace: &RunTraceRecorder<'_>,
        sink: Arc<crate::run::events::TerminalTrackingSink>,
    ) -> AppResult<RunOutcome> {
        let delegations: Vec<DirectDelegation> = prepared.direct_delegations.clone();
        let Some(executor) = self.delegate_executor.clone() else {
            return Err(AppError::InvalidInput(
                "Direct delegation requested but delegate executor is not configured".to_string(),
            ));
        };

        trace.record(
            RunPhase::ExecutingTool,
            0,
            0,
            0,
            "direct_delegations_start",
            None,
            format!("count={}", delegations.len()),
        );
        emit_phase(
            sink.as_ref(),
            prepared,
            RunPhase::ExecutingTool,
            Some(format!(
                "Delegating directly to {} role(s)...",
                delegations.len()
            )),
        );

        // 1. Pre-start capability gate for Browser/SSH roles.
        let mut precheck_errors: Vec<Option<String>> = vec![None; delegations.len()];
        let mut effective_enable_browser = prepared.enable_browser;
        for (idx, item) in delegations.iter().enumerate() {
            if *prepared.cancel_rx.borrow() {
                return self.finalize_cancelled(prepared, "", "", None, None, trace, sink.as_ref());
            }
            if let Err(err) =
                ensure_role_capability_before_start(self, prepared, &item.role_id, sink.as_ref())
                    .await
            {
                if matches!(err, AppError::Cancelled(_)) {
                    return self.finalize_cancelled(
                        prepared,
                        "",
                        "",
                        None,
                        None,
                        trace,
                        sink.as_ref(),
                    );
                }
                precheck_errors[idx] = Some(format!(
                    "Capability confirmation for @{} declined or failed: {err}",
                    item.role_id
                ));
            } else if required_capability_for_role(&item.role_id) == Some(CapabilityKind::Browser) {
                effective_enable_browser = true;
            }
        }

        // 2. Run delegations concurrently (capped at 3 via Semaphore + JoinSet) preserving order.
        let sem = Arc::new(Semaphore::new(MAX_DIRECT_DELEGATION_CONCURRENCY));
        let mut join_set: JoinSet<(usize, DelegateToolPayload)> = JoinSet::new();
        let run_duration = self.max_run_duration;

        for (idx, (item, precheck_err)) in delegations
            .into_iter()
            .zip(precheck_errors.into_iter())
            .enumerate()
        {
            let sem_c = Arc::clone(&sem);
            let exec_c = Arc::clone(&executor);
            let sink_c: Arc<dyn EventSink> = sink.clone();
            let run_id_c = prepared.run_id.clone();
            let conv_id_c = prepared.conversation_id.clone();
            let msg_id_c = prepared.assistant_message_id.clone();
            let model_id_c = prepared.model_id.clone();
            let enable_thinking = prepared.enable_thinking;
            let cancel_rx = prepared.cancel_rx.clone();
            join_set.spawn(async move {
                let _permit = match sem_c.acquire_owned().await {
                    Ok(p) => p,
                    Err(err) => {
                        return (
                            idx,
                            failed_payload(
                                &item.role_id,
                                DelegateStatus::Failed,
                                format!("Direct delegation concurrency semaphore closed: {err}"),
                            ),
                        );
                    }
                };
                if let Some(reason) = precheck_err {
                    return (
                        idx,
                        failed_payload(&item.role_id, DelegateStatus::Failed, reason),
                    );
                }
                let raw_args = json!({
                    "role": item.role_id,
                    "task": item.task,
                    "acceptance_criteria": default_criteria_for_direct_role(&item.role_id),
                })
                .to_string();
                let req = DelegateExecutionRequest {
                    parent_run_id: run_id_c,
                    conversation_id: conv_id_c,
                    message_id: msg_id_c,
                    model_id: model_id_c,
                    enable_thinking,
                    enable_browser: effective_enable_browser,
                    parent_tainted_by_untrusted: false,
                    raw_arguments: raw_args,
                    parent_remaining_steps: DEFAULT_LOOP_MAX_STEPS,
                    parent_remaining_duration: run_duration,
                    cancel_rx,
                };
                let payload = match exec_c.execute_delegate(req, sink_c).await {
                    Ok(raw_json) => match serde_json::from_str::<DelegateToolPayload>(&raw_json) {
                        Ok(parsed) => parsed,
                        Err(parse_err) => failed_payload(
                            &item.role_id,
                            DelegateStatus::Failed,
                            format!(
                                "Delegation output failed strict JSON parsing (never treated as success): {parse_err}"
                            ),
                        ),
                    },
                    Err(AppError::Cancelled(msg)) => {
                        failed_payload(&item.role_id, DelegateStatus::Cancelled, msg)
                    }
                    Err(err) => failed_payload(
                        &item.role_id,
                        DelegateStatus::Failed,
                        format!("Delegation execution failed: {err}"),
                    ),
                };
                (idx, payload)
            });
        }

        let mut indexed_results: Vec<(usize, DelegateToolPayload)> = Vec::new();
        while let Some(res) = join_set.join_next().await {
            match res {
                Ok(pair) => indexed_results.push(pair),
                Err(join_err) => {
                    tracing::error!(
                        code = "RUN-072",
                        error = %join_err,
                        "Direct delegation task panicked or aborted"
                    );
                    indexed_results.push((
                        indexed_results.len(),
                        failed_payload(
                            "general",
                            DelegateStatus::Failed,
                            format!("Delegation task panicked: {join_err}"),
                        ),
                    ));
                }
            }
        }
        indexed_results.sort_by_key(|(idx, _)| *idx);

        if *prepared.cancel_rx.borrow() {
            return self.finalize_cancelled(prepared, "", "", None, None, trace, sink.as_ref());
        }

        // 3. Emit each delegated sub-run as a structured DelegateCard JSON block for the UI.
        let mut cards_markdown = String::new();
        let mut synthesis_cards = Vec::with_capacity(indexed_results.len());
        for (_, payload) in &indexed_results {
            let pretty = match serde_json::to_string_pretty(payload) {
                Ok(s) => s,
                Err(err) => {
                    tracing::warn!(
                        code = "RUN-071",
                        error = %err,
                        "Failed serializing direct delegation card"
                    );
                    continue;
                }
            };
            let block = format!("```json\n{pretty}\n```\n\n");
            cards_markdown.push_str(&block);
            sink.emit(RunEvent::Delta(RunDeltaPayload {
                run_id: prepared.run_id.clone(),
                conversation_id: prepared.conversation_id.clone(),
                message_id: prepared.assistant_message_id.clone(),
                delta: block,
                seq: None,
            }));
            synthesis_cards.push(pretty);
        }

        // 4. Invoke the main model ONCE solely to synthesize the delegation cards into one concise reply.
        let synth_system = "You are noexp. Synthesize the completed delegated role cards below into one concise, well-structured final reply for the user. Preserve failure/incomplete statuses honestly and cite any verified evidence IDs. Do not call tools or invent unverified facts.";
        let untrusted_cards = wrap_untrusted_block(
            "untrusted_tool_output",
            r#"tool="direct_delegations""#,
            &synthesis_cards.join("\n---\n"),
        );
        let synth_user = format!(
            "Synthesize these {} delegated sub-run results into a concise final answer:\n\n{}",
            synthesis_cards.len(),
            untrusted_cards
        );
        let mut input = vec![json!({"role":"user","content":synth_user})];
        let mut tainted = false;
        let mut sources = Vec::new();
        crate::run::queue_dispatcher::drain_injected_into_messages(
            self,
            sink.as_ref(),
            prepared,
            1,
            None,
            &mut input,
            &mut tainted,
            &mut sources,
            trace,
        )?;
        let max_retries = config.max_self_heal_retries.min(MAX_SELF_HEAL_RETRIES);
        let mut reasoning_timer = ReasoningTimer::default();

        let started_synth = Instant::now();
        let synth_output = match self
            .stream_turn_with_retry(
                1,
                config,
                (!window_is_estimated).then_some(context_window),
                synth_system,
                &input,
                &[],
                max_retries,
                false,
                prepared,
                &mut reasoning_timer,
                trace,
                sink.as_ref(),
            )
            .await
        {
            Ok(out) => out,
            Err((err, partial_c, partial_r)) => {
                let mut combined = cards_markdown;
                combined.push_str(&partial_c);
                self.persist_partial_output(
                    &prepared.run_id,
                    &prepared.assistant_message_id,
                    &combined,
                    &partial_r,
                    "direct_delegation_synthesis_error",
                );
                return Err(err);
            }
        };

        trace.record(
            RunPhase::Streaming,
            1,
            0,
            0,
            "direct_delegations_synthesized",
            None,
            format!(
                "cards={} synth_ms={}",
                synthesis_cards.len(),
                started_synth.elapsed().as_millis()
            ),
        );

        let mut total_content = cards_markdown;
        if !synth_output.content.trim().is_empty() {
            total_content.push_str(synth_output.content.trim());
        }
        let total_usage = synth_output.reported_usage;
        let duration_ms = reasoning_timer.finish();

        if synth_output.cancelled || *prepared.cancel_rx.borrow() {
            return self.finalize_cancelled(
                prepared,
                &total_content,
                &synth_output.reasoning,
                duration_ms,
                None,
                trace,
                sink.as_ref(),
            );
        }

        let mut synth_budget = TokenBudget {
            system_protocol_tokens: kernel::estimate_tokens(synth_system),
            global_rules_tokens: 0,
            skill_tokens: 0,
            history_tokens: kernel::estimate_tokens(&synth_user),
            muted_saved_tokens: 0,
            compacted_saved_tokens: 0,
            active_compactions_count: 0,
            summary_tokens: 0,
            rag_tokens: 0,
            stored_outputs_count: 0,
            total_context_tokens: 0,
            context_window,
            utilization_pct: 0.0,
            // The synthesis request sends the cards, not the conversation, so its usage is
            // not recorded as the conversation's context; the total is the estimate.
            reported_context_tokens: None,
            trailing_estimate_tokens: 0,
            window_is_estimated,
            last_request_cache: None,
            superseded_compaction_ids: Vec::new(),
        };
        synth_budget.settle_total();
        let synth_compiled = CompiledPrompt {
            system_prompt: synth_system.to_string(),
            messages: Vec::new(),
            budget: synth_budget,
        };
        self.finalize_completed(
            prepared,
            &synth_compiled,
            total_content,
            synth_output.reasoning,
            duration_ms,
            total_usage,
            trace,
            sink.as_ref(),
        )
    }
}
