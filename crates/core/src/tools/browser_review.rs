//! 职责：浏览器复合动作门禁流水线（`run_guarded_browser_actions_on_page`），串联 SSRF 预检、站点授权、导航前后风险评估与登录/验证码移交。
//! 边界与依赖：位于 `crates/core/src/tools`（Layer 1），仅依赖 `kernel` 与 `crate::guard`。
//! 核心不变量/约束：交互动作绝不在导航落地审查前执行；重定向到未授权或危险页面在返回快照前强制拦截或审批。

use std::collections::HashSet;
use tokio::sync::watch;

use kernel::{
    AppError, AppResult, BrowserAction, BrowserControlState, BrowserDriver, BrowserExecResult,
    BrowserHandOffInfo, BrowserSpaceStatus, ErrorClass, EventSink, RiskCategory, RunEvent,
    RunPhase, RunPhasePayload, Store,
};

use crate::guard::user_rules::load_guard_policy_for_target;
use crate::guard::{
    assess_browser_actions, build_site_access_ask_request, check_post_action_navigation,
    collect_unpermitted_origins, evaluate_browser_risk_with_policy, summarize_actions_for_log,
    validate_navigation_url, AskGate, AskOutcome, PostNavReview, RiskFinding,
};

pub const TAB_URL_LOG_PREFIX: &str = "tab_url: ";

#[derive(Debug)]
pub enum BrowserGuardOutcome {
    Completed(BrowserExecResult),
    HandedOff(BrowserHandOffInfo),
    Cancelled(Option<String>),
}

