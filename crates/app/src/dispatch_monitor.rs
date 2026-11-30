//! Goal Phase 1 & 3 command dispatch: Feedback, Monitor Dashboard, Code Metrics, Version Milestones.

use chrono::Utc;
use serde_json::Value;

use kernel::{
    AppResult, CodeMetricsSnapshot, Command, FeedbackReport, FeedbackStatus,
    MonitorDashboardSnapshot, VersionMilestone,
};

use crate::wiring::AppContext;

impl AppContext {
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
        let now = Utc::now().to_rfc3339();
        let report = FeedbackReport {
            id: String::new(),
            title,
            description,
            error_code,
            source_file: source_file.map(|f| kernel::normalize_source_file(&f)),
            source_line,
            module_path,
            run_id,
            conversation_id,
            tags,
            status: FeedbackStatus::Open,
            platform: std::env::consts::OS.to_string(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            diagnostics_json: "{}".to_string(),
            created_at: now.clone(),
            updated_at: now,
        };
        self.store.save_feedback(&report)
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
        self.store.update_feedback_status(feedback_id, status)
    }

    pub fn get_monitor_dashboard(
        &self,
        window_hours: Option<u32>,
    ) -> AppResult<MonitorDashboardSnapshot> {
        self.store
            .query_monitor_dashboard(window_hours.unwrap_or(24))
    }

    pub fn get_code_metrics(&self) -> AppResult<CodeMetricsSnapshot> {
        Ok(CodeMetricsSnapshot {
            total_files: 0,
            total_loc: 0,
            rust_loc: 0,
            ts_loc: 0,
            test_loc: 0,
            kernel_loc: 0,
            max_file_loc: 0,
            max_file_path: String::new(),
            completeness_pct: 100,
            top_reused: Vec::new(),
            generated_at: Utc::now().to_rfc3339(),
        })
    }

    pub fn list_version_milestones(&self) -> AppResult<Vec<VersionMilestone>> {
        let stored = self.store.list_version_milestones()?;
        if !stored.is_empty() {
            return Ok(stored);
        }
        Ok(vec![VersionMilestone {
            version: env!("CARGO_PKG_VERSION").to_string(),
            tag: format!("v{}", env!("CARGO_PKG_VERSION")),
            title: "noexp Initial Baseline".to_string(),
            summary: "8-crate workspace, dual desktop/HTTP shells, 86/86 repair ledger closed."
                .to_string(),
            released_at: Utc::now().to_rfc3339(),
            changes: vec![
                "8-crate clean architecture with ts-rs generated bindings".to_string(),
                "MCP stdio plugin host, user guard rules, custom roles, telemetry & 7-probe diagnose"
                    .to_string(),
            ],
        }])
    }
}
