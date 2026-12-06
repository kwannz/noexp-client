//! 职责：统一承载问题反馈与监控面板、版本里程碑、持久化定时任务及待办/层级任务单的 `AppContext` 编排。
//! 边界与依赖：归属 `crates/app`，协调 `store::SqliteStore`、`crate::logging` 与 `crate::scheduler`。
//! 核心不变量/约束：反馈诊断严格脱敏（零聊天正文、零密钥）；版本标签强制校验 SemVer；定时任务触发变更必重算 `next_run_at`。

use chrono::Utc;
use kernel::{
    normalize_path_separators, AppError, AppResult, FeedbackStatus, ScheduleJob, TodoItem,
    WorkTaskItem, WorkTaskStatus,
};
use serde_json::{json, Value};
use store::{FeedbackReport, MonitorDashboardSnapshot, VersionMilestone};

use crate::logging::read_recent_log_lines;
use crate::scheduler::compute_next_run_at;
use crate::wiring::AppContext;

fn non_empty_trimmed(raw: Option<String>) -> Option<String> {
    raw.and_then(|s| (!s.trim().is_empty()).then(|| s.trim().to_string()))
}

fn validate_semver_tag(tag: &str) -> AppResult<()> {
    let Some(rest) = tag.strip_prefix('v') else {
        return Err(AppError::InvalidInput(format!(
            "Invalid version tag '{tag}': expected semantic version like v0.1.0"
        )));
    };
    let (core, prerelease) = rest
        .split_once('-')
        .map_or((rest, None), |(c, p)| (c, Some(p)));
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3
        || parts
            .iter()
            .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(AppError::InvalidInput(format!(
            "Invalid version tag '{tag}': expected vMAJOR.MINOR.PATCH (e.g. v0.1.0)"
        )));
    }
    if let Some(pre) = prerelease {
        if pre.is_empty()
            || !pre
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        {
            return Err(AppError::InvalidInput(format!(
                "Invalid prerelease suffix in version tag '{tag}'"
            )));
        }
    }
    Ok(())
}

fn normalize_task_role_alias(raw: &str) -> String {
    match raw.trim().to_lowercase().as_str() {
        "科研" | "科研专家" | "科研專家" | "research-scientist" | "scientist" => {
            "research_scientist".to_string()
        }
        "开发" | "開發" | "研发工程师" | "研發工程師" | "software-engineer" | "swe" => {
            "software_engineer".to_string()
        }
        "运营"
        | "營運"
        | "运营专家"
        | "營運專家"
        | "运维"
        | "运维专家"
        | "operations-specialist" => "operations_specialist".to_string(),
        _ => raw.trim().to_string(),
    }
}

