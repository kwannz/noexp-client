//! Goal Phase 2 command dispatch: Skill Library, Conversation Tags, and Persistent Schedules.

use chrono::Utc;
use serde_json::Value;

use kernel::{AppResult, Command, Conversation, ScenarioPreset, ScheduleJob, ScheduleRunRecord};

use crate::wiring::AppContext;

impl AppContext {
    pub async fn try_dispatch_schedule(&self, cmd: Command) -> Result<AppResult<Value>, Command> {
        match cmd {
            Command::SaveSkillPreset { preset } => Ok(self
                .save_skill_preset(preset)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::DeleteSkillPreset { preset_id } => Ok(self
                .delete_skill_preset(&preset_id)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::ExportSkillPresets => Ok(self
                .export_skill_presets()
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::ImportSkillPresets { presets } => Ok(self
                .import_skill_presets(presets)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::UpdateConversationTags {
                conversation_id,
                tags,
            } => Ok(self
                .update_conversation_tags(&conversation_id, &tags)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::ListScheduleJobs => Ok(self
                .list_schedule_jobs()
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::SaveScheduleJob { job } => Ok(self
                .save_schedule_job(job)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::DeleteScheduleJob { job_id } => Ok(self
                .delete_schedule_job(&job_id)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::ToggleScheduleJob { job_id, enabled } => Ok(self
                .toggle_schedule_job(&job_id, enabled)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::RunScheduleJobNow { job_id } => Ok(self
                .run_schedule_job_now(&job_id)
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::ListScheduleRuns { job_id, limit } => Ok(self
                .list_schedule_runs(job_id.as_deref(), limit)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            other => Err(other),
        }
    }

    pub fn save_skill_preset(&self, preset: ScenarioPreset) -> AppResult<ScenarioPreset> {
        self.store.save_preset(&preset)
    }

    pub fn delete_skill_preset(&self, preset_id: &str) -> AppResult<bool> {
        self.store.delete_preset(preset_id)
    }

    pub fn export_skill_presets(&self) -> AppResult<Vec<ScenarioPreset>> {
        self.store.list_presets()
    }

    pub fn import_skill_presets(
        &self,
        presets: Vec<ScenarioPreset>,
    ) -> AppResult<Vec<ScenarioPreset>> {
        let mut saved = Vec::with_capacity(presets.len());
        for preset in presets {
            saved.push(self.store.save_preset(&preset)?);
        }
        Ok(saved)
    }

    pub fn update_conversation_tags(
        &self,
        conversation_id: &str,
        tags: &[String],
    ) -> AppResult<Conversation> {
        self.store.update_conversation_tags(conversation_id, tags)
    }

    pub fn list_schedule_jobs(&self) -> AppResult<Vec<ScheduleJob>> {
        self.store.list_schedule_jobs()
    }

    pub fn save_schedule_job(&self, job: ScheduleJob) -> AppResult<ScheduleJob> {
        self.store.save_schedule_job(&job)
    }

    pub fn delete_schedule_job(&self, job_id: &str) -> AppResult<bool> {
        self.store.delete_schedule_job(job_id)
    }

    pub fn toggle_schedule_job(&self, job_id: &str, enabled: bool) -> AppResult<ScheduleJob> {
        let mut job = self.store.get_schedule_job(job_id)?;
        job.enabled = enabled;
        self.store.save_schedule_job(&job)
    }

    pub async fn run_schedule_job_now(&self, job_id: &str) -> AppResult<ScheduleRunRecord> {
        let mut job = self.store.get_schedule_job(job_id)?;
        let now = Utc::now().to_rfc3339();
        let record = self.store.save_schedule_run(&ScheduleRunRecord {
            id: String::new(),
            job_id: job.id.clone(),
            run_id: None,
            status: "queued".to_string(),
            summary: format!("Scheduled job '{}' queued for execution", job.name),
            error_code: None,
            started_at: now.clone(),
            finished_at: None,
            duration_ms: 0,
        })?;
        job.last_run_at = Some(now);
        job.last_status = Some("queued".to_string());
        job.run_count = job.run_count.saturating_add(1);
        self.store.save_schedule_job(&job)?;
        Ok(record)
    }

    pub fn list_schedule_runs(
        &self,
        job_id: Option<&str>,
        limit: Option<u32>,
    ) -> AppResult<Vec<ScheduleRunRecord>> {
        self.store
            .list_schedule_runs(job_id, limit.unwrap_or(50) as usize)
    }
}
