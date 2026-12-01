//! Goal Phase 1 & 3 command dispatch: Feedback, Monitor Dashboard, Code Metrics, Version Milestones.

use chrono::Utc;
use serde_json::{json, Value};

use kernel::{
    normalize_source_file, AppError, AppResult, CodeMetricsSnapshot, Command, FeedbackReport,
    FeedbackStatus, MonitorDashboardSnapshot, RunTraceEvent, TelemetryMode, VersionMilestone,
};
use net::report::{forward_feedback_report, sanitize_log_line};

use crate::logging::read_recent_log_lines;
use crate::wiring::AppContext;

const MAX_FEEDBACK_TRACE_EVENTS: usize = 25;
const MAX_FEEDBACK_LOG_LINES: usize = 20;

impl AppContext {
    #[allow(clippy::result_large_err)]
    pub async fn try_dispatch_monitor(&self, cmd: Command) -> Result<AppResult<Value>, Command> {
        match cmd {
            Command::SubmitFeedback {
                title,
                description,
                error_code,
                source_file,
                source_line,
                module_path,
                run_id,
                conversation_id,
                tags,
            } => Ok(self
                .submit_feedback(
                    title,
                    description,
                    error_code,
                    source_file,
                    source_line,
                    module_path,
                    run_id,
                    conversation_id,
                    tags,
                )
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::ListFeedback { status, tag, limit } => Ok(self
                .list_feedback(status, tag.as_deref(), limit)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::UpdateFeedbackStatus { feedback_id, status } => Ok(self
                .update_feedback_status(&feedback_id, status)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::GetMonitorDashboard { window_hours } => Ok(self
                .get_monitor_dashboard(window_hours)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::GetCodeMetrics => Ok(self
                .get_code_metrics()
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::ListVersionMilestones => Ok(self
                .list_version_milestones()
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            other => Err(other),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn submit_feedback(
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
        let norm_file = source_file
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(normalize_source_file);
        let clean_code = error_code
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let clean_module = module_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let clean_run_id = run_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let clean_conv_id = conversation_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        let platform = format!("{}/{}", std::env::consts::OS, std::env::consts::ARCH);
        let app_version = env!("CARGO_PKG_VERSION").to_string();

        // Collect strictly sanitized diagnostics (ZERO chat message bodies, ZERO API keys/secrets).
        let trace_events = self
            .store
            .list_run_trace(
                clean_run_id.as_deref(),
                if clean_run_id.is_none() {
                    clean_conv_id.as_deref()
                } else {
                    None
                },
                MAX_FEEDBACK_TRACE_EVENTS,
            )
            .unwrap_or_else(|err| {
                tracing::warn!(code = "MON-002", error = %err, "Failed to collect run_trace for feedback");
                Vec::new()
            });
        let sanitized_traces: Vec<Value> = trace_events
            .iter()
            .map(|ev| {
                json!({
                    "seq": ev.seq,
                    "ts": ev.ts,
                    "phase": ev.phase,
                    "turn": ev.turn,
                    "attempt": ev.attempt,
                    "step": ev.step,
                    "role": ev.role,
                    "event": ev.event,
                    "errorCode": ev.error_code,
                    "summary": sanitize_log_line(&ev.summary),
                })
            })
            .collect();
        let sanitized_logs: Vec<String> =
            read_recent_log_lines(&self.data_dir, MAX_FEEDBACK_LOG_LINES)
                .into_iter()
                .map(|line| sanitize_log_line(&line))
                .collect();

        let diagnostics = json!({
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
        });
        let diagnostics_json = serde_json::to_string(&diagnostics)?;

        let report = FeedbackReport {
            id: String::new(),
            title: sanitize_log_line(&title),
            description: sanitize_log_line(&description),
            error_code: clean_code.clone(),
            source_file: norm_file.clone(),
            source_line,
            module_path: clean_module.clone(),
            run_id: clean_run_id.clone(),
            conversation_id: clean_conv_id.clone(),
            tags,
            status: FeedbackStatus::Open,
            platform,
            app_version,
            diagnostics_json,
            created_at: now.clone(),
            updated_at: now.clone(),
        };
        let saved = self.store.save_feedback(&report)?;

        let loc_note = match (&saved.source_file, saved.source_line) {
            (Some(f), Some(l)) => format!(" [{f}:{l}]"),
            (Some(f), None) => format!(" [{f}]"),
            _ => String::new(),
        };
        let next_seq = trace_events
            .last()
            .map(|e| e.seq.saturating_add(1))
            .unwrap_or(1);
        if let Err(err) = self.store.append_run_trace(&RunTraceEvent {
            run_id: saved
                .run_id
                .clone()
                .unwrap_or_else(|| format!("feedback-{}", saved.id)),
            parent_run_id: None,
            conversation_id: saved
                .conversation_id
                .clone()
                .unwrap_or_else(|| "system".to_string()),
            seq: next_seq,
            ts: now,
            phase: "idle".to_string(),
            turn: 0,
            attempt: 0,
            step: 0,
            role: Some("user".to_string()),
            event: "feedback_submitted".to_string(),
            error_code: saved.error_code.clone(),
            summary: format!("Feedback {} submitted: {}{}", saved.id, saved.title, loc_note),
        }) {
            tracing::warn!(code = "MON-003", error = %err, "Failed to append feedback_submitted trace");
        }

        // Non-blocking forward to configured self-hosted monitor endpoint (never blocks local save).
        if let Ok(tel_cfg) = self.store.get_telemetry_config() {
            if tel_cfg.mode != TelemetryMode::Off && !tel_cfg.endpoint.trim().is_empty() {
                let saved_gw = match self.store.get_config() {
                    Ok(cfg) => Some(cfg.gateway_base_url),
                    Err(err) => {
                        tracing::warn!(
                            code = err.code(),
                            error = %err,
                            "Failed to load saved gateway URL before telemetry feedback forward"
                        );
                        None
                    }
                };
                match core::guard::site_policy::validate_outbound_url(
                    &tel_cfg.endpoint,
                    saved_gw.as_deref(),
                    "NET-040",
                    "NET-041",
                ) {
                    Ok(_) => {
                        if let Ok(handle) = tokio::runtime::Handle::try_current() {
                            let report_clone = saved.clone();
                            handle.spawn(async move {
                                let forwarded = forward_feedback_report(&tel_cfg, &report_clone).await;
                                tracing::debug!(
                                    module = "MON",
                                    feedback_id = %report_clone.id,
                                    forwarded,
                                    "Completed background feedback forward attempt"
                                );
                            });
                        }
                    }
                    Err(err) => {
                        tracing::warn!(
                            module = "MON",
                            code = err.code(),
                            error = %err,
                            "Blocked background feedback forward by outbound address policy"
                        );
                    }
                }
            }
        }

        tracing::info!(
            module = "MON",
            code = "MON-001",
            feedback_id = %saved.id,
            error_code = saved.error_code.as_deref().unwrap_or(""),
            source_file = saved.source_file.as_deref().unwrap_or(""),
            source_line = saved.source_line.unwrap_or(0),
            "Saved sanitized user feedback report"
        );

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

    pub fn update_feedback_status(
        &self,
        feedback_id: &str,
        status: FeedbackStatus,
    ) -> AppResult<FeedbackReport> {
        let updated = self.store.update_feedback_status(feedback_id, status)?;
        tracing::info!(
            module = "MON",
            code = "MON-004",
            feedback_id = %updated.id,
            status = ?updated.status,
            "Updated feedback report status"
        );
        Ok(updated)
    }

    pub fn get_monitor_dashboard(
        &self,
        window_hours: Option<u32>,
    ) -> AppResult<MonitorDashboardSnapshot> {
        self.store
            .query_monitor_dashboard(window_hours.unwrap_or(24))
    }

    pub fn get_code_metrics(&self) -> AppResult<CodeMetricsSnapshot> {
        let root = crate::code_metrics::resolve_workspace_root();
        crate::code_metrics::collect_workspace_metrics(&root, self.store.as_ref())
    }

    pub fn list_version_milestones(&self) -> AppResult<Vec<VersionMilestone>> {
        self.list_seeded_version_milestones()
    }
}
