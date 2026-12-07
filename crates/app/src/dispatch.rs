//! 职责：承载核心配置、模型目录、会话树、工作流审批、浏览器空间与统一 IPC/HTTP 命令分发入口（`dispatch.rs`）。
//! 边界与依赖：归属 `crates/app`，协调 `store::SqliteStore`、`core`、`PiRuntime` 与 `command_registry`。
//! 核心不变量/约束：`get_config` / `save_config` 永不向客户端返回明文网关 API Key；双壳层统一经 `command_registry` 分发。

use std::sync::Arc;

use chrono::Utc;
use core::tools::browser_ssh::review::{run_guarded_browser_actions, BrowserGuardOutcome};
use core::{enhance_prompt_via_gateway, PromptEnhanceResult};
use kernel::{
    AppError, AppResult, AskDecision, AskKind, AskRequest, AskResolvedPayload, BrowserExecRequest,
    BrowserExecResult, BrowserSpaceState, ClientLogEntry, CompactionSegment, Conversation,
    ConversationTreeView, ErrorClass, EventSink, GlobalConfig, MemoryStore, ModelSpec,
    RiskCategory, RuleLayer, RunEvent, RunStartedResponse, RunTraceEvent, SendMessageRequest,
    Skill, SystemSkillContent, SystemSkillPrefOp, SystemSkillsCatalog, TokenBudget,
    BUILTIN_DEEPSEEK_PROVIDER_ID, NOEXP_PROVIDER_ID,
};
use serde_json::Value;
use tokio::sync::watch;
use uuid::Uuid;

use crate::command_registry::{dispatch_command, dispatch_raw_command, CommandSource};
use crate::wiring::AppContext;
use crate::Command;

