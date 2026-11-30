//! Goal Phase 2-3 SQLite persistence: Schedule Jobs/Runs, TodoList, and Hierarchical Work Tasks.

use chrono::Utc;
use rusqlite::{params, OptionalExtension, Row};
use uuid::Uuid;

use crate::sqlite::SqliteStore;
use crate::stage8_state::{normalize_tags, parse_str_list};
use crate::DbResultExt;
use kernel::{
    AppError, AppResult, ScheduleJob, ScheduleRunRecord, ScheduleTrigger, TodoItem, TodoPriority,
    WorkTaskItem, WorkTaskStatus,
};

fn todo_priority_str(p: TodoPriority) -> &'static str {
    match p {
        TodoPriority::Low => "low",
        TodoPriority::Medium => "medium",
        TodoPriority::High => "high",
        TodoPriority::Urgent => "urgent",
    }
}

fn parse_todo_priority(raw: &str) -> TodoPriority {
    match raw {
        "low" => TodoPriority::Low,
        "high" => TodoPriority::High,
        "urgent" => TodoPriority::Urgent,
        _ => TodoPriority::Medium,
    }
}

fn task_status_str(st: WorkTaskStatus) -> &'static str {
    match st {
        WorkTaskStatus::Todo => "todo",
        WorkTaskStatus::InProgress => "in_progress",
        WorkTaskStatus::Review => "review",
        WorkTaskStatus::Done => "done",
        WorkTaskStatus::Blocked => "blocked",
    }
}

fn parse_task_status(raw: &str) -> WorkTaskStatus {
    match raw {
        "in_progress" => WorkTaskStatus::InProgress,
        "review" => WorkTaskStatus::Review,
        "done" => WorkTaskStatus::Done,
        "blocked" => WorkTaskStatus::Blocked,
        _ => WorkTaskStatus::Todo,
    }
}

impl SqliteStore {
    // --- Schedule Jobs & Runs ---

