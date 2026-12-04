//! Computer Use command dispatch (`crates/app/src/dispatch_computer.rs`).
//!
//! Routes native desktop IPC commands through the same Plan-mode rule, privacy guardrails,
//! per-window authorization, dangerous-operation checks and unified `AskGate` escalations used
//! by agent tool calls, and exposes the global stop.

use std::sync::Arc;

use core::tools::{
    capture_authorized_screenshot, execute_guarded_computer_action,
    list_permitted_computer_windows, snapshot_authorized_window, verify_computer_target_privacy,
    ComputerCallContext,
};
use kernel::{
    AppError, AppResult, ComputerActionRequest, ComputerActionResult, ComputerDriver,
    ComputerScreenshotRequest, ComputerScreenshotResult, ComputerSnapshotRequest,
    ComputerSnapshotResult, ComputerStatus, ComputerWindowInfo, EventSink, PermissionMode,
};

use crate::wiring::AppContext;

/// Desktop IPC calls made outside any conversation share this approval scope.
const DESKTOP_SCOPE: &str = "desktop";

fn cancelled<T>(outcome: Result<T, Option<String>>) -> AppResult<T> {
    outcome.map_err(|reason| {
        AppError::Cancelled(reason.unwrap_or_else(|| "Computer action cancelled".to_string()))
    })
}

impl AppContext {
    fn desktop_driver(&self) -> AppResult<Arc<dyn ComputerDriver>> {
        self.pi.computer_driver().ok_or_else(|| {
            AppError::coded(
                "CMP-044",
                kernel::ErrorClass::UserFixable,
                "Native computer control is only available in the desktop app",
            )
        })
    }

    /// The approval scope and mode for a desktop IPC call: a named conversation brings its own
    /// permission mode; the desktop panel itself is not a conversation and has no Plan mode.
    fn computer_scope(&self, conversation_id: Option<&str>) -> AppResult<(String, PermissionMode)> {
        match conversation_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) => Ok((
                id.to_string(),
                self.store.get_conversation(id)?.permission_mode,
            )),
            None => Ok((DESKTOP_SCOPE.to_string(), PermissionMode::Collaborate)),
        }
    }

    fn computer_call<'a>(
        &'a self,
        driver: &'a dyn ComputerDriver,
        conversation_id: &'a str,
        mode: PermissionMode,
        sink: &'a dyn EventSink,
    ) -> ComputerCallContext<'a> {
        ComputerCallContext {
            driver,
            approvals: self.approval_gate.as_ref(),
            control: self.pi.computer_control(),
            store: Some(self.store.as_ref()),
            run_id: None,
            conversation_id,
            message_id: None,
            mode,
            sink,
        }
    }

    pub async fn get_computer_status(&self) -> AppResult<ComputerStatus> {
        self.desktop_driver()?.status().await
    }

    pub async fn list_computer_windows(
        &self,
        app: Option<&str>,
    ) -> AppResult<Vec<ComputerWindowInfo>> {
        let driver = self.desktop_driver()?;
        list_permitted_computer_windows(driver.as_ref(), app, None).await
    }

    pub async fn snapshot_computer(
        &self,
        req: ComputerSnapshotRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<ComputerSnapshotResult> {
        let driver = self.desktop_driver()?;
        let (scope, mode) = self.computer_scope(None)?;
        let ctx = self.computer_call(driver.as_ref(), &scope, mode, sink.as_ref());
        cancelled(snapshot_authorized_window(&ctx, req, None).await?)
    }

    pub async fn execute_computer_action(
        &self,
        conversation_id: Option<&str>,
        req: ComputerActionRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<ComputerActionResult> {
        let driver = self.desktop_driver()?;
        let (scope, mode) = self.computer_scope(conversation_id)?;
        let ctx = self.computer_call(driver.as_ref(), &scope, mode, sink.as_ref());
        cancelled(execute_guarded_computer_action(&ctx, req, None).await?)
    }

    pub async fn capture_computer_screenshot(
        &self,
        req: ComputerScreenshotRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<ComputerScreenshotResult> {
        let driver = self.desktop_driver()?;
        verify_computer_target_privacy(
            driver.as_ref(),
            req.app.as_deref(),
            req.window_id.as_deref(),
            req.window_title.as_deref(),
            None,
            req.screen.is_some(),
        )
        .await?;
        let (scope, mode) = self.computer_scope(None)?;
        let ctx = self.computer_call(driver.as_ref(), &scope, mode, sink.as_ref());
        cancelled(capture_authorized_screenshot(&ctx, &req, None).await?)
    }

    /// Global stop (M7): cancels desktop-control runs, approval waits and in-flight actions.
    /// Returns how many runs or operations were stopped.
    pub async fn stop_computer_control(&self) -> AppResult<usize> {
        let _driver = self.desktop_driver()?;
        let pi_stopped = self.pi.stop_computer_control().await?;
        let runner_stopped = self.runner.stop_computer_control().await?;
        Ok(pi_stopped + runner_stopped)
    }
}
