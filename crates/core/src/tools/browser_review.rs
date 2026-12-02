use std::collections::HashSet;
use tokio::sync::watch;

use kernel::{
    AppError, AppResult, BrowserAction, BrowserControlState, BrowserDriver, BrowserExecResult,
    BrowserHandOffInfo, BrowserSpaceStatus, EventSink, RiskCategory, RunEvent, RunPhase,
    RunPhasePayload, Store,
};

use crate::guard::user_rules::load_guard_policy_for_target;
use crate::guard::{
    assess_browser_actions, build_site_access_ask_request, check_post_action_navigation,
    collect_unpermitted_origins, evaluate_browser_risk_with_policy, summarize_actions_for_log,
    validate_navigation_url, AskGate, AskOutcome, PostNavReview, RiskFinding,
};

pub const TAB_URL_LOG_PREFIX: &str = "tab_url: ";

/// Outcome of a guarded Stage 5 browser tool execution (Section 6.7 / S-09 / S-10 / R-09).
#[derive(Debug)]
pub enum BrowserGuardOutcome {
    /// Completed actions and passed post-action `Reviewing` checks.
    Completed(BrowserExecResult),
    /// Handed off to the user in ego lite (login / CAPTCHA / 2FA); the current run
    /// should end cleanly without calling `finish()`, telling the user what to do.
    HandedOff(BrowserHandOffInfo),
    /// Cancelled by the user mid-execution or while waiting for confirmation.
    Cancelled(Option<String>),
}

/// Extracts all tab URLs emitted by `EgoLiteDriver` (`tab_url: <url>`) from `step_logs`.
pub fn extract_tab_urls_from_step_logs(step_logs: &[String]) -> Vec<String> {
    step_logs
        .iter()
        .filter_map(|line| line.strip_prefix(TAB_URL_LOG_PREFIX))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
}

/// Splits a compound browser action sequence around `Navigate` -> interactive (`Click`/`Fill`)
/// boundaries so that navigation always completes and enters `Reviewing` first, giving the
/// guardrail the **fresh destination URL and full new page snapshot** before any `Click`/`Fill`
/// runs on that page (`S-09`).
pub fn split_actions_around_navigation(actions: &[BrowserAction]) -> Vec<Vec<BrowserAction>> {
    let mut batches: Vec<Vec<BrowserAction>> = Vec::new();
    let mut current: Vec<BrowserAction> = Vec::new();
    let mut seen_navigate = false;
    let mut seen_interactive = false;

    for action in actions {
        match action {
            BrowserAction::Navigate { .. } => {
                if seen_interactive && !current.is_empty() {
                    batches.push(std::mem::take(&mut current));
                    seen_interactive = false;
                }
                seen_navigate = true;
                current.push(action.clone());
            }
            BrowserAction::Click { .. } | BrowserAction::Fill { .. } => {
                if seen_navigate && !current.is_empty() {
                    batches.push(std::mem::take(&mut current));
                    seen_navigate = false;
                }
                seen_interactive = true;
                current.push(action.clone());
            }
            BrowserAction::Wait { .. }
            | BrowserAction::Snapshot { .. }
            | BrowserAction::Screenshot => {
                current.push(action.clone());
            }
        }
    }

    if !current.is_empty() {
        batches.push(current);
    }
    batches
}

/// Detects whether a fresh post-navigation page snapshot represents a login / CAPTCHA / 2FA
/// challenge that requires `handOff()` to the user in ego lite (Section 6.7 / R-09).
pub fn detect_handoff_challenge(url: &str, snapshot: &str) -> Option<String> {
    if let Some(finding) = assess_browser_actions(
        &[BrowserAction::Snapshot { max_chars: None }],
        Some(url),
        Some(snapshot),
    ) {
        if finding.category == RiskCategory::CaptchaOr2fa {
            return Some(finding.summary);
        }
    }

    let lower_url = url.to_ascii_lowercase();
    let lower_snap = snapshot.to_ascii_lowercase();
    let is_login_url = lower_url.contains("/login")
        || lower_url.contains("/signin")
        || lower_url.contains("/sign-in")
        || lower_url.contains("/oauth")
        || lower_url.contains("/sso");
    let has_password_prompt = lower_snap.contains("password")
        || lower_snap.contains("passcode")
        || snapshot.contains("密码")
        || snapshot.contains("登录");

    if is_login_url && has_password_prompt {
        return Some(format!(
            "Login or authentication page detected at {url}; handing off TaskSpace to user."
        ));
    }

    None
}