    pub fn list_schedule_jobs(&self) -> AppResult<Vec<ScheduleJob>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, prompt, skill_id, role_id, conversation_id, model, trigger_json,
                        enabled, tags_json, next_run_at, last_run_at, last_status, run_count, updated_at
                 FROM schedule_jobs
                 ORDER BY updated_at DESC, id ASC",
            )
            .db()?;
        let rows = stmt.query_map([], row_to_schedule_job).db()?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.db()?);
        }
        Ok(out)
    }

    pub fn get_schedule_job(&self, job_id: &str) -> AppResult<ScheduleJob> {
        let conn = self.lock_conn()?;
        conn.query_row(
            "SELECT id, name, prompt, skill_id, role_id, conversation_id, model, trigger_json,
                    enabled, tags_json, next_run_at, last_run_at, last_status, run_count, updated_at
             FROM schedule_jobs WHERE id = ?1",
            params![job_id],
            row_to_schedule_job,
        )
        .optional()
        .db()?
        .ok_or_else(|| AppError::NotFound(format!("Schedule job not found: {job_id}")))
    }

    pub fn save_schedule_job(&self, job: &ScheduleJob) -> AppResult<ScheduleJob> {
        let name = job.name.trim();
        if name.is_empty() || job.prompt.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "Schedule job name and prompt cannot be empty".to_string(),
            ));
        }
        let id = if job.id.trim().is_empty() {
            format!("job-{}", Uuid::new_v4().simple())
        } else {
            job.id.trim().to_string()
        };
        let now = Utc::now().to_rfc3339();
        let trigger_json = serde_json::to_string(&job.trigger)?;
        let tags_json = serde_json::to_string(&normalize_tags(&job.tags))?;

        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO schedule_jobs (
                id, name, prompt, skill_id, role_id, conversation_id, model, trigger_json,
                enabled, tags_json, next_run_at, last_run_at, last_status, run_count, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                prompt = excluded.prompt,
                skill_id = excluded.skill_id,
                role_id = excluded.role_id,
                conversation_id = excluded.conversation_id,
                model = excluded.model,
                trigger_json = excluded.trigger_json,
                enabled = excluded.enabled,
                tags_json = excluded.tags_json,
                next_run_at = excluded.next_run_at,
                last_run_at = excluded.last_run_at,
                last_status = excluded.last_status,
                run_count = excluded.run_count,
                updated_at = excluded.updated_at",
            params![
                id,
                name,
                job.prompt,
                job.skill_id.as_deref(),
                job.role_id.as_deref(),
                job.conversation_id.as_deref(),
                job.model.as_deref(),
                trigger_json,
                if job.enabled { 1 } else { 0 },
                tags_json,
                job.next_run_at.as_deref(),
                job.last_run_at.as_deref(),
                job.last_status.as_deref(),
                i64::from(job.run_count),
                now,
            ],
        )
        .db()?;
        drop(conn);
        self.get_schedule_job(&id)
    }

    pub fn delete_schedule_job(&self, job_id: &str) -> AppResult<bool> {
        let conn = self.lock_conn()?;
        let affected = conn
            .execute("DELETE FROM schedule_jobs WHERE id = ?1", params![job_id])
            .db()?;
        Ok(affected > 0)
    }

    pub fn save_schedule_run(&self, record: &ScheduleRunRecord) -> AppResult<ScheduleRunRecord> {
        let id = if record.id.trim().is_empty() {
            format!("srun-{}", Uuid::new_v4().simple())
        } else {
            record.id.trim().to_string()
        };
        let started_at = if record.started_at.trim().is_empty() {
            Utc::now().to_rfc3339()
        } else {
            record.started_at.clone()
        };
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO schedule_runs (
                id, job_id, run_id, status, summary, error_code, started_at, finished_at, duration_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                run_id = excluded.run_id,
                status = excluded.status,
                summary = excluded.summary,
                error_code = excluded.error_code,
                finished_at = excluded.finished_at,
                duration_ms = excluded.duration_ms",
            params![
                id,
                record.job_id,
                record.run_id.as_deref(),
                record.status,
                record.summary,
                record.error_code.as_deref(),
                started_at,
                record.finished_at.as_deref(),
                i64::from(record.duration_ms),
            ],
        )
        .db()?;
        let mut saved = record.clone();
        saved.id = id;
        saved.started_at = started_at;
        Ok(saved)
    }

    pub fn list_schedule_runs(
        &self,
        job_id: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<ScheduleRunRecord>> {
        let cap = limit.clamp(1, 500) as i64;
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, job_id, run_id, status, summary, error_code, started_at, finished_at, duration_ms
                 FROM schedule_runs
                 WHERE (?1 IS NULL OR job_id = ?1)
                 ORDER BY started_at DESC
                 LIMIT ?2",
            )
            .db()?;
        let rows = stmt
            .query_map(params![job_id, cap], |r| {
                let dur: i64 = r.get(8)?;
                Ok(ScheduleRunRecord {
                    id: r.get(0)?,
                    job_id: r.get(1)?,
                    run_id: r.get(2)?,
                    status: r.get(3)?,
                    summary: r.get(4)?,
                    error_code: r.get(5)?,
                    started_at: r.get(6)?,
                    finished_at: r.get(7)?,
                    duration_ms: u32::try_from(dur.max(0)).unwrap_or(0),
                })
            })
            .db()?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.db()?);
        }
        Ok(out)
    }

    // --- Todos & Hierarchical Work Tasks ---

    pub fn list_todos(&self, include_done: bool, tag: Option<&str>) -> AppResult<Vec<TodoItem>> {
        let tag_filter = tag.map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty());
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, title, done, priority, tags_json, due_at, linked_task_id, created_at, updated_at
                 FROM todo_items
                 WHERE (?1 = 1 OR done = 0)
                 ORDER BY done ASC, updated_at DESC",
            )
            .db()?;
        let rows = stmt
            .query_map(params![if include_done { 1 } else { 0 }], row_to_todo)
            .db()?;
        let mut out = Vec::new();
        for row in rows {
            let item = row.db()?;
            if let Some(ref tf) = tag_filter {
                if !item.tags.iter().any(|t| t == tf) {
                    continue;
                }
            }
            out.push(item);
        }
        Ok(out)
    }

    pub fn save_todo(&self, todo: &TodoItem) -> AppResult<TodoItem> {
        let title = todo.title.trim();
        if title.is_empty() {
            return Err(AppError::InvalidInput("Todo title cannot be empty".to_string()));
        }
        let id = if todo.id.trim().is_empty() {
            format!("todo-{}", Uuid::new_v4().simple())
        } else {
            todo.id.trim().to_string()
        };
        let now = Utc::now().to_rfc3339();
        let created_at = if todo.created_at.trim().is_empty() {
            now.clone()
        } else {
            todo.created_at.clone()
        };
        let tags_json = serde_json::to_string(&normalize_tags(&todo.tags))?;
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO todo_items (
                id, title, done, priority, tags_json, due_at, linked_task_id, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                done = excluded.done,
                priority = excluded.priority,
                tags_json = excluded.tags_json,
                due_at = excluded.due_at,
                linked_task_id = excluded.linked_task_id,
                updated_at = excluded.updated_at",
            params![
                id,
                title,
                if todo.done { 1 } else { 0 },
                todo_priority_str(todo.priority),
                tags_json,
                todo.due_at.as_deref(),
                todo.linked_task_id.as_deref(),
                created_at,
                now,
            ],
        )
        .db()?;
        conn.query_row(
            "SELECT id, title, done, priority, tags_json, due_at, linked_task_id, created_at, updated_at
             FROM todo_items WHERE id = ?1",
            params![id],
            row_to_todo,
        )
        .db()
    }

    pub fn delete_todo(&self, todo_id: &str) -> AppResult<bool> {
        let conn = self.lock_conn()?;
        let affected = conn
            .execute("DELETE FROM todo_items WHERE id = ?1", params![todo_id])
            .db()?;
        Ok(affected > 0)
    }

    pub fn list_work_tasks(
        &self,
        status: Option<WorkTaskStatus>,
        assigned_role: Option<&str>,
        tag: Option<&str>,
    ) -> AppResult<Vec<WorkTaskItem>> {
        let role_filter = assigned_role.map(str::trim).filter(|r| !r.is_empty());
        let tag_filter = tag.map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty());
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, parent_id, title, description, status, assigned_role, tags_json,
                        acceptance_criteria_json, evidence_refs_json, linked_run_id,
                        progress_pct, created_at, updated_at
                 FROM work_tasks
                 WHERE (?1 IS NULL OR status = ?1)
                   AND (?2 IS NULL OR assigned_role = ?2)
                 ORDER BY updated_at DESC, id ASC",
            )
            .db()?;
        let status_param = status.map(task_status_str);
        let rows = stmt
            .query_map(params![status_param, role_filter], row_to_work_task)
            .db()?;
        let mut out = Vec::new();
        for row in rows {
            let item = row.db()?;
            if let Some(ref tf) = tag_filter {
                if !item.tags.iter().any(|t| t == tf) {
                    continue;
                }
            }
            out.push(item);
        }
        Ok(out)
    }

    pub fn get_work_task(&self, task_id: &str) -> AppResult<WorkTaskItem> {
        let conn = self.lock_conn()?;
        conn.query_row(
            "SELECT id, parent_id, title, description, status, assigned_role, tags_json,
                    acceptance_criteria_json, evidence_refs_json, linked_run_id,
                    progress_pct, created_at, updated_at
             FROM work_tasks WHERE id = ?1",
            params![task_id],
            row_to_work_task,
        )
        .optional()
        .db()?
        .ok_or_else(|| AppError::NotFound(format!("Work task not found: {task_id}")))
    }

    pub fn save_work_task(&self, task: &WorkTaskItem) -> AppResult<WorkTaskItem> {
        let title = task.title.trim();
        if title.is_empty() {
            return Err(AppError::InvalidInput("Work task title cannot be empty".to_string()));
        }
        let id = if task.id.trim().is_empty() {
            format!("task-{}", Uuid::new_v4().simple())
        } else {
            task.id.trim().to_string()
        };
        let now = Utc::now().to_rfc3339();
        let created_at = if task.created_at.trim().is_empty() {
            now.clone()
        } else {
            task.created_at.clone()
        };
        let tags_json = serde_json::to_string(&normalize_tags(&task.tags))?;
        let criteria_json = serde_json::to_string(&task.acceptance_criteria)?;
        let evidence_json = serde_json::to_string(&task.evidence_refs)?;
        let pct = task.progress_pct.min(100);

        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO work_tasks (
                id, parent_id, title, description, status, assigned_role, tags_json,
                acceptance_criteria_json, evidence_refs_json, linked_run_id,
                progress_pct, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(id) DO UPDATE SET
                parent_id = excluded.parent_id,
                title = excluded.title,
                description = excluded.description,
                status = excluded.status,
                assigned_role = excluded.assigned_role,
                tags_json = excluded.tags_json,
                acceptance_criteria_json = excluded.acceptance_criteria_json,
                evidence_refs_json = excluded.evidence_refs_json,
                linked_run_id = excluded.linked_run_id,
                progress_pct = excluded.progress_pct,
                updated_at = excluded.updated_at",
            params![
                id,
                task.parent_id.as_deref(),
                title,
                task.description,
                task_status_str(task.status),
                task.assigned_role.as_deref(),
                tags_json,
                criteria_json,
                evidence_json,
                task.linked_run_id.as_deref(),
                i64::from(pct),
                created_at,
                now,
            ],
        )
        .db()?;
        drop(conn);
        self.get_work_task(&id)
    }

    pub fn delete_work_task(&self, task_id: &str) -> AppResult<bool> {
        let conn = self.lock_conn()?;
        let affected = conn
            .execute("DELETE FROM work_tasks WHERE id = ?1", params![task_id])
            .db()?;
        Ok(affected > 0)
    }
}

