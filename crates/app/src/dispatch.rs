//! 职责：承载核心配置、模型目录、会话树、工作流审批、浏览器空间与统一 IPC/HTTP 命令分发入口（`dispatch.rs`）。
//! 边界与依赖：归属 `crates/app`，协调 `store::SqliteStore`、`core`、`PiRuntime` 与 `command_registry`。
//! 核心不变量/约束：`get_config` / `save_config` 永不向客户端返回明文网关 API Key；双壳层统一经 `command_registry` 分发。

use std::sync::Arc;

use core::tools::browser_ssh::review::{run_guarded_browser_actions, BrowserGuardOutcome};
use core::{enhance_prompt_via_gateway, PromptEnhanceResult};
use kernel::{
    AppError, AppResult, AskDecision, AskRequest, AskResolvedPayload, BrowserExecRequest,
    BrowserExecResult, BrowserSpaceState, ClientLogEntry, CompactionSegment, Conversation,
    ConversationTreeView, EventSink, GlobalConfig, MemoryStore, ModelSpec, RunEvent,
    RunStartedResponse, RunTraceEvent, SendMessageRequest, Skill, StoredOutput, TokenBudget,
};
use serde_json::Value;
use tokio::sync::watch;

use crate::command_registry::{dispatch_command, dispatch_raw_command, CommandSource};
use crate::wiring::AppContext;
use crate::Command;

fn sanitize_config_for_client(mut cfg: GlobalConfig) -> GlobalConfig {
    cfg.api_key.clear();
    cfg
}

impl AppContext {
    async fn emit_space_snapshot(&self, sink: &dyn EventSink, space_id: &str) {
        if let Ok(spaces) = self.browser.list_spaces().await {
            if let Some(space) = spaces.into_iter().find(|s| s.space_id == space_id) {
                sink.emit(RunEvent::BrowserSpaceUpdated(space));
            }
        }
    }

    pub fn get_config(&self) -> AppResult<GlobalConfig> {
        self.store.get_config().map(sanitize_config_for_client)
    }

    pub fn save_config(&self, config: &GlobalConfig) -> AppResult<GlobalConfig> {
        core::guard::site_policy::validate_gateway_config_url(&config.gateway_base_url)?;
        self.store
            .save_config(config)
            .map(sanitize_config_for_client)
    }

    pub async fn list_models(&self) -> AppResult<Vec<ModelSpec>> {
        let config = self.store.get_config()?;
        if config.api_key.trim().is_empty() {
            return Ok(Vec::new());
        }
        self.sync_model_directory(&config).await
    }

    pub(crate) async fn sync_model_directory(
        &self,
        config: &GlobalConfig,
    ) -> AppResult<Vec<ModelSpec>> {
        let models = self.model_client.sync_gateway_models(config).await?;
        let ids: Vec<String> = models.iter().map(|m| m.id.clone()).collect();
        self.store.record_model_directory(&ids)?;
        Ok(models)
    }

    pub async fn sync_gateway_models(&self) -> AppResult<Vec<ModelSpec>> {
        let config = self.store.get_config()?;
        core::guard::site_policy::validate_outbound_url(
            &config.gateway_base_url,
            Some(&config.gateway_base_url),
            "NET-040",
            "NET-041",
        )?;
        self.sync_model_directory(&config).await
    }

    pub async fn test_gateway_connection(&self, draft: &GlobalConfig) -> AppResult<Vec<ModelSpec>> {
        let stored = self.store.get_config()?;
        let mut effective = draft.clone();
        if effective.api_key.trim().is_empty() && effective.has_api_key {
            effective.api_key = stored.api_key;
        }
        self.sync_model_directory(&effective).await
    }

    pub fn list_skills(&self) -> AppResult<Vec<Skill>> {
        self.store.list_skills()
    }

    pub fn save_skill(&self, preset: Skill) -> AppResult<Skill> {
        self.store.save_skill(&preset)
    }

    pub fn import_skills(&self, presets: Vec<Skill>) -> AppResult<Vec<Skill>> {
        presets
            .into_iter()
            .map(|p| self.store.save_skill(&p))
            .collect()
    }

    pub fn update_conversation_tags(
        &self,
        conversation_id: &str,
        tags: &[String],
    ) -> AppResult<Conversation> {
        self.store.update_conversation_tags(conversation_id, tags)
    }

    pub fn list_conversations(&self, query: Option<&str>) -> AppResult<Vec<Conversation>> {
        self.store.list_conversations(query)
    }

