use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use core::{
    assess_browser_actions, assess_ssh_command, enhance_prompt_via_gateway, ApprovalGate,
};
use kernel::{
    AppResult, ApprovalDecision, ApprovalRequest, BrowserExecRequest, BrowserExecResult,
    BrowserSpaceState, BrowserSpaceStatus, ClientLogEntry, Command, CompactionSegment,
    Conversation, ConversationTreeView, EnhancePromptResponse, EventSink, GlobalConfig,
    HarnessEvent, HitlApprovalResolvedPayload, ModelSpec, OffloadedRef, RetryMessageRequest,
    RunStartedResponse, RunTraceEvent, ScenarioPreset, SendMessageRequest, SshConfigAlias,
    SshExecRequest, SshExecResult, SshHostConfig, SshHostSummary, TokenBudget,
    DEFAULT_OFFLOAD_INLINE_CHARS,
};

use crate::wiring::AppContext;

const APPROVAL_TIMEOUT_SECS: u64 = 300;

/// S-04: Never return the plaintext gateway API key to frontend shells.
/// Frontend only receives `has_api_key`, `api_key_hint`, and `keychain_degraded`.
fn sanitize_config_for_client(mut cfg: GlobalConfig) -> GlobalConfig {
    cfg.api_key.clear();
    cfg
}

impl AppContext {
    async fn emit_space_snapshot(&self, sink: &dyn EventSink, space_id: &str) {
        if let Ok(spaces) = self.browser.list_spaces().await {
            if let Some(space) = spaces.into_iter().find(|s| s.space_id == space_id) {
                sink.emit(HarnessEvent::BrowserSpaceUpdated(space));
            }
        }
    }

    pub fn get_config(&self) -> AppResult<GlobalConfig> {
        self.store.get_config().map(sanitize_config_for_client)
    }

    pub fn save_config(&self, config: &GlobalConfig) -> AppResult<GlobalConfig> {
        self.store
            .save_config(config)
            .map(sanitize_config_for_client)
    }

    pub fn list_models(&self) -> AppResult<Vec<ModelSpec>> {
        Ok(net::default_models())
    }

    pub async fn sync_gateway_models(&self) -> AppResult<Vec<ModelSpec>> {
        let config = self.store.get_config()?;
        self.model_client.sync_gateway_models(&config).await
    }

    /// Side-effect-free gateway connectivity check (S-04):
    /// tests the supplied draft URL/key without mutating SQLite or keychain secrets.
    /// When the draft leaves `api_key` empty and `has_api_key` is true, reuses the stored secret.
    pub async fn test_gateway_connection(&self, draft: &GlobalConfig) -> AppResult<Vec<ModelSpec>> {
        let stored = self.store.get_config()?;
        let mut effective = draft.clone();
        if effective.api_key.trim().is_empty() && effective.has_api_key {
            effective.api_key = stored.api_key;
        }
        self.model_client.sync_gateway_models(&effective).await
    }

    pub fn list_presets(&self) -> AppResult<Vec<ScenarioPreset>> {
        self.store.list_presets()
    }

    pub fn list_conversations(&self, query: Option<&str>) -> AppResult<Vec<Conversation>> {
        self.store.list_conversations(query)
    }

    pub fn create_conversation(
        &self,
        title: Option<String>,
        model: Option<String>,
        preset_id: Option<String>,
    ) -> AppResult<Conversation> {
        self.store.create_conversation(title, model, preset_id)
    }

    pub fn rename_conversation(
        &self,
        conversation_id: &str,
        title: &str,
    ) -> AppResult<Conversation> {
        self.store.rename_conversation(conversation_id, title)
    }

    pub fn update_conversation_model(
        &self,
        conversation_id: &str,
        model: &str,
    ) -> AppResult<Conversation> {
        self.store.update_conversation_model(conversation_id, model)
    }

    pub fn update_conversation_preset(
        &self,
        conversation_id: &str,
        preset_id: Option<&str>,
    ) -> AppResult<Conversation> {
        self.store
            .update_conversation_preset(conversation_id, preset_id)
    }