fn row_to_schedule_job(row: &Row<'_>) -> rusqlite::Result<ScheduleJob> {
    let trigger_raw: String = row.get(7)?;
    let trigger: ScheduleTrigger = match serde_json::from_str(&trigger_raw) {
        Ok(t) => t,
        Err(err) => {
            tracing::warn!(code = "STO-026", error = %err, "Failed to parse schedule_jobs.trigger_json");
            ScheduleTrigger::Interval { secs: 3600 }
        }
    };
    let enabled_i: i64 = row.get(8)?;
    let tags_raw: String = row.get(9)?;
    let count_i: i64 = row.get(13)?;
    Ok(ScheduleJob {
        id: row.get(0)?,
        name: row.get(1)?,
        prompt: row.get(2)?,
        skill_id: row.get(3)?,
        role_id: row.get(4)?,
        conversation_id: row.get(5)?,
        model: row.get(6)?,
        trigger,
        enabled: enabled_i != 0,
        tags: parse_str_list(&tags_raw, "schedule_jobs.tags_json"),
        next_run_at: row.get(10)?,
        last_run_at: row.get(11)?,
        last_status: row.get(12)?,
        run_count: u32::try_from(count_i.max(0)).unwrap_or(0),
        updated_at: row.get(14)?,
    })
}

