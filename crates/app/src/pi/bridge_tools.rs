//! 职责：承载 `PiTurnBridgeContext` 下 7 个第一方桥接工具（记忆写入、浏览器空间、SSH 远程执行、桌面控制与子代理委派）的真实执行逻辑。
//! 边界与依赖：位于 `crates/app/src/pi`，复用 `core::tools`、`core::guard::mode_policy`、`store::SqliteStore` 与宿主注入驱动。
//! 核心不变量/约束：零硬编码工具名字面量（统一从 `bridged_tool_names()` 读取），群聊成员严格隔离私有记忆宫殿，委派权限单向收敛。

use std::path::PathBuf;
use std::sync::Arc;

use core::guard::mode_policy::delegated_permission_mode;
use core::tools::browser_ssh::review::{run_guarded_browser_actions_on_page, BrowserGuardOutcome};
use core::tools::{
    capture_authorized_screenshot, execute_guarded_computer_action,
    list_permitted_computer_windows, snapshot_authorized_window, verify_computer_target_privacy,
    ComputerCallContext,
};
use kernel::{
    AppError, AppResult, BrowserAction, BrowserControlState, BrowserExecResult,
    ComputerActionRequest, ComputerDriver, ComputerScreenshotRequest, ComputerSnapshotRequest,
    EventSink, MemorySource, RunEvent, SshExecRequest,
};
use serde_json::{json, Value};

use super::bridge::{
    bridged_tool_names, DelegateCallSpec, PiTurnBridgeContext, SequencerSinkAdapter,
};

impl PiTurnBridgeContext {
    pub(super) async fn handle_exec_tool(&self, payload: &Value) -> AppResult<Value> {
        let tool_name = payload
            .get("toolName")
            .and_then(Value::as_str)
            .unwrap_or("");
        let params = payload.get("params").cloned().unwrap_or_else(|| json!({}));
        let names = bridged_tool_names();

        if tool_name == names.remember {
            return self.exec_remember(&params).await;
        }
        if tool_name == names.browser {
            return self.exec_browser(&params).await;
        }
        if tool_name == names.ssh {
            return self.exec_ssh(&params).await;
        }
        if tool_name == names.computer_observe {
            return self.exec_computer_observe(&params).await;
        }
        if tool_name == names.computer_act {
            return self.exec_computer_act(&params).await;
        }
        if tool_name == names.computer_screenshot {
            return self.exec_computer_screenshot(&params).await;
        }
        if tool_name == names.delegate {
            return self.exec_delegate(&params).await;
        }

        Err(AppError::InvalidInput(format!(
            "Unsupported bridged tool '{tool_name}'"
        )))
    }

    async fn exec_remember(&self, params: &Value) -> AppResult<Value> {
        let content = params
            .get("content")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::InvalidInput("remember requires non-empty content".into()))?;
        let room = params
            .get("room")
            .and_then(Value::as_str)
            .unwrap_or("general");

