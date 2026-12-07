//! 职责：提供 `PiRuntime` 会话级扩展操作（历史工具调用查询、运行队列清空恢复、`!cmd`/`!!cmd` 写入上下文、`/export` HTML 导出与技能目录列举）。
//! 边界与依赖：位于 `crates/app/src/pi`，依赖 `store::SqliteStore`、`drivers::pi` 与 `super::{projector, skills_discovery}`，供 `command_registry` 调用。
//! 核心不变量/约束：`/export` 在隔离副本上启动受限 `pi` 绝不与活跃回合争抢 `.lock`；`!!cmd` 强制标记 `muted_from_context = true` 永不进入模型上下文。

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use drivers::pi::{PiProcess, PiSessionTarget};
use kernel::{
    AppError, AppResult, ClearRunQueueResult, EventSink, MessageRole, PersistedToolCall,
    PiDiscoveredSkill, PiExportHtmlResult, PiUserBashResult, QueuedMessageStatus, RunEvent,
    RunItem, Store, TerminalExecResult,
};
use tokio::sync::oneshot;
use uuid::Uuid;

use super::config::{build_launch_spec, pi_provider_key, sync_managed_agent_dir, LaunchSpecParams};
use super::projector::prepare_isolated_branch_pi_session;
use super::runner::resolve_active_workspace_path;
use super::runtime::{lock_std, PiRuntime};
use super::skills_discovery::discover_portable_skills;

