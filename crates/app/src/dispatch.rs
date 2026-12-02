use std::sync::Arc;

use serde_json::Value;
use tokio::sync::watch;

use core::prompt::compiler::PromptEnhanceResult;
use core::run::prepare::RunStartedResponse;
use core::tools::browser_ssh::review::{run_guarded_browser_actions, BrowserGuardOutcome};
use core::tools::ssh_manager::SshExecResult;
use core::{
    assess_ssh_command, enhance_prompt_via_gateway, request_trust_host_and_persist, AskOutcome,
    HostKeyChallenge,
};
use crate::Command;
use kernel::{
    AppError, AppResult, AskDecision, AskRequest, BrowserExecRequest, BrowserExecResult,
    BrowserSpaceState, ClientLogEntry, CompactionSegment, Conversation,
    ConversationTreeView, EventSink, GlobalConfig, RunEvent, AskResolvedPayload,
    MemoryStore, ModelSpec, StoredOutput, Store, RetryMessageRequest,
    RunTraceEvent, Skill, SendMessageRequest, SshConfigAlias,
    SshExecRequest, SshHostConfig, SshHostSummary, TokenBudget,
    DEFAULT_STORED_OUTPUT_INLINE_CHARS,
};

use crate::wiring::AppContext;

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

    /// Returns live models from the configured gateway (`/v1/models`).
    /// When the gateway is unconfigured, returns an empty list rather than static defaults.
    /// When configured but unreachable/failing, surfaces the explicit gateway error.
    pub async fn list_models(&self) -> AppResult<Vec<ModelSpec>> {
        let config = self.store.get_config()?;
        if config.api_key.trim().is_empty()
        {
            return Ok(Vec::new());
        }
        self.sync_model_directory(&config).await
    }

    /// GW-MODELS: the one path that reads the live directory for the user. Its chat models become
    /// the set that settings, conversations and schedules may name.
    pub(crate) async fn sync_model_directory(&self, config: &GlobalConfig) -> AppResult<Vec<ModelSpec>> {
        let models = self.model_client.sync_gateway_models(config).await?;
        let ids: Vec<String> = models.iter().map(|model| model.id.clone()).collect();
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

    /// Verifies the draft key at the single supported gateway without changing saved credentials.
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

    /// Creates a conversation bound to `workspace_root` in one transaction. The folder passes the
    /// same check as `bind_workspace`; a blank or failing folder is an error and creates nothing.
    pub fn create_conversation_in_workspace(
        &self,
        title: Option<String>,
        model: Option<String>,
        skill_id: Option<String>,
        workspace_root: &str,
    ) -> AppResult<Conversation> {
        if workspace_root.trim().is_empty() {
            return Err(AppError::InvalidInput("Choose a folder for the new conversation, or leave the folder out".to_string()));
        }
        let root = core::guard::workspace_files::bindable_directory(workspace_root.trim())?;
        let created = self.store.create_conversation_in_workspace(title, model, skill_id, &root)?;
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

    pub fn update_conversation_model(
        &self,
        conversation_id: &str,
        model: &str,
    ) -> AppResult<Conversation> {
        self.store.update_conversation_model(conversation_id, model)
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
    ) -> AppResult<ConversationTreeView> {
        self.runner
            .compact_conversation_with_model(conversation_id)
            .await
    }

    pub async fn delete_conversation(&self, conversation_id: &str) -> AppResult<bool> {
        if let Err(err) = self
            .memory
            .delete_auto_for_conversation(conversation_id)
            .await
        {
            tracing::warn!(
                code = "MEM-034",
                conversation_id = %conversation_id,
                error = %err,
                "Failed to cascade AutoDistill memory cleanup on conversation delete"
            );
        }
        if let Ok(spaces) = self.browser.list_spaces().await {
            for space in spaces
                .into_iter()
                .filter(|s| s.conversation_id.as_deref() == Some(conversation_id))
            {
                if let Err(err) = self.browser.release_space(&space.space_id).await {
                    tracing::warn!(
                        code = "BRW-039",
                        conversation_id = %conversation_id,
                        space_id = %space.space_id,
                        error = %err,
                        "Failed to release conversation browser space on conversation delete"
                    );
                }
            }
        }
        self.approval_gate.clear_session_prefixes(conversation_id);
        self.runner.clear_untrusted_corpus(conversation_id);
        self.cleanup_conversation_checkpoints(conversation_id).await;
        let _stopped_bg = self
            .runner
            .background_commands()
            .stop_for_conversation(conversation_id);
        let previous = self.store.pending_workspace_root(conversation_id)?;
        let deleted = self.store.delete_conversation(conversation_id)?;
        self.store.discard_workspace_receipts(previous.as_deref(), &core::guard::workspace_files::create_reserved_directory)?;
        Ok(deleted)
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
        from_message_id: Option<&str>,
    ) -> AppResult<Conversation> {
        self.runner.fork_conversation(conversation_id, from_message_id)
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

    /// Fetches a stored output respecting P1 conversation ownership:
    /// - With `Some(conv_id)`, matches strictly `WHERE ref_id = ?1 AND conversation_id = ?2`.
    /// - With `None`/empty (standalone terminal/SSH), matches strictly `WHERE ref_id = ?1 AND conversation_id IS NULL`.
    pub fn fetch_stored_output(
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

    pub fn retry_message_with_model(
        &self,
        req: RetryMessageRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RunStartedResponse> {
        self.retry_message_tracked(req, sink)
    }

    pub fn cancel_run(&self, run_id: &str) -> bool {
        self.cancel_run_tracked(run_id)
    }

    pub async fn list_browser_spaces(&self) -> AppResult<Vec<BrowserSpaceState>> {
        self.browser.list_spaces().await
    }

    pub async fn allocate_browser_space(
        &self,
        conversation_id: Option<String>,
        sink: &dyn EventSink,
    ) -> AppResult<BrowserSpaceState> {
        self.allocate_browser_space_with_profile(conversation_id, None, sink)
            .await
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
            let profile_opt = clean_profile.as_deref().map(Some);
            if let Err(err) = self.store.update_conversation_browser_state(
                cid,
                profile_opt,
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
        let owner = self.browser.list_spaces().await?.into_iter()
            .find(|space| space.space_id == space_id)
            .and_then(|space| space.conversation_id);
        let Some(conversation_id) = owner else {
            return self.browser.release_space(space_id).await;
        };
        // Serialize choosing a surviving tab with other concurrent closes in the same chat.
        let _guard = self.runner.resource_locks()
            .lock_key(&format!("browser:close:{conversation_id}")).await;
        let released = self.browser.release_space(space_id).await?;
        if released {
            let replacement = self.browser.list_spaces().await?.into_iter()
                .filter(|space| space.conversation_id.as_deref() == Some(&conversation_id))
                .max_by(|a, b| a.updated_at.cmp(&b.updated_at).then(a.space_id.cmp(&b.space_id)));
            // A newer allocation can already have become active while the driver was closing.
            self.store.rebind_after_browser_space_release(
                &conversation_id, space_id, replacement.as_ref().map(|space| space.space_id.as_str()),
            )?;
        }
        Ok(released)
    }

    pub async fn pick_browser_element(&self, space_id: &str) -> AppResult<serde_json::Value> {
        self.browser.pick_element(space_id).await
    }

    pub async fn execute_browser_script(
        &self,
        req: BrowserExecRequest,
        sink: &dyn EventSink,
    ) -> AppResult<BrowserExecResult> {
        let space = self.browser.list_spaces().await?.into_iter()
            .find(|space| space.space_id == req.space_id)
            .ok_or_else(|| AppError::NotFound(format!("Browser space not found: {}", req.space_id)))?;
        let owner = space.conversation_id.as_deref();
        if let Some(requested) = req.conversation_id.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
            if owner != Some(requested) {
                return Err(AppError::InvalidInput("Browser space belongs to a different conversation.".into()));
            }
        }
        let conv_id = match owner { Some(id) => id, None => "" };
        let require_site_access_ask = owner.is_some();
        let (_cancel_tx, mut cancel_rx) = watch::channel(false);

        let outcome = run_guarded_browser_actions(
            self.store.as_ref(),
            self.browser.as_ref(),
            self.approval_gate.as_ref(),
            "manual_browser_exec",
            conv_id,
            "",
            &req.space_id,
            Some(&space.url),
            space.last_snapshot_summary.as_deref(),
            &req.actions,
            req.task_done_cleanup,
            require_site_access_ask,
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
            sink.emit(RunEvent::AskResolved(
                AskResolvedPayload {
                    request_id: request_id.to_string(),
                    approved: eff_approved,
                    note: eff_note,
                },
            ));
        }
        Ok(resolved)
    }

    pub fn list_pending_asks(&self) -> Vec<AskRequest> {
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
        sink.emit(RunEvent::SshStatusUpdated(saved.clone()));
        Ok(saved)
    }

    pub fn delete_ssh_profile(&self, profile_id: &str) -> AppResult<bool> {
        self.ssh.delete_profile(profile_id)
    }

    /// Scans an unknown SSH host's fingerprint and prompts the user via `AskGate(AskKind::TrustHost)`
    /// before appending the verified key to `known_hosts` (S-07).
    pub(crate) async fn try_trust_unknown_ssh_host_with_hooks<FScan, FPersist>(
        &self,
        alias: &str,
        conversation_id: &str,
        sink: &dyn EventSink,
        scan_fn: FScan,
        persist_fn: FPersist,
    ) -> AppResult<bool>
    where
        FScan: std::future::Future<Output = AppResult<drivers::ssh::ScannedHostKey>>,
        FPersist: FnOnce(&HostKeyChallenge) -> AppResult<()>,
    {
        let scanned = scan_fn.await?;
        let challenge = HostKeyChallenge {
            alias: alias.to_string(),
            host: scanned.host,
            port: scanned.port,
            key_type: scanned.key_type,
            fingerprint: scanned.fingerprint,
            known_hosts_line: scanned.known_hosts_line,
        };
        request_trust_host_and_persist(
            &self.approval_gate,
            None,
            conversation_id,
            &challenge,
            None,
            sink,
            persist_fn,
        )
        .await
    }

    async fn try_trust_unknown_ssh_host(
        &self,
        alias: &str,
        conversation_id: &str,
        sink: &dyn EventSink,
    ) -> AppResult<bool> {
        let aliases = self.ssh.list_config_aliases().unwrap_or_else(|_| Vec::new());
        let matched = aliases.into_iter().find(|entry| entry.alias == alias);
        let host = matched
            .as_ref()
            .and_then(|e| e.host_name.clone())
            .filter(|h| !h.trim().is_empty())
            .unwrap_or_else(|| alias.to_string());
        let port = matched.and_then(|e| e.port).unwrap_or(22);
        let known_hosts_path = drivers::ssh::default_known_hosts_path().ok_or_else(|| {
            AppError::InvalidInput(
                "Could not resolve ~/.ssh/known_hosts path for host key trust".to_string(),
            )
        })?;
        self.try_trust_unknown_ssh_host_with_hooks(
            alias,
            conversation_id,
            sink,
            drivers::ssh::scan_host_key(&host, port),
            |challenge| {
                let entry = drivers::ssh::ScannedHostKey {
                    host: challenge.host.clone(),
                    port: challenge.port,
                    key_type: challenge.key_type.clone(),
                    fingerprint: challenge.fingerprint.clone(),
                    known_hosts_line: challenge.known_hosts_line.clone(),
                };
                drivers::ssh::append_trusted_host_key(&known_hosts_path, &entry)
            },
        )
        .await
    }

    pub async fn connect_ssh_profile(
        &self,
        profile_id: &str,
        read_only_mode: bool,
        sink: &dyn EventSink,
    ) -> AppResult<SshHostSummary> {
        let first_attempt = self.ssh.connect_profile(profile_id, read_only_mode).await;
        let final_attempt = match first_attempt {
            Ok(profile) => Ok(profile),
            Err(err) if drivers::ssh::is_unknown_host_key_error(&err.to_string()) => {
                let profile = self.ssh.get_profile(profile_id).await?;
                match self
                    .try_trust_unknown_ssh_host(&profile.alias, "", sink)
                    .await
                {
                    Ok(true) => self.ssh.connect_profile(profile_id, read_only_mode).await,
                    Ok(false) => Err(AppError::Cancelled(
                        "SSH host key verification cancelled".to_string(),
                    )),
                    Err(trust_err) => Err(trust_err),
                }
            }
            Err(err) => Err(err),
        };
        match final_attempt {
            Ok(profile) => {
                sink.emit(RunEvent::SshStatusUpdated(profile.clone()));
                Ok(profile)
            }
            Err(err) => {
                if let Ok(mut updated) = self.ssh.get_profile(profile_id).await {
                    updated.last_error = Some(err.to_string());
                    sink.emit(RunEvent::SshStatusUpdated(updated));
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
        sink.emit(RunEvent::SshStatusUpdated(profile.clone()));
        Ok(profile)
    }

    pub async fn add_ssh_port_forward(
        &self,
        profile_id: &str,
        local_port: u16,
        remote_port: u16,
        sink: &dyn EventSink,
    ) -> AppResult<SshHostSummary> {
        let profile = self
            .ssh
            .add_port_forward(profile_id, local_port, remote_port)
            .await?;
        sink.emit(RunEvent::SshStatusUpdated(profile.clone()));
        Ok(profile)
    }

    pub async fn cancel_ssh_port_forward(
        &self,
        profile_id: &str,
        local_port: u16,
        remote_port: u16,
        sink: &dyn EventSink,
    ) -> AppResult<SshHostSummary> {
        let profile = self
            .ssh
            .cancel_port_forward(profile_id, local_port, remote_port)
            .await?;
        sink.emit(RunEvent::SshStatusUpdated(profile.clone()));
        Ok(profile)
    }

    pub async fn execute_ssh_command(
        &self,
        req: SshExecRequest,
        sink: &dyn EventSink,
    ) -> AppResult<SshExecResult> {
        let profile = self.ssh.get_profile(&req.profile_id).await?;
        let conv_id = match req.conversation_id.as_deref() {
            Some(id) => id.to_string(),
            None => String::new(),
        };

        if let Some(finding) =
            assess_ssh_command(&profile.alias, &req.command, profile.read_only_mode)
        {
            if finding.denied_by_policy {
                return Err(AppError::ApprovalRejected(finding.summary));
            }
            let approval = finding.into_approval_request(conv_id.clone(), None);
            match self
                .approval_gate
                .ask_and_wait(None, approval, None, sink)
                .await
            {
                AskOutcome::Approved { .. } => {}
                AskOutcome::Denied { error, .. } => return Err(error),
                AskOutcome::Cancelled => {
                    return Err(AppError::Cancelled(
                        "SSH command confirmation cancelled".to_string(),
                    ));
                }
            }
        }

        let (ssh_task_id, cancel_rx) = self.track_ssh_start(
            &req.profile_id,
            &profile.alias,
            &req.command,
            req.conversation_id.clone(),
            sink,
        );
        let exec_res = self
            .ssh
            .execute_command_for_conversation(
                req.conversation_id.as_deref(),
                &req.profile_id,
                &req.command,
                DEFAULT_STORED_OUTPUT_INLINE_CHARS,
                Some(cancel_rx.clone()),
            )
            .await;

        let final_res = match exec_res {
            Ok(res) => Ok(res),
            Err(err) if drivers::ssh::is_unknown_host_key_error(&err.to_string()) => {
                match self
                    .try_trust_unknown_ssh_host(&profile.alias, &conv_id, sink)
                    .await
                {
                    Ok(true) => {
                        self.ssh
                            .execute_command_for_conversation(
                                req.conversation_id.as_deref(),
                                &req.profile_id,
                                &req.command,
                                DEFAULT_STORED_OUTPUT_INLINE_CHARS,
                                Some(cancel_rx),
                            )
                            .await
                    }
                    Ok(false) => Err(AppError::Cancelled(
                        "SSH host key verification cancelled".to_string(),
                    )),
                    Err(trust_err) => Err(trust_err),
                }
            }
            Err(err) => Err(err),
        };
        self.track_ssh_finish(&ssh_task_id, &final_res, sink);
        final_res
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

    /// Unified command dispatch entrypoint shared by `desktop` and `server` shells (M12 #4).
    pub async fn dispatch(
        &self,
        cmd: Command,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<Value> {
        crate::command_registry::dispatch_command(self, cmd, sink).await
    }

    /// JSON-envelope command dispatch entrypoint used by the HTTP shell (`crates/server`).
    pub async fn dispatch_raw(
        &self,
        payload: Value,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<Value> {
        crate::command_registry::dispatch_raw_command(self, payload, sink).await
    }
}
