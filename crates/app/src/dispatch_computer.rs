//! 职责：原生桌面计算机操控（Computer Use）命令分发与权限作用域构造（`dispatch_computer.rs`）。
//! 边界与依赖：归属 `crates/app`，将桌面 IPC 命令路由至 `core::tools` 统一隐私防线、`AskGate` 审批与全局停止控制器。
//! 核心不变量/约束：缺失原生驱动统一返回 `CMP-044`；命名会话继承其 `PermissionMode`，独立面板默认归属 `"desktop"` 作用域。

use std::sync::Arc;

use core::tools::{
    capture_authorized_screenshot, execute_guarded_computer_action, snapshot_authorized_window,
    verify_computer_target_privacy, ComputerCallContext,
};
use kernel::{
    AppError, AppResult, ComputerActionRequest, ComputerActionResult, ComputerDriver,
    ComputerScreenshotRequest, ComputerScreenshotResult, ComputerSnapshotRequest,
    ComputerSnapshotResult, EventSink, PermissionMode,
};

use crate::wiring::AppContext;

const DESKTOP_SCOPE: &str = "desktop";

fn cancelled<T>(outcome: Result<T, Option<String>>) -> AppResult<T> {
    outcome
        .map_err(|r| AppError::Cancelled(r.unwrap_or_else(|| "Computer action cancelled".into())))
}

impl AppContext {
    pub(crate) fn desktop_driver(&self) -> AppResult<Arc<dyn ComputerDriver>> {
        self.pi.computer_driver().ok_or_else(|| {
            AppError::coded(
                "CMP-044",
                kernel::ErrorClass::UserFixable,
                "Native computer control is only available in the desktop app",
            )
        })
    }

    fn computer_ctx<'a>(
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

    pub(crate) async fn snapshot_computer(
        &self,
        req: ComputerSnapshotRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<ComputerSnapshotResult> {
        let driver = self.desktop_driver()?;
        let ctx = self.computer_ctx(
            driver.as_ref(),
            DESKTOP_SCOPE,
            PermissionMode::Collaborate,
            sink.as_ref(),
        );
        cancelled(snapshot_authorized_window(&ctx, req, None).await?)
    }

    pub(crate) async fn execute_computer_action(
        &self,
        conversation_id: Option<&str>,
        req: ComputerActionRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<ComputerActionResult> {
        let driver = self.desktop_driver()?;
        let (scope, mode) = match conversation_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) => (
                id.to_string(),
                self.store.get_conversation(id)?.permission_mode,
            ),
            None => (DESKTOP_SCOPE.to_string(), PermissionMode::Collaborate),
        };
        let ctx = self.computer_ctx(driver.as_ref(), &scope, mode, sink.as_ref());
        cancelled(execute_guarded_computer_action(&ctx, req, None).await?)
    }

    pub(crate) async fn capture_computer_screenshot(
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
        let ctx = self.computer_ctx(
            driver.as_ref(),
            DESKTOP_SCOPE,
            PermissionMode::Collaborate,
            sink.as_ref(),
        );
        cancelled(capture_authorized_screenshot(&ctx, &req, None).await?)
    }
}