fn truncate_utf8_preview(raw: &str, max_bytes: usize) -> String {
    if raw.len() <= max_bytes {
        return raw.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !raw.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n… [truncated {} bytes]", &raw[..end], raw.len() - end)
}

fn sanitize_export_slug(title: &str) -> String {
    let slug: String = title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let collapsed: String = slug
        .split('-')
        .filter(|seg| !seg.is_empty())
        .take(6)
        .collect::<Vec<_>>()
        .join("-");
    if collapsed.is_empty() {
        "session".to_string()
    } else {
        collapsed
    }
}

fn looks_like_tool_error(output: &str) -> bool {
    let trimmed = output.trim_start();
    trimmed.starts_with("Error:")
        || trimmed.starts_with("[GRD-")
        || trimmed.starts_with("[PRM-")
        || trimmed.starts_with("Blocked ")
}

impl PiRuntime {
    /// Loads and pairs persisted `RunItem` tool calls and outputs for all assistant messages in a conversation.
    pub fn list_conversation_tool_calls(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<PersistedToolCall>> {
        let nodes = self.store().get_conversation_nodes(conversation_id)?;
        let assistant_ids: Vec<&str> = nodes
            .iter()
            .filter(|n| n.role == MessageRole::Assistant)
            .map(|n| n.id.as_str())
            .collect();
        if assistant_ids.is_empty() {
            return Ok(Vec::new());
        }
        let items_by_msg = (self.store().as_ref() as &dyn Store).run_items(&assistant_ids)?;
        let mut out = Vec::new();
        for msg_id in assistant_ids {
            let Some(records) = items_by_msg.get(msg_id) else {
                continue;
            };
            let mut call_index: HashMap<String, usize> = HashMap::new();
            for rec in records {
                match &rec.item {
                    RunItem::FunctionCall {
                        call_id,
                        name,
                        arguments,
                    } => {
                        let idx = out.len();
                        call_index.insert(call_id.clone(), idx);
                        out.push(PersistedToolCall {
                            call_id: call_id.clone(),
                            message_id: msg_id.to_string(),
                            turn: rec.turn,
                            tool_name: name.clone(),
                            arguments: arguments.clone(),
                            output: None,
                            is_error: false,
                        });
                    }
                    RunItem::FunctionCallOutput { call_id, output } => {
                        if let Some(&idx) = call_index.get(call_id) {
                            out[idx].is_error = looks_like_tool_error(output);
                            out[idx].output = Some(output.clone());
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    /// Clears queued messages in both the active `pi` process (`clear_queue`) and SQLite pending queue,
    /// returning all unconsumed message texts in FIFO order for editor restoration (`Alt+Up` / `Escape`).
    pub async fn clear_run_queue(
        &self,
        conversation_id: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<ClearRunQueueResult> {
        let clean_conv = conversation_id.trim();
        if clean_conv.is_empty() {
            return Err(AppError::InvalidInput(
                "conversation_id cannot be empty".to_string(),
            ));
        }

        let clear_tx = {
            let runs = lock_std(&self.inner.active_runs);
            runs.iter()
                .rev()
                .find(|r| r.is_root_run && r.conversation_id == clean_conv)
                .and_then(|r| r.clear_queue_tx.clone())
        };

        let mut restored = Vec::new();
        if let Some(tx) = clear_tx {
            let (reply_tx, reply_rx) = oneshot::channel();
            if tx.send(reply_tx).is_ok() {
                match tokio::time::timeout(Duration::from_millis(600), reply_rx).await {
                    Ok(Ok(pi_msgs)) => restored.extend(pi_msgs),
                    Ok(Err(err)) => {
                        tracing::warn!(module = "PI", conversation_id = clean_conv, error = %err, "Active run clear_queue channel closed");
                    }
                    Err(_) => {
                        tracing::warn!(
                            module = "PI",
                            conversation_id = clean_conv,
                            "Timed out waiting for active pi clear_queue response"
                        );
                    }
                }
            }
        }

        let snapshot = self.store().list_message_queue(clean_conv)?;
        let mut removed_count: u32 = 0;
        for item in snapshot.items {
            if item.status == QueuedMessageStatus::Pending {
                if !item.content.trim().is_empty() && !restored.contains(&item.content) {
                    restored.push(item.content.clone());
                }
                if self.store().delete_queued_message(&item.id)?.is_some() {
                    removed_count = removed_count.saturating_add(1);
                }
            }
        }

        if let Ok(latest) = self.store().list_message_queue(clean_conv) {
            sink.emit(RunEvent::QueueUpdated(latest));
        }

        Ok(ClearRunQueueResult {
            conversation_id: clean_conv.to_string(),
            restored_messages: restored,
            removed_count,
        })
    }

    /// Appends a `!cmd` / `!!cmd` direct bash execution result to the active conversation branch.
    /// When `exclude_from_context` is true (`!!cmd`), the node is marked `muted_from_context = true`.
    pub fn record_user_bash_result(
        &self,
        conversation_id: &str,
        command: &str,
        result: TerminalExecResult,
        exclude_from_context: bool,
    ) -> AppResult<PiUserBashResult> {
        if self.has_active_root_run(conversation_id) {
            return Err(AppError::InvalidInput(
                "Cannot record direct bash command while a reply is streaming in this conversation.".to_string(),
            ));
        }
        let conv = self.store().get_conversation(conversation_id)?;
        let parent_id = super::runner::active_leaf_id(self.store(), &conv)?;
        let mut combined = String::new();
        if !result.stdout.is_empty() {
            combined.push_str(&result.stdout);
        }
        if !result.stderr.is_empty() {
            if !combined.is_empty() && !combined.ends_with('\n') {
                combined.push('\n');
            }
            combined.push_str(&result.stderr);
        }
        let body = if combined.trim().is_empty() {
            "(no output)".to_string()
        } else {
            truncate_utf8_preview(&combined, 32_768)
        };
        let prefix = if exclude_from_context { "!!" } else { "!" };
        let timed_out = result.exit_code == 124;
        let status_note = if timed_out {
            format!("timed out, exit {}", result.exit_code)
        } else {
            format!("exit {}", result.exit_code)
        };
        let content = format!("{prefix} `{command}` ({status_note})\n```text\n{body}\n```");
        let mut node = self.store().add_message_branch(
            conversation_id,
            parent_id,
            MessageRole::User,
            None,
            content,
            None,
            Vec::new(),
            None,
        )?;
        if exclude_from_context {
            let _budget =
                self.store()
                    .set_message_muted_and_budget(conversation_id, &node.id, true)?;
            node.muted_from_context = true;
        }
        Ok(PiUserBashResult {
            exec_id: result.exec_id,
            command: command.to_string(),
            exit_code: result.exit_code,
            stdout: result.stdout,
            stderr: result.stderr,
            duration_ms: u64::from(result.duration_ms),
            timed_out,
            excluded_from_context: exclude_from_context,
            message_node: node,
        })
    }

    /// Exports a conversation session to standalone HTML using `pi`'s native `export_html` RPC
    /// against an isolated temporary session copy (zero lock contention with active runs).
    pub async fn export_pi_session_html(
        &self,
        conversation_id: &str,
    ) -> AppResult<PiExportHtmlResult> {
        const MAX_EXPORT_HTML_BYTES: u64 = 16 * 1024 * 1024;
        let conv = self.store().get_conversation(conversation_id)?;
        let active_leaf = super::runner::active_leaf_id(self.store(), &conv)?;
        let export_run_id = format!("export-{}", Uuid::new_v4().simple());
        // Read-only SQLite snapshot into an isolated branch file: never mutates `pi_sessions` or live JSONL.
        let isolated = prepare_isolated_branch_pi_session(
            self.store(),
            self.paths(),
            &conv,
            &export_run_id,
            active_leaf.as_deref(),
        )?;
        let export_out_dir =
            std::env::temp_dir().join(format!("noexp-pi-export-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&export_out_dir)?;
        let temp_html = export_out_dir.join("export.html");
        let isolated_parent = isolated.jsonl_path.parent().map(PathBuf::from);

        let export_res: AppResult<String> = async {
            let cfg = self.store().get_config_without_secret()?;
            let profile = sync_managed_agent_dir(
                self.paths(),
                self.store(),
                &cfg,
                "http://127.0.0.1:9/v1",
                &[conv.active_model.as_str()],
            )?;
            let target = kernel::resolve_model_target(&cfg, &conv.active_model);
            let provider = pi_provider_key(&target.provider_id);
            let spec = build_launch_spec(LaunchSpecParams {
                paths: self.paths(),
                agent_dir_override: Some(profile.agent_dir),
                cwd: export_out_dir.clone(),
                workspace_root: Some(export_out_dir.clone()),
                session: PiSessionTarget::Persistent {
                    session_file: isolated.jsonl_path.clone(),
                    session_dir: isolated_parent.clone(),
                },
                mode: kernel::PermissionMode::Collaborate,
                provider: &provider,
                model_id: &target.upstream_model_id,
                thinking_level: "off",
                tools: Vec::new(),
                exclude_tools: Vec::new(),
                system_prompt: None,
                append_system_prompts: Vec::new(),
                skills: Vec::new(),
                extra_read_only_paths: Vec::new(),
                enable_builtin_mcp: false,
                proxy_port: None,
                proxy_uds_path: None,
            })?;
            let proc = PiProcess::spawn(&spec, None)?;
            let exported_path = proc
                .export_html(Some(&temp_html), Duration::from_secs(15))
                .await;
            proc.shutdown_gracefully(Duration::from_millis(250)).await;
            let returned_path = exported_path?;
            // Fail-closed confused-deputy guard: reject symlinks and any path other than our fixed `temp_html`.
            let meta = fs::symlink_metadata(&temp_html)?;
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(AppError::Internal(
                    "Refused non-regular or symlinked export.html from pi sidecar".to_string(),
                ));
            }
            if meta.len() > MAX_EXPORT_HTML_BYTES {
                return Err(AppError::Internal(
                    "Exported HTML exceeds 16 MiB safety limit".to_string(),
                ));
            }
            let expected_canon = fs::canonicalize(&temp_html)?;
            let returned_canon = fs::canonicalize(&returned_path)?;
            if returned_canon != expected_canon {
                return Err(AppError::Internal(
                    "Refused unexpected export_html path outside isolated export directory"
                        .to_string(),
                ));
            }
            let html = fs::read_to_string(&expected_canon)?;
            Ok(html)
        }
        .await;
        if let Some(dir) = isolated_parent {
            let _cleanup_sess = fs::remove_dir_all(&dir);
        }
        let _cleanup_out = fs::remove_dir_all(&export_out_dir);
        let html = export_res?;

        let exports_dir = self.paths().data_dir.join("exports");
        fs::create_dir_all(&exports_dir)?;
        let short_id: String = conversation_id.chars().take(8).collect();
        let file_name = format!("{}-{}.html", sanitize_export_slug(&conv.title), short_id);
        let saved_path = exports_dir.join(&file_name);
        fs::write(&saved_path, &html)?;

        Ok(PiExportHtmlResult {
            conversation_id: conversation_id.to_string(),
            file_name,
            saved_path: saved_path.to_string_lossy().into_owned(),
            html,
        })
    }

    /// Lists both managed SQLite skills and safely discovered `.agents/skills` (user + bound workspace).
    pub fn list_pi_skills(
        &self,
        conversation_id: Option<&str>,
    ) -> AppResult<Vec<PiDiscoveredSkill>> {
        let bound_ws: Option<PathBuf> = conversation_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|cid| self.store().get_conversation(cid).ok())
            .and_then(|conv| resolve_active_workspace_path(&conv));

        let mut by_name: BTreeMap<String, PiDiscoveredSkill> = BTreeMap::new();
        for skill in self.store().list_skills()? {
            let safe_id = super::system_skills::sanitize_skill_name(&skill.id);
            let desc = if skill.subtitle.trim().is_empty() {
                skill.title.clone()
            } else {
                skill.subtitle.clone()
            };
            by_name.insert(
                safe_id.clone(),
                PiDiscoveredSkill {
                    name: safe_id.clone(),
                    description: desc,
                    path: self
                        .paths()
                        .skills_dir
                        .join(&safe_id)
                        .join("SKILL.md")
                        .to_string_lossy()
                        .into_owned(),
                    scope: "managed".to_string(),
                },
            );
        }
        let portable = discover_portable_skills(&self.paths().data_dir, bound_ws.as_deref());
        for item in portable.items {
            by_name.entry(item.name.clone()).or_insert(item);
        }
        Ok(by_name.into_values().collect())
    }
}
