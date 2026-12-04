//! 职责：`PiRuntime` 统一编排宿主，管理 `drivers::pi::PiProcessPool`、`net::pi_gateway_proxy::PiGatewayProxy`、多分支会话生命周期、消息队列收据续跑、手动压缩、实时分叉、Prompt Fanout 与群聊。
//! 边界与依赖：位于 `crates/app/src/pi`，由 `AppContext::compose` 构造并供 `dispatch*.rs`、`app_tasks.rs`、`scheduler.rs` 与 `diagnose.rs` 调用。
//! 核心不变量/约束：网关代理惰性绑定 `127.0.0.1:0` 并在 `shutdown()` 时同步关闭；手动压缩严格等待活跃回合完成落盘后再启动；原始密钥永不离开 Rust 内存。

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use core::tools::ComputerControl;
use core::{AskGate, SshManager};
use drivers::pi::{PiPoolConfig, PiPoolTelemetry, PiProcessPool};
use kernel::RunStartedResponse;
use kernel::{
    AppError, AppResult, Attachment, BrowserDriver, ComputerDriver, Conversation,
    ConversationTreeView, CredentialProvider, DirectDelegation, EventSink, FanoutSessionView,
    GroupMessageRequest, GroupRoundStarted, MessageRole, ModelClient, ReasoningEffort,
    RetryMessageRequest, RunPhase, SendMessageRequest, StreamingMessageSnapshot, WorkspaceHost,
};
use net::pi_gateway_proxy::PiGatewayProxy;
use net::HttpModelClient;
use store::SqliteStore;
use tokio::sync::{mpsc, oneshot, watch, OnceCell};
use uuid::Uuid;

use super::bridge::SshExecCallback;
use super::compaction::{execute_manual_compaction, CompactConversationArgs};
use super::config::PiRuntimePaths;
use super::credentials::AppCredentialProvider;
use super::fanout::PiFanoutController;
use super::group::PiGroupController;
use super::projector::{
    insert_turn_placeholders, prepare_conversation_pi_session, prepare_isolated_branch_pi_session,
    PreparedPiSession,
};
use super::sequencer::PiRunSequencer;
use super::side_chat::{verify_side_chat_retry_allowed, PiUsageTracker};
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
    pub(super) scheduled_queue_ids: Arc<Mutex<Vec<String>>>,
    sequencer: Option<PiRunSequencer>,
    pub(super) is_root_run: bool,
    pub(super) has_direct_delegations: bool,
}