pub fn extract_tab_urls_from_step_logs(step_logs: &[String]) -> Vec<String> {
    step_logs
        .iter()
        .filter_map(|line| line.strip_prefix(TAB_URL_LOG_PREFIX).map(str::trim))
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn split_actions_around_navigation(actions: &[BrowserAction]) -> Vec<Vec<BrowserAction>> {
    let (mut batches, mut cur, mut seen_nav, mut seen_act) = (Vec::new(), Vec::new(), false, false);
    for action in actions {
        match action {
            BrowserAction::Navigate { .. } => {
                if seen_act && !cur.is_empty() {
                    batches.push(std::mem::take(&mut cur));
                    seen_act = false;
                }
                seen_nav = true;
            }
            BrowserAction::Click { .. } | BrowserAction::Fill { .. } => {
                if seen_nav && !cur.is_empty() {
                    batches.push(std::mem::take(&mut cur));
                    seen_nav = false;
                }
                seen_act = true;
            }
            BrowserAction::Wait { .. }
            | BrowserAction::Snapshot { .. }
            | BrowserAction::Screenshot => {}
        }
        cur.push(action.clone());
    }
    if !cur.is_empty() {
        batches.push(cur);
    }
    batches
}

pub fn detect_handoff_challenge(url: &str, snapshot: &str) -> Option<String> {
    if let Some(f) = assess_browser_actions(
        &[BrowserAction::Snapshot { max_chars: None }],
        Some(url),
        Some(snapshot),
    ) {
        if f.category == RiskCategory::CaptchaOr2fa {
            return Some(f.summary);
        }
    }
    let (lu, ls) = (url.to_ascii_lowercase(), snapshot.to_ascii_lowercase());
    let is_login = ["/login", "/signin", "/sign-in", "/oauth", "/sso"]
        .iter()
        .any(|p| lu.contains(p));
    let has_pw = ls.contains("password")
        || ls.contains("passcode")
        || snapshot.contains("密码")
        || snapshot.contains("登录");
    (is_login && has_pw).then(|| {
        format!("Login or authentication page detected at {url}; handing off TaskSpace to user.")
    })
}

async fn wait_cancelled(cancel_rx: &mut watch::Receiver<bool>) {
    while !*cancel_rx.borrow() {
        if cancel_rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

struct BrowserTurn<'a> {
    store: &'a dyn Store,
    browser: &'a dyn BrowserDriver,
    approvals: &'a AskGate,
    run_id: &'a str,
    conv_id: &'a str,
    msg_id: &'a str,
    space_id: &'a str,
    sink: &'a dyn EventSink,
}

impl BrowserTurn<'_> {
    async fn emit_space(&self) {
        if let Ok(spaces) = self.browser.list_spaces().await {
            if let Some(space) = spaces.into_iter().find(|s| s.space_id == self.space_id) {
                self.sink.emit(RunEvent::BrowserSpaceUpdated(space));
            }
        }
    }

    async fn sync_status(&self, status: BrowserSpaceStatus) {
        if let Err(err) = self.browser.set_space_status(self.space_id, status).await {
            tracing::warn!(module = "BRW", code = "BRW-011", space_id = %self.space_id, status = ?status, error = %err, "Failed to update browser space status");
        }
        self.emit_space().await;
    }

    fn emit_phase(&self, phase: RunPhase, detail: impl Into<String>) {
        self.sink.emit(RunEvent::Phase(RunPhasePayload {
            run_id: self.run_id.into(),
            conversation_id: self.conv_id.into(),
            message_id: self.msg_id.into(),
            phase,
            detail: Some(detail.into()),
            seq: None,
            terminal: phase.is_terminal(),
        }));
    }

    async fn ask_finding(
        &self,
        finding: RiskFinding,
        resume_detail: &str,
        cancel_rx: &mut watch::Receiver<bool>,
    ) -> AppResult<bool> {
        if finding.denied_by_policy {
            return Err(AppError::ApprovalRejected(finding.summary));
        }
        self.sync_status(BrowserSpaceStatus::AwaitingApproval).await;
        self.emit_phase(RunPhase::AwaitingApproval, finding.summary.clone());
        let req = finding.into_approval_request(self.conv_id.into(), Some(self.space_id.into()));
        let outcome = self
            .approvals
            .ask_and_wait(Some(self.run_id), req, Some(cancel_rx), self.sink)
            .await;
        self.sync_status(BrowserSpaceStatus::Idle).await;
        match outcome {
            AskOutcome::Approved { .. } => {
                self.emit_phase(RunPhase::ExecutingTool, resume_detail);
                Ok(true)
            }
            AskOutcome::Cancelled => Ok(false),
            AskOutcome::Denied { error, .. } => Err(error),
        }
    }

    async fn ask_sites(
        &self,
        unpermitted: &[String],
        is_redirect: bool,
        permitted: &mut HashSet<String>,
        cancel_rx: &mut watch::Receiver<bool>,
    ) -> AppResult<bool> {
        self.sync_status(BrowserSpaceStatus::AwaitingApproval).await;
        let wait_msg = if is_redirect {
            format!(
                "Reviewing redirect to unpermitted site(s): {}",
                unpermitted.join(", ")
            )
        } else {
            format!(
                "Awaiting site access approval for {}",
                unpermitted.join(", ")
            )
        };
        self.emit_phase(RunPhase::AwaitingApproval, wait_msg);
        let req = build_site_access_ask_request(
            self.conv_id,
            Some(self.space_id.into()),
            unpermitted,
            is_redirect,
        );
        match self
            .approvals
            .ask_and_wait(Some(self.run_id), req, Some(cancel_rx), self.sink)
            .await
        {
            AskOutcome::Approved { .. } => {
                for origin in unpermitted {
                    self.store.grant_site_permission(self.conv_id, origin)?;
                    permitted.insert(origin.clone());
                }
                if is_redirect {
                    self.sync_status(BrowserSpaceStatus::Idle).await;
                } else {
                    self.emit_phase(
                        RunPhase::ExecutingTool,
                        "Site access granted; continuing browser actions",
                    );
                }
                Ok(true)
            }
            AskOutcome::Cancelled => {
                self.sync_status(BrowserSpaceStatus::Idle).await;
                Ok(false)
            }
            AskOutcome::Denied { error, .. } => {
                self.sync_status(BrowserSpaceStatus::Idle).await;
                Err(error)
            }
        }
    }
}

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
    let ctx = BrowserTurn {
        store,
        browser,
        approvals,
        run_id,
        conv_id: conversation_id,
        msg_id: message_id,
        space_id,
        sink,
    };
    let mut permitted: HashSet<String> = store
        .list_site_permissions(conversation_id)?
        .into_iter()
        .map(|p| p.origin)
        .collect();
    let mut requested = Vec::new();
    for action in actions {
        if let BrowserAction::Navigate { url } = action {
            let origin = validate_navigation_url(url)?;
            if !requested.contains(&origin) {
                requested.push(origin);
            }
        }
    }

    if require_site_access_ask {
        let unpermitted = collect_unpermitted_origins(actions, &permitted)?;
        if !unpermitted.is_empty()
            && !ctx
                .ask_sites(&unpermitted, false, &mut permitted, cancel_rx)
                .await?
        {
            return Ok(BrowserGuardOutcome::Cancelled(None));
        }
    } else {
        permitted.extend(requested);
        if let Some(origin) = current_url.and_then(|u| validate_navigation_url(u).ok()) {
            permitted.insert(origin);
        }
    }

    let batches = split_actions_around_navigation(actions);
    if batches.is_empty() {
        return Err(AppError::InvalidInput(
            "Browser action list cannot be empty".into(),
        ));
    }

    let (mut active_url, mut active_snap) = (
        current_url.map(str::to_owned),
        current_snapshot.map(str::to_owned),
    );
    let (mut combined_logs, mut final_result) = (Vec::new(), None);

    for (idx, batch) in batches.iter().enumerate() {
        let more = idx + 1 < batches.len();
        tracing::info!(module = "TOL", run_id = %run_id, space_id = %space_id, batch = idx + 1, total_batches = batches.len(), actions = ?summarize_actions_for_log(batch), "Executing guarded browser action batch");

        let policy = load_guard_policy_for_target(store, "browser");
        if let Some(finding) = evaluate_browser_risk_with_policy(
            batch,
            active_url.as_deref(),
            active_snap.as_deref(),
            &policy,
        )
        .finding
        {
            if !ctx
                .ask_finding(
                    finding,
                    "Approval granted; executing ego_browser_run",
                    cancel_rx,
                )
                .await?
            {
                return Ok(BrowserGuardOutcome::Cancelled(None));
            }
        }

        let exec_res = {
            let mut cancel_watch = cancel_rx.clone();
            tokio::select! {
                biased;
                () = wait_cancelled(&mut cancel_watch) => {
                    if let Err(err) = browser.cancel_active(space_id).await {
                        tracing::debug!(module = "BRW", space_id = %space_id, error = %err, "cancel_active returned error during browser cancellation");
                    }
                    ctx.sync_status(BrowserSpaceStatus::Idle).await;
                    return Ok(BrowserGuardOutcome::Cancelled(None));
                }
                res = browser.execute_compound_actions_on_page(space_id, page_label, batch, !more && task_done_cleanup, !more && capture_screenshot) => match res {
                    Ok(out) => out,
                    Err(AppError::Cancelled(msg)) => {
                        ctx.sync_status(BrowserSpaceStatus::Idle).await;
                        return Ok(BrowserGuardOutcome::Cancelled(Some(msg)));
                    }
                    Err(err) => return Err(err),
                },
            }
        };
        ctx.emit_space().await;

        let tab_urls = extract_tab_urls_from_step_logs(&exec_res.step_logs);
        match check_post_action_navigation(&exec_res.url, &tab_urls, &permitted) {
            PostNavReview::Allowed => {}
            PostNavReview::SsrfBlocked { url, reason } => {
                return Err(AppError::coded(
                    "BRW-021",
                    ErrorClass::UserFixable,
                    format!(
                        "Reviewing blocked redirect to internal/forbidden target '{url}': {reason}"
                    ),
                ));
            }
            PostNavReview::UnpermittedRedirect {
                unpermitted_origins,
                ..
            } => {
                if !ctx
                    .ask_sites(&unpermitted_origins, true, &mut permitted, cancel_rx)
                    .await?
                {
                    return Ok(BrowserGuardOutcome::Cancelled(None));
                }
            }
        }

        if let Some(reason) = detect_handoff_challenge(&exec_res.url, &exec_res.semantic_snapshot) {
            let handoff = browser.hand_off_space(space_id, &reason).await?;
            if let Err(err) = store.update_conversation_browser_state(
                conversation_id,
                None,
                Some(BrowserControlState::HandedOff),
                Some(Some(space_id)),
            ) {
                tracing::warn!(module = "BRW", code = "BRW-013", conversation_id = %conversation_id, error = %err, "Failed to persist HandedOff browser control state on conversation");
            }
            ctx.emit_space().await;
            return Ok(BrowserGuardOutcome::HandedOff(handoff));
        }

        if let Some(finding) = assess_browser_actions(
            &[BrowserAction::Snapshot { max_chars: None }],
            Some(&exec_res.url),
            Some(&exec_res.semantic_snapshot),
        ) {
            if finding.denied_by_policy {
                return Err(AppError::ApprovalRejected(finding.summary));
            }
            if !more && finding.category != RiskCategory::CaptchaOr2fa {
                if !ctx
                    .ask_finding(
                        finding,
                        "Post-navigation review approved; returning page snapshot",
                        cancel_rx,
                    )
                    .await?
                {
                    return Ok(BrowserGuardOutcome::Cancelled(None));
                }
            }
        }

        active_url = Some(exec_res.url.clone());
        active_snap = Some(exec_res.semantic_snapshot.clone());
        combined_logs.extend(exec_res.step_logs.iter().cloned());
        final_result = Some(exec_res);
    }

    let mut out = final_result.ok_or_else(|| {
        AppError::Internal("Guarded browser pipeline produced no execution result".into())
    })?;
    out.step_logs = combined_logs;
    Ok(BrowserGuardOutcome::Completed(out))
}

#[cfg(test)]
#[path = "browser_review_tests.rs"]
mod tests;
