//! Computer Use command dispatch (`crates/app/src/dispatch_computer.rs`).
//!
//! Routes direct UI/HTTP IPC commands through the exact same privacy guardrails,
//! dangerous-operation checks, and unified `AskGate` HITL foreground escalation used by
//! agent tool calls.

use std::sync::Arc;

use serde_json::Value;

use core::guard::enforce_computer_target_privacy;
use core::tools::{
    execute_guarded_computer_action, verify_computer_snapshot_after_capture,
    verify_computer_target_privacy,
};
use kernel::{
    AppError, AppResult, Command, ComputerActionRequest, ComputerActionResult,
    ComputerScreenshotRequest, ComputerScreenshotResult, ComputerSnapshotRequest,
    ComputerSnapshotResult, ComputerStatus, ComputerWindowInfo, EventSink,
};

use crate::wiring::AppContext;

impl AppContext {
    #[allow(clippy::result_large_err)]
    pub async fn try_dispatch_computer(
        &self,
        cmd: Command,
        sink: Arc<dyn EventSink>,
    ) -> Result<AppResult<Value>, Command> {
        match cmd {
            Command::GetComputerStatus => Ok(self
                .get_computer_status()
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::ListComputerWindows { app } => Ok(self
                .list_computer_windows(app.as_deref())
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::SnapshotComputer { req } => Ok(self
                .snapshot_computer(req)
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::ExecuteComputerAction {
                conversation_id,
                req,
            } => Ok(self
                .execute_computer_action(conversation_id.as_deref(), req, sink)
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::CaptureComputerScreenshot { req } => Ok(self
                .capture_computer_screenshot(req)
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            other => Err(other),
        }
    }

    pub async fn get_computer_status(&self) -> AppResult<ComputerStatus> {
        self.computer.status().await
    }

    pub async fn list_computer_windows(
        &self,
        app: Option<&str>,
    ) -> AppResult<Vec<ComputerWindowInfo>> {
        enforce_computer_target_privacy(app, None)?;
        self.computer.list_windows(app).await
    }

    pub async fn snapshot_computer(
        &self,
        req: ComputerSnapshotRequest,
    ) -> AppResult<ComputerSnapshotResult> {
        verify_computer_target_privacy(
            self.computer.as_ref(),
            req.app.as_deref(),
            req.window_id.as_deref(),
            req.window_title.as_deref(),
            req.surface.as_deref(),
            false,
        )
        .await?;
        let snap = self.computer.snapshot(&req).await?;
        verify_computer_snapshot_after_capture(self.computer.as_ref(), &req, &snap).await?;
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
            self.computer.as_ref(),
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
        verify_computer_target_privacy(
            self.computer.as_ref(),
            req.app.as_deref(),
            req.window_id.as_deref(),
            req.window_title.as_deref(),
            None,
            req.screen.is_some(),
        )
        .await?;
        self.computer.screenshot(&req).await
    }
}