impl AppContext {
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn submit_feedback(
        &self,
        title: String,
        description: String,
        error_code: Option<String>,
        source_file: Option<String>,
        source_line: Option<u32>,
        module_path: Option<String>,
        run_id: Option<String>,
        conversation_id: Option<String>,
        tags: Vec<String>,
        contact_email: Option<String>,
        upload_to_gateway: Option<bool>,
    ) -> AppResult<FeedbackReport> {
        let trimmed_title = title.trim();
        if trimmed_title.is_empty() || trimmed_title.chars().count() > 500 {
            return Err(AppError::InvalidInput(
                "Feedback title must be between 1 and 500 characters".to_string(),
            ));
        }
        if description.chars().count() > 32_768 || tags.len() > 32 {
            return Err(AppError::InvalidInput(
                "Feedback description or tag count exceeds maximum limit".to_string(),
            ));
        }
        let now = Utc::now().to_rfc3339();
        let norm_file = non_empty_trimmed(source_file).map(|s| normalize_path_separators(&s));
        let clean_code = non_empty_trimmed(error_code);
        let clean_module = non_empty_trimmed(module_path);
        let clean_run_id = non_empty_trimmed(run_id);
        let clean_conv_id = non_empty_trimmed(conversation_id);
        let platform = format!("{}/{}", std::env::consts::OS, std::env::consts::ARCH);
        let app_version = env!("CARGO_PKG_VERSION").to_string();

        let sanitized_traces: Vec<Value> = self
            .store
            .list_run_trace(
                clean_run_id.as_deref(),
                clean_run_id.is_none().then_some(clean_conv_id.as_deref()).flatten(),
                25,
            )
            .unwrap_or_else(|err| {
                tracing::warn!(code = "MON-002", error = %err, "Failed to collect run_trace for feedback");
                Vec::new()
            })
            .iter()
            .map(|ev| {
                json!({
                    "seq": ev.seq, "ts": ev.ts, "phase": ev.phase, "turn": ev.turn,
                    "attempt": ev.attempt, "step": ev.step, "role": ev.role,
                    "event": ev.event, "errorCode": ev.error_code,
                    "summary": kernel::redact(&ev.summary),
                })
            })
            .collect();
        let sanitized_logs: Vec<String> = read_recent_log_lines(&self.data_dir, 20)
            .into_iter()
            .map(|line| kernel::redact(&line))
            .collect();
        let clean_email = non_empty_trimmed(contact_email);
        let diagnostics_json = serde_json::to_string(&json!({
            "schema": "noexp.feedback.diagnostics.v1",
            "capturedAt": now,
            "platform": platform,
            "appVersion": app_version,
            "errorCode": clean_code,
            "sourceFile": norm_file,
            "sourceLine": source_line,
            "modulePath": clean_module,
            "runId": clean_run_id,
            "conversationId": clean_conv_id,
            "runTraceCount": sanitized_traces.len(),
            "runTraceSummary": sanitized_traces,
            "recentLogs": sanitized_logs,
            "remoteDelivery": {
                "status": "local_only",
                "ticketId": Value::Null,
                "error": Value::Null,
                "contactEmail": clean_email,
            },
        }))?;

        let mut saved = self.store.save_feedback(&FeedbackReport {
            id: String::new(),
            title: kernel::redact(&title),
            description: kernel::redact(&description),
            error_code: clean_code,
            source_file: norm_file,
            source_line,
            module_path: clean_module,
            run_id: clean_run_id,
            conversation_id: clean_conv_id,
            tags,
            status: FeedbackStatus::Open,
            platform,
            app_version,
            diagnostics_json,
            remote_ticket_id: None,
            remote_status: Some("local_only".to_string()),
            remote_error: None,
            created_at: now.clone(),
            updated_at: now,
        })?;

        let should_upload =
            upload_to_gateway.unwrap_or(true) && !kernel::env::TEST_MODE.get().unwrap_or(false);
        if should_upload {
            saved = self.upload_feedback_report(&saved, clean_email).await?;
        }

        let loc_note = match (&saved.source_file, saved.source_line) {
            (Some(f), Some(l)) => format!(" [{f}:{l}]"),
            (Some(f), None) => format!(" [{f}]"),
            _ => String::new(),
        };
        if let Err(err) = self.record_user_trace(
            saved
                .run_id
                .clone()
                .unwrap_or_else(|| format!("feedback-{}", saved.id)),
            saved
                .conversation_id
                .clone()
                .unwrap_or_else(|| "system".to_string()),
            "idle",
            "feedback_submitted",
            saved.error_code.clone(),
            format!(
                "Feedback {} submitted: {}{}",
                saved.id, saved.title, loc_note
            ),
        ) {
            tracing::warn!(code = "MON-003", error = %err, "Failed to append feedback_submitted trace");
        }
        tracing::info!(module = "MON", code = "MON-001", feedback_id = %saved.id, "Saved sanitized user feedback report");
        Ok(saved)
    }

    pub fn list_feedback(
        &self,
        status: Option<FeedbackStatus>,
        tag: Option<&str>,
        limit: Option<u32>,
    ) -> AppResult<Vec<FeedbackReport>> {
        self.store
            .list_feedback(status, tag, limit.unwrap_or(50) as usize)
    }