        let target_palace = if let Some(ref bot_palace) = self.group_bot_palace_id {
            bot_palace.clone()
        } else if let Some(explicit) = params
            .get("palace")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            explicit.to_string()
        } else {
            let mounts = self
                .store
                .list_conversation_palaces(&self.conversation_id)?;
            mounts.first().map(|m| m.palace_id.clone()).ok_or_else(|| {
                AppError::InvalidInput(
                    "No writable Memory Palace is mounted on this conversation".into(),
                )
            })?
        };

        let sink_adapter = SequencerSinkAdapter(self.sequencer.clone());
        let entry = self
            .memory
            .remember_entry(
                &target_palace,
                room,
                content,
                Some(self.conversation_id.clone()),
                Some(self.sequencer.message_id().to_string()),
                MemorySource::ExplicitModel,
                &sink_adapter,
            )
            .await?;
        let out_json = json!({
            "saved": true,
            "id": entry.id,
            "palace": entry.palace_id,
            "room": entry.room,
        });
        Ok(json!({
            "content": [{ "type": "text", "text": serde_json::to_string(&out_json)? }],
            "details": out_json
        }))
    }

    async fn exec_browser(&self, params: &Value) -> AppResult<Value> {
        let actions: Vec<BrowserAction> =
            serde_json::from_value(params.get("actions").cloned().unwrap_or_else(|| json!([])))
                .map_err(|e| AppError::InvalidInput(format!("Invalid browser actions: {e}")))?;
        let capture_screenshot = params
            .get("capture_screenshot")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let task_done_cleanup = params
            .get("task_done_cleanup")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let finish_space = params
            .get("finish_space")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let page_label = params
            .get("page_id")
            .or_else(|| params.get("page_label"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let conv = self.store.get_conversation(&self.conversation_id)?;
        let requested_space = params
            .get("space_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| conv.browser_space_id.clone());

        let sink_adapter = SequencerSinkAdapter(self.sequencer.clone());
        let space = match requested_space {
            Some(sid) => {
                let spaces = self.browser.list_spaces().await?;
                match spaces.into_iter().find(|s| s.space_id == sid) {
                    Some(found) => {
                        let _updated = self.store.update_conversation_browser_state(
                            &self.conversation_id,
                            None,
                            Some(BrowserControlState::Agent),
                            Some(Some(&found.space_id)),
                        );
                        found
                    }
                    None => {
                        let created = self
                            .browser
                            .allocate_space_with_profile(
                                Some(self.conversation_id.clone()),
                                conv.browser_profile_id.clone(),
                            )
                            .await?;
                        let _updated = self.store.update_conversation_browser_state(
                            &self.conversation_id,
                            None,
                            Some(BrowserControlState::Agent),
                            Some(Some(&created.space_id)),
                        );
                        sink_adapter.emit(RunEvent::BrowserSpaceUpdated(created.clone()));
                        created
                    }
                }
            }
            None => {
                let created = self
                    .browser
                    .allocate_space_with_profile(
                        Some(self.conversation_id.clone()),
                        conv.browser_profile_id.clone(),
                    )
                    .await?;
                if let Err(err) = self.store.update_conversation_browser_state(
                    &self.conversation_id,
                    None,
                    Some(BrowserControlState::Agent),
                    Some(Some(&created.space_id)),
                ) {
                    tracing::warn!(
                        code = "BRW-034",
                        conversation_id = %self.conversation_id,
                        space_id = %created.space_id,
                        error = %err,
                        "Failed to persist browser_space_id during bridged ego_browser_run"
                    );
                }
                sink_adapter.emit(RunEvent::BrowserSpaceUpdated(created.clone()));
                created
            }
        };

        let close_space = finish_space || task_done_cleanup;
        if actions.is_empty() && close_space {
            let _finished = self.browser.finish_space(&space.space_id).await;
            let _cleared = self.store.update_conversation_browser_state(
                &self.conversation_id,
                None,
                Some(BrowserControlState::Idle),
                Some(None),
            );
            let res = BrowserExecResult {
                space_id: space.space_id,
                url: space.url,
                title: "Closed browsing space".to_string(),
                semantic_snapshot: String::new(),
                screenshot_base64: None,
                step_logs: vec!["finished_space".to_string()],
                cleaned_up: true,
            };
            return Ok(json!({
                "content": [{ "type": "text", "text": serde_json::to_string(&res)? }],
                "details": res
            }));
        }

        let want_shot = capture_screenshot
            || actions
                .iter()
                .any(|a| matches!(a, BrowserAction::Screenshot));
        let mut cancel_rx = self.cancel_rx.clone();
        let outcome = run_guarded_browser_actions_on_page(
            self.store.as_ref(),
            self.browser.as_ref(),
            self.approvals.as_ref(),
            self.sequencer.run_id(),
            &self.conversation_id,
            self.sequencer.message_id(),
            &space.space_id,
            page_label,
            Some(&space.url),
            space.last_snapshot_summary.as_deref(),
            &actions,
            task_done_cleanup,
            want_shot,
            true,
            &mut cancel_rx,
            &sink_adapter,
        )
        .await?;

        if close_space {
            if finish_space && !task_done_cleanup {
                let _finished = self.browser.finish_space(&space.space_id).await;
            }
            let _cleared = self.store.update_conversation_browser_state(
                &self.conversation_id,
                None,
                Some(BrowserControlState::Idle),
                Some(None),
            );
        } else if let Ok(spaces) = self.browser.list_spaces().await {
            if let Some(updated) = spaces.into_iter().find(|s| s.space_id == space.space_id) {
                sink_adapter.emit(RunEvent::BrowserSpaceUpdated(updated));
            }
        }

        match outcome {
            BrowserGuardOutcome::Completed(mut res) => {
                let mut content = Vec::new();
                let maybe_img = if want_shot {
                    res.screenshot_base64.take()
                } else {
                    res.screenshot_base64 = None;
                    None
                };
                content.push(json!({
                    "type": "text",
                    "text": serde_json::to_string(&res)?
                }));
                if let Some(b64) = maybe_img.filter(|s| !s.is_empty()) {
                    content.push(json!({
                        "type": "image",
                        "data": b64,
                        "mimeType": "image/png"
                    }));
                }
                Ok(json!({ "content": content, "details": res }))
            }
            BrowserGuardOutcome::HandedOff(info) => {
                let _handed = self.store.update_conversation_browser_state(
                    &self.conversation_id,
                    None,
                    Some(BrowserControlState::HandedOff),
                    Some(Some(&space.space_id)),
                );
                let text = serde_json::to_string(&info)?;
                Ok(json!({
                    "content": [{ "type": "text", "text": text }],
                    "details": info
                }))
            }
            BrowserGuardOutcome::Cancelled(reason) => Err(AppError::Cancelled(
                reason.unwrap_or_else(|| "Browser action cancelled".into()),
            )),
        }
    }

    async fn exec_ssh(&self, params: &Value) -> AppResult<Value> {
        let profile_id = params
            .get("profile_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::InvalidInput("ssh_exec requires profile_id".into()))?
            .to_string();
        let command = params
            .get("command")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::InvalidInput("ssh_exec requires command".into()))?
            .to_string();
        let sink: Arc<dyn EventSink> = Arc::new(SequencerSinkAdapter(self.sequencer.clone()));
        let req = SshExecRequest {
            profile_id,
            command,
            conversation_id: Some(self.conversation_id.clone()),
            exec_id: None,
        };
        if let Some(ref cb) = self.ssh_exec_cb {
            let val = cb(req, sink).await?;
            return Ok(json!({
                "content": [{ "type": "text", "text": serde_json::to_string(&val)? }],
                "details": val
            }));
        }
        let res = self
            .ssh
            .execute_command_for_conversation(
                Some(&self.conversation_id),
                &req.profile_id,
                &req.command,
                kernel::DEFAULT_STORED_OUTPUT_INLINE_CHARS,
                Some(self.cancel_rx.clone()),
            )
            .await?;
        Ok(json!({
            "content": [{ "type": "text", "text": serde_json::to_string(&res)? }],
            "details": res
        }))
    }

    fn require_computer(&self) -> AppResult<&dyn ComputerDriver> {
        self.computer.as_deref().ok_or_else(|| {
            AppError::coded(
                "CMP-044",
                kernel::ErrorClass::UserFixable,
                "Native computer control is only available in the desktop app",
            )
        })
    }

    async fn exec_computer_observe(&self, params: &Value) -> AppResult<Value> {
        let driver = self.require_computer()?;
        let mode_str = params
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("status");
        let perm_mode = self.effective_mode()?;
        let sink_adapter = SequencerSinkAdapter(self.sequencer.clone());
        let mut cancel_rx = self.cancel_rx.clone();

        match mode_str {
            "status" => {
                let status = driver.status().await?;
                Ok(json!({
                    "content": [{ "type": "text", "text": serde_json::to_string(&status)? }],
                    "details": status
                }))
            }
            "windows" => {
                let app = params.get("app").and_then(Value::as_str);
                let title = params.get("window_title").and_then(Value::as_str);
                let wins = list_permitted_computer_windows(driver, app, title).await?;
                Ok(json!({
                    "content": [{ "type": "text", "text": serde_json::to_string(&wins)? }],
                    "details": { "windows": wins }
                }))
            }
            _ => {
                let req: ComputerSnapshotRequest = serde_json::from_value(params.clone())
                    .map_err(|e| AppError::InvalidInput(format!("Invalid snapshot args: {e}")))?;
                let call_ctx = ComputerCallContext {
                    driver,
                    approvals: self.approvals.as_ref(),
                    control: &self.computer_control,
                    store: Some(self.store.as_ref()),
                    run_id: Some(self.sequencer.run_id()),
                    conversation_id: &self.conversation_id,
                    message_id: Some(self.sequencer.message_id()),
                    mode: perm_mode,
                    sink: &sink_adapter,
                };
                let snap = snapshot_authorized_window(&call_ctx, req, Some(&mut cancel_rx))
                    .await?
                    .map_err(|r| {
                        AppError::Cancelled(
                            r.unwrap_or_else(|| "Computer observe cancelled".into()),
                        )
                    })?;
                Ok(json!({
                    "content": [{ "type": "text", "text": serde_json::to_string(&snap)? }],
                    "details": snap
                }))
            }
        }
    }

    async fn exec_computer_act(&self, params: &Value) -> AppResult<Value> {
        let driver = self.require_computer()?;
        let perm_mode = self.effective_mode()?;
        let req: ComputerActionRequest = serde_json::from_value(params.clone())
            .map_err(|e| AppError::InvalidInput(format!("Invalid computer_act args: {e}")))?;
        let sink_adapter = SequencerSinkAdapter(self.sequencer.clone());
        let mut cancel_rx = self.cancel_rx.clone();
        let call_ctx = ComputerCallContext {
            driver,
            approvals: self.approvals.as_ref(),
            control: &self.computer_control,
            store: Some(self.store.as_ref()),
            run_id: Some(self.sequencer.run_id()),
            conversation_id: &self.conversation_id,
            message_id: Some(self.sequencer.message_id()),
            mode: perm_mode,
            sink: &sink_adapter,
        };
        let res = execute_guarded_computer_action(&call_ctx, req, Some(&mut cancel_rx))
            .await?
            .map_err(|r| {
                AppError::Cancelled(r.unwrap_or_else(|| "Computer action cancelled".into()))
            })?;
        Ok(json!({
            "content": [{ "type": "text", "text": serde_json::to_string(&res)? }],
            "details": res
        }))
    }

    async fn exec_computer_screenshot(&self, params: &Value) -> AppResult<Value> {
        let driver = self.require_computer()?;
        let perm_mode = self.effective_mode()?;
        let req: ComputerScreenshotRequest = serde_json::from_value(params.clone())
            .map_err(|e| AppError::InvalidInput(format!("Invalid screenshot args: {e}")))?;
        let mut cancel_rx = self.cancel_rx.clone();
        verify_computer_target_privacy(
            driver,
            req.app.as_deref(),
            req.window_id.as_deref(),
            req.window_title.as_deref(),
            None,
            req.screen.is_some(),
        )
        .await?;
        let sink_adapter = SequencerSinkAdapter(self.sequencer.clone());
        let call_ctx = ComputerCallContext {
            driver,
            approvals: self.approvals.as_ref(),
            control: &self.computer_control,
            store: Some(self.store.as_ref()),
            run_id: Some(self.sequencer.run_id()),
            conversation_id: &self.conversation_id,
            message_id: Some(self.sequencer.message_id()),
            mode: perm_mode,
            sink: &sink_adapter,
        };
        let mut res = capture_authorized_screenshot(&call_ctx, &req, Some(&mut cancel_rx))
            .await?
            .map_err(|r| AppError::Cancelled(r.unwrap_or_else(|| "Screenshot cancelled".into())))?;
        let b64 = std::mem::take(&mut res.base64_png);
        let mut content = vec![json!({
            "type": "text",
            "text": serde_json::to_string(&res)?
        })];
        if !b64.is_empty() {
            content.push(json!({
                "type": "image",
                "data": b64,
                "mimeType": res.mime_type
            }));
        }
        Ok(json!({ "content": content, "details": res }))
    }

    async fn exec_delegate(&self, params: &Value) -> AppResult<Value> {
        let Some(ref cb) = self.delegate_cb else {
            return Err(AppError::InvalidInput(
                "Delegate sub-runner is not available in this context".into(),
            ));
        };
        let task = params
            .get("task")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::InvalidInput("delegate requires non-empty task".into()))?
            .to_string();
        let role = params
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("general")
            .to_string();
        let acceptance_criteria = params
            .get("acceptance_criteria")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let max_tool_steps = params
            .get("max_tool_steps")
            .and_then(Value::as_u64)
            .map(|v| v.clamp(1, 32) as u32);
        let max_duration_secs = params
            .get("max_duration_secs")
            .and_then(Value::as_u64)
            .map(|v| v.clamp(5, 600));

        let parent_mode = self.effective_mode()?;
        let conv = self.store.get_conversation(&self.conversation_id)?;
        let ws_root = conv
            .worktree_path
            .as_deref()
            .or(conv.workspace_root.as_deref())
            .map(PathBuf::from);

        let spec = DelegateCallSpec {
            parent_run_id: self.sequencer.run_id().to_string(),
            conversation_id: self.conversation_id.clone(),
            parent_mode: delegated_permission_mode(parent_mode),
            workspace_cwd: self.workspace_cwd.clone(),
            workspace_root: ws_root,
            model_id: conv.active_model,
            task,
            role,
            acceptance_criteria,
            max_tool_steps,
            max_duration_secs,
        };
        let out = cb(spec).await?;
        Ok(json!({
            "content": [{ "type": "text", "text": serde_json::to_string(&out)? }],
            "details": out
        }))
    }
}
