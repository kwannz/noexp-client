//! 职责：`PiRuntime` 统一编排宿主，管理 `drivers::pi::PiProcessPool`、`net::pi_gateway_proxy::PiGatewayProxy`、多分支会话生命周期、消息队列收据续跑、手动压缩、实时分叉、Prompt Fanout 与群聊。
//! 边界与依赖：位于 `crates/app/src/pi`，由 `AppContext::compose` 构造并供 `dispatch*.rs`、`app_tasks.rs`、`scheduler.rs` 与 `diagnose.rs` 调用。
//! 核心不变量/约束：网关代理惰性绑定 `127.0.0.1:0` 并在 `shutdown()` 时同步关闭；手动压缩严格等待活跃回合完成落盘后再启动；原始密钥永不离开 Rust 内存。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use core::tools::ComputerControl;
use core::{AskGate, SshManager};
use drivers::pi::{PiPoolConfig, PiPoolTelemetry, PiProcessPool};
use kernel::{
    AppError, AppResult, Attachment, BrowserDriver, ComputerDriver, Conversation,
    ConversationTreeView, CredentialProvider, DirectDelegation, EventSink, MessageNode,
    MessageRole, ModelClient, ReasoningEffort, RetryMessageRequest, RunPhase, RunStartedResponse,
    SendMessageRequest, StreamingMessageSnapshot, WorkspaceHost,
};
use net::pi_gateway_proxy::PiGatewayProxy;
use net::HttpModelClient;
use store::SqliteStore;
use tokio::sync::{mpsc, oneshot, watch, OnceCell};
use uuid::Uuid;

use super::bridge::SshExecCallback;
use super::config::PiRuntimePaths;
use super::credentials::AppCredentialProvider;
use super::fanout::PiFanoutController;
use super::group::PiGroupController;
use super::projector::{
    insert_turn_placeholders, prepare_conversation_pi_session, prepare_isolated_branch_pi_session,
    PreparedPiSession,
};
use super::runner::{active_leaf_id, distill_single_user_turn, resolve_active_workspace_path};
use super::sequencer::PiRunSequencer;
use super::side_chat::{verify_side_chat_retry_allowed, PiUsageTracker};
use super::system_skills::SystemSkillRegistry;
pub(crate) use super::turn_exec::PreparedRootTurn;
pub(crate) use super::turn_sub::{EphemeralTurnSpec, GroupMemberTurnSpec};
use crate::memory_router::RoutedMemoryStore;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RootTerminalKind {
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug)]
pub(crate) struct SteerInjection {
    pub(crate) content: String,
    pub(crate) attachments: Vec<Attachment>,
    pub(crate) queued_message_id: Option<String>,
    pub(crate) delivery_mode: kernel::PiQueueDeliveryMode,
    pub(crate) ack_tx: Option<oneshot::Sender<()>>,
}

pub struct PiStartGate {
    tx: oneshot::Sender<()>,
}

impl PiStartGate {
    pub fn release(self) {
        let _sent = self.tx.send(());
    }
}

pub(crate) struct ActiveRunDropGuard {
    runtime: PiRuntime,
    run_id: String,
}

impl Drop for ActiveRunDropGuard {
    fn drop(&mut self) {
        self.runtime.unregister_active_run(&self.run_id);
    }
}

struct ActiveCompactionGuard {
    runtime: PiRuntime,
    conversation_id: String,
}

impl Drop for ActiveCompactionGuard {
    fn drop(&mut self) {
        lock_std(&self.runtime.inner.active_compactions).remove(&self.conversation_id);
    }
}

pub(super) struct ActivePiRunControl {
    pub(super) run_id: String,
    pub(super) conversation_id: String,
    cancel_tx: watch::Sender<bool>,
    done_tx: watch::Sender<bool>,
    pub(super) done_rx: watch::Receiver<bool>,
    pub(super) steer_tx: Option<mpsc::UnboundedSender<SteerInjection>>,
    pub(super) clear_queue_tx: Option<mpsc::UnboundedSender<oneshot::Sender<Vec<String>>>>,
    pub(super) scheduled_queue_ids: Arc<Mutex<Vec<String>>>,
    sequencer: Option<PiRunSequencer>,
    pub(super) is_root_run: bool,
    pub(super) has_direct_delegations: bool,
}