fn row_to_todo(row: &Row<'_>) -> rusqlite::Result<TodoItem> {
    let done_i: i64 = row.get(2)?;
    let prio_raw: String = row.get(3)?;
    let tags_raw: String = row.get(4)?;
    Ok(TodoItem {
        id: row.get(0)?,
        title: row.get(1)?,
        done: done_i != 0,
        priority: parse_todo_priority(&prio_raw),
        tags: parse_str_list(&tags_raw, "todo_items.tags_json"),
        due_at: row.get(5)?,
        linked_task_id: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

fn row_to_work_task(row: &Row<'_>) -> rusqlite::Result<WorkTaskItem> {
    let status_raw: String = row.get(4)?;
    let tags_raw: String = row.get(6)?;
    let criteria_raw: String = row.get(7)?;
    let evidence_raw: String = row.get(8)?;
    let pct_i: i64 = row.get(10)?;
    Ok(WorkTaskItem {
        id: row.get(0)?,
        parent_id: row.get(1)?,
        title: row.get(2)?,
        description: row.get(3)?,
        status: parse_task_status(&status_raw),
        assigned_role: row.get(5)?,
        tags: parse_str_list(&tags_raw, "work_tasks.tags_json"),
        acceptance_criteria: parse_str_list(&criteria_raw, "work_tasks.acceptance_criteria_json"),
        evidence_refs: parse_str_list(&evidence_raw, "work_tasks.evidence_refs_json"),
        linked_run_id: row.get(9)?,
        progress_pct: u8::try_from(pct_i.clamp(0, 100)).unwrap_or(0),
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}
