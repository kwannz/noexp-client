use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use chrono::Utc;
use tokio::sync::{watch, Mutex};

use crate::ego::ego_lite::EgoLiteDriver;
use crate::ego::script::{
    build_close_page_script, build_compound_script_for_page, build_hand_off_script,
    build_list_profiles_script, build_new_page_script, build_take_over_script,
    clean_and_truncate_snapshot, last_requested_snapshot_limit, parse_ego_script_output,
    parse_sentinel_json, summarize_snapshot, EgoClosePageOutput, EgoHandOffOutput,
    EgoNewPageOutput, EgoProfilesOutput, EgoTakeOverOutput, DEFAULT_SUMMARY_CHARS,
    TAB_URL_STEP_LOG_PREFIX,
};
use crate::ego::BrowserDriver;
use kernel::{
    AppError, AppResult, BrowserAction, BrowserControlState, BrowserExecResult, BrowserHandOffInfo,
    BrowserProfileInfo, BrowserSpaceState, BrowserSpaceStatus, ErrorClass,
};

#[async_trait]
impl BrowserDriver for EgoLiteDriver {
    async fn allocate_space(
        &self,
        conversation_id: Option<String>,
    ) -> Result<BrowserSpaceState, AppError> {
        self.allocate_space_with_profile(conversation_id, None)
            .await
    }

    async fn allocate_space_with_profile(
        &self,
        conversation_id: Option<String>,
        profile_id: Option<String>,
    ) -> Result<BrowserSpaceState, AppError> {
        EgoLiteDriver::allocate_space_with_profile(self, conversation_id, profile_id).await
    }

    async fn is_available(&self) -> bool {
        // Capability discovery runs on every model turn: no service process or version cache.
        // Actual service readiness belongs to health_check and the requested browser action.
        self.resolve_binary_path().is_ok()
    }

    async fn release_space(&self, space_id: &str) -> Result<bool, AppError> {
        let removed = {
            let mut guard = self.spaces.write().await;
            guard.remove(space_id)
        };

        let Some(space) = removed else {
            return Ok(false);
        };

        for (label, cancel_tx) in space.active_cancel_txs {
            if let Err(err) = cancel_tx.send(true) {
                tracing::debug!(
                    module = "BRW",
                    space_id = %space_id,
                    page_label = %label,
                    error = %err,
                    "Active cancel receiver already dropped during release_space"
                );
            }
        }

        if space.created_by_noexp {
            if let Some(ego_id) = space.ego_task_space_id {
                self.cleanup.untrack(ego_id);
                if let Err(err) = self.finish_ego_space_best_effort(ego_id).await {
                    tracing::warn!(
                        code = "BRW-010",
                        ego_id,
                        space_id = %space_id,
                        error = %err,
                        "Best-effort cleanup of released ego space failed"
                    );
                }
            }
        }

        Ok(true)
    }

    async fn list_spaces(&self) -> Result<Vec<BrowserSpaceState>, AppError> {
        self.reclaim_stale_spaces().await;
        let guard = self.spaces.read().await;
        let mut list: Vec<BrowserSpaceState> =
            guard.values().map(|space| space.state.clone()).collect();
        list.sort_by(|a, b| {
            a.updated_at
                .cmp(&b.updated_at)
                .then(a.space_id.cmp(&b.space_id))
        });
        Ok(list)
    }

    async fn set_space_status(
        &self,
        space_id: &str,
        status: BrowserSpaceStatus,
    ) -> Result<(), AppError> {
        let mut guard = self.spaces.write().await;
        let space = guard
            .get_mut(space_id)
            .ok_or_else(|| AppError::NotFound(format!("Browser space {space_id} not found")))?;
        space.state.status = status;
        space.state.updated_at = Utc::now().to_rfc3339();
        space.last_activity = Instant::now();
        Ok(())
    }

    async fn list_profiles(&self) -> AppResult<Vec<BrowserProfileInfo>> {
        let script = build_list_profiles_script();
        let run_out = self.run_node_script(&script, None, None).await?;
        let parsed: EgoProfilesOutput = parse_sentinel_json(&run_out.result_stream)?;
        Ok(parsed.profiles)
    }

