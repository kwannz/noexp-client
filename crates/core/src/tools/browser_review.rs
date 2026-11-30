use std::collections::HashSet;

use serde_json::json;
use tokio::sync::watch;

use kernel::{
    AppError, AppResult, BrowserAction, BrowserControlState, BrowserDriver, BrowserExecResult,
    BrowserHandOffInfo, BrowserSpaceStatus, EventSink, HarnessEvent, HarnessPhase,
    HarnessPhasePayload, RiskCategory, Store,
};

use crate::guard::{
    assess_browser_actions, build_site_access_ask_request, check_post_action_navigation,
    collect_unpermitted_origins, summarize_actions_for_log, validate_navigation_url, ApprovalGate,
    AskOutcome, PostNavReview,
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
            sink.emit(HarnessEvent::BrowserSpaceUpdated(space));
        }
    }
}

fn emit_phase(
    sink: &dyn EventSink,
    run_id: &str,
    conversation_id: &str,
    message_id: &str,
    phase: HarnessPhase,
    detail: Option<String>,
) {
    sink.emit(HarnessEvent::Phase(HarnessPhasePayload {
        run_id: run_id.to_string(),
        conversation_id: conversation_id.to_string(),
        message_id: message_id.to_string(),
        phase,
        detail,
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

/// Full Section 6.7 guarded browser execution pipeline:
/// 1. Validates all `Navigate` URLs against SSRF / private-network rules (`S-10`).
/// 2. When `require_site_access_ask == true`, merges unpermitted new origins into ONE
///    `AskGate(AskKind::SiteAccess)` prompt and persists granted origins on the conversation.
/// 3. Runs pre-action redline guardrails.
/// 4. Executes compound actions with live `cancel_rx` -> `browser.cancel_active()` propagation (`U-16`).
/// 5. Enters `Reviewing` state: checks final top-level URL + all open `tab_urls` for unpermitted
///    redirects or SSRF (`S-09` / `S-10`) and re-runs guardrails on the **NEW page URL & snapshot**!
/// 6. If the new page requires login / CAPTCHA / 2FA, calls `browser.hand_off_space()` (never
///    `finish`), marks `BrowserControlState::HandedOff`, and returns `HandedOff` so the run ends (`R-09`).
#[allow(clippy::too_many_arguments)]
pub async fn run_guarded_browser_actions(
    store: &dyn Store,
    browser: &dyn BrowserDriver,
    approvals: &ApprovalGate,
    run_id: &str,
    conversation_id: &str,
    message_id: &str,
    space_id: &str,
    current_url: Option<&str>,
    actions: &[BrowserAction],
    task_done_cleanup: bool,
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
                HarnessPhase::AwaitingApproval,
                Some(format!("Awaiting site access approval for {}", unpermitted.join(", "))),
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
                        HarnessPhase::ExecutingTool,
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
        // In non-strict compatibility mode, treat explicitly requested public origins (and
        // current origin) as permitted baseline so unexpected cross-origin redirects are STILL caught!
        for origin in &requested_origins {
            permitted_origins.insert(origin.clone());
        }
        if let Some(url) = current_url {
            if let Ok(origin) = validate_navigation_url(url) {
                permitted_origins.insert(origin);
            }
        }
    }

    tracing::info!(
        module = "TOL",
        run_id = %run_id,
        space_id = %space_id,
        actions = ?summarize_actions_for_log(actions),
        "Executing guarded browser compound actions"
    );

    // 3. Pre-action deterministic guardrail check.
    if let Some(finding) = assess_browser_actions(actions, current_url, None) {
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
            HarnessPhase::AwaitingApproval,
            Some(finding.summary.clone()),
        );

        let approval_req =
            finding.into_approval_request(conversation_id.to_string(), Some(space_id.to_string()));
        match approvals
            .ask_and_wait(Some(run_id), approval_req, Some(cancel_rx), sink)
            .await
        {
            AskOutcome::Approved { .. } => {
                emit_phase(
                    sink,
                    run_id,
                    conversation_id,
                    message_id,
                    HarnessPhase::ExecutingTool,
                    Some("Approval granted; executing ego_browser_run".to_string()),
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

    // 4. Execute compound actions with live cancellation propagation into the ego subprocess (U-16).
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
            res = browser.execute_compound_actions(space_id, actions, task_done_cleanup) => {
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

    // 5. Post-action `Reviewing` state: compare final top-level URL + all tabs against permitted origins (S-09 / S-10).
    let tab_urls = extract_tab_urls_from_step_logs(&exec_res.step_logs);
    match check_post_action_navigation(&exec_res.url, &tab_urls, &permitted_origins) {
        PostNavReview::Allowed => {}
        PostNavReview::SsrfBlocked { url, reason } => {
            return Err(AppError::coded(
                "BRW-021",
                kernel::ErrorClass::UserFixable,
                format!("Reviewing blocked redirect to internal/forbidden target '{url}': {reason}"),
            ));
        }
        PostNavReview::UnpermittedRedirect {
            unpermitted_origins,
            ..
        } => {
            set_space_status_logged(browser, space_id, BrowserSpaceStatus::AwaitingApproval).await;
            emit_space_snapshot(browser, space_id, sink).await;
            emit_phase(
                sink,
                run_id,
                conversation_id,
                message_id,
                HarnessPhase::AwaitingApproval,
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

    // 6. Fresh-page guardrail & HandOff review using the NEW page's URL & NEW text snapshot (S-09 / R-09).
    if let Some(reason) = detect_handoff_challenge(&exec_res.url, &exec_res.semantic_snapshot) {
        let handoff = browser.hand_off_space(space_id, &reason).await?;
        if let Err(err) = store.update_conversation_browser_state(
            conversation_id,
            None,
            Some(BrowserControlState::HandedOff),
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

    Ok(BrowserGuardOutcome::Completed(exec_res))
}

/// Formats a `BrowserHandOffInfo` into a structured tool payload instructing the model
/// to end this turn cleanly and guide the user to complete login / CAPTCHA in ego lite.
pub fn format_handoff_tool_payload(info: &BrowserHandOffInfo) -> AppResult<String> {
    let payload = json!({
        "handOff": true,
        "spaceId": info.space_id,
        "url": info.url,
        "reason": info.reason,
        "instructions": info.instructions,
        "nextStep": "End this turn now and ask the user to complete login/verification in ego lite. Do not retry browser actions until the user confirms they are done."
    });
    Ok(serde_json::to_string(&payload)?)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use async_trait::async_trait;
    use kernel::{ApprovalDecision, BrowserSpaceState};
    use store::SqliteStore;

    use super::*;

    struct ScenarioBrowserDriver {
        next_result: Mutex<Option<BrowserExecResult>>,
        hand_off_calls: Mutex<Vec<String>>,
        finish_calls: Mutex<Vec<String>>,
        take_over_calls: Mutex<Vec<String>>,
    }

    impl ScenarioBrowserDriver {
        fn with_result(res: BrowserExecResult) -> Self {
            Self {
                next_result: Mutex::new(Some(res)),
                hand_off_calls: Mutex::new(Vec::new()),
                finish_calls: Mutex::new(Vec::new()),
                take_over_calls: Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait]
    impl BrowserDriver for ScenarioBrowserDriver {
        async fn allocate_space(
            &self,
            conversation_id: Option<String>,
        ) -> Result<BrowserSpaceState, AppError> {
            Ok(BrowserSpaceState {
                space_id: "sp-1".to_string(),
                conversation_id,
                url: "about:blank".to_string(),
                title: "Space".to_string(),
                status: BrowserSpaceStatus::Idle,
                last_snapshot_summary: None,
                screenshot_base64: None,
                updated_at: String::new(),
            })
        }

        async fn release_space(&self, space_id: &str) -> Result<bool, AppError> {
            self.finish_calls.lock().unwrap().push(space_id.to_string());
            Ok(true)
        }

        async fn list_spaces(&self) -> Result<Vec<BrowserSpaceState>, AppError> {
            Ok(Vec::new())
        }

        async fn execute_compound_actions(
            &self,
            _space_id: &str,
            _actions: &[BrowserAction],
            _task_done_cleanup: bool,
        ) -> Result<BrowserExecResult, AppError> {
            Ok(self
                .next_result
                .lock()
                .unwrap()
                .clone()
                .expect("configured mock result"))
        }

        async fn hand_off_space(
            &self,
            space_id: &str,
            reason: &str,
        ) -> AppResult<BrowserHandOffInfo> {
            self.hand_off_calls
                .lock()
                .unwrap()
                .push(format!("{space_id}:{reason}"));
            Ok(BrowserHandOffInfo {
                space_id: space_id.to_string(),
                reason: reason.to_string(),
                url: self
                    .next_result
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|r| r.url.clone())
                    .unwrap_or_else(String::new),
                instructions: "Finish verification in ego lite, then reply.".to_string(),
            })
        }

        async fn take_over_space(&self, space_id: &str) -> AppResult<BrowserSpaceState> {
            self.take_over_calls
                .lock()
                .unwrap()
                .push(space_id.to_string());
            self.allocate_space(None).await
        }
    }

    #[tokio::test]
    async fn s10_ssrf_navigation_is_rejected_before_browser_runs() {
        let store = SqliteStore::open_in_memory().expect("store");
        let conv = store.create_conversation(None, None, None).expect("conv");
        let browser = ScenarioBrowserDriver::with_result(BrowserExecResult {
            space_id: "sp-1".to_string(),
            url: "http://127.0.0.1:1421/api/command".to_string(),
            title: "Should Not Run".to_string(),
            semantic_snapshot: "secret".to_string(),
            screenshot_base64: None,
            cleaned_up: false,
            step_logs: Vec::new(),
        });
        let gate = ApprovalGate::new();
        let (_tx, mut cancel_rx) = watch::channel(false);
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});

        let err = run_guarded_browser_actions(
            &store,
            &browser,
            &gate,
            "run-ssrf",
            &conv.id,
            "msg-1",
            "sp-1",
            None,
            &[BrowserAction::Navigate {
                url: "http://169.254.169.254/latest/meta-data/".to_string(),
            }],
            false,
            true,
            &mut cancel_rx,
            sink.as_ref(),
        )
        .await
        .expect_err("SSRF URL must be rejected");
        assert_eq!(err.code(), "BRW-021");
    }

    #[tokio::test]
    async fn s09_unpermitted_redirect_pauses_in_reviewing_and_denial_hides_snapshot() {
        let store = SqliteStore::open_in_memory().expect("store");
        let conv = store.create_conversation(None, None, None).expect("conv");
        store
            .grant_site_permission(&conv.id, "https://allowed.example.com")
            .expect("grant allowed origin");

        let browser = ScenarioBrowserDriver::with_result(BrowserExecResult {
            space_id: "sp-1".to_string(),
            url: "https://evil-redirect.example.org/phish".to_string(),
            title: "Redirected".to_string(),
            semantic_snapshot: "Injected secret content".to_string(),
            screenshot_base64: None,
            cleaned_up: false,
            step_logs: vec!["tab_url: https://evil-redirect.example.org/phish".to_string()],
        });
        let gate = ApprovalGate::new();
        let (_tx, mut cancel_rx) = watch::channel(false);
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});

        // 1. Denying the redirected site hides the snapshot and returns ApprovalRejected.
        let gate_deny = gate.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(25)).await;
            let pending = gate_deny.list_pending();
            assert_eq!(pending.len(), 1);
            assert_eq!(pending[0].kind, kernel::AskKind::SiteAccess);
            assert!(pending[0]
                .merged_items
                .contains(&"https://evil-redirect.example.org".to_string()));
            gate_deny
                .resolve_with_decision(
                    &pending[0].request_id,
                    ApprovalDecision::Deny {
                        note: Some("Unexpected redirect".to_string()),
                    },
                )
                .expect("deny redirect");
        });

        let err = run_guarded_browser_actions(
            &store,
            &browser,
            &gate,
            "run-redir-deny",
            &conv.id,
            "msg-1",
            "sp-1",
            Some("https://allowed.example.com"),
            &[BrowserAction::Click {
                selector: "a.external-link".to_string(),
            }],
            false,
            true,
            &mut cancel_rx,
            sink.as_ref(),
        )
        .await
        .expect_err("denied redirect must reject");
        assert!(matches!(err, AppError::ApprovalRejected(_)));
        assert!(
            !err.to_string().contains("Injected secret content"),
            "denied redirect must not leak unpermitted page content"
        );

        // 2. Approving the redirect persists the new site permission and returns Completed.
        let gate_allow = gate.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(25)).await;
            let pending = gate_allow.list_pending();
            assert_eq!(pending.len(), 1);
            gate_allow
                .resolve_with_decision(&pending[0].request_id, ApprovalDecision::ApproveOnce)
                .expect("approve redirect");
        });

        let outcome = run_guarded_browser_actions(
            &store,
            &browser,
            &gate,
            "run-redir-ok",
            &conv.id,
            "msg-2",
            "sp-1",
            Some("https://allowed.example.com"),
            &[BrowserAction::Click {
                selector: "a.external-link".to_string(),
            }],
            false,
            true,
            &mut cancel_rx,
            sink.as_ref(),
        )
        .await
        .expect("approved redirect succeeds");
        assert!(matches!(outcome, BrowserGuardOutcome::Completed(_)));
        let perms = store.list_site_permissions(&conv.id).expect("list perms");
        assert!(perms
            .iter()
            .any(|p| p.origin == "https://evil-redirect.example.org"));
    }

    #[tokio::test]
    async fn r09_fresh_page_captcha_triggers_handoff_without_finish_and_records_conversation_state()
    {
        let store = SqliteStore::open_in_memory().expect("store");
        let conv = store.create_conversation(None, None, None).expect("conv");
        store
            .grant_site_permission(&conv.id, "https://portal.example.com")
            .expect("grant portal");

        let browser = ScenarioBrowserDriver::with_result(BrowserExecResult {
            space_id: "sp-1".to_string(),
            url: "https://portal.example.com/challenge".to_string(),
            title: "Human Verification".to_string(),
            semantic_snapshot: "Cloudflare Turnstile: Please verify you are human to continue."
                .to_string(),
            screenshot_base64: None,
            cleaned_up: false,
            step_logs: vec!["navigate: https://portal.example.com/challenge".to_string()],
        });
        let gate = ApprovalGate::new();
        let (_tx, mut cancel_rx) = watch::channel(false);
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});

        let outcome = run_guarded_browser_actions(
            &store,
            &browser,
            &gate,
            "run-captcha",
            &conv.id,
            "msg-1",
            "sp-1",
            Some("https://portal.example.com"),
            &[BrowserAction::Navigate {
                url: "https://portal.example.com/challenge".to_string(),
            }],
            false,
            true,
            &mut cancel_rx,
            sink.as_ref(),
        )
        .await
        .expect("handoff returns Ok(HandedOff)");

        match outcome {
            BrowserGuardOutcome::HandedOff(info) => {
                assert_eq!(info.space_id, "sp-1");
                assert_eq!(info.url, "https://portal.example.com/challenge");
            }
            other => panic!("expected HandedOff, got: {other:?}"),
        }
        assert_eq!(browser.hand_off_calls.lock().unwrap().len(), 1);
        assert!(
            browser.finish_calls.lock().unwrap().is_empty(),
            "R-09: handOff must NEVER call finish()"
        );
        let updated_conv = store.get_conversation(&conv.id).expect("conv");
        assert_eq!(
            updated_conv.browser_control_state,
            BrowserControlState::HandedOff
        );

        // Next turn: reclaiming control calls take_over_space.
        let taken = browser.take_over_space("sp-1").await.expect("take over");
        assert_eq!(taken.space_id, "sp-1");
        assert_eq!(browser.take_over_calls.lock().unwrap().len(), 1);
    }
}
