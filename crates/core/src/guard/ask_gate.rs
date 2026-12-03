//! 职责：统一用户审批关口（`AskGate`），承接安全护栏、站点访问、能力开启、SSH 主机信任与桌面控制逐窗口确认。
//! 边界与依赖：归属 `crates/core/src/guard`（Layer 0），仅依赖 `kernel`、`tokio::sync`、`chrono` 与 `uuid`。
//! 核心不变量/约束：等待期间必须释放任务持有的资源锁并在批准后重获锁才发出 `AskResolved(true)`；同回合卡片合并按 `rule_layer` 严格分层，`RuleLayer::Fixed` 永不并入非 `Fixed` 卡片且永不授予跨次豁免。

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
#[cfg(test)]
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::{oneshot, watch};
use uuid::Uuid;

use kernel::{
    AppError, AskDecision as KernelDecision, AskKind, AskRequest, AskResolvedPayload, EventSink,
    RiskCategory, RuleLayer, RunEvent,
};

/// Task-scoped resource lock lease released before entering `AskGate` and re-acquired
/// after user approval (Card 4.4 / M14).
pub trait TaskResourceLockLease: Send + Sync {
    fn release_before_ask<'a>(&'a self) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;
    fn reacquire_after_ask<'a>(&'a self) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;
}

/// Read-only observer injected by `RunEngine` so `AskGate` verifies `held_locks_count(run_id) == 0`
/// right before waiting for user input (Card 4.4 / M14).
pub trait HeldLockCounter: Send + Sync {
    fn held_locks_count(&self, run_id: &str) -> usize;
}

tokio::task_local! {
    static ACTIVE_ASK_LOCK_LEASE: Arc<dyn TaskResourceLockLease>;
}

/// Runs `fut` with `lease` registered as the active task's resource lock lease so any nested
/// `AskGate::ask_and_wait` releases it before waiting on user approval and re-acquires afterward.
pub async fn scope_ask_lock_lease<F: Future>(
    lease: Arc<dyn TaskResourceLockLease>,
    fut: F,
) -> F::Output {
    ACTIVE_ASK_LOCK_LEASE.scope(lease, fut).await
}

/// Wire-compatible resolution payload delivered to an awaiting caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskDecision {
    pub request_id: String,
    pub approved: bool,
    pub decision: KernelDecision,
    pub note: Option<String>,
    pub resolved_at: String,
}

/// Outcome returned by `AskGate::ask_and_wait`.
#[derive(Debug)]
pub enum AskOutcome {
    Approved {
        decision: KernelDecision,
        note: Option<String>,
    },
    Denied {
        error: AppError,
        note: Option<String>,
    },
    Cancelled,
}

type MergeKey = (String, AskKind, RiskCategory, Option<RuleLayer>);

struct PendingAsk {
    request: AskRequest,
    run_id: Option<String>,
    merge_key: Option<MergeKey>,
    waiters: Vec<(u64, oneshot::Sender<AskDecision>)>,
}

#[derive(Default)]
struct AskGateState {
    pending: HashMap<String, PendingAsk>,
    approved_for_run: HashSet<(String, &'static str, String)>,
    approved_for_conversation: HashSet<(String, String)>,
    allowed_session_prefixes: HashMap<String, Vec<String>>,
    next_waiter_id: u64,
}

fn ask_kind_key(kind: AskKind) -> &'static str {
    match kind {
        AskKind::GuardAction => "guard_action",
        AskKind::SiteAccess => "site_access",
        AskKind::EnableCapability => "enable_capability",
        AskKind::TrustHost => "trust_host",
    }
}

/// RAII guard that deterministically removes a pending waiter (and its queue entry
/// when no waiters remain) on drop — guaranteeing zero leaked pending asks on
/// cancellation, error, early return, future drop, or panic (Section 6.2 / R-08).
pub struct PendingAskGuard {
    state: Arc<Mutex<AskGateState>>,
    request_id: String,
    waiter_id: u64,
    armed: bool,
}

impl PendingAskGuard {
    pub fn request_id(&self) -> &str {
        &self.request_id
    }