    async fn hand_off_space(&self, space_id: &str, reason: &str) -> AppResult<BrowserHandOffInfo> {
        let (ego_id_opt, current_url) = {
            let guard = self.spaces.read().await;
            let space = guard
                .get(space_id)
                .ok_or_else(|| AppError::NotFound(format!("Browser space {space_id} not found")))?;
            (space.ego_task_space_id, space.state.url.clone())
        };

        let final_url = if let Some(ego_id) = ego_id_opt {
            let script = build_hand_off_script(ego_id);
            let run_out = self.run_node_script(&script, None, None).await?;
            let parsed: EgoHandOffOutput = parse_sentinel_json(&run_out.result_stream)?;
            if parsed.url.trim().is_empty() {
                current_url
            } else {
                parsed.url
            }
        } else {
            current_url
        };

        {
            let mut guard = self.spaces.write().await;
            if let Some(space) = guard.get_mut(space_id) {
                space.control_state = BrowserControlState::HandedOff;
                space.state.status = BrowserSpaceStatus::AwaitingApproval;
                if !final_url.is_empty() {
                    space.state.url = final_url.clone();
                }
                space.state.updated_at = Utc::now().to_rfc3339();
                space.last_activity = Instant::now();
            }
        }

        let instructions = format!(
            "Control of the browser TaskSpace has been handed off to you ({reason}). Complete the step in ego lite, then reply to continue."
        );
        Ok(BrowserHandOffInfo {
            space_id: space_id.to_string(),
            reason: reason.to_string(),
            url: final_url,
            instructions,
        })
    }

    async fn take_over_space(&self, space_id: &str) -> AppResult<BrowserSpaceState> {
        let ego_id_opt = {
            let guard = self.spaces.read().await;
            let space = guard
                .get(space_id)
                .ok_or_else(|| AppError::NotFound(format!("Browser space {space_id} not found")))?;
            space.ego_task_space_id
        };

        let updated_meta = if let Some(ego_id) = ego_id_opt {
            let script = build_take_over_script(ego_id);
            let run_out = self.run_node_script(&script, None, None).await?;
            let parsed: EgoTakeOverOutput = parse_sentinel_json(&run_out.result_stream)?;
            Some((parsed.url, parsed.title))
        } else {
            None
        };

        let mut guard = self.spaces.write().await;
        let space = guard
            .get_mut(space_id)
            .ok_or_else(|| AppError::NotFound(format!("Browser space {space_id} not found")))?;
        space.control_state = BrowserControlState::Agent;
        space.state.status = BrowserSpaceStatus::Idle;
        if let Some((url, title)) = updated_meta {
            if !url.trim().is_empty() {
                space.state.url = url;
            }
            if !title.trim().is_empty() {
                space.state.title = title;
            }
        }
        space.state.updated_at = Utc::now().to_rfc3339();
        space.last_activity = Instant::now();
        Ok(space.state.clone())
    }

