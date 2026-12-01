//! Goal Phase 2 command dispatch: Skill Library, Conversation Tags, and Persistent Schedules.

use chrono::Utc;
use serde_json::Value;

use kernel::{AppResult, Command, Conversation, ScenarioPreset, ScheduleJob, ScheduleRunRecord};

use crate::scheduler::{compute_next_run_at, execute_schedule_job};
use crate::wiring::AppContext;

impl AppContext {
    #[allow(clippy::result_large_err)]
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

    pub fn save_schedule_job(&self, mut job: ScheduleJob) -> AppResult<ScheduleJob> {
        let computed_next = compute_next_run_at(&job.trigger, Utc::now())?;
        let trigger_changed = if !job.id.trim().is_empty() {
            self.store
                .get_schedule_job(job.id.trim())
                .map(|existing| existing.trigger != job.trigger)
                .unwrap_or(false)
        } else {
            false
        };
        if job.enabled {
            if trigger_changed
                || job
                    .next_run_at
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .is_empty()
            {
                job.next_run_at = computed_next;
            }
        } else {
            job.next_run_at = None;
        }
        self.store.save_schedule_job(&job)
    }

    pub fn delete_schedule_job(&self, job_id: &str) -> AppResult<bool> {
        self.store.delete_schedule_job(job_id)
    }

    pub fn toggle_schedule_job(&self, job_id: &str, enabled: bool) -> AppResult<ScheduleJob> {
        let mut job = self.store.get_schedule_job(job_id)?;
        job.enabled = enabled;
        job.next_run_at = if enabled {
            compute_next_run_at(&job.trigger, Utc::now())?
        } else {
            None
        };
        self.store.save_schedule_job(&job)
    }

    pub async fn run_schedule_job_now(&self, job_id: &str) -> AppResult<ScheduleRunRecord> {
        execute_schedule_job(self, job_id, "manual").await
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