fn sanitize_config_for_client(mut cfg: GlobalConfig) -> GlobalConfig {
    cfg.api_key.clear();
    for provider in &mut cfg.providers {
        provider.api_key.clear();
    }
    cfg
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn guard_ask_request(
    conversation_id: &str,
    category: RiskCategory,
    summary: String,
    why_asked: String,
    rule_id: String,
    rule_layer: RuleLayer,
    matched_snippet: Option<String>,
    actions_preview: Vec<String>,
) -> AskRequest {
    AskRequest {
        request_id: Uuid::new_v4().to_string(),
        conversation_id: conversation_id.to_string(),
        space_id: None,
        kind: AskKind::GuardAction,
        category,
        summary,
        why_asked,
        rule_id: Some(rule_id),
        rule_layer: Some(rule_layer),
        matched_snippet,
        merged_items: Vec::new(),
        target_url: None,
        actions_preview,
        created_at: Utc::now().to_rfc3339(),
    }
}

impl AppContext {
    pub(crate) fn record_user_trace(
        &self,
        run_id: String,
        conversation_id: String,
        phase: &str,
        event: &str,
        error_code: Option<String>,
        summary: String,
    ) -> AppResult<()> {
        self.store.append_run_trace(&RunTraceEvent {
            run_id,
            parent_run_id: None,
            conversation_id,
            seq: 0,
            ts: Utc::now().to_rfc3339(),
            phase: phase.to_string(),
            turn: 0,
            attempt: 0,
            step: 0,
            role: Some("user".to_string()),
            event: event.to_string(),
            error_code,
            summary,
        })
    }

    pub fn get_config(&self) -> AppResult<GlobalConfig> {
        self.store.get_config().map(sanitize_config_for_client)
    }

    pub fn save_config(&self, config: &GlobalConfig) -> AppResult<GlobalConfig> {
        kernel::validate_model_providers(&config.providers)?;
        core::guard::site_policy::validate_gateway_config_url(&config.gateway_base_url)?;
        self.store
            .save_config(config)
            .map(sanitize_config_for_client)
    }

    pub(crate) async fn sync_model_directory(
        &self,
        config: &GlobalConfig,
    ) -> AppResult<Vec<ModelSpec>> {
        let mut effective = config.clone();
        crate::pi::credentials::attach_provider_keys(&self.store, &mut effective)?;
        let models = self.model_client.sync_gateway_models(&effective).await?;
        let noexp_ids: Vec<String> = models
            .iter()
            .filter(|model| model.provider_id == NOEXP_PROVIDER_ID)
            .map(|model| model.id.clone())
            .collect();
        if !noexp_ids.is_empty() {
            self.store.record_model_directory(&noexp_ids)?;
        }
        for provider in effective
            .providers
            .iter()
            .filter(|provider| provider.enabled)
        {
            let provider_models: Vec<ModelSpec> = models
                .iter()
                .filter(|model| model.provider_id == provider.id)
                .cloned()
                .collect();
            if provider_models.is_empty() {
                continue;
            }
            if let Err(error) = self
                .store
                .save_provider_catalog_cache(&provider.id, &provider_models)
            {
                tracing::warn!(
                    code = error.code(),
                    provider = %provider.id,
                    "Failed to persist provider catalog cache"
                );
            }
        }
        Ok(models)
    }

    pub async fn sync_gateway_models(&self) -> AppResult<Vec<ModelSpec>> {
        let mut config = self.store.get_config()?;
        core::guard::site_policy::validate_outbound_url(
            &config.gateway_base_url,
            Some(&config.gateway_base_url),
            "NET-040",
            "NET-041",
        )?;
        crate::pi::credentials::attach_provider_keys(&self.store, &mut config)?;
        let mut models = match self.sync_model_directory(&config).await {
            Ok(live) => live,
            Err(err) => {
                let mut cached = Vec::new();
                self.merge_cached_provider_models(&config, &mut cached);
                if cached.is_empty() {
                    return Err(err);
                }
                cached
            }
        };
        self.merge_cached_provider_models(&config, &mut models);
        if config.api_key.trim().is_empty() && config.default_model == kernel::DEFAULT_MODEL_ID {
            let preferred = format!("{BUILTIN_DEEPSEEK_PROVIDER_ID}/deepseek-chat");
            let adopted = models
                .iter()
                .find(|model| model.id == preferred)
                .or_else(|| {
                    models.iter().find(|model| {
                        model.provider_id == BUILTIN_DEEPSEEK_PROVIDER_ID
                            && model.kind == kernel::ModelKind::Chat
                    })
                })
                .or_else(|| {
                    models.iter().find(|model| {
                        model.provider_id != NOEXP_PROVIDER_ID
                            && model.kind == kernel::ModelKind::Chat
                    })
                });
            if let Some(model) = adopted {
                self.store.adopt_provider_default_model(&model.id)?;
            }
        }
        Ok(models)
    }

    /// Merges cached external provider models from SQLite `provider_catalog_cache` for any
    /// enabled provider with credentials whose live directory did not return entries.
    pub(crate) fn merge_cached_provider_models(
        &self,
        cfg: &GlobalConfig,
        live: &mut Vec<ModelSpec>,
    ) {
        let mut seen_providers: std::collections::HashSet<String> =
            live.iter().map(|model| model.provider_id.clone()).collect();
        let mut seen_ids: std::collections::HashSet<String> =
            live.iter().map(|model| model.id.clone()).collect();
        for provider in &cfg.providers {
            let has_creds = !provider.api_key.trim().is_empty() || provider.has_api_key;
            if !provider.enabled || !has_creds || seen_providers.contains(&provider.id) {
                continue;
            }
            if let Ok(cached) = self.store.load_provider_catalog_cache(&provider.id) {
                if !cached.is_empty() {
                    seen_providers.insert(provider.id.clone());
                    for model in cached {
                        if seen_ids.insert(model.id.clone()) {
                            live.push(model);
                        }
                    }
                }
            }
        }
    }

    /// Tests the NOEXP gateway or one external provider by fetching its live `/models`
    /// directory through the shared pinned, redirect-free client.
    pub async fn test_gateway_connection(
        &self,
        config: &GlobalConfig,
        provider_id: Option<&str>,
    ) -> AppResult<Vec<ModelSpec>> {
        let provider_id = provider_id.unwrap_or(NOEXP_PROVIDER_ID);
        if provider_id == NOEXP_PROVIDER_ID {
            let mut effective = config.clone();
            effective.providers.clear();
            if effective.api_key.trim().is_empty() && effective.has_api_key {
                effective.api_key = self.store.get_config()?.api_key;
            }
            return self.sync_model_directory(&effective).await;
        }

        kernel::validate_provider_id(provider_id)?;
        let mut provider = config
            .providers
            .iter()
            .find(|provider| provider.id == provider_id)
            .cloned()
            .or_else(|| {
                self.store
                    .load_model_providers()
                    .ok()
                    .and_then(|providers| {
                        providers
                            .into_iter()
                            .find(|provider| provider.id == provider_id)
                    })
            })
            .ok_or_else(|| {
                AppError::coded(
                    "CFG-016",
                    ErrorClass::UserFixable,
                    format!("Provider '{provider_id}' is not configured"),
                )
            })?;
        provider.base_url = kernel::normalize_provider_base_url(&provider.base_url)?;
        if !provider.enabled {
            return Err(AppError::coded(
                "CFG-018",
                ErrorClass::UserFixable,
                format!("Provider '{provider_id}' is disabled"),
            ));
        }
        if provider.api_key.trim().is_empty() {
            let origin = store::normalize_origin(&provider.base_url)?;
            if let Some(key) = self.store.get_api_key_for_origin(&origin)? {
                provider.api_key = key;
                provider.has_api_key = true;
            }
        }
        if provider.api_key.trim().is_empty() {
            return Err(AppError::coded(
                "CFG-017",
                ErrorClass::UserFixable,
                format!("Save an API key for provider '{provider_id}'"),
            ));
        }
        let mut effective = config.clone();
        effective.api_key.clear();
        effective.providers = vec![provider.clone()];
        let models = self.sync_model_directory(&effective).await?;
        let provider_models: Vec<ModelSpec> = models
            .into_iter()
            .filter(|model| model.provider_id == provider_id)
            .collect();
        if provider_models.is_empty() {
            return Err(AppError::coded(
                "NET-101",
                ErrorClass::UserFixable,
                format!("Provider '{provider_id}' lists no supported model"),
            ));
        }
        Ok(provider_models)
    }

    pub fn list_skills(&self) -> AppResult<Vec<Skill>> {
        self.store.list_skills()
    }

    pub fn list_system_skills(&self) -> AppResult<SystemSkillsCatalog> {
        self.pi.system_skills().catalog()
    }

    pub fn get_system_skill_content(&self, skill_id: &str) -> AppResult<SystemSkillContent> {
        self.pi.system_skills().read_skill_content(skill_id)
    }

    pub fn update_system_skill_state(
        &self,
        op: SystemSkillPrefOp,
    ) -> AppResult<SystemSkillsCatalog> {
        let catalog = self.pi.system_skills().apply_pref_op(op)?;
        self.pi.evict_idle_processes();
        Ok(catalog)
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

    pub(crate) fn create_conversation_in_workspace(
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

    pub async fn delete_conversation(&self, conversation_id: &str) -> AppResult<bool> {
        let _identity = match self.pi.begin_conversation_change(conversation_id) {
            Ok(guard) => guard,
            Err(AppError::NotFound(_)) => return Ok(false),
            Err(error) => return Err(error),
        };
        let _cancelled = self.pi.cancel_conversation_runs(conversation_id);
        self.pi.wait_for_conversation_runs(conversation_id).await?;
        self.stop_conversation_terminals(conversation_id).await?;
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
        crate::pi::cleanup_deleted_conversation_sessions(
            &self.store,
            self.pi.paths(),
            conversation_id,
        );
        self.pi.evict_conversation_ws(conversation_id).await;
        self.cleanup_conversation_checkpoints(conversation_id).await;
        let previous = self.store.pending_workspace_root(conversation_id)?;
        let bot_palace_ids: Vec<String> = match self.store.list_group_bots(conversation_id) {
            Ok(bots) => bots.into_iter().filter_map(|b| b.palace_id).collect(),
            Err(err) => {
                tracing::warn!(conversation_id = %conversation_id, error = %err, "failed to list group bots before conversation delete");
                Vec::new()
            }
        };
        let deleted = self.store.delete_conversation(conversation_id)?;
        if deleted {
            self.cleanup_orphan_bot_palaces(&bot_palace_ids);
        }
        self.store.discard_workspace_receipts(
            previous.as_deref(),
            &core::guard::workspace_files::create_reserved_directory,
        )?;
        Ok(deleted)
    }

    pub fn delete_message_node(&self, conversation_id: &str, message_id: &str) -> AppResult<bool> {
        let _identity = self.pi.begin_conversation_change(conversation_id)?;
        if self.pi.is_conversation_active(conversation_id) || self.pi.is_compacting(conversation_id)
        {
            return Err(AppError::InvalidInput(
                "Cannot delete a message while a turn is running in this conversation".into(),
            ));
        }
        match self.store.get_message_node(message_id) {
            Ok(node) if node.conversation_id != conversation_id => {
                return Err(AppError::InvalidInput(format!(
                    "Message {message_id} does not belong to conversation {conversation_id}"
                )));
            }
            Ok(_) => {}
            Err(AppError::NotFound(_)) => return Ok(false),
            Err(err) => return Err(err),
        }
        self.store.delete_message_node(message_id)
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
        let _identity = self.pi.begin_conversation_change(conversation_id)?;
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

    pub async fn enhance_prompt(
        &self,
        raw_prompt: &str,
        skill_id: Option<&str>,
        model_id: Option<&str>,
    ) -> AppResult<PromptEnhanceResult> {
        let mut config = self.store.get_config()?;
        crate::pi::credentials::attach_provider_keys(&self.store, &mut config)?;
        let preset = match skill_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(pid) => self.store.get_skill(pid)?,
            None => None,
        };
        let effective_model = model_id.map(str::trim).filter(|s| {
            !s.is_empty() && kernel::ModelKind::infer(s) == Some(kernel::ModelKind::Chat)
        });
        if let Some(model) = effective_model {
            config.default_model = model.to_string();
        } else {
            let fallback =
                crate::pi::fallback_provider_model(&self.store, &config, &config.default_model);
            config.default_model = fallback;
        }
        enhance_prompt_via_gateway(
            self.model_client.as_ref(),
            &config,
            raw_prompt,
            preset.as_ref(),
            effective_model,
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
            .map(str::to_string);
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
                tracing::warn!(code = "BRW-034", conversation_id = %cid, space_id = %space.space_id, error = %err, "Failed to persist allocated browser_space_id on conversation");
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
            .find(|s| s.space_id == space_id)
            .and_then(|s| s.conversation_id);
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
                .filter(|s| s.conversation_id.as_deref() == Some(&conversation_id))
                .max_by(|a, b| {
                    a.updated_at
                        .cmp(&b.updated_at)
                        .then(a.space_id.cmp(&b.space_id))
                });
            self.store.rebind_after_browser_space_release(
                &conversation_id,
                space_id,
                replacement.as_ref().map(|s| s.space_id.as_str()),
            )?;
        }
        Ok(released)
    }

    pub(crate) async fn execute_browser_script(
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
        if let Ok(spaces) = self.browser.list_spaces().await {
            if let Some(updated) = spaces.into_iter().find(|s| s.space_id == req.space_id) {
                sink.emit(RunEvent::BrowserSpaceUpdated(updated));
            }
        }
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
        let effective = decision.unwrap_or_else(|| {
            if approved {
                AskDecision::ApproveOnce
            } else {
                AskDecision::Deny { note: note.clone() }
            }
        });
        let (eff_approved, eff_note) = match &effective {
            AskDecision::Deny { note: deny_note } => (false, deny_note.clone().or(note)),
            _ => (true, note),
        };
        let resolved = self
            .approval_gate
            .resolve_with_decision(request_id, effective)?;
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

    pub(crate) fn report_client_log(entry: &ClientLogEntry) -> bool {
        let (run_id, code, detail) = (
            entry.run_id.as_deref().unwrap_or(""),
            entry.error_code.as_deref().unwrap_or(""),
            entry.detail.as_deref().unwrap_or(""),
        );
        match entry.level.to_ascii_lowercase().as_str() {
            "error" => {
                tracing::error!(module = %entry.module, event = %entry.event, run_id = %run_id, error_code = %code, detail = %detail, "{}", entry.message)
            }
            "warn" | "warning" => {
                tracing::warn!(module = %entry.module, event = %entry.event, run_id = %run_id, error_code = %code, detail = %detail, "{}", entry.message)
            }
            _ => {
                tracing::info!(module = %entry.module, event = %entry.event, run_id = %run_id, error_code = %code, detail = %detail, "{}", entry.message)
            }
        }
        true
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