    async fn pick_element(&self, space_id: &str) -> AppResult<serde_json::Value> {
        let (ego_id_opt, page_label, page_lock) = {
            let mut guard = self.spaces.write().await;
            let space = guard
                .get_mut(space_id)
                .ok_or_else(|| AppError::NotFound(format!("Browser space {space_id} not found")))?;
            let label = if space.page_label.trim().is_empty() {
                "p1".to_string()
            } else {
                space.page_label.clone()
            };
            let lock = Arc::clone(
                space
                    .page_locks
                    .entry(label.clone())
                    .or_insert_with(|| Arc::new(Mutex::new(()))),
            );
            (space.ego_task_space_id, label, lock)
        };
        let Some(ego_id) = ego_id_opt else {
            return Err(AppError::Browser(
                "Browser space has no open page yet; navigate to a URL first before picking an element."
                    .to_string(),
            ));
        };

        let _page_guard = page_lock.lock().await;
        let shot_path =
            std::env::temp_dir().join(format!("noexp-pick-{}.png", uuid::Uuid::new_v4()));
        struct TempShotGuard(std::path::PathBuf);
        impl Drop for TempShotGuard {
            fn drop(&mut self) {
                if self.0.exists() {
                    if let Err(err) = std::fs::remove_file(&self.0) {
                        tracing::debug!(
                            module = "BRW",
                            error = %err,
                            "Failed cleaning up temporary element picker screenshot"
                        );
                    }
                }
            }
        }
        let _shot_cleanup = TempShotGuard(shot_path.clone());

        let (cancel_tx, cancel_rx) = watch::channel(false);
        {
            let mut guard = self.spaces.write().await;
            if let Some(space) = guard.get_mut(space_id) {
                space
                    .active_cancel_txs
                    .insert("picker".to_string(), cancel_tx);
            }
        }
        let script = crate::ego::picker::build_pick_element_script(ego_id, &page_label, &shot_path);
        let run_res = self.run_node_script(&script, Some(cancel_rx), None).await;
        {
            let mut guard = self.spaces.write().await;
            if let Some(space) = guard.get_mut(space_id) {
                space.active_cancel_txs.remove("picker");
                space.last_activity = Instant::now();
            }
        }
        let run_out = run_res?;
        crate::ego::picker::parse_picked_element_output(&run_out.result_stream)
    }

    async fn cancel_active(&self, space_id: &str) -> AppResult<bool> {
        let senders: Vec<(String, watch::Sender<bool>)> = {
            let guard = self.spaces.read().await;
            match guard.get(space_id) {
                Some(space) => space
                    .active_cancel_txs
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
                None => Vec::new(),
            }
        };
        let mut any = false;
        for (label, tx) in senders {
            match tx.send(true) {
                Ok(()) => any = true,
                Err(err) => {
                    tracing::debug!(
                        module = "BRW",
                        space_id = %space_id,
                        page_label = %label,
                        error = %err,
                        "Browser cancel channel already closed"
                    );
                }
            }
        }
        Ok(any)
    }

    async fn allocate_page(&self, space_id: &str) -> AppResult<String> {
        let (page_sem, init_lock) = {
            let guard = self.spaces.read().await;
            let space = guard
                .get(space_id)
                .ok_or_else(|| AppError::NotFound(format!("Browser space {space_id} not found")))?;
            if space.state.status == BrowserSpaceStatus::Closed {
                return Err(AppError::Browser(format!(
                    "Browser space {space_id} is closed"
                )));
            }
            if space.control_state == BrowserControlState::HandedOff {
                return Err(AppError::coded(
                    "BRW-031",
                    ErrorClass::UserFixable,
                    "Cannot allocate a page while this browser TaskSpace is handed off to the user.",
                ));
            }
            (
                Arc::clone(&space.page_sem),
                Arc::clone(&space.space_init_lock),
            )
        };

        // Respect ego-lite's page cap via queuing on `page_sem` (M14).
        let permit = page_sem.acquire_owned().await.map_err(|_| {
            AppError::Browser(format!("Browser space {space_id} page semaphore closed"))
        })?;

        // Serialize space creation / newPage creation briefly so ego_task_space_id is initialized once.
        let _init_guard = init_lock.lock().await;
        let (target_space_id, space_name, profile_id) = {
            let guard = self.spaces.read().await;
            let space = guard
                .get(space_id)
                .ok_or_else(|| AppError::NotFound(format!("Browser space {space_id} not found")))?;
            (
                space.ego_task_space_id,
                space.ego_space_name.clone(),
                space.profile_id.clone(),
            )
        };

        let script = build_new_page_script(target_space_id, &space_name, profile_id.as_deref())?;
        let run_out = self.run_node_script(&script, None, None).await?;
        let parsed: EgoNewPageOutput = parse_sentinel_json(&run_out.result_stream)?;
        let label = parsed.page_label.trim().to_string();
        if label.is_empty() {
            return Err(AppError::Browser(
                "ego-browser newPage() returned an empty page label".to_string(),
            ));
        }

        let mut guard = self.spaces.write().await;
        let space = guard
            .get_mut(space_id)
            .ok_or_else(|| AppError::NotFound(format!("Browser space {space_id} not found")))?;
        if let Some(ego_id) = parsed.task_space_id {
            space.ego_task_space_id = Some(ego_id);
            if space.created_by_noexp {
                self.cleanup.track(ego_id);
            }
        }
        space.allocated_pages.insert(label.clone(), permit);
        space
            .page_locks
            .entry(label.clone())
            .or_insert_with(|| Arc::new(Mutex::new(())));
        space.last_activity = Instant::now();
        Ok(label)
    }

