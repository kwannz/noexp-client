//! 职责：交互终端后台保留审批与应用退出清理。
//! 边界与依赖：通过同一个 AskGate 请求确认，通过 WorkspaceHost 操作会话。
//! 核心不变量：任何权限模式都不能跳过后台保留确认；应用退出时保留会话也必须结束。

use crate::{dispatch::guard_ask_request, AppContext};
use core::guard::AskOutcome;
use kernel::{
    AppError, AppResult, EventSink, RiskCategory, RuleLayer, TerminalExecRequest,
    TerminalExecResult, TerminalSessionInfo, TerminalSize,
};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

struct TerminalCaller(tokio::sync::watch::Sender<bool>);
impl Drop for TerminalCaller {
    fn drop(&mut self) {
        self.0.send_replace(true);
    }
}

struct TerminalRequest {
    requests: Arc<Mutex<HashSet<String>>>,
    id: String,
}
impl Drop for TerminalRequest {
    fn drop(&mut self) {
        self.requests
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.id);
    }
}

impl AppContext {
    pub(crate) async fn execute_interactive_terminal(
        &self,
        req: TerminalExecRequest,
        size: TerminalSize,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<TerminalExecResult> {
        self.execute_terminal_owned(req, Some(size.validate()?), sink)
            .await
    }

    pub(crate) async fn execute_terminal_owned(
        &self,
        mut req: TerminalExecRequest,
        size: Option<TerminalSize>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<TerminalExecResult> {
        let id = req
            .exec_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let request = if size.is_some() {
            if !self
                .terminal_requests
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(id.clone())
            {
                return Err(AppError::InvalidInput(
                    "Terminal execution ID is already active".into(),
                ));
            }
            Some(TerminalRequest {
                requests: self.terminal_requests.clone(),
                id: id.clone(),
            })
        } else {
            None
        };
        req.exec_id = Some(id.clone());
        let ctx = self.clone();
        let (caller, mut disconnected) = tokio::sync::watch::channel(false);
        let _caller = TerminalCaller(caller);
        tokio::spawn(async move {
            let _request = request;
            let mut shutdown = ctx.terminal_shutdown.subscribe();
            if *shutdown.borrow() || *disconnected.borrow() {
                return Err(AppError::Cancelled(
                    "Terminal request ended before launch".into(),
                ));
            }
            let execution = ctx.execute_terminal(req, size, sink);
            tokio::pin!(execution);
            tokio::select! {
                biased;
                outcome = &mut execution => outcome,
                _ = async { shutdown.wait_for(|closed| *closed).await.is_ok() } => {
                    ctx.cancel_terminal_command(&id).await?;
                    execution.await
                }
                _ = async { disconnected.wait_for(|closed| *closed).await.is_ok() } => {
                    let detached = size.is_some() && ctx.require_workspace_host()?.terminal_sessions().iter()
                        .any(|session| session.exec_id == id && session.detached);
                    if !detached {
                        ctx.cancel_terminal_command(&id).await?;
                    }
                    // Continue completion bookkeeping even after an approved background session loses its HTTP caller.
                    execution.await
                }
            }
        })
        .await
        .map_err(|error| AppError::Internal(format!("Terminal task failed: {error}")))?
    }

    pub(crate) async fn detach_terminal(
        &self,
        exec_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<TerminalSessionInfo> {
        let host = self.require_workspace_host()?;
        let session = host
            .terminal_sessions()
            .into_iter()
            .find(|session| session.exec_id == exec_id)
            .ok_or_else(|| {
                AppError::InvalidInput("Interactive terminal is no longer running".into())
            })?;
        if session.detached {
            return Ok(session);
        }
        let mut request = guard_ask_request(
            session.conversation_id.as_deref().unwrap_or(exec_id),
            RiskCategory::HighRiskSsh,
            format!("Keep terminal running in background: {}", session.command),
            "This command will continue after you leave the terminal. It remains visible in the session list and ends when the application exits.".into(),
            "fixed.terminal_detach".into(),
            RuleLayer::Fixed,
            Some(session.command.clone()),
            vec![session.command, session.cwd],
        );
        request.request_id = format!("pty:{}", request.request_id);
        let mut shutdown = self.terminal_shutdown.subscribe();
        match self
            .approval_gate
            .ask_and_wait(None, request, Some(&mut shutdown), sink.as_ref())
            .await
        {
            AskOutcome::Approved { .. } => host.detach_terminal(exec_id),
            AskOutcome::Denied { error, .. } => Err(error),
            AskOutcome::Cancelled => Err(AppError::Cancelled(
                "Background terminal request cancelled".into(),
            )),
        }
    }

    pub(crate) fn guard_terminal_peer(
        &self,
        exec_id: &str,
        source: crate::command_registry::CommandSource,
    ) -> AppResult<()> {
        if self
            .terminal_requests
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .contains(exec_id.trim())
        {
            source.require_loopback("Interactive terminal control")?;
        }
        Ok(())
    }

    pub(crate) async fn stop_conversation_terminals(&self, conversation_id: &str) -> AppResult<()> {
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let tasks: Vec<_> = self
                    .background_tracker
                    .list_tasks()
                    .into_iter()
                    .filter(|task| {
                        task.kind == kernel::BackgroundTaskKind::Terminal
                            && task.cancellable
                            && task.conversation_id.as_deref() == Some(conversation_id)
                    })
                    .collect();
                if tasks.is_empty() && !self.pi.has_conversation_terminal(conversation_id) {
                    return Ok(());
                }
                for task in tasks {
                    self.cancel_background_task(&task.task_id).await?;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .map_err(|_| {
            AppError::Internal(
                "Terminal cleanup did not finish before conversation deletion".into(),
            )
        })?
    }

    pub fn shutdown_terminals(&self) {
        self.terminal_shutdown.send_replace(true);
        for task in self.background_tracker.list_tasks() {
            if task.kind == kernel::BackgroundTaskKind::Terminal {
                let _cancelled = self.background_tracker.prepare_cancel(&task.task_id);
            }
        }
        if let Some(host) = &self.workspace_host {
            host.shutdown_terminals();
        }
    }
}