    pub fn compact_conversation(&self, conversation_id: &str) -> AppResult<ConversationTreeView> {
        self.store.compact_conversation(conversation_id)
    }

    pub fn delete_conversation(&self, conversation_id: &str) -> AppResult<bool> {
        self.store.delete_conversation(conversation_id)
    }

    pub fn get_conversation_tree(&self, conversation_id: &str) -> AppResult<ConversationTreeView> {
        self.store.get_tree_view(conversation_id)
    }

    pub fn switch_branch(
        &self,
        conversation_id: &str,
        parent_id: &str,
        child_id: &str,
    ) -> AppResult<ConversationTreeView> {
        self.store.switch_branch(conversation_id, parent_id, child_id)
    }

    pub fn fork_conversation(
        &self,
        conversation_id: &str,
        from_message_id: &str,
    ) -> AppResult<Conversation> {
        self.store.fork_conversation(conversation_id, from_message_id)
    }

    pub fn set_message_muted(
        &self,
        conversation_id: &str,
        message_id: &str,
        muted: bool,
    ) -> AppResult<TokenBudget> {
        self.store
            .set_message_muted_and_budget(conversation_id, message_id, muted)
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

    pub fn restore_compacted_segment(
        &self,
        conversation_id: &str,
        segment_id: &str,
    ) -> AppResult<ConversationTreeView> {
        let _restored =
            self.store
                .set_compaction_segment_restored(conversation_id, segment_id, true)?;
        self.store.get_tree_view(conversation_id)
    }

    pub fn fetch_offloaded_ref(&self, ref_id: &str) -> AppResult<OffloadedRef> {
        self.store.get_offloaded_ref(ref_id)
    }

    pub async fn enhance_prompt(
        &self,
        raw_prompt: &str,
        preset_id: Option<&str>,
        model_id: Option<&str>,
    ) -> AppResult<EnhancePromptResponse> {
        let mut config = self.store.get_config()?;
        if let Some(mid) = model_id.map(str::trim).filter(|s| !s.is_empty()) {
            config.default_model = mid.to_string();
        }
        let preset = match preset_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(pid) => self.store.get_preset(pid)?,
            None => None,
        };
        enhance_prompt_via_gateway(
            self.model_client.as_ref(),
            &config,
            raw_prompt,
            preset.as_ref(),
        )
        .await
    }