    pub fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for PendingAskGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let remove_entry = if let Some(entry) = guard.pending.get_mut(&self.request_id) {
            entry.waiters.retain(|(id, _)| *id != self.waiter_id);
            entry.waiters.is_empty()
        } else {
            false
        };
        if remove_entry {
            guard.pending.remove(&self.request_id);
        }
    }
}

/// Unified "Ask User" gate (Section 6.2 / R-08 / A-07):
/// - One queue and one `ask_and_wait` entrypoint for guardrail confirmations, site access,
///   capability enablement, and SSH host trust (`AskKind`).
/// - No artificial timeout; waits until user decides or `cancel_rx` cancels.
/// - RAII `PendingAskGuard` cleans up pending entries on every exit path.
/// - Coalesces concurrent same-run same-kind requests into one card via `merged_items`.
#[derive(Clone, Default)]
pub struct AskGate {
    state: Arc<Mutex<AskGateState>>,
    held_lock_counter: Arc<Mutex<Option<Arc<dyn HeldLockCounter>>>>,
}

impl AskGate {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, AskGateState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Attaches a `HeldLockCounter` (e.g. `KeyedResourceLocks`) so `ask_and_wait` verifies
    /// `held_locks_count(run_id) == 0` at gate entry (Card 4.4).
    pub fn attach_held_lock_counter(&self, counter: Arc<dyn HeldLockCounter>) {
        let mut slot = match self.held_lock_counter.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        *slot = Some(counter);
    }

    /// Registers a pending request with RAII cleanup guard and optional same-run coalescing.
    pub fn register_guarded(
        &self,
        run_id: Option<&str>,
        mut req: AskRequest,
    ) -> (AskRequest, oneshot::Receiver<AskDecision>, PendingAskGuard) {
        if req.request_id.trim().is_empty() {
            req.request_id = Uuid::new_v4().to_string();
        }
        if req.created_at.trim().is_empty() {
            req.created_at = Utc::now().to_rfc3339();
        }
        if req.why_asked.trim().is_empty() {
            req.why_asked = req.summary.clone();
        }

        let (tx, rx) = oneshot::channel();
        let mut state = self.lock_state();
        state.next_waiter_id = state.next_waiter_id.saturating_add(1);
        let waiter_id = state.next_waiter_id;

        let merge_key = if req.rule_layer == Some(RuleLayer::Fixed) {
            None
        } else {
            run_id
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|rid| (rid.to_string(), req.kind, req.category, req.rule_layer))
        };

        // Coalesce concurrent same-run same-kind requests into a single card (Section 6.2).
        if let Some(ref key) = merge_key {
            if let Some((existing_id, existing)) = state
                .pending
                .iter_mut()
                .find(|(_, entry)| entry.merge_key.as_ref() == Some(key))
            {
                let item_label = req
                    .actions_preview
                    .first()
                    .cloned()
                    .unwrap_or_else(|| req.summary.clone());
                if existing.request.merged_items.is_empty() {
                    if let Some(first) = existing.request.actions_preview.first().cloned() {
                        existing.request.merged_items.push(first);
                    }
                }
                if !existing.request.merged_items.contains(&item_label) {
                    existing.request.merged_items.push(item_label);
                }
                for preview in &req.actions_preview {
                    if !existing.request.actions_preview.contains(preview) {
                        existing.request.actions_preview.push(preview.clone());
                    }
                }
                existing.waiters.push((waiter_id, tx));
                let merged_req = existing.request.clone();
                let guard = PendingAskGuard {
                    state: Arc::clone(&self.state),
                    request_id: existing_id.clone(),
                    waiter_id,
                    armed: true,
                };
                return (merged_req, rx, guard);
            }
        }

