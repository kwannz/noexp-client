//! 职责：把 CLI/RPC 请求映射到现有应用命令和消息队列。
//! 边界与依赖：复用 AppContext、统一审批与 OpenSSH 档案，不直接启动进程。
//! 核心不变量：一个会话至多一个主动回复；取消暂停队列；结束前回收所属运行。

use std::collections::HashSet;
use std::sync::Arc;

use app::{AppContext, Command};
use kernel::{
    AppError, AppResult, AskDecision, Conversation, EventSink, PermissionMode, QueuedMessageStatus,
    RunEvent, RunPhase, SendMessageRequest, SshHostConfig,
};
use serde::de::DeserializeOwned;

use super::protocol::{PromptOptions, RpcInboundFrame, RpcOutcome};

pub(super) struct Session {
    pub ctx: AppContext,
    pub sink: Arc<dyn EventSink>,
    defaults: PromptOptions,
    conversation: Option<String>,
    roots: HashSet<String>,
}

impl Session {
    pub fn new(ctx: AppContext, sink: Arc<dyn EventSink>, defaults: PromptOptions) -> Self {
        Self {
            ctx,
            sink,
            defaults,
            conversation: None,
            roots: HashSet::new(),
        }
    }

    pub async fn command<T: DeserializeOwned>(&self, command: Command) -> AppResult<T> {
        let result = self.ctx.dispatch(command, Arc::clone(&self.sink)).await?;
        Ok(serde_json::from_value(result)?)
    }

    fn conversation(&self) -> AppResult<&str> {
        self.conversation
            .as_deref()
            .ok_or_else(|| AppError::InvalidInput("Send a prompt before this command".into()))
    }

    pub fn idle(&self) -> AppResult<bool> {
        let Some(id) = self.conversation.as_deref() else {
            return Ok(true);
        };
        if self.ctx.pi.is_conversation_active(id) {
            return Ok(false);
        }
        let queue = self.ctx.store.list_message_queue(id)?;
        Ok(queue.paused
            || !queue.items.iter().any(|item| {
                matches!(
                    item.status,
                    QueuedMessageStatus::Pending | QueuedMessageStatus::Dispatched
                )
            }))
    }

    pub async fn accept(&mut self, frame: RpcInboundFrame) -> AppResult<()> {
        match frame {
            RpcInboundFrame::Prompt { prompt, options } => self.prompt(prompt, options).await,
            RpcInboundFrame::Steer { text } => {
                let conversation_id = self.conversation()?.to_owned();
                let run_id = self.roots.iter().next().cloned().ok_or_else(|| {
                    AppError::InvalidInput(
                        "No active reply to steer; send a prompt or follow_up".into(),
                    )
                })?;
                let _: serde_json::Value = self
                    .command(Command::InjectRunMessage {
                        conversation_id,
                        run_id: Some(run_id),
                        content: text,
                        queued_message_id: None,
                        delivery_mode: Some(kernel::PiQueueDeliveryMode::Steer),
                    })
                    .await?;
                Ok(())
            }
            RpcInboundFrame::FollowUp { text } => {
                let id = self.conversation()?.to_owned();
                self.ctx
                    .enqueue_message(&id, &text, &[], Arc::clone(&self.sink))?;
                self.ctx.resume_message_queue(&id, Arc::clone(&self.sink))?;
                Ok(())
            }
            RpcInboundFrame::ResolveAsk {
                request_id,
                decision,
            } => {
                let id = self.conversation()?;
                if !self
                    .ctx
                    .list_pending_asks()
                    .iter()
                    .any(|ask| ask.request_id == request_id && ask.conversation_id == id)
                {
                    return Err(AppError::NotFound(
                        "No pending request with this ID in the CLI conversation".into(),
                    ));
                }
                let approved = !matches!(decision, AskDecision::Deny { .. });
                if !self.ctx.resolve_ask_with_decision(
                    &request_id,
                    approved,
                    None,
                    Some(decision),
                    self.sink.as_ref(),
                )? {
                    return Err(AppError::NotFound("The request has already ended".into()));
                }
                Ok(())
            }
            RpcInboundFrame::Cancel => {
                let id = self.conversation()?.to_owned();
                if !self.ctx.pi.is_conversation_active(&id) {
                    return Err(AppError::InvalidInput("No active reply to cancel".into()));
                }
                self.cancel()?;
                Ok(())
            }
        }
    }

