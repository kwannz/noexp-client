//! Command declarations, schedule domain: scheduled jobs and their runs.
//! Lookup, validation and dispatch live in the registry (`command_registry.rs`).

command_domain! { "schedule";
    direct "list_schedule_jobs", ListScheduleJobs {} => |ctx| ctx.list_schedule_jobs()?;
    direct "save_schedule_job", SaveScheduleJob { job } => |ctx| ctx.save_schedule_job(job)?;
    direct "list_schedule_versions", ListScheduleVersions { job_id } => |ctx| ctx.list_schedule_versions(&job_id)?;
    direct "restore_schedule_version", RestoreScheduleVersion { job_id, revision, expected_revision } => |ctx| ctx.restore_schedule_version(&job_id, revision, expected_revision)?;
    direct "delete_schedule_job", DeleteScheduleJob { job_id } => |ctx| ctx.delete_schedule_job(&job_id)?;
    direct "toggle_schedule_job", ToggleScheduleJob { job_id, enabled } => |ctx| ctx.toggle_schedule_job(&job_id, enabled)?;
    direct "run_schedule_job_now", RunScheduleJobNow { job_id, input } => |ctx| ctx.run_schedule_job_now(&job_id, input.as_deref()).await?;
    direct "list_schedule_runs", ListScheduleRuns { job_id, limit } => |ctx| ctx.list_schedule_runs(job_id.as_deref(), limit)?;
}