struct RootTurnSeed {
    run_id: String,
    user_node: MessageNode,
    returned_user_id: Option<String>,
    assistant_id: String,
    model_id: String,
    req_effort: Option<ReasoningEffort>,
    req_thinking: bool,
    direct_delegations: Vec<DirectDelegation>,
    preload_skills: Vec<String>,
    session_prep: PreparedPiSession,
    is_retry: bool,
    ssh_cb: Option<SshExecCallback>,
    sink: Arc<dyn EventSink>,
}

pub(crate) struct PiRuntimeInner {
    pub(crate) store: Arc<SqliteStore>,
    pub(crate) model_client: HttpModelClient,
    pub(crate) model_client_dyn: Arc<dyn ModelClient>,
    pub(crate) credentials: Arc<AppCredentialProvider>,
    pub(crate) proxy: OnceCell<PiGatewayProxy>,
    pub(crate) pool: PiProcessPool,
    pub(crate) paths: PiRuntimePaths,
    pub(crate) system_skills: SystemSkillRegistry,
    pub(crate) browser: Arc<dyn BrowserDriver>,
    pub(crate) ssh: Arc<SshManager>,
    pub(crate) memory: Arc<RoutedMemoryStore>,
    pub(crate) approvals: Arc<AskGate>,
    pub(crate) workspace_host: Mutex<Option<Arc<dyn WorkspaceHost>>>,
    pub(crate) computer: Mutex<Option<Arc<dyn ComputerDriver>>>,
    pub(crate) computer_control: Arc<ComputerControl>,
    pub(crate) usage_tracker: Arc<PiUsageTracker>,
    pub(super) fanout: PiFanoutController,
    pub(super) group: PiGroupController,
    pub(super) active_runs: Mutex<Vec<ActivePiRunControl>>,
    pub(super) lifecycle_gate: Mutex<()>,
    pub(super) history_editing: Mutex<HashSet<super::history::HistoryWorkspace>>,
    pub(super) terminal_workspaces: Mutex<HashMap<super::history::TerminalWorkspace, usize>>,
    active_compactions: Mutex<HashMap<String, watch::Sender<bool>>>,
}

#[derive(Clone)]
pub struct PiRuntime {
    pub(crate) inner: Arc<PiRuntimeInner>,
}

pub(super) fn lock_std<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl PiRuntimeInner {
    pub(crate) fn active_runs_count_other(&self, conv_id: &str, exclude_run_id: &str) -> usize {
        lock_std(&self.active_runs)
            .iter()
            .filter(|r| r.is_root_run && r.conversation_id == conv_id && r.run_id != exclude_run_id)
            .count()
    }
}