        let request_id = req.request_id.clone();
        state.pending.insert(
            request_id.clone(),
            PendingAsk {
                request: req.clone(),
                run_id: run_id.map(ToString::to_string),
                merge_key,
                waiters: vec![(waiter_id, tx)],
            },
        );
        let guard = PendingAskGuard {
            state: Arc::clone(&self.state),
            request_id,
            waiter_id,
            armed: true,
        };
        (req, rx, guard)
    }

    /// Backwards-compatible registration helper returning `(AskRequest, Receiver)`.
    #[cfg(test)]
    pub(crate) fn request_approval(
        &self,
        req: AskRequest,
    ) -> (AskRequest, oneshot::Receiver<AskDecision>) {
        let (registered, rx, mut guard) = self.register_guarded(None, req);
        // Legacy callers manage cleanup via `cancel_pending`; disarm so drop does not remove early.
        guard.disarm();
        (registered, rx)
    }

    /// Unified waiting entrypoint (Section 6.2 / R-08):
    /// - Reuses `ApproveForRun` grants for non-Fixed rules within the same run.
    /// - Emits `RunEvent::AskRequired` and waits without timeout until user decides or `cancel_rx` cancels.
    /// - Automatically cleans up via `PendingAskGuard` on every exit path (cancel, drop, panic).
    pub async fn ask_and_wait(
        &self,
        run_id: Option<&str>,
        req: AskRequest,
        mut cancel_rx: Option<&mut watch::Receiver<bool>>,
        sink: &dyn EventSink,
    ) -> AskOutcome {
        if cancel_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
            return AskOutcome::Cancelled;
        }

        // Honor existing `ApproveForRun` grant for non-Fixed rules in the same run.
        if let (Some(rid), Some(rule_id)) = (
            run_id.map(str::trim).filter(|s| !s.is_empty()),
            req.rule_id.as_deref().filter(|s| !s.is_empty()),
        ) {
            if req.rule_layer != Some(RuleLayer::Fixed)
                && self.lock_state().approved_for_run.contains(&(
                    rid.to_string(),
                    ask_kind_key(req.kind),
                    rule_id.to_string(),
                ))
            {
                return AskOutcome::Approved {
                    decision: KernelDecision::ApproveForRun,
                    note: None,
                };
            }
        }

        // Card 4.4: Release any held resource lock BEFORE waiting for user response, then assert
        // `held_locks_count(run_id) == 0` at Ask gate entry so other runs are never blocked.
        let active_lease = ACTIVE_ASK_LOCK_LEASE.try_with(Arc::clone).ok();
        if let Some(ref lease) = active_lease {
            lease.release_before_ask().await;
        }
        if let Some(rid) = run_id.map(str::trim).filter(|s| !s.is_empty()) {
            let counter_opt = {
                let slot = match self.held_lock_counter.lock() {
                    Ok(g) => g,
                    Err(poisoned) => poisoned.into_inner(),
                };
                slot.clone()
            };
            if let Some(counter) = counter_opt {
                let held = counter.held_locks_count(rid);
                if held != 0 {
                    tracing::error!(
                        module = "RUN",
                        code = "RUN-076",
                        run_id = %rid,
                        held_locks = held,
                        "AskGate entered while run still holds resource lock(s)"
                    );
                    debug_assert_eq!(
                        held, 0,
                        "AskGate entry requires held_locks_count(run_id) == 0"
                    );
                }
            }
        }

        if cancel_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
            return AskOutcome::Cancelled;
        }

        let (registered, mut rx, mut guard) = self.register_guarded(run_id, req);
        let req_id = registered.request_id.clone();
        sink.emit(RunEvent::AskRequired(registered));

        let wait_result = match cancel_rx.as_deref_mut() {
            Some(cancel) => {
                let cancelled = if *cancel.borrow() {
                    None
                } else {
                    tokio::select! {
                        biased;
                        c = async { cancel.wait_for(|v| *v).await.is_ok() } => {
                            if c { None } else { Some(rx.await) }
                        }
                        decision = &mut rx => Some(decision),
                    }
                };
                let Some(decision) = cancelled else {
                    drop(guard);
                    if !self.lock_state().pending.contains_key(&req_id) {
                        sink.emit(RunEvent::AskResolved(AskResolvedPayload {
                            request_id: req_id,
                            approved: false,
                            note: Some("Cancelled".to_string()),
                        }));
                    }
                    return AskOutcome::Cancelled;
                };
                decision
            }
            None => rx.await,
        };

        guard.disarm();
        match wait_result {
            Ok(res) if res.approved => {
                // Card 4.4 / CE-03: Check upfront cancellation, re-acquire the resource lock
                // BEFORE emitting `AskResolved(true)`, and remain cancellable across spurious updates.
                if let Some(cancel) = cancel_rx {
                    if *cancel.borrow() {
                        return AskOutcome::Cancelled;
                    }
                    if let Some(lease) = active_lease {
                        let reacquire = lease.reacquire_after_ask();
                        tokio::pin!(reacquire);
                        tokio::select! {
                            biased;
                            cancelled = async { cancel.wait_for(|c| *c).await.is_ok() } => {
                                if cancelled {
                                    return AskOutcome::Cancelled;
                                }
                                reacquire.await;
                            }
                            () = &mut reacquire => {}
                        }
                    }
                } else if let Some(lease) = active_lease {
                    lease.reacquire_after_ask().await;
                }
                sink.emit(RunEvent::AskResolved(AskResolvedPayload {
                    request_id: req_id,
                    approved: true,
                    note: res.note.clone(),
                }));
                AskOutcome::Approved {
                    decision: res.decision,
                    note: res.note,
                }
            }
            Ok(res) => {
                let reason = res
                    .note
                    .clone()
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| "Rejected by user".to_string());
                sink.emit(RunEvent::AskResolved(AskResolvedPayload {
                    request_id: req_id.clone(),
                    approved: false,
                    note: res.note.clone(),
                }));
                AskOutcome::Denied {
                    error: AppError::ApprovalRejected(format!(
                        "Approval request {req_id} rejected: {reason}"
                    )),
                    note: res.note,
                }
            }
            Err(_) => AskOutcome::Cancelled,
        }
    }

    /// Resolves a pending request with a rich Section 6.2 `AskDecision`
    /// (`ApproveOnce` | `ApproveForRun` | `Deny { note }`).
    pub fn resolve_with_decision(
        &self,
        request_id: &str,
        decision: KernelDecision,
    ) -> Result<bool, AppError> {
        let entry = {
            let mut state = self.lock_state();
            let removed = state.pending.remove(request_id);
            if let Some(ref pending) = removed {
                if matches!(decision, KernelDecision::ApproveForRun)
                    && pending.request.rule_layer != Some(RuleLayer::Fixed)
                {
                    if let (Some(ref rid), Some(ref rule_id)) =
                        (&pending.run_id, &pending.request.rule_id)
                    {
                        state.approved_for_run.insert((
                            rid.clone(),
                            ask_kind_key(pending.request.kind),
                            rule_id.clone(),
                        ));
                    }
                }
                if matches!(decision, KernelDecision::ApproveForConversation)
                    && pending.request.rule_layer != Some(RuleLayer::Fixed)
                {
                    if let Some(ref rule_id) = pending.request.rule_id {
                        state
                            .approved_for_conversation
                            .insert((pending.request.conversation_id.clone(), rule_id.clone()));
                    }
                }
                if let KernelDecision::AllowSessionPrefix { ref prefix } = decision {
                    let clean = prefix.trim();
                    if pending.request.rule_layer != Some(RuleLayer::Fixed)
                        && crate::guard::workspace_sandbox::is_safe_session_prefix(clean)
                    {
                        let list = state
                            .allowed_session_prefixes
                            .entry(pending.request.conversation_id.clone())
                            .or_default();
                        if !list.iter().any(|existing| existing == clean) {
                            list.push(clean.to_string());
                        }
                    }
                }
            }
            removed
        };

        let Some(pending) = entry else {
            return Ok(false);
        };

        let effective_decision = if pending.request.rule_layer == Some(RuleLayer::Fixed) {
            match decision {
                KernelDecision::ApproveOnce
                | KernelDecision::ApproveForRun
                | KernelDecision::ApproveForConversation
                | KernelDecision::AllowSessionPrefix { .. } => KernelDecision::ApproveOnce,
                deny @ KernelDecision::Deny { .. } => deny,
            }
        } else {
            decision
        };

        let (approved, note) = match &effective_decision {
            KernelDecision::ApproveOnce
            | KernelDecision::ApproveForRun
            | KernelDecision::ApproveForConversation
            | KernelDecision::AllowSessionPrefix { .. } => (true, None),
            KernelDecision::Deny { note } => (false, note.clone()),
        };

        let resolved_at = Utc::now().to_rfc3339();
        let mut delivered = false;
        for (_, sender) in pending.waiters {
            let payload = AskDecision {
                request_id: request_id.to_string(),
                approved,
                decision: effective_decision.clone(),
                note: note.clone(),
                resolved_at: resolved_at.clone(),
            };
            if sender.send(payload).is_ok() {
                delivered = true;
            }
        }
        Ok(delivered)
    }

    /// Returns all command prefixes approved for this conversation session via `AllowSessionPrefix`.
    pub fn session_allowed_prefixes(&self, conversation_id: &str) -> Vec<String> {
        self.lock_state()
            .allowed_session_prefixes
            .get(conversation_id)
            .cloned()
            .unwrap_or_else(Vec::new)
    }

    /// Returns whether a non-Fixed conversation-scoped grant (e.g. `perm.collaborate_write`)
    /// has been approved for this conversation in the current session.
    pub fn has_conversation_rule_grant(&self, conversation_id: &str, rule_id: &str) -> bool {
        self.lock_state()
            .approved_for_conversation
            .contains(&(conversation_id.to_string(), rule_id.to_string()))
    }

    /// Clears session-level `AllowSessionPrefix` approvals for a conversation.
    pub fn clear_session_prefixes(&self, conversation_id: &str) {
        self.lock_state()
            .allowed_session_prefixes
            .remove(conversation_id);
    }

    /// Backwards-compatible resolver (`approved: bool, note: Option<String>`).
    pub fn resolve_approval(
        &self,
        request_id: &str,
        approved: bool,
        note: Option<String>,
    ) -> Result<bool, AppError> {
        let decision = if approved {
            KernelDecision::ApproveOnce
        } else {
            KernelDecision::Deny { note: note.clone() }
        };
        let Some(pending) = self.lock_state().pending.remove(request_id) else {
            return Ok(false);
        };
        let resolved_at = Utc::now().to_rfc3339();
        let mut delivered = false;
        for (_, sender) in pending.waiters {
            let payload = AskDecision {
                request_id: request_id.to_string(),
                approved,
                decision: decision.clone(),
                note: note.clone(),
                resolved_at: resolved_at.clone(),
            };
            if sender.send(payload).is_ok() {
                delivered = true;
            }
        }
        Ok(delivered)
    }

    /// Returns all currently pending confirmation requests ordered deterministically.
    pub fn list_pending(&self) -> Vec<AskRequest> {
        let mut items: Vec<AskRequest> = self
            .lock_state()
            .pending
            .values()
            .map(|entry| entry.request.clone())
            .collect();
        items.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then(a.request_id.cmp(&b.request_id))
        });
        items
    }

    /// Removes a pending request without resolving it.
    #[cfg(test)]
    pub(crate) fn cancel_pending(&self, request_id: &str) -> bool {
        self.lock_state().pending.remove(request_id).is_some()
    }

    /// Legacy timeout-based helper kept for unit tests.
    #[cfg(test)]
    pub(crate) async fn await_decision(
        rx: oneshot::Receiver<AskDecision>,
        timeout: Duration,
    ) -> Result<(), AppError> {
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(decision)) if decision.approved => Ok(()),
            Ok(Ok(decision)) => {
                let reason = decision
                    .note
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| "Rejected by user".to_string());
                Err(AppError::ApprovalRejected(format!(
                    "Approval request {} rejected: {reason}",
                    decision.request_id
                )))
            }
            Ok(Err(_)) => Err(AppError::ApprovalRejected(
                "Approval request was cancelled before a decision was made".to_string(),
            )),
            Err(_) => Err(AppError::ApprovalRejected(format!(
                "Approval request timed out after {}s",
                timeout.as_secs()
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_req(conv: &str, preview: &str, rule_layer: RuleLayer) -> AskRequest {
        AskRequest {
            request_id: String::new(),
            conversation_id: conv.to_string(),
            space_id: None,
            kind: AskKind::GuardAction,
            category: RiskCategory::ExternalSubmit,
            summary: format!("Confirm: {preview}"),
            why_asked: "External form submit requires confirmation".to_string(),
            rule_id: Some("default_external_submit_keyword".to_string()),
            rule_layer: Some(rule_layer),
            matched_snippet: Some(preview.to_string()),
            merged_items: Vec::new(),
            target_url: Some("https://app.example.com".to_string()),
            actions_preview: vec![preview.to_string()],
            created_at: String::new(),
        }
    }

    #[tokio::test]
    async fn r08_raii_guard_cleans_up_pending_on_cancel_and_future_drop() {
        let gate = AskGate::new();
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

        // 1. Cancellation via watch channel cleans up pending queue immediately.
        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        let gate_c = gate.clone();
        let sink_c = Arc::clone(&sink);
        let handle = tokio::spawn(async move {
            gate_c
                .ask_and_wait(
                    Some("run-cancel"),
                    sample_req("conv-1", "click -> button.submit", RuleLayer::Default),
                    Some(&mut cancel_rx),
                    sink_c.as_ref(),
                )
                .await
        });

        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(gate.list_pending().len(), 1);
        cancel_tx.send(true).expect("send cancel");

        let outcome = handle.await.expect("join cancelled ask");
        assert!(matches!(outcome, AskOutcome::Cancelled));
        assert!(
            gate.list_pending().is_empty(),
            "R-08: cancelled ask must be cleaned up immediately by RAII guard"
        );

        // 2. Dropping an in-flight ask future (e.g., outer select / abort) cleans up pending entry.
        let (_req, _rx, guard) = gate.register_guarded(
            Some("run-drop"),
            sample_req("conv-1", "click -> button.publish", RuleLayer::Default),
        );
        assert_eq!(gate.list_pending().len(), 1);
        drop(guard);
        assert!(
            gate.list_pending().is_empty(),
            "R-08: dropping PendingAskGuard must remove pending entry deterministically"
        );
    }

    #[tokio::test]
    async fn r08_merges_concurrent_same_run_same_kind_asks_and_honors_approve_for_run() {
        let gate = AskGate::new();
        let events = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
        let events_c = Arc::clone(&events);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            events_c.lock().unwrap().push(ev);
        });

        let g1 = gate.clone();
        let s1 = Arc::clone(&sink);
        let t1 = tokio::spawn(async move {
            g1.ask_and_wait(
                Some("run-merge"),
                sample_req("conv-1", "click -> button#post-1", RuleLayer::Default),
                None,
                s1.as_ref(),
            )
            .await
        });

        tokio::time::sleep(Duration::from_millis(15)).await;
        let g2 = gate.clone();
        let s2 = Arc::clone(&sink);
        let t2 = tokio::spawn(async move {
            g2.ask_and_wait(
                Some("run-merge"),
                sample_req("conv-1", "click -> button#post-2", RuleLayer::Default),
                None,
                s2.as_ref(),
            )
            .await
        });

        tokio::time::sleep(Duration::from_millis(20)).await;
        let pending = gate.list_pending();
        assert_eq!(
            pending.len(),
            1,
            "same-run same-kind asks must merge into one pending card"
        );
        assert_eq!(pending[0].merged_items.len(), 2);
        assert!(pending[0].merged_items.iter().any(|s| s.contains("post-1")));
        assert!(pending[0].merged_items.iter().any(|s| s.contains("post-2")));

        let req_id = pending[0].request_id.clone();
        assert!(gate
            .resolve_with_decision(&req_id, KernelDecision::ApproveForRun)
            .expect("resolve ApproveForRun"));

        let o1 = t1.await.expect("join t1");
        let o2 = t2.await.expect("join t2");
        assert!(matches!(o1, AskOutcome::Approved { .. }));
        assert!(matches!(o2, AskOutcome::Approved { .. }));
        assert!(gate.list_pending().is_empty());

        // Subsequent same-run Default ask reuses ApproveForRun without blocking!
        let o3 = gate
            .ask_and_wait(
                Some("run-merge"),
                sample_req("conv-1", "click -> button#post-3", RuleLayer::Default),
                None,
                sink.as_ref(),
            )
            .await;
        assert!(matches!(
            o3,
            AskOutcome::Approved {
                decision: KernelDecision::ApproveForRun,
                ..
            }
        ));
    }

    #[tokio::test]
    async fn ce02_never_merges_fixed_ask_into_default_card_or_grants_approve_for_run_across_fixed_rule(
    ) {
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: RunEvent| {});

        for fixed_first in [false, true] {
            let gate = AskGate::new();
            let run_id = if fixed_first {
                "run-fixed-1"
            } else {
                "run-def-1"
            };

            let mut fixed_req = sample_req("conv-ce02", "exec -> rm -rf build", RuleLayer::Fixed);
            fixed_req.rule_id = Some("fixed_destructive".to_string());
            let mut default_req =
                sample_req("conv-ce02", "click -> button.submit", RuleLayer::Default);
            default_req.rule_id = Some("default_submit".to_string());

            let g_def = gate.clone();
            let s_def = Arc::clone(&sink);
            let g_fix = gate.clone();
            let s_fix = Arc::clone(&sink);

            let (t_def, t_fix) = if fixed_first {
                let tf = tokio::spawn(async move {
                    g_fix
                        .ask_and_wait(Some(run_id), fixed_req, None, s_fix.as_ref())
                        .await
                });
                tokio::time::sleep(Duration::from_millis(10)).await;
                let td = tokio::spawn(async move {
                    g_def
                        .ask_and_wait(Some(run_id), default_req, None, s_def.as_ref())
                        .await
                });
                (td, tf)
            } else {
                let td = tokio::spawn(async move {
                    g_def
                        .ask_and_wait(Some(run_id), default_req, None, s_def.as_ref())
                        .await
                });
                tokio::time::sleep(Duration::from_millis(10)).await;
                let tf = tokio::spawn(async move {
                    g_fix
                        .ask_and_wait(Some(run_id), fixed_req, None, s_fix.as_ref())
                        .await
                });
                (td, tf)
            };

            tokio::time::sleep(Duration::from_millis(15)).await;
            let pending = gate.list_pending();
            assert_eq!(
                pending.len(),
                2,
                "fixed_first={fixed_first}: RuleLayer::Fixed and RuleLayer::Default must never coalesce"
            );
            let def_card = pending
                .iter()
                .find(|p| p.rule_layer == Some(RuleLayer::Default))
                .expect("default card");
            let fix_card = pending
                .iter()
                .find(|p| p.rule_layer == Some(RuleLayer::Fixed))
                .expect("fixed card");

            // Approving the Default card for the run must NOT approve the Fixed waiter!
            gate.resolve_with_decision(&def_card.request_id, KernelDecision::ApproveForRun)
                .expect("resolve default");
            let def_out = t_def.await.expect("join default");
            assert!(matches!(
                def_out,
                AskOutcome::Approved {
                    decision: KernelDecision::ApproveForRun,
                    ..
                }
            ));
            tokio::task::yield_now().await;
            assert!(
                !t_fix.is_finished(),
                "fixed_first={fixed_first}: ApproveForRun on Default card must never resolve Fixed ask"
            );

            // Even if a caller submits ApproveForRun against the Fixed card directly, it is clamped
            // to ApproveOnce and grants zero run-level exemption.
            gate.resolve_with_decision(&fix_card.request_id, KernelDecision::ApproveForRun)
                .expect("resolve fixed");
            let fix_out = t_fix.await.expect("join fixed");
            assert!(
                matches!(
                    fix_out,
                    AskOutcome::Approved {
                        decision: KernelDecision::ApproveOnce,
                        ..
                    }
                ),
                "Fixed card resolution must clamp ApproveForRun to ApproveOnce, got {fix_out:?}"
            );
        }
    }

    #[tokio::test]
    async fn ce03_emits_ask_resolved_only_after_lock_reacquire_and_never_hangs_on_prior_cancel() {
        struct RealMutexLease {
            resource: Arc<tokio::sync::Mutex<()>>,
            held: tokio::sync::Mutex<Option<tokio::sync::OwnedMutexGuard<()>>>,
            on_release: Option<Box<dyn Fn() + Send + Sync>>,
        }
        impl RealMutexLease {
            fn arc(
                resource: &Arc<tokio::sync::Mutex<()>>,
                initial: Option<tokio::sync::OwnedMutexGuard<()>>,
                on_release: Option<Box<dyn Fn() + Send + Sync>>,
            ) -> Arc<dyn TaskResourceLockLease> {
                Arc::new(Self {
                    resource: Arc::clone(resource),
                    held: tokio::sync::Mutex::new(initial),
                    on_release,
                })
            }
        }
        impl TaskResourceLockLease for RealMutexLease {
            fn release_before_ask<'a>(&'a self) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
                Box::pin(async move {
                    let _ = self.held.lock().await.take();
                    if let Some(ref cb) = self.on_release {
                        cb();
                    }
                })
            }
            fn reacquire_after_ask<'a>(&'a self) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
                Box::pin(async move {
                    *self.held.lock().await = Some(Arc::clone(&self.resource).lock_owned().await);
                })
            }
        }

        let gate = AskGate::new();
        let resource = Arc::new(tokio::sync::Mutex::new(()));
        let resolved_states = Arc::new(Mutex::new(Vec::<(bool, bool)>::new()));
        let (res_s, states_s) = (Arc::clone(&resource), Arc::clone(&resolved_states));
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::AskResolved(p) = ev {
                states_s
                    .lock()
                    .unwrap()
                    .push((p.approved, res_s.try_lock().is_err()));
            }
        });

        let initial = Arc::clone(&resource).lock_owned().await;
        let lease_a = RealMutexLease::arc(&resource, Some(initial), None);
        let (g1, s1) = (gate.clone(), Arc::clone(&sink));
        let run_a = tokio::spawn(async move {
            let req = sample_req("conv-ce03", "click -> submit", RuleLayer::Default);
            scope_ask_lock_lease(lease_a, g1.ask_and_wait(Some("run-a"), req, None, &*s1)).await
        });

        tokio::time::sleep(Duration::from_millis(15)).await;
        let contender_guard = Arc::clone(&resource).lock_owned().await;
        let pending_a = gate.list_pending()[0].request_id.clone();
        gate.resolve_with_decision(&pending_a, KernelDecision::ApproveOnce)
            .expect("approve run_a");
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(resolved_states.lock().unwrap().is_empty());
        drop(contender_guard);
        let out_a = tokio::time::timeout(Duration::from_secs(1), run_a)
            .await
            .expect("run_a finishes")
            .expect("join run_a");
        assert!(matches!(out_a, AskOutcome::Approved { .. }));
        assert_eq!(*resolved_states.lock().unwrap(), vec![(true, true)]);

        let held_forever = Arc::clone(&resource).lock_owned().await;
        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        let tx_rel = cancel_tx.clone();
        let lease_c = RealMutexLease::arc(
            &resource,
            None,
            Some(Box::new(move || {
                let _ = tx_rel.send(true);
            })),
        );
        let req_c = sample_req("conv-ce03", "click -> danger", RuleLayer::Default);
        let out_c = tokio::time::timeout(
            Duration::from_millis(200),
            scope_ask_lock_lease(
                lease_c,
                gate.ask_and_wait(Some("run-c"), req_c, Some(&mut cancel_rx), &*sink),
            ),
        )
        .await
        .expect("prior cancel must never hang");
        assert!(matches!(out_c, AskOutcome::Cancelled));

        let (reacq_tx, mut reacq_rx) = watch::channel(false);
        let lease_d = RealMutexLease::arc(&resource, None, None);
        let (g3, s3) = (gate.clone(), Arc::clone(&sink));
        let run_d = tokio::spawn(async move {
            let req = sample_req("conv-ce03", "click -> blocked", RuleLayer::Default);
            scope_ask_lock_lease(
                lease_d,
                g3.ask_and_wait(Some("run-d"), req, Some(&mut reacq_rx), &*s3),
            )
            .await
        });
        tokio::time::sleep(Duration::from_millis(15)).await;
        let pending_d = gate.list_pending()[0].request_id.clone();
        gate.resolve_with_decision(&pending_d, KernelDecision::ApproveOnce)
            .expect("approve run_d");
        tokio::time::sleep(Duration::from_millis(15)).await;
        reacq_tx.send(false).expect("spurious non-cancel update");
        tokio::time::sleep(Duration::from_millis(5)).await;
        reacq_tx.send(true).expect("cancel during reacquire");
        let out_d = tokio::time::timeout(Duration::from_millis(200), run_d)
            .await
            .expect("cancel during lock reacquire must not hang")
            .expect("join run_d");
        assert!(matches!(out_d, AskOutcome::Cancelled));
        assert_eq!(*resolved_states.lock().unwrap(), vec![(true, true)]);
        drop(held_forever);
    }
}