    pub(crate) async fn retry_feedback_upload(
        &self,
        feedback_id: &str,
        contact_email: Option<String>,
    ) -> AppResult<FeedbackReport> {
        let report = self.store.get_feedback(feedback_id)?;
        if report.remote_status.as_deref() == Some("sent") && report.remote_ticket_id.is_some() {
            return Ok(report);
        }
        if kernel::env::TEST_MODE.get().unwrap_or(false) {
            return Ok(report);
        }
        let persisted_email = serde_json::from_str::<Value>(&report.diagnostics_json)
            .ok()
            .and_then(|v| {
                v.pointer("/remoteDelivery/contactEmail")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            });
        let effective_email = non_empty_trimmed(contact_email).or(persisted_email);
        self.upload_feedback_report(&report, effective_email).await
    }

    async fn upload_feedback_report(
        &self,
        report: &FeedbackReport,
        contact_email: Option<String>,
    ) -> AppResult<FeedbackReport> {
        let diag_snapshot: Value = serde_json::from_str(&report.diagnostics_json)
            .unwrap_or_else(|_| json!({ "schema": "noexp.feedback.diagnostics.v1" }));
        let recent_summary = diag_snapshot
            .pointer("/runTraceSummary/0/summary")
            .and_then(Value::as_str)
            .or_else(|| {
                diag_snapshot
                    .pointer("/recentLogs")
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.last())
                    .and_then(Value::as_str)
            })
            .map(str::to_string);
        let input = net::support::SupportFeedbackInput {
            request_id: report.id.clone(),
            title: report.title.clone(),
            description: report.description.clone(),
            contact_email: contact_email.clone(),
            error_code: report.error_code.clone(),
            source_file: report.source_file.clone(),
            source_line: report.source_line,
            module_path: report.module_path.clone(),
            run_id: report.run_id.clone(),
            app_version: report.app_version.clone(),
            platform: report.platform.clone(),
            tags: report.tags.clone(),
            recent_summary,
        };
        let upload_res = self
            .pi
            .http_model_client()
            .submit_support_request(&input)
            .await;
        // Re-read current record to prevent a late failed upload from overwriting an already-sent ticket.
        let latest = self.store.get_feedback(&report.id)?;
        if latest.remote_status.as_deref() == Some("sent") && latest.remote_ticket_id.is_some() {
            return Ok(latest);
        }
        let mut diag: Value = serde_json::from_str(&latest.diagnostics_json)
            .unwrap_or_else(|_| json!({ "schema": "noexp.feedback.diagnostics.v1" }));
        match upload_res {
            Ok(receipt) => {
                tracing::info!(
                    feedback_id = %report.id,
                    ticket_id = %receipt.ticket_id,
                    "Feedback uploaded to NOEXP support relay"
                );
                diag["remoteDelivery"] = json!({
                    "status": "sent",
                    "ticketId": receipt.ticket_id,
                    "error": Value::Null,
                    "contactEmail": contact_email,
                    "sentAt": Utc::now().to_rfc3339(),
                });
            }
            Err(err) => {
                tracing::warn!(
                    feedback_id = %report.id,
                    code = err.code(),
                    error = %err,
                    "Feedback saved locally but remote support upload failed"
                );
                diag["remoteDelivery"] = json!({
                    "status": "failed",
                    "ticketId": Value::Null,
                    "error": kernel::redact(&err.to_string()),
                    "contactEmail": contact_email,
                    "attemptedAt": Utc::now().to_rfc3339(),
                });
            }
        }
        let updated_json = serde_json::to_string(&diag)?;
        self.store
            .update_feedback_diagnostics(&report.id, &updated_json)
    }

    pub(crate) fn update_feedback_status(
        &self,
        feedback_id: &str,
        status: FeedbackStatus,
    ) -> AppResult<FeedbackReport> {
        let updated = self.store.update_feedback_status(feedback_id, status)?;
        tracing::info!(module = "MON", code = "MON-004", feedback_id = %updated.id, status = ?updated.status, "Updated feedback report status");
        Ok(updated)
    }

    pub fn delete_feedback_report(&self, id: &str) -> AppResult<bool> {
        let deleted = self.store.delete_feedback_report(id)?;
        if deleted {
            tracing::info!(module = "MON", code = "MON-005", feedback_id = %id, "Deleted feedback report");
        }
        Ok(deleted)
    }

    pub fn get_monitor_dashboard(
        &self,
        window_hours: Option<u32>,
    ) -> AppResult<MonitorDashboardSnapshot> {
        self.store
            .query_monitor_dashboard(window_hours.unwrap_or(24))
    }

    pub fn list_version_milestones(&self) -> AppResult<Vec<VersionMilestone>> {
        self.store.list_version_milestones()
    }

    pub fn save_version_milestone(
        &self,
        milestone: VersionMilestone,
    ) -> AppResult<VersionMilestone> {
        let (version, title) = (milestone.version.trim(), milestone.title.trim());
        if version.is_empty() || title.is_empty() {
            return Err(AppError::InvalidInput(
                "Version milestone version and title cannot be empty".to_string(),
            ));
        }
        let tag = if milestone.tag.trim().is_empty() {
            format!("v{}", version.trim_start_matches('v'))
        } else {
            milestone.tag.trim().to_string()
        };
        validate_semver_tag(&tag)?;
        let released_at = if milestone.released_at.trim().is_empty() {
            Utc::now().to_rfc3339()
        } else {
            milestone.released_at.trim().to_string()
        };
        let mut changes = Vec::new();
        for ch in milestone
            .changes
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            if !changes.iter().any(|x| x == ch) {
                changes.push(ch.to_string());
            }
        }
        let saved = self.store.save_version_milestone(&VersionMilestone {
            version: version.trim_start_matches('v').to_string(),
            tag,
            title: title.to_string(),
            summary: milestone.summary.trim().to_string(),
            released_at,
            changes,
        })?;
        tracing::info!(module = "VER", code = "VER-002", version = %saved.version, tag = %saved.tag, "Saved version milestone");
        Ok(saved)
    }

    pub fn save_schedule_job(&self, mut job: ScheduleJob) -> AppResult<ScheduleJob> {
        let computed_next = compute_next_run_at(&job.trigger, Utc::now())?;
        let trigger_changed = !job.id.trim().is_empty()
            && self
                .store
                .get_schedule_job(job.id.trim())
                .is_ok_and(|existing| existing.trigger != job.trigger);
        if job.enabled {
            if trigger_changed
                || job
                    .next_run_at
                    .as_deref()
                    .map_or(true, |s| s.trim().is_empty())
            {
                job.next_run_at = computed_next;
            }
        } else {
            job.next_run_at = None;
        }
        self.store.save_schedule_job(&job)
    }

    pub fn list_todos(&self, include_done: bool, tag: Option<&str>) -> AppResult<Vec<TodoItem>> {
        self.store.list_todos(include_done, tag)
    }

    pub fn save_todo(&self, todo: TodoItem) -> AppResult<TodoItem> {
        if todo.title.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "Todo title cannot be empty".to_string(),
            ));
        }
        let saved = self.store.save_todo(&todo)?;
        tracing::info!(module = "TSK", code = "TSK-001", todo_id = %saved.id, done = saved.done, "Saved todo item");
        Ok(saved)
    }

    pub fn delete_todo(&self, todo_id: &str) -> AppResult<bool> {
        self.store.delete_todo(todo_id)
    }

    pub fn list_work_tasks(
        &self,
        status: Option<WorkTaskStatus>,
        assigned_role: Option<&str>,
        tag: Option<&str>,
    ) -> AppResult<Vec<WorkTaskItem>> {
        self.store.list_work_tasks(status, assigned_role, tag)
    }

    pub fn get_work_task(&self, task_id: &str) -> AppResult<WorkTaskItem> {
        self.store.get_work_task(task_id)
    }

    pub fn save_work_task(&self, mut task: WorkTaskItem) -> AppResult<WorkTaskItem> {
        if task.title.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "Work task title cannot be empty".to_string(),
            ));
        }
        task.assigned_role = task
            .assigned_role
            .and_then(|r| (!r.trim().is_empty()).then(|| normalize_task_role_alias(r.trim())));
        let saved = self.store.save_work_task(&task)?;
        tracing::info!(module = "TSK", code = "TSK-010", task_id = %saved.id, progress_pct = saved.progress_pct, "Saved work task");
        Ok(saved)
    }

    pub fn delete_work_task(&self, task_id: &str) -> AppResult<bool> {
        self.store.delete_work_task(task_id)
    }
}