impl PiRuntime {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        store: Arc<SqliteStore>,
        model_client: HttpModelClient,
        model_client_dyn: Arc<dyn ModelClient>,
        credentials: Arc<AppCredentialProvider>,
        data_dir: &Path,
        browser: Arc<dyn BrowserDriver>,
        ssh: Arc<SshManager>,
        memory: Arc<RoutedMemoryStore>,
        approvals: Arc<AskGate>,
        workspace_host: Option<Arc<dyn WorkspaceHost>>,
        computer_control: Arc<ComputerControl>,
    ) -> AppResult<Self> {
        let paths = PiRuntimePaths::from_data_dir(data_dir);
        paths.ensure_dirs()?;
        let system_skills = SystemSkillRegistry::new(&paths.data_dir.join("pi"));
        Ok(Self {
            inner: Arc::new(PiRuntimeInner {
                store,
                model_client,
                model_client_dyn,
                credentials,
                proxy: OnceCell::new(),
                pool: PiProcessPool::new(PiPoolConfig::default()),
                paths,
                system_skills,
                browser,
                ssh,
                memory,
                approvals,
                workspace_host: Mutex::new(workspace_host),
                computer: Mutex::new(None),
                computer_control,
                usage_tracker: Arc::new(PiUsageTracker::default()),
                fanout: PiFanoutController::default(),
                group: PiGroupController::default(),
                active_runs: Mutex::new(Vec::new()),
                lifecycle_gate: Mutex::new(()),
                history_editing: Mutex::new(HashSet::new()),
                terminal_workspaces: Mutex::new(HashMap::new()),
                active_compactions: Mutex::new(HashMap::new()),
            }),
        })
    }

    pub fn set_workspace_host(&self, host: Arc<dyn WorkspaceHost>) {
        *lock_std(&self.inner.workspace_host) = Some(host);
    }
    pub fn set_computer_driver(&self, driver: Arc<dyn ComputerDriver>) {
        *lock_std(&self.inner.computer) = Some(driver);
    }
    pub fn workspace_host(&self) -> Option<Arc<dyn WorkspaceHost>> {
        lock_std(&self.inner.workspace_host).clone()
    }
    pub fn computer_driver(&self) -> Option<Arc<dyn ComputerDriver>> {
        lock_std(&self.inner.computer).clone()
    }
    pub fn computer_control(&self) -> &ComputerControl {
        &self.inner.computer_control
    }
    pub fn pool_telemetry(&self) -> PiPoolTelemetry {
        self.inner.pool.telemetry()
    }
    pub fn system_skills(&self) -> &SystemSkillRegistry {
        &self.inner.system_skills
    }
    pub(crate) fn store(&self) -> &Arc<SqliteStore> {
        &self.inner.store
    }
    pub(crate) fn paths(&self) -> &PiRuntimePaths {
        &self.inner.paths
    }
    pub(crate) fn evict_idle_processes(&self) {
        self.inner.pool.evict_idle_sync();
    }
    pub(crate) fn model_client(&self) -> &dyn ModelClient {
        self.inner.model_client_dyn.as_ref()
    }
    #[cfg(test)]
    pub(crate) fn model_client_arc(&self) -> Arc<dyn ModelClient> {
        Arc::clone(&self.inner.model_client_dyn)
    }
    #[cfg(test)]
    pub(crate) fn memory_store(&self) -> &Arc<RoutedMemoryStore> {
        &self.inner.memory
    }
    pub fn set_catalog_persistence(&self, persistence: Arc<dyn net::sse::CatalogPersistence>) {
        self.inner.model_client.set_catalog_persistence(persistence);
    }
    pub(super) async fn lock_repo(&self, key: &str) -> tokio::sync::OwnedMutexGuard<()> {
        self.inner.fanout.lock_repo(key).await
    }

    pub async fn stop_computer_control(&self) -> AppResult<usize> {
        let cancelled = self
            .inner
            .computer_control
            .stop_all()
            .iter()
            .filter(|rid| self.cancel_run(rid))
            .count();
        let driver_stopped = match self.computer_driver() {
            Some(driver) => driver.cancel_active().await?,
            None => false,
        };
        Ok(cancelled + usize::from(driver_stopped))
    }

    pub async fn shutdown(&self) {
        self.inner.pool.shutdown().await;
        if let Some(proxy) = self.inner.proxy.get() {
            proxy.shutdown();
        }
    }

    pub(crate) async fn evict_conversation_ws(&self, conversation_id: &str) {
        if let Some(proxy) = self.inner.proxy.get() {
            proxy.evict_conversation_ws(conversation_id).await;
        }
    }

    pub(crate) async fn ensure_proxy(&self) -> AppResult<&PiGatewayProxy> {
        self.inner
            .proxy
            .get_or_try_init(|| async {
                let creds: Arc<dyn CredentialProvider> =
                    Arc::clone(&self.inner.credentials) as Arc<dyn CredentialProvider>;
                PiGatewayProxy::bind(self.inner.model_client.clone(), creds).await
            })
            .await
    }

    pub fn has_active_root_run(&self, conversation_id: &str) -> bool {
        lock_std(&self.inner.active_runs)
            .iter()
            .any(|c| c.is_root_run && c.conversation_id == conversation_id)
    }

    pub fn is_conversation_active(&self, conversation_id: &str) -> bool {
        self.has_active_root_run(conversation_id)
            || self.inner.group.has_active_round(conversation_id)
    }

    pub fn is_compacting(&self, conversation_id: &str) -> bool {
        lock_std(&self.inner.active_compactions).contains_key(conversation_id)
    }

    fn push_active_run(&self, ctrl: ActivePiRunControl) {
        let mut runs = lock_std(&self.inner.active_runs);
        runs.retain(|r| r.run_id != ctrl.run_id);
        runs.push(ctrl);
    }

    pub(crate) fn register_ephemeral_run_guarded(
        &self,
        run_id: &str,
        conversation_id: &str,
        cancel_tx: watch::Sender<bool>,
    ) -> AppResult<ActiveRunDropGuard> {
        let _lifecycle = lock_std(&self.inner.lifecycle_gate);
        self.require_history_ready(conversation_id)?;
        let (done_tx, done_rx) = watch::channel(false);
        self.push_active_run(ActivePiRunControl {
            run_id: run_id.to_string(),
            conversation_id: conversation_id.to_string(),
            cancel_tx,
            done_tx,
            done_rx,
            steer_tx: None,
            clear_queue_tx: None,
            scheduled_queue_ids: Arc::new(Mutex::new(Vec::new())),
            sequencer: None,
            is_root_run: false,
            has_direct_delegations: false,
        });
        Ok(self.active_run_drop_guard(run_id))
    }

    pub(crate) fn active_run_drop_guard(&self, run_id: &str) -> ActiveRunDropGuard {
        ActiveRunDropGuard {
            runtime: self.clone(),
            run_id: run_id.to_string(),
        }
    }

    pub(crate) fn unregister_active_run(&self, run_id: &str) {
        let mut runs = lock_std(&self.inner.active_runs);
        if let Some(pos) = runs.iter().position(|r| r.run_id == run_id) {
            runs.remove(pos).done_tx.send_replace(true);
        }
    }

    pub fn cancel_run(&self, run_id: &str) -> bool {
        lock_std(&self.inner.active_runs)
            .iter()
            .find(|r| r.run_id == run_id)
            .is_some_and(|ctrl| {
                let _sent = ctrl.cancel_tx.send(true);
                true
            })
    }

    pub fn cancel_conversation_runs(&self, conversation_id: &str) -> usize {
        self.inner.usage_tracker.clear_conversation(conversation_id);
        lock_std(&self.inner.active_runs)
            .iter()
            .filter(|c| c.conversation_id == conversation_id)
            .map(|c| {
                let _sent = c.cancel_tx.send(true);
            })
            .count()
    }

    /// Wait until a run has released its tools and turn resources.
    pub async fn wait_for_run(&self, run_id: &str) -> AppResult<()> {
        let receiver = lock_std(&self.inner.active_runs)
            .iter()
            .find(|run| run.run_id == run_id)
            .map(|run| run.done_rx.clone());
        if let Some(mut receiver) = receiver {
            tokio::time::timeout(Duration::from_secs(10), receiver.wait_for(|done| *done))
                .await
                .map_err(|_| {
                    AppError::Internal("Timed out waiting for run resources to close".into())
                })?
                .map_err(|_| {
                    AppError::Internal("Run cleanup signal closed before completion".into())
                })?;
        }
        Ok(())
    }

    /// After cancellation, wait for every run owned by the selected conversation.
    pub async fn wait_for_conversation_runs(&self, conversation_id: &str) -> AppResult<()> {
        let run_ids: Vec<_> = lock_std(&self.inner.active_runs)
            .iter()
            .filter(|run| run.conversation_id == conversation_id)
            .map(|run| run.run_id.clone())
            .collect();
        for run_id in run_ids {
            self.wait_for_run(&run_id).await?;
        }
        Ok(())
    }

    fn require_ready_for_turn(&self, conversation_id: &str, action_verb: &str) -> AppResult<()> {
        self.require_history_ready(conversation_id)?;
        if tokio::runtime::Handle::try_current().is_err() {
            return Err(AppError::Internal(format!(
                "Tokio runtime is unavailable; {action_verb} must be called inside an active Tokio runtime"
            )));
        }
        if self.is_compacting(conversation_id) {
            return Err(AppError::InvalidInput(format!(
                "Wait for compaction to finish or stop it before {action_verb}"
            )));
        }
        if self.inner.group.has_active_round(conversation_id) {
            return Err(AppError::InvalidInput(
                "A group round is currently running in this conversation".into(),
            ));
        }
        Ok(())
    }

    fn spawn_root_turn(
        &self,
        conv: &Conversation,
        seed: RootTurnSeed,
    ) -> AppResult<(RunStartedResponse, PiStartGate)> {
        let (reasoning_effort, enable_thinking) =
            resolve_reasoning(seed.req_effort, seed.req_thinking, conv.reasoning_effort);
        if let Some(explicit) = seed.req_effort.filter(|&e| e != conv.reasoning_effort) {
            self.store()
                .update_conversation_reasoning_effort(&conv.id, explicit)?;
        }

        let sequencer = PiRunSequencer::with_usage_tracker(
            seed.run_id.clone(),
            None,
            conv.id.clone(),
            seed.assistant_id.clone(),
            None,
            Arc::clone(self.store()),
            Some(Arc::clone(&self.inner.usage_tracker)),
            Arc::clone(&seed.sink),
        )
        .with_crash_journal_dir(self.paths().data_dir.join("pi").join("inflight"));

        let is_image_model =
            kernel::ModelKind::infer(&seed.model_id) == Some(kernel::ModelKind::Image);
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let (done_tx, done_rx) = watch::channel(false);
        let (steer_tx, steer_rx) = mpsc::unbounded_channel();
        let (clear_queue_tx, clear_queue_rx) = mpsc::unbounded_channel();
        self.push_active_run(ActivePiRunControl {
            run_id: seed.run_id.clone(),
            conversation_id: conv.id.clone(),
            cancel_tx,
            done_tx,
            done_rx,
            steer_tx: (!is_image_model).then_some(steer_tx),
            clear_queue_tx: (!is_image_model).then_some(clear_queue_tx),
            scheduled_queue_ids: Arc::new(Mutex::new(Vec::new())),
            sequencer: Some(sequencer.clone()),
            is_root_run: true,
            has_direct_delegations: !seed.direct_delegations.is_empty(),
        });
        let _saved = self.store().upsert_run_state(
            &seed.run_id,
            None,
            &conv.id,
            &seed.assistant_id,
            &seed.model_id,
            RunPhase::CompilingPrompt,
        );

        let prepared = PreparedRootTurn {
            run_id: seed.run_id.clone(),
            conversation_id: conv.id.clone(),
            user_node: seed.user_node,
            assistant_message_id: seed.assistant_id.clone(),
            model_id: seed.model_id,
            reasoning_effort,
            enable_thinking,
            direct_delegations: seed.direct_delegations,
            preload_skills: seed.preload_skills,
            session_prep: seed.session_prep,
            is_retry_existing_user: seed.is_retry,
            sequencer,
            cancel_rx,
            steer_rx,
            clear_queue_rx,
            ssh_cb: seed.ssh_cb,
        };
        let (gate_tx, gate_rx) = oneshot::channel();
        let (rt_clone, sink) = (self.clone(), seed.sink);
        tokio::spawn(async move {
            if is_image_model {
                rt_clone.execute_image_turn(prepared, gate_rx, sink).await;
            } else {
                rt_clone.execute_root_turn(prepared, gate_rx, sink).await;
            }
        });

        Ok((
            RunStartedResponse {
                run_id: seed.run_id,
                user_message_id: seed.returned_user_id,
                assistant_message_id: seed.assistant_id,
            },
            PiStartGate { tx: gate_tx },
        ))
    }

    pub fn spawn_send_message_gated(
        &self,
        req: SendMessageRequest,
        explicit_run_id: Option<String>,
        ssh_cb: Option<SshExecCallback>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<(RunStartedResponse, PiStartGate)> {
        let lifecycle = lock_std(&self.inner.lifecycle_gate);
        self.spawn_send_message_under_lifecycle_gate(req, explicit_run_id, ssh_cb, sink, &lifecycle)
    }

    pub(super) fn spawn_send_message_under_lifecycle_gate(
        &self,
        req: SendMessageRequest,
        explicit_run_id: Option<String>,
        ssh_cb: Option<SshExecCallback>,
        sink: Arc<dyn EventSink>,
        _lifecycle: &std::sync::MutexGuard<'_, ()>,
    ) -> AppResult<(RunStartedResponse, PiStartGate)> {
        if req.content.trim().is_empty() && req.attachments.is_empty() {
            return Err(AppError::InvalidInput(
                "Message content or attachments must be provided".into(),
            ));
        }
        kernel::validate_message_attachments(&req.attachments)?;
        self.require_ready_for_turn(&req.conversation_id, "sending a message")?;

        let conv = self.store().get_conversation(&req.conversation_id)?;
        let resolved_model = req
            .model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map_or_else(|| conv.active_model.clone(), str::to_string);
        self.store().require_offered_model(&resolved_model)?;
        if kernel::ModelKind::infer(&resolved_model) == Some(kernel::ModelKind::Image) {
            if req.content.trim().is_empty() {
                return Err(AppError::InvalidInput(
                    "Image generation requires a text prompt".into(),
                ));
            }
            if !req.direct_delegations.is_empty() {
                return Err(AppError::InvalidInput(
                    "Image generation models do not support agent delegations".into(),
                ));
            }
        }

        let resolved_skill = req.skill_id.clone().or_else(|| conv.skill_id.clone());
        let auto_title = (conv.root_message_id.is_none() && is_placeholder_title(&conv.title))
            .then(|| derive_conversation_title(&req.content))
            .flatten();
        if auto_title.is_some()
            || resolved_model != conv.active_model
            || resolved_skill != conv.skill_id
        {
            self.store().update_conversation_meta(
                &req.conversation_id,
                auto_title.as_deref(),
                Some(&resolved_model),
                Some(resolved_skill.as_deref()),
            )?;
        }

        let effective_parent_id = self.resolve_effective_parent(&conv, req.parent_id.as_deref())?;
        let active_leaf = active_leaf_id(self.store(), &conv)?;
        let run_id = explicit_run_id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let use_isolated = conv.context_end_message_id.is_some()
            || self.has_active_root_run(&req.conversation_id)
            || active_leaf != effective_parent_id
            || !req.direct_delegations.is_empty();
        let session_prep = self.prepare_root_pi_session(
            &conv,
            &run_id,
            effective_parent_id.as_deref(),
            use_isolated,
        )?;

        let (user_node, assistant_node) = insert_turn_placeholders(
            self.store(),
            &req.conversation_id,
            effective_parent_id,
            &Uuid::new_v4().to_string(),
            &Uuid::new_v4().to_string(),
            &req.content,
            req.attachments,
            &resolved_model,
            None,
        )?;
        let returned_user_id = Some(user_node.id.clone());
        self.spawn_root_turn(
            &conv,
            RootTurnSeed {
                run_id,
                user_node,
                returned_user_id,
                assistant_id: assistant_node.id,
                model_id: resolved_model,
                req_effort: req.reasoning_effort,
                req_thinking: req.enable_thinking,
                direct_delegations: req.direct_delegations,
                preload_skills: req.preload_skills,
                session_prep,
                is_retry: false,
                ssh_cb,
                sink,
            },
        )
    }

    pub fn spawn_retry_message_gated(
        &self,
        req: RetryMessageRequest,
        ssh_cb: Option<SshExecCallback>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<(RunStartedResponse, PiStartGate)> {
        let _lifecycle = lock_std(&self.inner.lifecycle_gate);
        self.require_ready_for_turn(&req.conversation_id, "retrying")?;
        let model_clean = req.model.trim();
        self.store().require_offered_model(model_clean)?;

        let conv = self.store().get_conversation(&req.conversation_id)?;
        let target = self.store().get_message_node(&req.target_assistant_id)?;
        if target.conversation_id != req.conversation_id {
            return Err(AppError::InvalidInput(
                "Target assistant message does not belong to specified conversation".into(),
            ));
        }
        if target.role != MessageRole::Assistant {
            return Err(AppError::InvalidInput(
                "Target message for retry must be an assistant message".into(),
            ));
        }
        let user_parent_id = target.parent_id.ok_or_else(|| {
            AppError::InvalidInput("Target assistant message has no parent message".into())
        })?;
        verify_side_chat_retry_allowed(self.store(), &conv, &user_parent_id)?;
        let user_node = self.store().get_message_node(&user_parent_id)?;

        if model_clean != conv.active_model {
            self.store().update_conversation_meta(
                &req.conversation_id,
                None,
                Some(model_clean),
                None,
            )?;
        }

        let run_id = Uuid::new_v4().to_string();
        let use_isolated =
            conv.context_end_message_id.is_some() || self.has_active_root_run(&req.conversation_id);
        let session_prep = self.prepare_root_pi_session(
            &conv,
            &run_id,
            user_node.parent_id.as_deref(),
            use_isolated,
        )?;
        let sibling = self.store().add_message_branch(
            &req.conversation_id,
            Some(user_node.id.clone()),
            MessageRole::Assistant,
            Some(model_clean.to_string()),
            String::new(),
            None,
            Vec::new(),
            None,
        )?;

        self.spawn_root_turn(
            &conv,
            RootTurnSeed {
                run_id,
                user_node,
                returned_user_id: None,
                assistant_id: sibling.id,
                model_id: model_clean.to_string(),
                req_effort: req.reasoning_effort,
                req_thinking: req.enable_thinking,
                direct_delegations: Vec::new(),
                preload_skills: Vec::new(),
                session_prep,
                is_retry: true,
                ssh_cb,
                sink,
            },
        )
    }

    fn prepare_root_pi_session(
        &self,
        conv: &Conversation,
        run_id: &str,
        parent_id: Option<&str>,
        use_isolated: bool,
    ) -> AppResult<PreparedPiSession> {
        if use_isolated {
            prepare_isolated_branch_pi_session(self.store(), self.paths(), conv, run_id, parent_id)
        } else {
            prepare_conversation_pi_session(self.store(), self.paths(), &conv.id, parent_id)
        }
    }

    fn resolve_effective_parent(
        &self,
        conv: &Conversation,
        requested: Option<&str>,
    ) -> AppResult<Option<String>> {
        if let Some(pid) = requested.map(str::trim).filter(|s| !s.is_empty()) {
            match self.store().get_message_node(pid) {
                Ok(_) => return Ok(Some(pid.to_string())),
                Err(AppError::NotFound(_)) => {}
                Err(err) => return Err(err),
            }
        }
        active_leaf_id(self.store(), conv)
    }

    pub async fn compact_conversation(
        &self,
        conversation_id: &str,
        instructions: Option<&str>,
        ssh_cb: Option<SshExecCallback>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<ConversationTreeView> {
        let mut pending_done: Vec<watch::Receiver<bool>> = lock_std(&self.inner.active_runs)
            .iter()
            .filter(|c| c.conversation_id == conversation_id)
            .map(|c| {
                let _sent = c.cancel_tx.send(true);
                c.done_rx.clone()
            })
            .collect();
        if !pending_done.is_empty() {
            self.inner.usage_tracker.clear_conversation(conversation_id);
            for rx in &mut pending_done {
                let _waited =
                    tokio::time::timeout(Duration::from_secs(5), rx.wait_for(|d| *d)).await;
            }
        }

        let (cancel_tx, cancel_rx) = watch::channel(false);
        {
            let _lifecycle = lock_std(&self.inner.lifecycle_gate);
            self.require_history_ready(conversation_id)?;
            let mut map = lock_std(&self.inner.active_compactions);
            if map.contains_key(conversation_id) {
                return Err(AppError::InvalidInput(
                    "Compaction is already running for this conversation".into(),
                ));
            }
            map.insert(conversation_id.to_string(), cancel_tx);
        }
        let compaction_guard = ActiveCompactionGuard {
            runtime: self.clone(),
            conversation_id: conversation_id.to_string(),
        };
        let res = self
            .execute_manual_compaction(conversation_id, instructions, cancel_rx, Arc::clone(&sink))
            .await;
        drop(compaction_guard);
        if res.is_ok() {
            let _dispatched = self.dispatch_next_queued_if_ready(conversation_id, ssh_cb, sink);
        }
        res
    }

    pub fn cancel_compaction(&self, conversation_id: &str) -> bool {
        lock_std(&self.inner.active_compactions)
            .get(conversation_id)
            .is_some_and(|tx| {
                let _sent = tx.send(true);
                true
            })
    }

    pub(crate) fn http_model_client(&self) -> &HttpModelClient {
        &self.inner.model_client
    }

    pub fn live_snapshots_for_conversation(
        &self,
        conversation_id: &str,
    ) -> Vec<StreamingMessageSnapshot> {
        lock_std(&self.inner.active_runs)
            .iter()
            .filter(|r| r.conversation_id == conversation_id)
            .filter_map(|r| r.sequencer.as_ref().and_then(PiRunSequencer::live_snapshot))
            .collect()
    }

    pub fn fork_conversation(
        &self,
        conversation_id: &str,
        from_message_id: Option<&str>,
    ) -> AppResult<Conversation> {
        let live = self.live_snapshots_for_conversation(conversation_id);
        let forked = self
            .store()
            .fork_conversation(conversation_id, from_message_id, &|| live.clone())?;
        let _exported = self.store().export_legacy_conversation_to_jsonl_v3(
            &forked.id,
            &self.paths().sessions_dir,
            true,
        )?;
        Ok(forked)
    }

    pub(super) async fn distill_root_turn_memories(
        &self,
        conv_id: &str,
        msg_id: &str,
        content: &str,
        tainted: bool,
    ) {
        if let Ok(mounts) = self.store().list_conversation_palaces(conv_id) {
            if let Some(writable) = mounts.first() {
                let _distilled = distill_single_user_turn(
                    self.inner.memory.as_ref() as &dyn kernel::MemoryStore,
                    &writable.palace_id,
                    conv_id,
                    msg_id,
                    content,
                    tainted,
                )
                .await;
            }
        }
    }

    pub async fn prewarm_conversation(&self, conversation_id: &str) {
        if self.is_conversation_active(conversation_id) {
            return;
        }
        let fut = async {
            let cfg = self.store().get_config()?;
            if !cfg.has_api_key && cfg.api_key.trim().is_empty() {
                return Ok::<(), AppError>(());
            }
            let conv = self.store().get_conversation(conversation_id)?;
            if kernel::ModelKind::infer(&conv.active_model) == Some(kernel::ModelKind::Image) {
                return Ok::<(), AppError>(());
            }
            self.store().require_offered_model(&conv.active_model)?;
            let leaf = active_leaf_id(self.store(), &conv)?;
            let prep = prepare_conversation_pi_session(
                self.store(),
                self.paths(),
                conversation_id,
                leaf.as_deref(),
            )?;
            let (eff, thk) = resolve_reasoning(None, false, conv.reasoning_effort);
            let proxy = self.ensure_proxy().await?;
            let (_, _, spec, _) = self
                .prepare_root_launch(
                    &cfg,
                    &conv,
                    resolve_active_workspace_path(&conv),
                    &conv.active_model,
                    eff,
                    thk,
                    &prep.jsonl_path,
                    proxy,
                )
                .await?;
            self.inner
                .pool
                .acquire(&prep.session_id, spec, None)
                .await?
                .release()
                .await;
            Ok(())
        };
        if let Err(err) = tokio::time::timeout(Duration::from_secs(4), fut).await {
            tracing::debug!(conversation_id, error = %err, "Workflow prewarm timed out");
        }
    }
}

fn is_placeholder_title(title: &str) -> bool {
    let t = title.trim();
    t.is_empty() || t.eq_ignore_ascii_case("new conversation")
}

fn derive_conversation_title(content: &str) -> Option<String> {
    let collapsed = content
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!collapsed.is_empty()).then(|| collapsed.chars().take(60).collect())
}

pub(super) fn resolve_reasoning(
    req_effort: Option<ReasoningEffort>,
    req_thinking: bool,
    conv_effort: ReasoningEffort,
) -> (ReasoningEffort, bool) {
    match req_effort {
        Some(eff) => (eff, eff.is_thinking() || req_thinking),
        None if req_thinking && !conv_effort.is_thinking() => (ReasoningEffort::Medium, true),
        None => (conv_effort, conv_effort.is_thinking() || req_thinking),
    }
}