    async fn prompt(&mut self, prompt: String, options: PromptOptions) -> AppResult<()> {
        if prompt.trim().is_empty() {
            return Err(AppError::InvalidInput("Prompt cannot be empty".into()));
        }
        if !self.idle()? {
            return Err(AppError::InvalidInput(
                "A reply is active; use steer, follow_up or cancel".into(),
            ));
        }
        let mut options = if self.conversation.is_none() {
            PromptOptions {
                cwd: options.cwd.or_else(|| self.defaults.cwd.clone()),
                ssh: options.ssh.or_else(|| self.defaults.ssh.clone()),
                model: options.model.or_else(|| self.defaults.model.clone()),
                mode: options.mode.or(self.defaults.mode),
            }
        } else {
            options
        };
        if options.ssh.is_none() {
            if let Some(cwd) = options.cwd.as_mut() {
                *cwd = std::path::absolute(&*cwd)?
                    .into_os_string()
                    .into_string()
                    .map_err(|_| {
                        AppError::InvalidInput("Workspace path is not valid UTF-8".into())
                    })?;
            }
        }
        if self.conversation.is_some() && (options.cwd.is_some() || options.ssh.is_some()) {
            // Binding is explicit on each prompt, through the same application guards.
            if let Some(ref cwd) = options.cwd {
                if options.ssh.is_none() {
                    let _: Conversation = self
                        .command(Command::BindWorkspace {
                            conversation_id: self.conversation()?.to_owned(),
                            workspace_root: Some(cwd.clone()),
                        })
                        .await?;
                }
            }
        }
        if self.conversation.is_none() {
            let workspace_root = if options.ssh.is_none() {
                Some(
                    options
                        .cwd
                        .clone()
                        .unwrap_or(std::env::current_dir()?.to_string_lossy().into_owned()),
                )
            } else {
                None
            };
            let conversation: Conversation = self
                .command(Command::CreateConversation {
                    title: Some("CLI".into()),
                    active_model: options.model.clone(),
                    skill_id: None,
                    workspace_root,
                })
                .await?;
            self.conversation = Some(conversation.id);
        }
        let id = self.conversation()?.to_owned();
        if let Some(alias) = options.ssh.as_deref() {
            self.bind_ssh(&id, alias, options.cwd.as_deref(), options.mode)
                .await?;
        }
        let bound = self.ctx.store.get_conversation(&id)?;
        let mode = options.mode.unwrap_or(bound.permission_mode);
        if mode == PermissionMode::Yolo
            && bound.ssh_profile_id.is_none()
            && bound.worktree_path.is_none()
        {
            self.ctx
                .create_git_worktree(&id, &format!("noexp-cli-{id}"))
                .await?;
        }
        self.ctx.set_conversation_permission(&id, mode).await?;
        let bound = self.ctx.store.get_conversation(&id)?;
        tracing::info!(module = "CLI", conversation_id = %id,
            workspace = ?bound.worktree_path.as_ref().or(bound.workspace_root.as_ref()),
            mode = bound.permission_mode.as_str(), "CLI conversation prepared");
        let started = self.ctx.send_message(
            SendMessageRequest {
                conversation_id: id,
                parent_id: None,
                content: prompt,
                model: options.model,
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None,
                direct_delegations: Vec::new(),
                preload_skills: Vec::new(),
            },
            Arc::clone(&self.sink),
        )?;
        self.roots.insert(started.run_id);
        Ok(())
    }

    async fn bind_ssh(
        &self,
        id: &str,
        alias: &str,
        cwd: Option<&str>,
        mode: Option<PermissionMode>,
    ) -> AppResult<()> {
        let profiles = self.ctx.store.list_ssh_profiles()?;
        let profile_id = match profiles
            .into_iter()
            .find(|p| p.id == alias || p.alias == alias)
        {
            Some(profile) => profile.id,
            None => {
                if !self
                    .ctx
                    .ssh
                    .list_config_aliases()?
                    .iter()
                    .any(|item| item.alias == alias)
                {
                    return Err(AppError::NotFound(format!(
                        "OpenSSH alias '{alias}' is not configured"
                    )));
                }
                self.ctx
                    .save_ssh_profile(
                        &SshHostConfig {
                            id: String::new(),
                            alias: alias.into(),
                            label: alias.into(),
                            read_only_mode: mode.unwrap_or(PermissionMode::Yolo)
                                == PermissionMode::Plan,
                            updated_at: String::new(),
                            remote_dir: None,
                        },
                        self.sink.as_ref(),
                    )
                    .await?
                    .id
            }
        };
        if let Some(cwd) = cwd {
            self.ctx.ssh.set_remote_dir(&profile_id, Some(cwd)).await?;
        }
        self.ctx
            .bind_conversation_ssh(id, Some(&profile_id))
            .await?;
        Ok(())
    }

    pub fn observe(&mut self, event: &RunEvent) -> Option<RpcOutcome> {
        if let RunEvent::QueueUpdated(queue) = event {
            if self.conversation.as_deref() == Some(queue.conversation_id.as_str()) {
                self.roots.extend(
                    queue
                        .items
                        .iter()
                        .filter(|item| item.status == QueuedMessageStatus::Dispatched)
                        .filter_map(|item| item.dispatched_run_id.clone()),
                );
            }
        }
        let (run_id, outcome) = match event {
            RunEvent::Done(done) if done.terminal => (&done.run_id, RpcOutcome::Completed),
            RunEvent::Phase(phase) if phase.terminal && phase.phase != RunPhase::Completed => (
                &phase.run_id,
                match phase.phase {
                    RunPhase::Completed => RpcOutcome::Completed,
                    RunPhase::Cancelled => RpcOutcome::Cancelled,
                    _ => RpcOutcome::Failed,
                },
            ),
            _ => return None,
        };
        self.roots.remove(run_id).then_some(outcome)
    }

    pub fn pending_asks(&self) -> Vec<kernel::AskRequest> {
        self.ctx
            .list_pending_asks()
            .into_iter()
            .filter(|ask| self.conversation.as_deref() == Some(ask.conversation_id.as_str()))
            .collect()
    }

    pub fn cancel(&self) -> AppResult<()> {
        if let Some(id) = self.conversation.as_deref() {
            self.ctx
                .store
                .set_message_queue_paused(id, true, Some("Stopped by CLI"))?;
            self.ctx.pi.cancel_conversation_runs(id);
        }
        Ok(())
    }

    pub async fn shutdown(&self) -> AppResult<()> {
        self.ctx.shutdown_terminals();
        let result = async {
            self.cancel()?;
            if let Some(id) = self.conversation.as_deref() {
                self.ctx.pi.wait_for_conversation_runs(id).await?;
            }
            Ok(())
        }
        .await;
        let cleanup = self.ctx.shutdown().await;
        result.and(cleanup)
    }
}