    async fn close_page(&self, space_id: &str, page_label: &str) -> AppResult<bool> {
        let clean_label = page_label.trim();
        if clean_label.is_empty() {
            return Ok(false);
        }
        let (ego_id_opt, page_lock) = {
            let guard = self.spaces.read().await;
            let Some(space) = guard.get(space_id) else {
                return Ok(false);
            };
            (
                space.ego_task_space_id,
                space.page_locks.get(clean_label).cloned(),
            )
        };
        let _page_guard = match page_lock {
            Some(lock) => Some(lock.lock_owned().await),
            None => None,
        };

        let closed_in_ego = if let Some(ego_id) = ego_id_opt {
            let script = build_close_page_script(ego_id, clean_label)?;
            match self.run_node_script(&script, None, None).await {
                Ok(out) => match parse_sentinel_json::<EgoClosePageOutput>(&out.result_stream) {
                    Ok(parsed) => parsed.closed,
                    Err(err) => {
                        tracing::warn!(
                            module = "BRW",
                            code = "BRW-042",
                            space_id = %space_id,
                            page_label = %clean_label,
                            error = %err,
                            "Failed to parse close_page response from ego-browser"
                        );
                        false
                    }
                },
                Err(err) => {
                    tracing::warn!(
                        module = "BRW",
                        code = "BRW-042",
                        space_id = %space_id,
                        page_label = %clean_label,
                        error = %err,
                        "ego-browser close_page script failed"
                    );
                    false
                }
            }
        } else {
            false
        };

        let removed_local = {
            let mut guard = self.spaces.write().await;
            if let Some(space) = guard.get_mut(space_id) {
                space.active_cancel_txs.remove(clean_label);
                space.pages_needing_state_probe.remove(clean_label);
                space.page_locks.remove(clean_label);
                space.last_activity = Instant::now();
                // Dropping the stored OwnedSemaphorePermit wakes the next queued allocate_page immediately.
                space.allocated_pages.remove(clean_label).is_some()
            } else {
                false
            }
        };

        Ok(closed_in_ego || removed_local)
    }

    async fn health_check(&self) -> Result<String, AppError> {
        EgoLiteDriver::health_check(self).await
    }

    async fn execute_compound_actions(
        &self,
        space_id: &str,
        actions: &[BrowserAction],
        task_done_cleanup: bool,
    ) -> Result<BrowserExecResult, AppError> {
        self.execute_compound_actions_on_page(
            space_id,
            None,
            actions,
            task_done_cleanup,
            self.config.capture_screenshot,
        )
        .await
    }