pub(crate) struct PiRuntimeInner {
    pub(crate) store: Arc<SqliteStore>,
    pub(crate) model_client: HttpModelClient,
    pub(crate) model_client_dyn: Arc<dyn ModelClient>,
    pub(crate) credentials: Arc<AppCredentialProvider>,
    pub(crate) proxy: OnceCell<PiGatewayProxy>,
    pub(crate) pool: PiProcessPool,
    pub(crate) paths: PiRuntimePaths,
    pub(crate) browser: Arc<dyn BrowserDriver>,
    pub(crate) ssh: Arc<SshManager>,
    pub(crate) memory: Arc<RoutedMemoryStore>,
    pub(crate) approvals: Arc<AskGate>,
    pub(crate) workspace_host: Mutex<Option<Arc<dyn WorkspaceHost>>>,
    pub(crate) computer: Mutex<Option<Arc<dyn ComputerDriver>>>,
    pub(crate) computer_control: Arc<ComputerControl>,
    pub(crate) usage_tracker: Arc<PiUsageTracker>,
    fanout: PiFanoutController,
    group: PiGroupController,
    pub(super) active_runs: Mutex<Vec<ActivePiRunControl>>,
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

struct RootSpawnArgs {
    run_id: String,
    conversation_id: String,
    user_message_id: String,
    returned_user_id: Option<String>,
    assistant_message_id: String,
    user_content: String,
    user_attachments: Vec<Attachment>,
    model_id: String,
    req_effort: Option<ReasoningEffort>,
    req_thinking: bool,
    conv_effort: ReasoningEffort,
    direct_delegations: Vec<DirectDelegation>,
    session_prep: PreparedPiSession,
    is_retry_existing_user: bool,
    ssh_cb: Option<SshExecCallback>,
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
        Ok(Self {
            inner: Arc::new(PiRuntimeInner {
                store,
                model_client,
                model_client_dyn,
                credentials,
                proxy: OnceCell::new(),
                pool: PiProcessPool::new(PiPoolConfig::default()),
                paths,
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

    pub async fn stop_computer_control(&self) -> AppResult<usize> {
        let runs = self.inner.computer_control.stop_all();
        let cancelled_runs = runs.iter().filter(|run_id| self.cancel_run(run_id)).count();
        let driver_stopped = match self.computer_driver() {
            Some(driver) => driver.cancel_active().await?,
            None => false,
        };
        Ok(cancelled_runs + usize::from(driver_stopped))
    }

    pub fn pool_telemetry(&self) -> PiPoolTelemetry {
        self.inner.pool.telemetry()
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

    pub(crate) fn model_client_arc(&self) -> Arc<dyn ModelClient> {
        Arc::clone(&self.inner.model_client_dyn)
    }

    pub(crate) fn memory_store(&self) -> &Arc<RoutedMemoryStore> {
        &self.inner.memory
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
            .any(|ctrl| ctrl.is_root_run && ctrl.conversation_id == conversation_id)
    }

    pub fn is_conversation_active(&self, conversation_id: &str) -> bool {
        self.has_active_root_run(conversation_id)
            || self.inner.group.has_active_round(conversation_id)
    }

    pub fn is_compacting(&self, conversation_id: &str) -> bool {
        lock_std(&self.inner.active_compactions).contains_key(conversation_id)
    }

    pub(crate) fn register_ephemeral_run_guarded(
        &self,
        run_id: &str,
        conversation_id: &str,
        cancel_tx: watch::Sender<bool>,
    ) -> ActiveRunDropGuard {
        let (done_tx, done_rx) = watch::channel(false);
        let mut runs = lock_std(&self.inner.active_runs);
        runs.retain(|r| r.run_id != run_id);
        runs.push(ActivePiRunControl {
            run_id: run_id.to_string(),
            conversation_id: conversation_id.to_string(),
            cancel_tx,
            done_tx,
            done_rx,
            steer_tx: None,
            scheduled_queue_ids: Arc::new(Mutex::new(Vec::new())),
            sequencer: None,
            is_root_run: false,
            has_direct_delegations: false,
        });
        ActiveRunDropGuard {
            runtime: self.clone(),
            run_id: run_id.to_string(),
        }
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
            let removed = runs.remove(pos);
            removed.done_tx.send_replace(true);
        }
    }

    pub fn cancel_run(&self, run_id: &str) -> bool {
        let runs = lock_std(&self.inner.active_runs);
        let Some(ctrl) = runs.iter().find(|r| r.run_id == run_id) else {
            return false;
        };
        let _sent = ctrl.cancel_tx.send(true);
        true
    }

    pub fn cancel_conversation_runs(&self, conversation_id: &str) -> usize {
        self.inner.usage_tracker.clear_conversation(conversation_id);
        let runs = lock_std(&self.inner.active_runs);
        let mut count = 0;
        for ctrl in runs.iter().filter(|c| c.conversation_id == conversation_id) {
            let _sent = ctrl.cancel_tx.send(true);
            count += 1;
        }
        count
    }

    fn require_ready_for_turn(&self, conversation_id: &str, action_verb: &str) -> AppResult<()> {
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
                "A group round is currently running in this conversation".to_string(),
            ));
        }
        Ok(())
    }

    fn register_and_spawn_root_turn(
        &self,
        args: RootSpawnArgs,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<(RunStartedResponse, PiStartGate)> {
        let (effective_effort, effective_thinking) =
            resolve_reasoning(args.req_effort, args.req_thinking, args.conv_effort);
        if let Some(explicit_effort) = args.req_effort {
            if explicit_effort != args.conv_effort {
                self.store()
                    .update_conversation_reasoning_effort(&args.conversation_id, explicit_effort)?;
            }
        }

        let sequencer = PiRunSequencer::with_usage_tracker(
            args.run_id.clone(),
            None,
            args.conversation_id.clone(),
            args.assistant_message_id.clone(),
            None,
            Arc::clone(self.store()),
            Some(Arc::clone(&self.inner.usage_tracker)),
            Arc::clone(&sink),
        )
        .with_crash_journal_dir(self.paths().data_dir.join("pi").join("inflight"));

        let (cancel_tx, cancel_rx) = watch::channel(false);
        let (done_tx, done_rx) = watch::channel(false);
        let (steer_tx, steer_rx) = mpsc::unbounded_channel();
        {
            let mut runs = lock_std(&self.inner.active_runs);
            runs.retain(|r| r.run_id != args.run_id);
            runs.push(ActivePiRunControl {
                run_id: args.run_id.clone(),
                conversation_id: args.conversation_id.clone(),
                cancel_tx,
                done_tx,
                done_rx,
                steer_tx: Some(steer_tx),
                scheduled_queue_ids: Arc::new(Mutex::new(Vec::new())),
                sequencer: Some(sequencer.clone()),
                is_root_run: true,
                has_direct_delegations: !args.direct_delegations.is_empty(),
            });
        }

        let _state_saved = self.store().upsert_run_state(
            &args.run_id,
            None,
            &args.conversation_id,
            &args.assistant_message_id,
            &args.model_id,
            RunPhase::CompilingPrompt,
        );

        let prepared = PreparedRootTurn {
            run_id: args.run_id.clone(),
            conversation_id: args.conversation_id,
            user_message_id: args.user_message_id,
            assistant_message_id: args.assistant_message_id.clone(),
            user_content: args.user_content,
            user_attachments: args.user_attachments,
            model_id: args.model_id,
            reasoning_effort: effective_effort,
            enable_thinking: effective_thinking,
            direct_delegations: args.direct_delegations,
            session_prep: args.session_prep,
            is_retry_existing_user: args.is_retry_existing_user,
            sequencer,
            cancel_rx,
            steer_rx,
            ssh_cb: args.ssh_cb,
        };

        let (gate_tx, gate_rx) = oneshot::channel();
        let rt_clone = self.clone();
        tokio::spawn(async move {
            rt_clone.execute_root_turn(prepared, gate_rx, sink).await;
        });

        Ok((
            RunStartedResponse {
                run_id: args.run_id,
                user_message_id: args.returned_user_id,
                assistant_message_id: args.assistant_message_id,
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
        if req.content.trim().is_empty() && req.attachments.is_empty() {
            return Err(AppError::InvalidInput(
                "Message content or attachments must be provided".to_string(),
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
            .map(str::to_string)
            .unwrap_or_else(|| conv.active_model.clone());
        self.store().require_offered_model(&resolved_model)?;

        let resolved_skill = req.skill_id.clone().or_else(|| conv.skill_id.clone());
        let auto_title = if conv.root_message_id.is_none() && is_placeholder_title(&conv.title) {
            derive_conversation_title(&req.content)
        } else {
            None
        };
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
        let active_leaf = if conv.root_message_id.is_some() {
            self.store()
                .get_active_path(&conv.id)?
                .last()
                .map(|n| n.id.clone())
        } else {
            None
        };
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

        let user_id = Uuid::new_v4().to_string();
        let asst_id = Uuid::new_v4().to_string();
        let (user_node, assistant_node) = insert_turn_placeholders(
            self.store(),
            &req.conversation_id,
            effective_parent_id,
            &user_id,
            &asst_id,
            &req.content,
            req.attachments.clone(),
            &resolved_model,
            None,
        )?;

        self.register_and_spawn_root_turn(
            RootSpawnArgs {
                run_id,
                conversation_id: req.conversation_id,
                user_message_id: user_node.id.clone(),
                returned_user_id: Some(user_node.id),
                assistant_message_id: assistant_node.id,
                user_content: req.content,
                user_attachments: req.attachments,
                model_id: resolved_model,
                req_effort: req.reasoning_effort,
                req_thinking: req.enable_thinking,
                conv_effort: conv.reasoning_effort,
                direct_delegations: req.direct_delegations,
                session_prep,
                is_retry_existing_user: false,
                ssh_cb,
            },
            sink,
        )
    }

    pub fn spawn_retry_message_gated(
        &self,
        req: RetryMessageRequest,
        ssh_cb: Option<SshExecCallback>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<(RunStartedResponse, PiStartGate)> {
        self.require_ready_for_turn(&req.conversation_id, "retrying")?;
        let model_clean = req.model.trim();
        self.store().require_offered_model(model_clean)?;

        let conv = self.store().get_conversation(&req.conversation_id)?;
        let target = self.store().get_message_node(&req.target_assistant_id)?;
        if target.conversation_id != req.conversation_id {
            return Err(AppError::InvalidInput(
                "Target assistant message does not belong to specified conversation".to_string(),
            ));
        }
        if target.role != MessageRole::Assistant {
            return Err(AppError::InvalidInput(
                "Target message for retry must be an assistant message".to_string(),
            ));
        }
        let user_parent_id = target.parent_id.ok_or_else(|| {
            AppError::InvalidInput("Target assistant message has no parent message".to_string())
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

        self.register_and_spawn_root_turn(
            RootSpawnArgs {
                run_id,
                conversation_id: req.conversation_id,
                user_message_id: user_node.id,
                returned_user_id: None,
                assistant_message_id: sibling.id,
                user_content: user_node.content,
                user_attachments: user_node.attachments,
                model_id: model_clean.to_string(),
                req_effort: req.reasoning_effort,
                req_thinking: req.enable_thinking,
                conv_effort: conv.reasoning_effort,
                direct_delegations: Vec::new(),
                session_prep,
                is_retry_existing_user: true,
                ssh_cb,
            },
            sink,
        )
    }

    fn prepare_root_pi_session(
        &self,
        conv: &Conversation,
        run_id: &str,
        parent_id: Option<&str>,
        use_isolated: bool,
    ) -> AppResult<super::projector::PreparedPiSession> {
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
        if conv.root_message_id.is_some() {
            Ok(self
                .store()
                .get_active_path(&conv.id)?
                .last()
                .map(|n| n.id.clone()))
        } else {
            Ok(None)
        }
    }

    pub async fn compact_conversation(
        &self,
        conversation_id: &str,
        instructions: Option<&str>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<ConversationTreeView> {
        let mut pending_done: Vec<watch::Receiver<bool>> = {
            let runs = lock_std(&self.inner.active_runs);
            runs.iter()
                .filter(|c| c.conversation_id == conversation_id)
                .map(|c| {
                    let _sent = c.cancel_tx.send(true);
                    c.done_rx.clone()
                })
                .collect()
        };
        if !pending_done.is_empty() {
            self.inner.usage_tracker.clear_conversation(conversation_id);
            for rx in &mut pending_done {
                let _settled =
                    tokio::time::timeout(Duration::from_secs(5), rx.wait_for(|d| *d)).await;
            }
        }

        let (cancel_tx, cancel_rx) = watch::channel(false);
        {
            let mut map = lock_std(&self.inner.active_compactions);
            if map.contains_key(conversation_id) {
                return Err(AppError::InvalidInput(
                    "Compaction is already running for this conversation".to_string(),
                ));
            }
            map.insert(conversation_id.to_string(), cancel_tx);
        }
        let compaction_guard = ActiveCompactionGuard {
            runtime: self.clone(),
            conversation_id: conversation_id.to_string(),
        };
        let proxy_ref = self.ensure_proxy().await?;
        let res = execute_manual_compaction(CompactConversationArgs {
            store: self.store(),
            model_client: &self.inner.model_client_dyn,
            pool: &self.inner.pool,
            proxy: proxy_ref,
            paths: self.paths(),
            conversation_id,
            instructions,
            cancel_rx,
            sink: Arc::clone(&sink),
        })
        .await;
        drop(compaction_guard);
        if res.is_ok() {
            let _dispatched = self.dispatch_next_queued_if_ready(conversation_id, sink);
        }
        res
    }

    pub fn cancel_compaction(&self, conversation_id: &str) -> bool {
        let map = lock_std(&self.inner.active_compactions);
        let Some(tx) = map.get(conversation_id) else {
            return false;
        };
        let _sent = tx.send(true);
        true
    }

    pub fn set_catalog_persistence(&self, persistence: Arc<dyn net::sse::CatalogPersistence>) {
        self.inner.model_client.set_catalog_persistence(persistence);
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
        let live_snapshots = self.live_snapshots_for_conversation(conversation_id);
        let forked = self
            .store()
            .fork_conversation(conversation_id, from_message_id, &|| live_snapshots.clone())?;
        let _exported = self.store().export_legacy_conversation_to_jsonl_v3(
            &forked.id,
            &self.paths().sessions_dir,
            true,
        )?;
        Ok(forked)
    }

    pub(super) async fn lock_repo(&self, key: &str) -> tokio::sync::OwnedMutexGuard<()> {
        self.inner.fanout.lock_repo(key).await
    }

    pub fn get_fanout_session(
        &self,
        session_id: Option<&str>,
        conversation_id: Option<&str>,
    ) -> AppResult<Option<FanoutSessionView>> {
        self.inner
            .fanout
            .get_fanout_session(self, session_id, conversation_id)
    }

    pub async fn start_prompt_fanout(
        &self,
        conversation_id: &str,
        prompt: &str,
        targets: &[String],
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        self.inner
            .fanout
            .start_prompt_fanout(self, conversation_id, prompt, targets, sink)
            .await
    }

    pub async fn merge_fanout_branch(
        &self,
        session_id: &str,
        branch_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        self.inner
            .fanout
            .merge_fanout_branch(self, session_id, branch_id, sink)
            .await
    }

    pub async fn discard_fanout(
        &self,
        session_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<FanoutSessionView> {
        self.inner
            .fanout
            .discard_fanout(self, session_id, sink)
            .await
    }

    pub fn send_group_message(
        &self,
        req: GroupMessageRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<GroupRoundStarted> {
        self.inner.group.start(self, req, sink)
    }

    pub fn cancel_group_round(&self, round_id: &str) -> bool {
        self.inner.group.cancel(self, round_id)
    }

    pub(super) async fn distill_root_turn_memories(
        &self,
        conv_id: &str,
        msg_id: &str,
        content: &str,
        tainted: bool,
    ) {
        let Ok(mounts) = self.store().list_conversation_palaces(conv_id) else {
            return;
        };
        let Some(writable) = mounts.first() else {
            return;
        };
        let turns = [core::context::DistillableTurn {
            message_id: msg_id.to_string(),
            role: MessageRole::User,
            content: content.to_string(),
            tainted_by_untrusted: tainted,
        }];
        let _saved = core::context::auto_distill_pure_user_memories(
            &writable.palace_id,
            conv_id,
            &turns,
            self.memory_store().as_ref() as &dyn kernel::MemoryStore,
        )
        .await;
    }
}

fn is_placeholder_title(title: &str) -> bool {
    let trimmed = title.trim();
    trimmed.is_empty() || trimmed.eq_ignore_ascii_case("new conversation")
}

fn derive_conversation_title(content: &str) -> Option<String> {
    let first_line = content
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let collapsed = first_line.split_whitespace().collect::<Vec<_>>().join(" ");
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

impl PiRuntime {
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
            self.store().require_offered_model(&conv.active_model)?;
            let active_leaf = if conv.root_message_id.is_some() {
                self.store()
                    .get_active_path(&conv.id)?
                    .last()
                    .map(|n| n.id.clone())
            } else {
                None
            };
            let session_prep = prepare_conversation_pi_session(
                self.store(),
                self.paths(),
                conversation_id,
                active_leaf.as_deref(),
            )?;
            let (eff, thk) = resolve_reasoning(None, false, conv.reasoning_effort);
            let proxy = self.ensure_proxy().await?;
            let bound_ws = super::fanout::resolve_active_workspace_path(&conv);
            let (_, _, spec) = self
                .prepare_root_launch(
                    &cfg,
                    &conv,
                    bound_ws,
                    &conv.active_model,
                    eff,
                    thk,
                    &session_prep.jsonl_path,
                    proxy,
                )
                .await?;
            let lease = self
                .inner
                .pool
                .acquire(&session_prep.session_id, spec, None)
                .await?;
            lease.release().await;
            Ok(())
        };
        if let Err(err) = tokio::time::timeout(Duration::from_secs(4), fut).await {
            tracing::debug!(conversation_id, error = %err, "Workflow prewarm timed out");
        }
    }
}
