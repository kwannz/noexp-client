//! Computer Use command dispatch (`crates/app/src/dispatch_computer.rs`).
//!
//! Routes native desktop IPC commands through the exact same privacy guardrails,
//! dangerous-operation checks, and unified `AskGate` HITL foreground escalation used by
//! agent tool calls.

use std::sync::Arc;

use core::tools::{
    execute_guarded_computer_action, list_permitted_computer_windows, verify_computer_snapshot_after_capture,
    verify_computer_target_privacy,
};
use kernel::{
    AppError, AppResult, ComputerDriver, ComputerActionRequest, ComputerActionResult,
    ComputerScreenshotRequest, ComputerScreenshotResult, ComputerSnapshotRequest,
    ComputerSnapshotResult, ComputerStatus, ComputerWindowInfo, EventSink,
};

use crate::wiring::AppContext;

impl AppContext {
    fn desktop_driver(&self) -> AppResult<&dyn ComputerDriver> {
        self.runner.computer_driver().ok_or_else(|| AppError::coded(
            "CMP-044", kernel::ErrorClass::UserFixable,
            "Native computer control is only available in the desktop app",
        ))
    }

    pub async fn get_computer_status(&self) -> AppResult<ComputerStatus> {
        self.desktop_driver()?.status().await
    }

    pub async fn list_computer_windows(
        &self,
        app: Option<&str>,
    ) -> AppResult<Vec<ComputerWindowInfo>> {
        list_permitted_computer_windows(self.desktop_driver()?, app, None).await
    }

    pub async fn snapshot_computer(
        &self,
        req: ComputerSnapshotRequest,
    ) -> AppResult<ComputerSnapshotResult> {
        let driver = self.desktop_driver()?;
        verify_computer_target_privacy(
            driver,
            req.app.as_deref(),
            req.window_id.as_deref(),
            req.window_title.as_deref(),
            req.surface.as_deref(),
            false,
        )
        .await?;
        let snap = driver.snapshot(&req).await?;
        verify_computer_snapshot_after_capture(driver, &req, &snap).await?;
        Ok(snap)
    }

    pub async fn execute_computer_action(
        &self,
        conversation_id: Option<&str>,
        req: ComputerActionRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<ComputerActionResult> {
        let conv_id = conversation_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("desktop");
        match execute_guarded_computer_action(
            self.desktop_driver()?,
            self.approval_gate.as_ref(),
            None,
            conv_id,
            None,
            req,
            None,
            sink.as_ref(),
        )
        .await?
        {
            Ok(result) => Ok(result),
            Err(reason) => Err(AppError::Cancelled(
                reason.unwrap_or_else(|| "Computer action cancelled".to_string()),
            )),
        }
    }

    pub async fn capture_computer_screenshot(
        &self,
        req: ComputerScreenshotRequest,
    ) -> AppResult<ComputerScreenshotResult> {
        let driver = self.desktop_driver()?;
        verify_computer_target_privacy(
            driver,
            req.app.as_deref(),
            req.window_id.as_deref(),
            req.window_title.as_deref(),
            None,
            req.screen.is_some(),
        )
        .await?;
        driver.screenshot(&req).await
    }
}