    async fn execute_compound_actions_on_page(
        &self,
        space_id: &str,
        page_label_override: Option<&str>,
        actions: &[BrowserAction],
        task_done_cleanup: bool,
        capture_screenshot: bool,
    ) -> Result<BrowserExecResult, AppError> {
        if actions.is_empty() {
            return Err(AppError::InvalidInput(
                "Browser action list cannot be empty".to_string(),
            ));
        }

        let (effective_label, page_lock) = {
            let mut guard = self.spaces.write().await;
            let space = guard
                .get_mut(space_id)
                .ok_or_else(|| AppError::NotFound(format!("Browser space {space_id} not found")))?;
            if space.state.status == BrowserSpaceStatus::Closed {
                return Err(AppError::Browser(format!(
                    "Browser space {space_id} is closed"
                )));
            }
            if space.control_state == BrowserControlState::HandedOff {
                return Err(AppError::coded(
                    "BRW-031",
                    ErrorClass::UserFixable,
                    "This browser TaskSpace is currently handed off to the user in ego lite. Wait for the user to finish and call take_over_space on the next turn before running further actions.",
                ));
            }
            let eff = match page_label_override.map(str::trim).filter(|s| !s.is_empty()) {
                Some(label) => label.to_string(),
                None => space.page_label.clone(),
            };
            let lock = Arc::clone(
                space
                    .page_locks
                    .entry(eff.clone())
                    .or_insert_with(|| Arc::new(Mutex::new(()))),
            );
            (eff, lock)
        };

        // Per-page execution lock: distinct pages in the SAME space run truly concurrently (M14).
        let _page_guard = page_lock.lock().await;

        let (cancel_tx, cancel_rx) = watch::channel(false);
        let (target_space_id, space_name, profile_id, page_label, probe_state_first) = {
            let mut guard = self.spaces.write().await;
            let space = guard
                .get_mut(space_id)
                .ok_or_else(|| AppError::NotFound(format!("Browser space {space_id} not found")))?;
            if space.control_state == BrowserControlState::HandedOff {
                return Err(AppError::coded(
                    "BRW-031",
                    ErrorClass::UserFixable,
                    "This browser TaskSpace is currently handed off to the user in ego lite. Wait for the user to finish and call take_over_space on the next turn before running further actions.",
                ));
            }
            space.state.status = BrowserSpaceStatus::Busy;
            space.state.updated_at = Utc::now().to_rfc3339();
            space.last_activity = Instant::now();
            space
                .active_cancel_txs
                .insert(effective_label.clone(), cancel_tx);
            let probe_first = space.pages_needing_state_probe.contains(&effective_label);
            (
                space.ego_task_space_id,
                space.ego_space_name.clone(),
                space.profile_id.clone(),
                effective_label.clone(),
                probe_first,
            )
        };

        let script = build_compound_script_for_page(
            target_space_id,
            &space_name,
            profile_id.as_deref(),
            &page_label,
            actions,
            capture_screenshot,
            probe_state_first,
            self.config.timeout_ms,
        )?;

        let run_outcome = self.run_node_script(&script, Some(cancel_rx), None).await;
        let (parsed, notices) = match run_outcome {
            Ok(out) => match parse_ego_script_output(&out.result_stream) {
                Ok(parsed) => (parsed, out.notices),
                Err(err) => {
                    let mut guard = self.spaces.write().await;
                    if let Some(space) = guard.get_mut(space_id) {
                        space.active_cancel_txs.remove(&page_label);
                        if space.active_cancel_txs.is_empty()
                            && space.state.status == BrowserSpaceStatus::Busy
                        {
                            space.state.status = BrowserSpaceStatus::Idle;
                        }
                        space.state.updated_at = Utc::now().to_rfc3339();
                        space.last_activity = Instant::now();
                    }
                    return Err(err);
                }
            },
            Err(err) => {
                // Restore Idle status & clear active cancel handle on failure/cancellation
                // WITHOUT calling `finish()` (Section 6.7 / M14).
                // On timeout, mark page so the very next call reads page state first (M14).
                let timed_out = matches!(&err, AppError::Browser(msg) if msg.contains("timed out"));
                let mut guard = self.spaces.write().await;
                if let Some(space) = guard.get_mut(space_id) {
                    space.active_cancel_txs.remove(&page_label);
                    if timed_out {
                        space.pages_needing_state_probe.insert(page_label.clone());
                    }
                    if space.active_cancel_txs.is_empty()
                        && space.state.status == BrowserSpaceStatus::Busy
                    {
                        space.state.status = BrowserSpaceStatus::Idle;
                    }
                    space.state.updated_at = Utc::now().to_rfc3339();
                    space.last_activity = Instant::now();
                }
                return Err(err);
            }
        };

        // Section 6.7: User proactively took over the TaskSpace -> stop and inform user, NEVER retry.
        if parsed.user_took_over || parsed.ownership.as_deref() == Some("user") {
            let mut guard = self.spaces.write().await;
            if let Some(space) = guard.get_mut(space_id) {
                space.active_cancel_txs.remove(&page_label);
                space.pages_needing_state_probe.remove(&page_label);
                space.control_state = BrowserControlState::User;
                space.state.status = BrowserSpaceStatus::Idle;
                space.state.updated_at = Utc::now().to_rfc3339();
                space.last_activity = Instant::now();
            }
            return Err(AppError::coded(
                "BRW-030",
                ErrorClass::UserFixable,
                "You took over this browser TaskSpace in ego lite. Automation has stopped without retrying; reply when you want noexp to continue.",
            ));
        }

        // Section 6.7 / R-09: TaskSpace is still delegated to user -> never silently reclaim it.
        if parsed.ownership.as_deref() == Some("agentDelegatedToUser") {
            let mut guard = self.spaces.write().await;
            if let Some(space) = guard.get_mut(space_id) {
                space.active_cancel_txs.remove(&page_label);
                space.pages_needing_state_probe.remove(&page_label);
                space.control_state = BrowserControlState::HandedOff;
                space.state.status = BrowserSpaceStatus::AwaitingApproval;
                space.state.updated_at = Utc::now().to_rfc3339();
                space.last_activity = Instant::now();
            }
            return Err(AppError::coded(
                "BRW-031",
                ErrorClass::UserFixable,
                "This browser TaskSpace is currently handed off to the user in ego lite. Wait for the user to finish and call take_over_space on the next turn before running further actions.",
            ));
        }

        let max_chars = match parsed
            .requested_max_chars
            .or_else(|| last_requested_snapshot_limit(actions))
        {
            Some(v) => v.max(64),
            None => self.config.default_max_snapshot_chars.max(64),
        };

        let combined_snapshot = clean_and_truncate_snapshot(&parsed.snapshot, max_chars);

        let mut step_logs = parsed.step_logs;
        for tab_url in &parsed.tab_urls {
            step_logs.push(format!("{TAB_URL_STEP_LOG_PREFIX}{tab_url}"));
        }
        for notice in &notices {
            step_logs.push(format!("notice: {notice}"));
        }
        if task_done_cleanup {
            step_logs.push("cleanup: burn-after-reading snapshot state cleared".to_string());
        }

        let latest_notice = notices.last().cloned();
        {
            let mut guard = self.spaces.write().await;
            if let Some(space) = guard.get_mut(space_id) {
                space.active_cancel_txs.remove(&page_label);
                space.pages_needing_state_probe.remove(&page_label);
                if let Some(ego_id) = parsed.task_space_id {
                    space.ego_task_space_id = Some(ego_id);
                    if space.created_by_noexp {
                        self.cleanup.track(ego_id);
                    }
                }
                if page_label_override.is_none() {
                    if let Some(label) = parsed.page_label {
                        if !label.is_empty() {
                            space.page_label = label;
                        }
                    }
                }
                space.control_state = BrowserControlState::Agent;
                space.state.url = parsed.url.clone();
                space.state.title = parsed.title.clone();
                if space.active_cancel_txs.is_empty() {
                    space.state.status = BrowserSpaceStatus::Idle;
                }
                if latest_notice.is_some() {
                    space.state.notice = latest_notice;
                }
                space.state.updated_at = Utc::now().to_rfc3339();
                space.last_activity = Instant::now();

                if task_done_cleanup {
                    space.state.last_snapshot_summary = None;
                    space.state.screenshot_base64 = None;
                } else {
                    space.state.last_snapshot_summary = Some(summarize_snapshot(
                        &combined_snapshot,
                        DEFAULT_SUMMARY_CHARS,
                    ));
                    space.state.screenshot_base64 = parsed.screenshot_base64.clone();
                }
            }
        }

        Ok(BrowserExecResult {
            space_id: space_id.to_string(),
            url: parsed.url,
            title: parsed.title,
            semantic_snapshot: combined_snapshot,
            screenshot_base64: parsed.screenshot_base64,
            cleaned_up: task_done_cleanup,
            step_logs,
        })
    }
}
