//! Persistent Schedule Jobs and Schedule Runs command handlers (`crates/app/src/dispatch_schedules.rs`).

use chrono::Utc;

use kernel::{AppResult, ScheduleJob};
use store::ScheduleRunRecord;

use crate::scheduler::{compute_next_run_at, execute_schedule_job};
use crate::wiring::AppContext;

impl AppContext {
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

    /// Runs the job now; `input`, when not blank, is appended to this run's message only.
    pub async fn run_schedule_job_now(
        &self,
        job_id: &str,
        input: Option<&str>,
    ) -> AppResult<ScheduleRunRecord> {
        execute_schedule_job(self, job_id, "manual", input).await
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