    pub fn create_conversation(
        &self,
        title: Option<String>,
        model: Option<String>,
        skill_id: Option<String>,
    ) -> AppResult<Conversation> {
        self.store.create_conversation(title, model, skill_id)
    }

    pub fn create_conversation_in_workspace(
        &self,
        title: Option<String>,
        model: Option<String>,
        skill_id: Option<String>,
        workspace_root: &str,
    ) -> AppResult<Conversation> {
        if workspace_root.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "Choose a folder for the new conversation, or leave the folder out".to_string(),
            ));
        }
        let root = core::guard::workspace_files::bindable_directory(workspace_root.trim())?;
        let created = self
            .store
            .create_conversation_in_workspace(title, model, skill_id, &root)?;
        tracing::info!(module = "WKS", conversation_id = %created.id, workspace_root = %root, "Created conversation bound to its workspace");
        Ok(created)
    }

    pub fn rename_conversation(
        &self,
        conversation_id: &str,
        title: &str,
    ) -> AppResult<Conversation> {
        self.store.rename_conversation(conversation_id, title)
    }

    pub fn update_conversation_skill(
        &self,
        conversation_id: &str,
        skill_id: Option<&str>,
    ) -> AppResult<Conversation> {
        self.store
            .update_conversation_skill(conversation_id, skill_id)
    }

    pub async fn compact_conversation(
        &self,
        conversation_id: &str,
        instructions: Option<&str>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<ConversationTreeView> {
        self.pi
            .compact_conversation(conversation_id, instructions, sink)
            .await
    }

    pub fn cancel_compaction(&self, conversation_id: &str) -> bool {
        self.pi.cancel_compaction(conversation_id)
    }

    pub async fn delete_conversation(&self, conversation_id: &str) -> AppResult<bool> {
        if let Err(err) = self
            .memory
            .delete_auto_for_conversation(conversation_id)
            .await
        {
            tracing::warn!(code = "MEM-034", conversation_id = %conversation_id, error = %err, "Failed to cascade AutoDistill memory cleanup on conversation delete");
        }
        if let Ok(spaces) = self.browser.list_spaces().await {
            for space in spaces
                .into_iter()
                .filter(|s| s.conversation_id.as_deref() == Some(conversation_id))
            {
                if let Err(err) = self.browser.release_space(&space.space_id).await {
                    tracing::warn!(code = "BRW-039", conversation_id = %conversation_id, space_id = %space.space_id, error = %err, "Failed to release browser space on conversation delete");
                }
            }
        }
        self.approval_gate.clear_session_prefixes(conversation_id);
        let _cancelled_pi = self.pi.cancel_conversation_runs(conversation_id);
        crate::pi::cleanup_deleted_conversation_sessions(
            &self.store,
            self.pi.paths(),
            conversation_id,
        );
        self.pi.evict_conversation_ws(conversation_id).await;
        self.cleanup_conversation_checkpoints(conversation_id).await;
        let previous = self.store.pending_workspace_root(conversation_id)?;
        let deleted = self.store.delete_conversation(conversation_id)?;
        self.store.discard_workspace_receipts(
            previous.as_deref(),
            &core::guard::workspace_files::create_reserved_directory,
        )?;
        Ok(deleted)
    }

    // integration-test-hook: Phase 5-7 integrator wires SQLite model_directory persistence; tested in crates/app/tests/hotpath_speed_props.rs
    pub fn bind_catalog_persistence(&self, persistence: Arc<dyn net::sse::CatalogPersistence>) {
        self.pi.set_catalog_persistence(persistence);
    }

    pub fn get_conversation_tree(&self, conversation_id: &str) -> AppResult<ConversationTreeView> {
        let mut view = self.store.get_tree_view(conversation_id)?;
        for snap in self.pi.live_snapshots_for_conversation(conversation_id) {
            if let Some(node) = view.nodes.get_mut(&snap.message_id) {
                node.content.clone_from(&snap.content);
                node.reasoning.clone_from(&snap.reasoning);
                node.reasoning_duration_ms = snap.reasoning_duration_ms;
            }
            if let Some(node) = view
                .active_path
                .iter_mut()
                .find(|n| n.id == snap.message_id)
            {
                node.content = snap.content;
                node.reasoning = snap.reasoning;
                node.reasoning_duration_ms = snap.reasoning_duration_ms;
            }
        }
        Ok(view)
    }

    pub fn switch_branch(
        &self,
        conversation_id: &str,
        parent_id: &str,
        child_id: &str,
    ) -> AppResult<ConversationTreeView> {
        self.store
            .switch_branch(conversation_id, parent_id, child_id)
    }

    pub fn fork_conversation(
        &self,
        conversation_id: &str,
        from_message_id: Option<&str>,
    ) -> AppResult<Conversation> {
        self.pi.fork_conversation(conversation_id, from_message_id)
    }

    pub fn get_token_budget(&self, conversation_id: &str) -> AppResult<TokenBudget> {
        self.store.get_token_budget(conversation_id)
    }

    pub fn list_compaction_segments(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<CompactionSegment>> {
        self.store.list_compaction_segments(conversation_id)
    }

    pub(crate) fn fetch_stored_output(
        &self,
        ref_id: &str,
        conversation_id: Option<&str>,
    ) -> AppResult<StoredOutput> {
        match conversation_id.map(str::trim).filter(|id| !id.is_empty()) {
            Some(conv_id) => self
                .store
                .get_stored_output_for_conversation(conv_id, ref_id),
            None => self.store.get_stored_output(ref_id),
        }
    }

    pub async fn enhance_prompt(
        &self,
        raw_prompt: &str,
        skill_id: Option<&str>,
        model_id: Option<&str>,
    ) -> AppResult<PromptEnhanceResult> {
        let config = self.store.get_config()?;
        let preset = match skill_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(pid) => self.store.get_skill(pid)?,
            None => None,
        };
        enhance_prompt_via_gateway(
            self.model_client.as_ref(),
            &config,
            raw_prompt,
            preset.as_ref(),
            model_id,
        )
        .await
    }

    pub fn send_message(
        &self,
        req: SendMessageRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RunStartedResponse> {
        self.send_message_tracked(req, sink)
    }

    pub fn cancel_run(&self, run_id: &str) -> bool {
        self.cancel_run_tracked(run_id)
    }

    pub async fn allocate_browser_space_with_profile(
        &self,
        conversation_id: Option<String>,
        profile_id: Option<String>,
        sink: &dyn EventSink,
    ) -> AppResult<BrowserSpaceState> {
        let clean_profile = profile_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let space = self
            .browser
            .allocate_space_with_profile(conversation_id.clone(), clean_profile.clone())
            .await?;
        if let Some(ref cid) = conversation_id {
            if let Err(err) = self.store.update_conversation_browser_state(
                cid,
                clean_profile.as_deref().map(Some),
                None,
                Some(Some(&space.space_id)),
            ) {
                tracing::warn!(
                    code = "BRW-034",
                    conversation_id = %cid,
                    space_id = %space.space_id,
                    error = %err,
                    "Failed to persist allocated browser_space_id on conversation"
                );
            }
        }
        sink.emit(RunEvent::BrowserSpaceUpdated(space.clone()));
        Ok(space)
    }

    pub async fn release_browser_space(&self, space_id: &str) -> AppResult<bool> {
        let owner = self
            .browser
            .list_spaces()
            .await?
            .into_iter()
            .find(|space| space.space_id == space_id)
            .and_then(|space| space.conversation_id);
        let Some(conversation_id) = owner else {
            return self.browser.release_space(space_id).await;
        };
        let _guard = self
            .workspace_write_locks
            .lock_key(&format!("browser:close:{conversation_id}"))
            .await;
        let released = self.browser.release_space(space_id).await?;
        if released {
            let replacement = self
                .browser
                .list_spaces()
                .await?
                .into_iter()
                .filter(|space| space.conversation_id.as_deref() == Some(&conversation_id))
                .max_by(|a, b| {
                    a.updated_at
                        .cmp(&b.updated_at)
                        .then(a.space_id.cmp(&b.space_id))
                });
            self.store.rebind_after_browser_space_release(
                &conversation_id,
                space_id,
                replacement.as_ref().map(|space| space.space_id.as_str()),
            )?;
        }
        Ok(released)
    }

    pub async fn execute_browser_script(
        &self,
        req: BrowserExecRequest,
        sink: &dyn EventSink,
    ) -> AppResult<BrowserExecResult> {
        let space = self
            .browser
            .list_spaces()
            .await?
            .into_iter()
            .find(|s| s.space_id == req.space_id)
            .ok_or_else(|| {
                AppError::NotFound(format!("Browser space not found: {}", req.space_id))
            })?;
        let owner = space.conversation_id.as_deref();
        if let Some(requested) = req
            .conversation_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            if owner != Some(requested) {
                return Err(AppError::InvalidInput(
                    "Browser space belongs to a different conversation.".into(),
                ));
            }
        }
        let (_cancel_tx, mut cancel_rx) = watch::channel(false);
        let outcome = run_guarded_browser_actions(
            self.store.as_ref(),
            self.browser.as_ref(),
            self.approval_gate.as_ref(),
            "manual_browser_exec",
            owner.unwrap_or(""),
            "",
            &req.space_id,
            Some(&space.url),
            space.last_snapshot_summary.as_deref(),
            &req.actions,
            req.task_done_cleanup,
            owner.is_some(),
            &mut cancel_rx,
            sink,
        )
        .await?;

        self.emit_space_snapshot(sink, &req.space_id).await;
        match outcome {
            BrowserGuardOutcome::Completed(exec_result) => Ok(exec_result),
            BrowserGuardOutcome::HandedOff(info) => Ok(BrowserExecResult {
                space_id: info.space_id,
                url: info.url,
                title: "Handed off to ego lite".to_string(),
                semantic_snapshot: info.instructions,
                screenshot_base64: None,
                step_logs: vec![format!("handoff: {}", info.reason)],
                cleaned_up: false,
            }),
            BrowserGuardOutcome::Cancelled(reason) => Err(AppError::Cancelled(
                reason.unwrap_or_else(|| "Browser action cancelled".to_string()),
            )),
        }
    }

    pub fn resolve_approval(
        &self,
        request_id: &str,
        approved: bool,
        note: Option<String>,
        sink: &dyn EventSink,
    ) -> AppResult<bool> {
        self.resolve_ask_with_decision(request_id, approved, note, None, sink)
    }

    pub fn resolve_ask_with_decision(
        &self,
        request_id: &str,
        approved: bool,
        note: Option<String>,
        decision: Option<AskDecision>,
        sink: &dyn EventSink,
    ) -> AppResult<bool> {
        let effective_decision = match decision {
            Some(d) => d,
            None if approved => AskDecision::ApproveOnce,
            None => AskDecision::Deny { note: note.clone() },
        };
        let (eff_approved, eff_note) = match &effective_decision {
            AskDecision::ApproveOnce
            | AskDecision::ApproveForRun
            | AskDecision::ApproveForConversation
            | AskDecision::AllowSessionPrefix { .. } => (true, note),
            AskDecision::Deny { note: deny_note } => (false, deny_note.clone().or(note)),
        };
        let resolved = self
            .approval_gate
            .resolve_with_decision(request_id, effective_decision)?;
        if resolved {
            sink.emit(RunEvent::AskResolved(AskResolvedPayload {
                request_id: request_id.to_string(),
                approved: eff_approved,
                note: eff_note,
            }));
        }
        Ok(resolved)
    }

    pub fn list_pending_asks(&self) -> Vec<AskRequest> {
        self.approval_gate.list_pending()
    }

    pub fn get_run_trace(
        &self,
        run_id: Option<&str>,
        conversation_id: Option<&str>,
        limit: Option<u32>,
    ) -> AppResult<Vec<RunTraceEvent>> {
        self.store.list_run_trace(
            run_id,
            conversation_id,
            limit.unwrap_or(200).clamp(1, 2000) as usize,
        )
    }

    pub fn report_client_log(&self, entry: &ClientLogEntry) -> AppResult<bool> {
        let run_id = entry.run_id.as_deref().unwrap_or("");
        let error_code = entry.error_code.as_deref().unwrap_or("");
        let detail = entry.detail.as_deref().unwrap_or("");
        match entry.level.to_ascii_lowercase().as_str() {
            "error" => {
                tracing::error!(module = %entry.module, event = %entry.event, run_id = %run_id, error_code = %error_code, detail = %detail, "{}", entry.message)
            }
            "warn" | "warning" => {
                tracing::warn!(module = %entry.module, event = %entry.event, run_id = %run_id, error_code = %error_code, detail = %detail, "{}", entry.message)
            }
            _ => {
                tracing::info!(module = %entry.module, event = %entry.event, run_id = %run_id, error_code = %error_code, detail = %detail, "{}", entry.message)
            }
        }
        Ok(true)
    }

    pub async fn dispatch(&self, cmd: Command, sink: Arc<dyn EventSink>) -> AppResult<Value> {
        dispatch_command(self, cmd, sink).await
    }

    pub async fn dispatch_raw(
        &self,
        payload: Value,
        sink: Arc<dyn EventSink>,
        loopback_peer: bool,
    ) -> AppResult<Value> {
        dispatch_raw_command(self, payload, CommandSource::Http { loopback_peer }, sink).await
    }

    pub async fn dispatch_desktop(
        &self,
        payload: Value,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<Value> {
        dispatch_raw_command(self, payload, CommandSource::Native, sink).await
    }
}
