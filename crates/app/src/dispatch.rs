use std::sync::Arc;

use serde_json::Value;
use tokio::sync::watch;

use core::tools::browser_ssh::review::{run_guarded_browser_actions, BrowserGuardOutcome};
use core::{
    assess_ssh_command, enhance_prompt_via_gateway, request_trust_host_and_persist, AskOutcome,
    HostKeyChallenge,
};
use kernel::{
    AppError, AppResult, ApprovalDecision, ApprovalRequest, BrowserExecRequest, BrowserExecResult,
    BrowserSpaceState, ClientLogEntry, Command, CompactionSegment, Conversation,
    ConversationTreeView, EventSink, GlobalConfig, HarnessEvent, HitlApprovalResolvedPayload,
    MemoryStore, ModelSpec, OffloadedRef, PromptEnhanceResult, RetryMessageRequest,
    RunStartedResponse, RunTraceEvent, ScenarioPreset, SendMessageRequest, SshConfigAlias,
    SshExecRequest, SshExecResult, SshHostConfig, SshHostSummary, TokenBudget,
    DEFAULT_OFFLOAD_INLINE_CHARS,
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
                sink.emit(HarnessEvent::BrowserSpaceUpdated(space));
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

    pub fn list_models(&self) -> AppResult<Vec<ModelSpec>> {
        Ok(net::default_models())
    }

    pub async fn sync_gateway_models(&self) -> AppResult<Vec<ModelSpec>> {
        let config = self.store.get_config()?;
        core::guard::site_policy::validate_outbound_url(
            &config.gateway_base_url,
            Some(&config.gateway_base_url),
            "NET-040",
            "NET-041",
        )?;
        self.model_client.sync_gateway_models(&config).await
    }

    /// Side-effect-free gateway connectivity check (S-04 / D8a):
    /// tests the supplied draft URL/key without mutating SQLite or keychain secrets.
    /// Enforces outbound SSRF address policy: loopback/private/link-local targets are rejected
    /// unless their `(scheme, host, port)` matches the saved gateway URL.
    /// When the draft leaves `api_key` empty and `has_api_key` is true, reuses the stored secret.
    pub async fn test_gateway_connection(&self, draft: &GlobalConfig) -> AppResult<Vec<ModelSpec>> {
        let stored = self.store.get_config()?;
        core::guard::site_policy::validate_outbound_url(
            &draft.gateway_base_url,
            Some(&stored.gateway_base_url),
            "NET-040",
            "NET-041",
        )?;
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
                        code = "BRW-038",
                        conversation_id = %conversation_id,
                        space_id = %space.space_id,
                        error = %err,
                        "Failed to release conversation browser space on conversation delete"
                    );
                }
            }
        }
        self.approval_gate.clear_session_prefixes(conversation_id);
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
    ) -> AppResult<PromptEnhanceResult> {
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
        if let Some(ref cid) = conversation_id {
            if let Some(ref pid) = clean_profile {
                let _updated = self
                    .store
                    .update_conversation_browser_state(cid, Some(Some(pid.as_str())), None)?;
            }
        }
        let space = self
            .browser
            .allocate_space_with_profile(conversation_id, clean_profile)
            .await?;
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
        let (current_url, current_snapshot) = match self.browser.list_spaces().await {
            Ok(spaces) => spaces
                .into_iter()
                .find(|s| s.space_id == req.space_id)
                .map(|s| (Some(s.url), s.last_snapshot_summary))
                .unwrap_or((None, None)),
            Err(err) => {
                tracing::warn!(
                    code = "BRW-012",
                    space_id = %req.space_id,
                    error = %err,
                    "Failed to read current browser space snapshot before manual execution"
                );
                (None, None)
            }
        };

        let clean_conv = req
            .conversation_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let conv_id = clean_conv.unwrap_or("");
        let require_site_access_ask = clean_conv.is_some();
        let (_cancel_tx, mut cancel_rx) = watch::channel(false);

        let outcome = run_guarded_browser_actions(
            self.store.as_ref(),
            self.browser.as_ref(),
            self.approval_gate.as_ref(),
            "manual_browser_exec",
            conv_id,
            "",
            &req.space_id,
            current_url.as_deref(),
            current_snapshot.as_deref(),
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
        self.resolve_approval_with_decision(request_id, approved, note, None, sink)
    }

    pub fn resolve_approval_with_decision(
        &self,
        request_id: &str,
        approved: bool,
        note: Option<String>,
        decision: Option<ApprovalDecision>,
        sink: &dyn EventSink,
    ) -> AppResult<bool> {
        let effective_decision = match decision {
            Some(d) => d,
            None if approved => ApprovalDecision::ApproveOnce,
            None => ApprovalDecision::Deny { note: note.clone() },
        };
        let (eff_approved, eff_note) = match &effective_decision {
            ApprovalDecision::ApproveOnce
            | ApprovalDecision::ApproveForRun
            | ApprovalDecision::AllowSessionPrefix { .. } => (true, note),
            ApprovalDecision::Deny { note: deny_note } => (false, deny_note.clone().or(note)),
        };
        let resolved = self
            .approval_gate
            .resolve_with_decision(request_id, effective_decision)?;
        if resolved {
            sink.emit(HarnessEvent::ApprovalResolved(
                HitlApprovalResolvedPayload {
                    request_id: request_id.to_string(),
                    approved: eff_approved,
                    note: eff_note,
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
                DEFAULT_OFFLOAD_INLINE_CHARS,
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
                                DEFAULT_OFFLOAD_INLINE_CHARS,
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
                serde_json::to_value(self.compact_conversation(&conversation_id).await?)?
            }
            Command::DeleteConversation { conversation_id } => {
                serde_json::to_value(self.delete_conversation(&conversation_id).await?)?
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
            Command::AllocateBrowserSpace {
                conversation_id,
                profile_id,
            } => serde_json::to_value(
                self.allocate_browser_space_with_profile(conversation_id, profile_id, sink.as_ref())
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
            } => serde_json::to_value(self.resolve_approval_with_decision(
                &request_id,
                approved,
                note,
                decision,
                sink.as_ref(),
            )?)?,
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
            Command::ListPalaces => serde_json::to_value(self.list_palaces()?)?,
            Command::SavePalace { palace } => serde_json::to_value(self.save_palace(&palace)?)?,
            Command::DeletePalace { palace_id } => {
                serde_json::to_value(self.delete_palace(&palace_id)?)?
            }
            Command::MountPalaces {
                conversation_id,
                palace_ids,
            } => serde_json::to_value(self.mount_palaces(&conversation_id, &palace_ids)?)?,
            Command::ListMountedPalaces { conversation_id } => {
                serde_json::to_value(self.list_mounted_palaces(&conversation_id)?)?
            }
            Command::ListMemories {
                palace_id,
                room,
                query,
                limit,
            } => serde_json::to_value(
                self.list_memories(&palace_id, room.as_deref(), query.as_deref(), limit)
                    .await?,
            )?,
            Command::RememberEntry {
                palace_id,
                room,
                content,
                conversation_id,
                message_id,
                source,
            } => serde_json::to_value(
                self.remember_entry(
                    &palace_id,
                    &room,
                    &content,
                    conversation_id,
                    message_id,
                    source,
                    sink.as_ref(),
                )
                .await?,
            )?,
            Command::DeleteMemory {
                palace_id,
                entry_id,
            } => serde_json::to_value(self.delete_memory(&palace_id, &entry_id).await?)?,
            Command::ExportPalace { palace_id } => {
                serde_json::to_value(self.export_palace(&palace_id).await?)?
            }
            Command::ImportPalace { palace_id, entries } => {
                serde_json::to_value(self.import_palace(&palace_id, &entries).await?)?
            }
            Command::RebuildPalaceIndex { palace_id } => {
                serde_json::to_value(self.rebuild_palace_index(&palace_id).await?)?
            }
            Command::ListBrowserProfiles => {
                serde_json::to_value(self.list_browser_profiles().await?)?
            }
            Command::CancelBrowserExec { space_id } => {
                serde_json::to_value(self.cancel_browser_exec(&space_id).await?)?
            }
            Command::ListSitePermissions { conversation_id } => {
                serde_json::to_value(self.list_site_permissions(&conversation_id)?)?
            }
            Command::RevokeSitePermission {
                conversation_id,
                origin,
            } => serde_json::to_value(self.revoke_site_permission(&conversation_id, &origin)?)?,
            Command::ListConversationCapabilities { conversation_id } => {
                serde_json::to_value(self.list_conversation_capabilities(&conversation_id)?)?
            }
            Command::RevokeConversationCapability {
                conversation_id,
                capability,
            } => serde_json::to_value(
                self.revoke_conversation_capability(&conversation_id, capability)?,
            )?,
            other => {
                let other = match self.try_dispatch_monitor(other).await { Ok(res) => return res, Err(c) => c };
                let other = match self.try_dispatch_schedule(other).await { Ok(res) => return res, Err(c) => c };
                let other = match self.try_dispatch_tasks(other).await { Ok(res) => return res, Err(c) => c };
                let other = match self.try_dispatch_workspace(other, Arc::clone(&sink)).await { Ok(res) => return res, Err(c) => c };
                let other = match self.try_dispatch_computer(other, Arc::clone(&sink)).await { Ok(res) => return res, Err(c) => c };
                return self.dispatch_stage7(other).await;
            }
        };
        Ok(val)
    }
}