    pub fn send_message(
        &self,
        req: SendMessageRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RunStartedResponse> {
        self.runner.spawn_send_message(req, sink)
    }

    pub fn retry_message_with_model(
        &self,
        req: RetryMessageRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RunStartedResponse> {
        self.runner.spawn_retry_message(req, sink)
    }

    pub fn cancel_run(&self, run_id: &str) -> bool {
        self.runner.cancel_run(run_id)
    }

    pub async fn list_browser_spaces(&self) -> AppResult<Vec<BrowserSpaceState>> {
        self.browser.list_spaces().await
    }

    pub async fn allocate_browser_space(
        &self,
        conversation_id: Option<String>,
        sink: &dyn EventSink,
    ) -> AppResult<BrowserSpaceState> {
        let space = self.browser.allocate_space(conversation_id).await?;
        sink.emit(HarnessEvent::BrowserSpaceUpdated(space.clone()));
        Ok(space)
    }

    pub async fn release_browser_space(&self, space_id: &str) -> AppResult<bool> {
        self.browser.release_space(space_id).await
    }

    pub async fn execute_browser_script(
        &self,
        req: BrowserExecRequest,
        sink: &dyn EventSink,
    ) -> AppResult<BrowserExecResult> {
        let current_url = self
            .browser
            .list_spaces()
            .await
            .ok()
            .and_then(|spaces| {
                spaces
                    .into_iter()
                    .find(|s| s.space_id == req.space_id)
                    .map(|s| s.url)
            });

        if let Some(finding) = assess_browser_actions(&req.actions, current_url.as_deref(), None) {
            if let Err(err) = self
                .browser
                .set_space_status(&req.space_id, BrowserSpaceStatus::AwaitingApproval)
                .await
            {
                tracing::warn!(
                    code = "BRW-011",
                    space_id = %req.space_id,
                    error = %err,
                    "Failed to mark browser space as awaiting approval"
                );
            }
            self.emit_space_snapshot(sink, &req.space_id).await;

            let conv_id = req.conversation_id.clone().unwrap_or_else(String::new);
            let approval = finding.into_approval_request(conv_id, Some(req.space_id.clone()));
            let (pending_req, rx) = self.approval_gate.request_approval(approval);
            let request_id = pending_req.request_id.clone();
            sink.emit(HarnessEvent::ApprovalRequired(pending_req));

            let decision =
                ApprovalGate::await_decision(rx, Duration::from_secs(APPROVAL_TIMEOUT_SECS)).await;
            if let Err(err) = decision {
                self.approval_gate.cancel_pending(&request_id);
                if let Err(status_err) = self
                    .browser
                    .set_space_status(&req.space_id, BrowserSpaceStatus::Idle)
                    .await
                {
                    tracing::warn!(
                        code = "BRW-011",
                        space_id = %req.space_id,
                        error = %status_err,
                        "Failed to reset browser space to Idle after approval rejection"
                    );
                }
                self.emit_space_snapshot(sink, &req.space_id).await;
                return Err(err);
            }
        }

        let exec_result = self
            .browser
            .execute_compound_actions(&req.space_id, &req.actions, req.task_done_cleanup)
            .await;
        self.emit_space_snapshot(sink, &req.space_id).await;
        exec_result
    }

    pub fn resolve_approval(
        &self,
        request_id: &str,
        approved: bool,
        note: Option<String>,
        sink: &dyn EventSink,
    ) -> AppResult<bool> {
        let resolved = self
            .approval_gate
            .resolve_approval(request_id, approved, note.clone())?;
        if resolved {
            sink.emit(HarnessEvent::ApprovalResolved(
                HitlApprovalResolvedPayload {
                    request_id: request_id.to_string(),
                    approved,
                    note,
                },
            ));
        }
        Ok(resolved)
    }

    pub fn list_pending_approvals(&self) -> Vec<ApprovalRequest> {
        self.approval_gate.list_pending()
    }

    pub fn list_ssh_config_aliases(&self) -> AppResult<Vec<SshConfigAlias>> {
        self.ssh.list_config_aliases()
    }

    pub async fn list_ssh_profiles(&self) -> AppResult<Vec<SshHostSummary>> {
        self.ssh.list_profiles().await
    }

    pub async fn save_ssh_profile(
        &self,
        profile: &SshHostConfig,
        sink: &dyn EventSink,
    ) -> AppResult<SshHostSummary> {
        let saved = self.ssh.save_profile(profile).await?;
        sink.emit(HarnessEvent::SshStatusUpdated(saved.clone()));
        Ok(saved)
    }

    pub fn delete_ssh_profile(&self, profile_id: &str) -> AppResult<bool> {
        self.ssh.delete_profile(profile_id)
    }

    pub async fn connect_ssh_profile(
        &self,
        profile_id: &str,
        read_only_mode: bool,
        sink: &dyn EventSink,
    ) -> AppResult<SshHostSummary> {
        match self.ssh.connect_profile(profile_id, read_only_mode).await {
            Ok(profile) => {
                sink.emit(HarnessEvent::SshStatusUpdated(profile.clone()));
                Ok(profile)
            }
            Err(err) => {
                if let Ok(mut updated) = self.ssh.get_profile(profile_id).await {
                    updated.last_error = Some(err.to_string());
                    sink.emit(HarnessEvent::SshStatusUpdated(updated));
                }
                Err(err)
            }
        }
    }

    pub async fn disconnect_ssh_profile(
        &self,
        profile_id: &str,
        sink: &dyn EventSink,
    ) -> AppResult<SshHostSummary> {
        let profile = self.ssh.disconnect_profile(profile_id).await?;
        sink.emit(HarnessEvent::SshStatusUpdated(profile.clone()));
        Ok(profile)
    }

    pub async fn execute_ssh_command(
        &self,
        req: SshExecRequest,
        sink: &dyn EventSink,
    ) -> AppResult<SshExecResult> {
        let profile = self.ssh.get_profile(&req.profile_id).await?;

        if let Some(finding) =
            assess_ssh_command(&profile.alias, &req.command, profile.read_only_mode)
        {
            let conv_id = req.conversation_id.clone().unwrap_or_else(String::new);
            let approval = finding.into_approval_request(conv_id, None);
            let (pending_req, rx) = self.approval_gate.request_approval(approval);
            let request_id = pending_req.request_id.clone();
            sink.emit(HarnessEvent::ApprovalRequired(pending_req));

            let decision =
                ApprovalGate::await_decision(rx, Duration::from_secs(APPROVAL_TIMEOUT_SECS)).await;
            if let Err(err) = decision {
                self.approval_gate.cancel_pending(&request_id);
                return Err(err);
            }
        }

        self.ssh
            .execute_command_for_conversation(
                req.conversation_id.as_deref(),
                &req.profile_id,
                &req.command,
                DEFAULT_OFFLOAD_INLINE_CHARS,
                None,
            )
            .await
    }

    pub fn get_run_trace(
        &self,
        run_id: Option<&str>,
        conversation_id: Option<&str>,
        limit: Option<u32>,
    ) -> AppResult<Vec<RunTraceEvent>> {
        let cap = limit.unwrap_or(200).clamp(1, 2000) as usize;
        self.store.list_run_trace(run_id, conversation_id, cap)
    }

    pub fn report_client_log(&self, entry: &ClientLogEntry) -> AppResult<bool> {
        let level = entry.level.to_ascii_lowercase();
        let run_id = entry.run_id.as_deref().unwrap_or("");
        let error_code = entry.error_code.as_deref().unwrap_or("");
        let detail = entry.detail.as_deref().unwrap_or("");
        match level.as_str() {
            "error" => tracing::error!(
                module = %entry.module,
                event = %entry.event,
                run_id = %run_id,
                error_code = %error_code,
                detail = %detail,
                "{}",
                entry.message
            ),
            "warn" | "warning" => tracing::warn!(
                module = %entry.module,
                event = %entry.event,
                run_id = %run_id,
                error_code = %error_code,
                detail = %detail,
                "{}",
                entry.message
            ),
            _ => tracing::info!(
                module = %entry.module,
                event = %entry.event,
                run_id = %run_id,
                error_code = %error_code,
                detail = %detail,
                "{}",
                entry.message
            ),
        }
        Ok(true)
    }

    /// Unified command dispatch entrypoint shared by `desktop` and `server` shells.
    pub async fn dispatch(
        &self,
        cmd: Command,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<Value> {
        let val = match cmd {
            Command::GetConfig => serde_json::to_value(self.get_config()?)?,
            Command::SaveConfig { config } => serde_json::to_value(self.save_config(&config)?)?,
            Command::ListModels => serde_json::to_value(self.list_models()?)?,
            Command::SyncGatewayModels => {
                serde_json::to_value(self.sync_gateway_models().await?)?
            }
            Command::TestGatewayConnection { config } => {
                serde_json::to_value(self.test_gateway_connection(&config).await?)?
            }
            Command::ListPresets => serde_json::to_value(self.list_presets()?)?,
            Command::ListConversations { query } => {
                serde_json::to_value(self.list_conversations(query.as_deref())?)?
            }
            Command::CreateConversation {
                title,
                active_model,
                preset_id,
            } => serde_json::to_value(self.create_conversation(title, active_model, preset_id)?)?,
            Command::RenameConversation {
                conversation_id,
                title,
            } => serde_json::to_value(self.rename_conversation(&conversation_id, &title)?)?,
            Command::UpdateConversationModel {
                conversation_id,
                model,
            } => serde_json::to_value(self.update_conversation_model(&conversation_id, &model)?)?,
            Command::UpdateConversationPreset {
                conversation_id,
                preset_id,
            } => serde_json::to_value(
                self.update_conversation_preset(&conversation_id, preset_id.as_deref())?,
            )?,
            Command::CompactConversation { conversation_id } => {
                serde_json::to_value(self.compact_conversation(&conversation_id)?)?
            }
            Command::DeleteConversation { conversation_id } => {
                serde_json::to_value(self.delete_conversation(&conversation_id)?)?
            }
            Command::GetConversationTree { conversation_id } => {
                serde_json::to_value(self.get_conversation_tree(&conversation_id)?)?
            }
            Command::SwitchBranch {
                conversation_id,
                parent_id,
                child_id,
            } => serde_json::to_value(self.switch_branch(
                &conversation_id,
                &parent_id,
                &child_id,
            )?)?,
            Command::ForkConversation {
                conversation_id,
                from_message_id,
            } => serde_json::to_value(
                self.fork_conversation(&conversation_id, &from_message_id)?,
            )?,
            Command::SetMessageMuted {
                conversation_id,
                message_id,
                muted,
            } => serde_json::to_value(self.set_message_muted(
                &conversation_id,
                &message_id,
                muted,
            )?)?,
            Command::GetTokenBudget { conversation_id } => {
                serde_json::to_value(self.get_token_budget(&conversation_id)?)?
            }
            Command::ListCompactionSegments { conversation_id } => {
                serde_json::to_value(self.list_compaction_segments(&conversation_id)?)?
            }
            Command::RestoreCompactedSegment {
                conversation_id,
                segment_id,
            } => serde_json::to_value(
                self.restore_compacted_segment(&conversation_id, &segment_id)?,
            )?,
            Command::FetchOffloadedRef { ref_id } => {
                serde_json::to_value(self.fetch_offloaded_ref(&ref_id)?)?
            }
            Command::EnhancePrompt {
                raw_prompt,
                preset_id,
                model_id,
            } => serde_json::to_value(
                self.enhance_prompt(&raw_prompt, preset_id.as_deref(), model_id.as_deref())
                    .await?,
            )?,
            Command::SendMessage { req } => {
                serde_json::to_value(self.send_message(req, Arc::clone(&sink))?)?
            }
            Command::RetryMessageWithModel { req } => {
                serde_json::to_value(self.retry_message_with_model(req, Arc::clone(&sink))?)?
            }
            Command::CancelRun { run_id } => serde_json::to_value(self.cancel_run(&run_id))?,
            Command::ListBrowserSpaces => {
                serde_json::to_value(self.list_browser_spaces().await?)?
            }
            Command::AllocateBrowserSpace { conversation_id } => serde_json::to_value(
                self.allocate_browser_space(conversation_id, sink.as_ref())
                    .await?,
            )?,
            Command::ReleaseBrowserSpace { space_id } => {
                serde_json::to_value(self.release_browser_space(&space_id).await?)?
            }
            Command::ExecuteBrowserScript { req } => {
                serde_json::to_value(self.execute_browser_script(req, sink.as_ref()).await?)?
            }
            Command::ResolveApproval {
                request_id,
                approved,
                note,
                decision,
            } => {
                let (eff_approved, eff_note) = match decision {
                    Some(ApprovalDecision::ApproveOnce | ApprovalDecision::ApproveForRun) => {
                        (true, note)
                    }
                    Some(ApprovalDecision::Deny { note: deny_note }) => {
                        (false, deny_note.or(note))
                    }
                    None => (approved, note),
                };
                serde_json::to_value(self.resolve_approval(
                    &request_id,
                    eff_approved,
                    eff_note,
                    sink.as_ref(),
                )?)?
            }
            Command::ListPendingApprovals => {
                serde_json::to_value(self.list_pending_approvals())?
            }
            Command::ListSshConfigAliases => {
                serde_json::to_value(self.list_ssh_config_aliases()?)?
            }
            Command::ListSshProfiles => serde_json::to_value(self.list_ssh_profiles().await?)?,
            Command::SaveSshProfile { profile } => {
                serde_json::to_value(self.save_ssh_profile(&profile, sink.as_ref()).await?)?
            }
            Command::DeleteSshProfile { profile_id } => {
                serde_json::to_value(self.delete_ssh_profile(&profile_id)?)?
            }
            Command::ConnectSshProfile {
                profile_id,
                read_only_mode,
            } => serde_json::to_value(
                self.connect_ssh_profile(
                    &profile_id,
                    read_only_mode.unwrap_or(true),
                    sink.as_ref(),
                )
                .await?,
            )?,
            Command::DisconnectSshProfile { profile_id } => serde_json::to_value(
                self.disconnect_ssh_profile(&profile_id, sink.as_ref())
                    .await?,
            )?,
            Command::ExecuteSshCommand { req } => {
                serde_json::to_value(self.execute_ssh_command(req, sink.as_ref()).await?)?
            }
            Command::GetRunTrace {
                run_id,
                conversation_id,
                limit,
            } => serde_json::to_value(self.get_run_trace(
                run_id.as_deref(),
                conversation_id.as_deref(),
                limit,
            )?)?,
            Command::ReportClientLog { entry } => {
                serde_json::to_value(self.report_client_log(&entry)?)?
            }
        };
        Ok(val)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use kernel::{
        Command, Conversation, ConversationTreeView, GlobalConfig, HarnessEvent, ModelSpec,
        SshHostConfig,
    };

    use crate::wiring::AppContext;

    #[test]
    fn unified_command_dispatch_covers_config_models_conversations_and_ssh() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build tokio runtime");
        rt.block_on(async {
        let ctx = AppContext::open_in_memory().expect("open in-memory app context");
        let events: Arc<Mutex<Vec<HarnessEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let events_clone = Arc::clone(&events);
        let sink: Arc<dyn kernel::EventSink> = Arc::new(move |ev: HarnessEvent| {
            events_clone.lock().unwrap().push(ev);
        });

        // 1. Config & Models & Presets
        let cfg_val = ctx
            .dispatch(Command::GetConfig, Arc::clone(&sink))
            .await
            .expect("get_config");
        let mut cfg: GlobalConfig = serde_json::from_value(cfg_val).expect("parse GlobalConfig");
        assert_eq!(cfg.balance_usd, 0.0);

        cfg.global_user_rules = "Be concise".to_string();
        cfg.api_key = "sk-secret-dispatch-9911".to_string();
        let saved_val = ctx
            .dispatch(Command::SaveConfig { config: cfg }, Arc::clone(&sink))
            .await
            .expect("save_config");
        let saved: GlobalConfig = serde_json::from_value(saved_val).expect("parse saved config");
        assert_eq!(saved.global_user_rules, "Be concise");
        assert_eq!(saved.api_key, "", "S-04: save_config must never echo plaintext api_key to client");
        assert!(saved.has_api_key);
        assert_eq!(saved.api_key_hint.as_deref(), Some("sk-...9911"));

        let fetched_val = ctx
            .dispatch(Command::GetConfig, Arc::clone(&sink))
            .await
            .expect("get_config after save");
        let fetched: GlobalConfig = serde_json::from_value(fetched_val).expect("parse fetched");
        assert_eq!(fetched.api_key, "", "S-04: get_config must never return plaintext api_key to client");
        assert!(fetched.has_api_key);
        assert_eq!(fetched.api_key_hint.as_deref(), Some("sk-...9911"));

        let models_val = ctx
            .dispatch(Command::ListModels, Arc::clone(&sink))
            .await
            .expect("list_models");
        let models: Vec<ModelSpec> = serde_json::from_value(models_val).expect("parse models");
        assert!(!models.is_empty());

        let presets_val = ctx
            .dispatch(Command::ListPresets, Arc::clone(&sink))
            .await
            .expect("list_presets");
        assert!(presets_val.as_array().is_some_and(|a| !a.is_empty()));

        // 2. Conversation lifecycle via dispatch
        let conv_val = ctx
            .dispatch(
                Command::CreateConversation {
                    title: Some("Dispatch Test".to_string()),
                    active_model: Some("gpt-4.1".to_string()),
                    preset_id: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("create_conversation");
        let conv: Conversation = serde_json::from_value(conv_val).expect("parse Conversation");
        assert_eq!(conv.title, "Dispatch Test");

        let renamed_val = ctx
            .dispatch(
                Command::RenameConversation {
                    conversation_id: conv.id.clone(),
                    title: "Renamed Dispatch".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("rename_conversation");
        let renamed: Conversation = serde_json::from_value(renamed_val).expect("parse renamed");
        assert_eq!(renamed.title, "Renamed Dispatch");

        let tree_val = ctx
            .dispatch(
                Command::GetConversationTree {
                    conversation_id: conv.id.clone(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("get_conversation_tree");
        let tree: ConversationTreeView = serde_json::from_value(tree_val).expect("parse tree");
        assert_eq!(tree.conversation.id, conv.id);

        // 3. SSH host config save & event emission + delete
        let profile = SshHostConfig {
            id: "ssh-dispatch-1".to_string(),
            alias: "staging-01".to_string(),
            label: "Staging".to_string(),
            read_only_mode: true,
            updated_at: String::new(),
        };
        let saved_ssh = ctx
            .dispatch(Command::SaveSshProfile { profile }, Arc::clone(&sink))
            .await
            .expect("save_ssh_profile");
        assert_eq!(saved_ssh["id"], "ssh-dispatch-1");
        assert!(
            events
                .lock()
                .unwrap()
                .iter()
                .any(|ev| matches!(ev, HarnessEvent::SshStatusUpdated(p) if p.id == "ssh-dispatch-1")),
            "save_ssh_profile dispatch must emit SshStatusUpdated"
        );

        let deleted_ssh = ctx
            .dispatch(
                Command::DeleteSshProfile {
                    profile_id: "ssh-dispatch-1".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("delete_ssh_profile");
        assert_eq!(deleted_ssh, serde_json::Value::Bool(true));

        // 4. Pending approvals + cancel_run (non-existent run returns false)
        let pending = ctx
            .dispatch(Command::ListPendingApprovals, Arc::clone(&sink))
            .await
            .expect("list_pending_approvals");
        assert_eq!(pending.as_array().map(Vec::len), Some(0));

        let cancelled = ctx
            .dispatch(
                Command::CancelRun {
                    run_id: "nonexistent".to_string(),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("cancel_run");
        assert_eq!(cancelled, serde_json::Value::Bool(false));

        let deleted_conv = ctx
            .dispatch(
                Command::DeleteConversation {
                    conversation_id: conv.id,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("delete_conversation");
        assert_eq!(deleted_conv, serde_json::Value::Bool(true));

        // 5. Diagnostics & client log reporting
        let trace = ctx
            .dispatch(
                Command::GetRunTrace {
                    run_id: None,
                    conversation_id: None,
                    limit: Some(50),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("get_run_trace");
        assert_eq!(trace.as_array().map(Vec::len), Some(0));

        let logged = ctx
            .dispatch(
                Command::ReportClientLog {
                    entry: kernel::ClientLogEntry {
                        level: "info".to_string(),
                        module: "UI-APP".to_string(),
                        event: "test_log".to_string(),
                        message: "client log wired".to_string(),
                        run_id: None,
                        error_code: None,
                        detail: None,
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("report_client_log");
        assert_eq!(logged, serde_json::Value::Bool(true));

        // 6. S-04: test_gateway_connection with an invalid draft key must NOT overwrite saved keychain secret
        let mut bad_draft = fetched.clone();
        bad_draft.gateway_base_url = "http://127.0.0.1:9/v1".to_string();
        bad_draft.api_key = "sk-temporary-bad-test-key".to_string();
        let test_res = ctx
            .dispatch(
                Command::TestGatewayConnection { config: bad_draft },
                Arc::clone(&sink),
            )
            .await;
        assert!(test_res.is_err(), "unreachable gateway test should return error");
        let after_test = ctx.store.get_config().expect("read stored config after test");
        assert_eq!(
            after_test.api_key, "sk-secret-dispatch-9911",
            "S-04: failed test_gateway_connection must never mutate stored keychain secret"
        );
        });
    }
}