async fn emit_space_snapshot(browser: &dyn BrowserDriver, space_id: &str, sink: &dyn EventSink) {
    if let Ok(spaces) = browser.list_spaces().await {
        if let Some(space) = spaces.into_iter().find(|s| s.space_id == space_id) {
            sink.emit(RunEvent::BrowserSpaceUpdated(space));
        }
    }
}

fn emit_phase(
    sink: &dyn EventSink,
    run_id: &str,
    conversation_id: &str,
    message_id: &str,
    phase: RunPhase,
    detail: Option<String>,
) {
    sink.emit(RunEvent::Phase(RunPhasePayload {
        run_id: run_id.to_string(),
        conversation_id: conversation_id.to_string(),
        message_id: message_id.to_string(),
        phase,
        detail,
        seq: None,
        terminal: phase.is_terminal(),
    }));
}

async fn set_space_status_logged(
    browser: &dyn BrowserDriver,
    space_id: &str,
    status: BrowserSpaceStatus,
) {
    if let Err(err) = browser.set_space_status(space_id, status).await {
        tracing::warn!(
            module = "BRW",
            code = "BRW-011",
            space_id = %space_id,
            status = ?status,
            error = %err,
            "Failed to update browser space status"
        );
    }
}

async fn wait_cancelled(cancel_rx: &mut watch::Receiver<bool>) {
    while !*cancel_rx.borrow() {
        if cancel_rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

enum GateResolution {
    Proceed,
    Cancelled,
}

#[allow(clippy::too_many_arguments)]
async fn resolve_guardrail_finding(
    finding: RiskFinding,
    browser: &dyn BrowserDriver,
    approvals: &AskGate,
    run_id: &str,
    conversation_id: &str,
    message_id: &str,
    space_id: &str,
    resume_detail: &str,
    cancel_rx: &mut watch::Receiver<bool>,
    sink: &dyn EventSink,
) -> AppResult<GateResolution> {
    if finding.denied_by_policy {
        return Err(AppError::ApprovalRejected(finding.summary));
    }

    set_space_status_logged(browser, space_id, BrowserSpaceStatus::AwaitingApproval).await;
    emit_space_snapshot(browser, space_id, sink).await;
    emit_phase(
        sink,
        run_id,
        conversation_id,
        message_id,
        RunPhase::AwaitingApproval,
        Some(finding.summary.clone()),
    );

    let approval_req =
        finding.into_approval_request(conversation_id.to_string(), Some(space_id.to_string()));
    match approvals
        .ask_and_wait(Some(run_id), approval_req, Some(cancel_rx), sink)
        .await
    {
        AskOutcome::Approved { .. } => {
            set_space_status_logged(browser, space_id, BrowserSpaceStatus::Idle).await;
            emit_space_snapshot(browser, space_id, sink).await;
            emit_phase(
                sink,
                run_id,
                conversation_id,
                message_id,
                RunPhase::ExecutingTool,
                Some(resume_detail.to_string()),
            );
            Ok(GateResolution::Proceed)
        }
        AskOutcome::Cancelled => {
            set_space_status_logged(browser, space_id, BrowserSpaceStatus::Idle).await;
            emit_space_snapshot(browser, space_id, sink).await;
            Ok(GateResolution::Cancelled)
        }
        AskOutcome::Denied { error, .. } => {
            set_space_status_logged(browser, space_id, BrowserSpaceStatus::Idle).await;
            emit_space_snapshot(browser, space_id, sink).await;
            Err(error)
        }
    }
}

/// Full Section 6.7 guarded browser execution pipeline:
/// 1. Validates all `Navigate` URLs against SSRF / private-network rules (`S-10`).
/// 2. When `require_site_access_ask == true`, merges unpermitted new origins into ONE
///    `AskGate(AskKind::SiteAccess)` prompt and persists granted origins on the conversation.
/// 3. Splits `Navigate` -> interactive (`Click`/`Fill`) segments so interactive actions are
///    NEVER executed before the landing page enters `Reviewing` (`S-09`).
/// 4. Runs deterministic pre-batch guardrails using the active page URL + active snapshot
///    (cross-turn `current_snapshot` or the freshly captured post-navigation snapshot).
/// 5. Executes each batch with live `cancel_rx` -> `browser.cancel_active()` propagation (`U-16`).
/// 6. Enters `Reviewing` after each batch: checks final top-level URL + all `tab_url:` entries
///    against SSRF & permitted origins (`S-09` / `S-10`), detects login/CAPTCHA for `HandOff`
///    (`R-09`), and re-runs `assess_browser_actions` on the NEW URL & NEW snapshot so redirected
///    payment/policy pages are gated before exposing their snapshot.
#[allow(clippy::too_many_arguments)]
pub async fn run_guarded_browser_actions(
    store: &dyn Store,
    browser: &dyn BrowserDriver,
    approvals: &AskGate,
    run_id: &str,
    conversation_id: &str,
    message_id: &str,
    space_id: &str,
    current_url: Option<&str>,
    current_snapshot: Option<&str>,
    actions: &[BrowserAction],
    task_done_cleanup: bool,
    require_site_access_ask: bool,
    cancel_rx: &mut watch::Receiver<bool>,
    sink: &dyn EventSink,
) -> AppResult<BrowserGuardOutcome> {
    let explicit_shot = actions
        .iter()
        .any(|a| matches!(a, BrowserAction::Screenshot));
    run_guarded_browser_actions_on_page(
        store,
        browser,
        approvals,
        run_id,
        conversation_id,
        message_id,
        space_id,
        None,
        current_url,
        current_snapshot,
        actions,
        task_done_cleanup,
        explicit_shot,
        require_site_access_ask,
        cancel_rx,
        sink,
    )
    .await
}

/// Full Section 6.7 / M14 guarded browser execution pipeline with explicit per-page targeting
/// and explicit-only screenshot capture.
#[allow(clippy::too_many_arguments)]
pub async fn run_guarded_browser_actions_on_page(
    store: &dyn Store,
    browser: &dyn BrowserDriver,
    approvals: &AskGate,
    run_id: &str,
    conversation_id: &str,
    message_id: &str,
    space_id: &str,
    page_label: Option<&str>,
    current_url: Option<&str>,
    current_snapshot: Option<&str>,
    actions: &[BrowserAction],
    task_done_cleanup: bool,
    capture_screenshot: bool,
    require_site_access_ask: bool,
    cancel_rx: &mut watch::Receiver<bool>,
    sink: &dyn EventSink,
) -> AppResult<BrowserGuardOutcome> {
    if *cancel_rx.borrow() {
        return Ok(BrowserGuardOutcome::Cancelled(None));
    }

    // 1. Always enforce SSRF / private-network / scheme policy BEFORE touching the browser (S-10).
    let mut permitted_origins: HashSet<String> = store
        .list_site_permissions(conversation_id)?
        .into_iter()
        .map(|p| p.origin)
        .collect();

    let requested_origins: Vec<String> = {
        let mut origins = Vec::new();
        for action in actions {
            if let BrowserAction::Navigate { url } = action {
                let origin = validate_navigation_url(url)?;
                if !origins.contains(&origin) {
                    origins.push(origin);
                }
            }
        }
        origins
    };

    // 2. Site access permission gate for any unpermitted origins (merged into 1 card, S-10).
    if require_site_access_ask {
        let unpermitted = collect_unpermitted_origins(actions, &permitted_origins)?;
        if !unpermitted.is_empty() {
            set_space_status_logged(browser, space_id, BrowserSpaceStatus::AwaitingApproval).await;
            emit_space_snapshot(browser, space_id, sink).await;
            emit_phase(
                sink,
                run_id,
                conversation_id,
                message_id,
                RunPhase::AwaitingApproval,
                Some(format!(
                    "Awaiting site access approval for {}",
                    unpermitted.join(", ")
                )),
            );

            let site_req = build_site_access_ask_request(
                conversation_id,
                Some(space_id.to_string()),
                &unpermitted,
                false,
            );
            match approvals
                .ask_and_wait(Some(run_id), site_req, Some(cancel_rx), sink)
                .await
            {
                AskOutcome::Approved { .. } => {
                    for origin in &unpermitted {
                        store.grant_site_permission(conversation_id, origin)?;
                        permitted_origins.insert(origin.clone());
                    }
                    emit_phase(
                        sink,
                        run_id,
                        conversation_id,
                        message_id,
                        RunPhase::ExecutingTool,
                        Some("Site access granted; continuing browser actions".to_string()),
                    );
                }
                AskOutcome::Cancelled => {
                    set_space_status_logged(browser, space_id, BrowserSpaceStatus::Idle).await;
                    emit_space_snapshot(browser, space_id, sink).await;
                    return Ok(BrowserGuardOutcome::Cancelled(None));
                }
                AskOutcome::Denied { error, .. } => {
                    set_space_status_logged(browser, space_id, BrowserSpaceStatus::Idle).await;
                    emit_space_snapshot(browser, space_id, sink).await;
                    return Err(error);
                }
            }
        }
    } else {
        // Compatibility mode for pre-5C E2E tests: treat explicitly requested public origins
        // as permitted baseline so unexpected cross-origin redirects are STILL caught.
        for origin in &requested_origins {
            permitted_origins.insert(origin.clone());
        }
        if let Some(url) = current_url {
            if let Ok(origin) = validate_navigation_url(url) {
                permitted_origins.insert(origin);
            }
        }
    }

    let batches = split_actions_around_navigation(actions);
    if batches.is_empty() {
        return Err(AppError::InvalidInput(
            "Browser action list cannot be empty".to_string(),
        ));
    }

    let mut active_url = current_url.map(ToString::to_string);
    let mut active_snapshot = current_snapshot.map(ToString::to_string);
    let mut combined_logs: Vec<String> = Vec::new();
    let mut final_result: Option<BrowserExecResult> = None;

    for (batch_idx, batch) in batches.iter().enumerate() {
        let has_more_batches = batch_idx + 1 < batches.len();
        let batch_cleanup = if has_more_batches {
            false
        } else {
            task_done_cleanup
        };

        tracing::info!(
            module = "TOL",
            run_id = %run_id,
            space_id = %space_id,
            batch = batch_idx + 1,
            total_batches = batches.len(),
            actions = ?summarize_actions_for_log(batch),
            "Executing guarded browser action batch"
        );

        // 3. Pre-batch deterministic guardrail check using current/fresh URL + snapshot + persisted user policy (S-09 / §6.10).
        let live_policy = load_guard_policy_for_target(store, "browser");
        if let Some(finding) = evaluate_browser_risk_with_policy(
            batch,
            active_url.as_deref(),
            active_snapshot.as_deref(),
            &live_policy,
        )
        .finding
        {
            match resolve_guardrail_finding(
                finding,
                browser,
                approvals,
                run_id,
                conversation_id,
                message_id,
                space_id,
                "Approval granted; executing ego_browser_run",
                cancel_rx,
                sink,
            )
            .await?
            {
                GateResolution::Proceed => {}
                GateResolution::Cancelled => return Ok(BrowserGuardOutcome::Cancelled(None)),
            }
        }

        // 4. Execute batch with live cancellation propagation into the ego subprocess (U-16).
        let exec_res = {
            let mut cancel_watch = cancel_rx.clone();
            tokio::select! {
                biased;
                _ = wait_cancelled(&mut cancel_watch) => {
                    if let Err(err) = browser.cancel_active(space_id).await {
                        tracing::debug!(
                            module = "BRW",
                            space_id = %space_id,
                            error = %err,
                            "cancel_active returned error during browser cancellation"
                        );
                    }
                    set_space_status_logged(browser, space_id, BrowserSpaceStatus::Idle).await;
                    emit_space_snapshot(browser, space_id, sink).await;
                    return Ok(BrowserGuardOutcome::Cancelled(None));
                }
                res = browser.execute_compound_actions_on_page(
                    space_id,
                    page_label,
                    batch,
                    batch_cleanup,
                    !has_more_batches && capture_screenshot,
                ) => {
                    match res {
                        Ok(out) => out,
                        Err(AppError::Cancelled(msg)) => {
                            set_space_status_logged(browser, space_id, BrowserSpaceStatus::Idle).await;
                            emit_space_snapshot(browser, space_id, sink).await;
                            return Ok(BrowserGuardOutcome::Cancelled(Some(msg)));
                        }
                        Err(err) => return Err(err),
                    }
                }
            }
        };
        emit_space_snapshot(browser, space_id, sink).await;

        // 5. Post-action `Reviewing`: verify final top-level URL + all open tab URLs (S-09 / S-10).
        let tab_urls = extract_tab_urls_from_step_logs(&exec_res.step_logs);
        match check_post_action_navigation(&exec_res.url, &tab_urls, &permitted_origins) {
            PostNavReview::Allowed => {}
            PostNavReview::SsrfBlocked { url, reason } => {
                return Err(AppError::coded(
                    "BRW-021",
                    kernel::ErrorClass::UserFixable,
                    format!(
                        "Reviewing blocked redirect to internal/forbidden target '{url}': {reason}"
                    ),
                ));
            }
            PostNavReview::UnpermittedRedirect {
                unpermitted_origins,
                ..
            } => {
                set_space_status_logged(browser, space_id, BrowserSpaceStatus::AwaitingApproval)
                    .await;
                emit_space_snapshot(browser, space_id, sink).await;
                emit_phase(
                    sink,
                    run_id,
                    conversation_id,
                    message_id,
                    RunPhase::AwaitingApproval,
                    Some(format!(
                        "Reviewing redirect to unpermitted site(s): {}",
                        unpermitted_origins.join(", ")
                    )),
                );

                let redirect_req = build_site_access_ask_request(
                    conversation_id,
                    Some(space_id.to_string()),
                    &unpermitted_origins,
                    true,
                );
                match approvals
                    .ask_and_wait(Some(run_id), redirect_req, Some(cancel_rx), sink)
                    .await
                {
                    AskOutcome::Approved { .. } => {
                        for origin in &unpermitted_origins {
                            store.grant_site_permission(conversation_id, origin)?;
                            permitted_origins.insert(origin.clone());
                        }
                        set_space_status_logged(browser, space_id, BrowserSpaceStatus::Idle).await;
                        emit_space_snapshot(browser, space_id, sink).await;
                    }
                    AskOutcome::Cancelled => {
                        set_space_status_logged(browser, space_id, BrowserSpaceStatus::Idle).await;
                        emit_space_snapshot(browser, space_id, sink).await;
                        return Ok(BrowserGuardOutcome::Cancelled(None));
                    }
                    AskOutcome::Denied { error, .. } => {
                        set_space_status_logged(browser, space_id, BrowserSpaceStatus::Idle).await;
                        emit_space_snapshot(browser, space_id, sink).await;
                        // Do NOT expose the unpermitted page snapshot to the model!
                        return Err(error);
                    }
                }
            }
        }

        // 6a. Fresh-page login / CAPTCHA / 2FA challenge -> HandOff immediately without `finish()` (R-09).
        if let Some(reason) = detect_handoff_challenge(&exec_res.url, &exec_res.semantic_snapshot) {
            let handoff = browser.hand_off_space(space_id, &reason).await?;
            if let Err(err) = store.update_conversation_browser_state(
                conversation_id,
                None,
                Some(BrowserControlState::HandedOff),
                Some(Some(space_id)),
            ) {
                tracing::warn!(
                    module = "BRW",
                    code = "BRW-013",
                    conversation_id = %conversation_id,
                    error = %err,
                    "Failed to persist HandedOff browser control state on conversation"
                );
            }
            emit_space_snapshot(browser, space_id, sink).await;
            return Ok(BrowserGuardOutcome::HandedOff(handoff));
        }

        // 6b. Fresh-page guardrail review on NEW URL & NEW snapshot (S-09).
        // Blocks `Deny` rules immediately; for `Ask` findings on the final batch (e.g. a
        // short-link redirect straight onto a checkout page), gates returning the snapshot.
        // When another interactive batch immediately follows, that batch's pre-action check
        // receives the exact fresh `active_url` & `active_snapshot` so the user gets ONE card.
        if let Some(finding) = assess_browser_actions(
            &[BrowserAction::Snapshot { max_chars: None }],
            Some(&exec_res.url),
            Some(&exec_res.semantic_snapshot),
        ) {
            if finding.denied_by_policy {
                return Err(AppError::ApprovalRejected(finding.summary));
            }
            if !has_more_batches && finding.category != RiskCategory::CaptchaOr2fa {
                match resolve_guardrail_finding(
                    finding,
                    browser,
                    approvals,
                    run_id,
                    conversation_id,
                    message_id,
                    space_id,
                    "Post-navigation review approved; returning page snapshot",
                    cancel_rx,
                    sink,
                )
                .await?
                {
                    GateResolution::Proceed => {}
                    GateResolution::Cancelled => return Ok(BrowserGuardOutcome::Cancelled(None)),
                }
            }
        }

        active_url = Some(exec_res.url.clone());
        active_snapshot = Some(exec_res.semantic_snapshot.clone());
        combined_logs.extend(exec_res.step_logs.iter().cloned());
        final_result = Some(exec_res);
    }

    let mut out = final_result.ok_or_else(|| {
        AppError::Internal("Guarded browser pipeline produced no execution result".to_string())
    })?;
    out.step_logs = combined_logs;
    Ok(BrowserGuardOutcome::Completed(out))
}

#[cfg(test)]
#[path = "browser_review_tests.rs"]
mod tests;
