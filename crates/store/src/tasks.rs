//! SQLite persistence for TodoList and Hierarchical Work Tasks.

use std::collections::HashSet;

use chrono::Utc;
use rusqlite::{params, OptionalExtension, Row};
use uuid::Uuid;

use crate::json_column::decode_or;
use crate::skills::normalize_tags;
use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{AppError, AppResult, TodoItem, TodoPriority, WorkTaskItem, WorkTaskStatus};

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
    // --- Todos & Hierarchical Work Tasks ---

    pub fn list_todos(&self, include_done: bool, tag: Option<&str>) -> AppResult<Vec<TodoItem>> {
        let tag_filter = tag
            .map(|t| t.trim().to_lowercase())
            .filter(|t| !t.is_empty());
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, title, done, priority, tags_json, due_at, linked_task_id, created_at, updated_at
                 FROM todo_items
                 WHERE (?1 = 1 OR done = 0)
                 ORDER BY done ASC,
                          CASE priority
                              WHEN 'urgent' THEN 0
                              WHEN 'high' THEN 1
                              WHEN 'medium' THEN 2
                              ELSE 3
                          END ASC,
                          updated_at DESC",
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
            return Err(AppError::InvalidInput(
                "Todo title cannot be empty".to_string(),
            ));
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
        let due_at = todo
            .due_at
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let linked_task_id = todo
            .linked_task_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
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
                due_at,
                linked_task_id,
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
        let tag_filter = tag
            .map(|t| t.trim().to_lowercase())
            .filter(|t| !t.is_empty());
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
            return Err(AppError::InvalidInput(
                "Work task title cannot be empty".to_string(),
            ));
        }
        let id = if task.id.trim().is_empty() {
            format!("task-{}", Uuid::new_v4().simple())
        } else {
            task.id.trim().to_string()
        };
        let parent_id = task
            .parent_id
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(ToString::to_string);

        if parent_id.as_deref() == Some(id.as_str()) {
            return Err(AppError::InvalidInput(
                "Work task cannot be its own parent".to_string(),
            ));
        }

        let criteria = clean_unique_strings(&task.acceptance_criteria);
        let evidence = clean_unique_strings(&task.evidence_refs);
        if task.status == WorkTaskStatus::Done && !criteria.is_empty() && evidence.is_empty() {
            return Err(AppError::InvalidInput(
                "Cannot mark task Done: acceptance criteria require at least one evidence reference or explicit verification"
                    .to_string(),
            ));
        }

        let now = Utc::now().to_rfc3339();
        let created_at = if task.created_at.trim().is_empty() {
            now.clone()
        } else {
            task.created_at.clone()
        };
        let assigned_role = task
            .assigned_role
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .map(ToString::to_string);
        let linked_run_id = task
            .linked_run_id
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .map(ToString::to_string);
        let tags_json = serde_json::to_string(&normalize_tags(&task.tags))?;
        let criteria_json = serde_json::to_string(&criteria)?;
        let evidence_json = serde_json::to_string(&evidence)?;

        let conn = self.lock_conn()?;

        // Validate parent existence and cycle-free ancestry.
        if let Some(ref pid) = parent_id {
            ensure_no_task_cycle(&conn, &id, pid)?;
        }

        let old_parent_id: Option<String> = conn
            .query_row(
                "SELECT parent_id FROM work_tasks WHERE id = ?1",
                params![&id],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()
            .db()?
            .flatten();

        let existing_children_pct = compute_direct_children_progress(&conn, &id)?;
        let pct = match existing_children_pct {
            Some(child_avg) => child_avg,
            None => canonical_leaf_progress(task.status, task.progress_pct),
        };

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
                parent_id.as_deref(),
                title,
                task.description,
                task_status_str(task.status),
                assigned_role.as_deref(),
                tags_json,
                criteria_json,
                evidence_json,
                linked_run_id.as_deref(),
                i64::from(pct),
                created_at,
                now,
            ],
        )
        .db()?;

        // Recompute progress_pct bottom-up along new parent chain (and previous chain if reparented).
        if let Some(ref pid) = parent_id {
            recompute_ancestor_progress_locked(&conn, pid, &now)?;
        }
        if let Some(ref old_pid) = old_parent_id {
            if old_parent_id != parent_id {
                recompute_ancestor_progress_locked(&conn, old_pid, &now)?;
            }
        }

        drop(conn);
        self.get_work_task(&id)
    }

    pub fn delete_work_task(&self, task_id: &str) -> AppResult<bool> {
        let now = Utc::now().to_rfc3339();
        let conn = self.lock_conn()?;
        let old_parent_id: Option<String> = conn
            .query_row(
                "SELECT parent_id FROM work_tasks WHERE id = ?1",
                params![task_id],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()
            .db()?
            .flatten();

        // Promote direct children to the deleted task's parent so zero dangling parent_ids remain.
        let _reparented = conn
            .execute(
                "UPDATE work_tasks SET parent_id = ?1, updated_at = ?2 WHERE parent_id = ?3",
                params![old_parent_id.as_deref(), now, task_id],
            )
            .db()?;

        let affected = conn
            .execute("DELETE FROM work_tasks WHERE id = ?1", params![task_id])
            .db()?;

        if affected > 0 {
            if let Some(ref pid) = old_parent_id {
                recompute_ancestor_progress_locked(&conn, pid, &now)?;
            }
        }
        Ok(affected > 0)
    }
}

fn clean_unique_strings(items: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        let trimmed = item.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn canonical_leaf_progress(status: WorkTaskStatus, requested_pct: u8) -> u8 {
    let clamped = requested_pct.min(100);
    match status {
        WorkTaskStatus::Done => 100,
        WorkTaskStatus::Todo => 0,
        WorkTaskStatus::Review => {
            if clamped < 80 {
                85
            } else {
                clamped.min(99)
            }
        }
        WorkTaskStatus::InProgress => {
            if clamped == 0 {
                50
            } else {
                clamped.min(99)
            }
        }
        WorkTaskStatus::Blocked => clamped.min(99),
    }
}

fn ensure_no_task_cycle(
    conn: &rusqlite::Connection,
    task_id: &str,
    proposed_parent_id: &str,
) -> AppResult<()> {
    let mut cursor = proposed_parent_id.to_string();
    let mut visited = HashSet::new();
    visited.insert(task_id.to_string());

    loop {
        if cursor == task_id {
            return Err(AppError::InvalidInput(format!(
                "Work task parent hierarchy cycle detected involving '{task_id}'"
            )));
        }
        if !visited.insert(cursor.clone()) {
            return Err(AppError::InvalidInput(format!(
                "Existing cycle detected in work task hierarchy at '{cursor}'"
            )));
        }
        let parent_row: Option<Option<String>> = conn
            .query_row(
                "SELECT parent_id FROM work_tasks WHERE id = ?1",
                params![&cursor],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()
            .db()?;
        match parent_row {
            None => {
                return Err(AppError::NotFound(format!(
                    "Parent work task not found: {cursor}"
                )));
            }
            Some(Some(next_parent)) if !next_parent.trim().is_empty() => {
                cursor = next_parent;
            }
            Some(_) => return Ok(()),
        }
    }
}

fn compute_direct_children_progress(
    conn: &rusqlite::Connection,
    parent_id: &str,
) -> AppResult<Option<u8>> {
    let mut stmt = conn
        .prepare("SELECT progress_pct FROM work_tasks WHERE parent_id = ?1")
        .db()?;
    let rows = stmt
        .query_map(params![parent_id], |r| r.get::<_, i64>(0))
        .db()?;
    let mut count: u64 = 0;
    let mut sum: u64 = 0;
    for row in rows {
        let p = row.db()?.clamp(0, 100) as u64;
        sum = sum.saturating_add(p);
        count = count.saturating_add(1);
    }
    if count == 0 {
        return Ok(None);
    }
    let avg = ((sum + count / 2) / count).min(100) as u8;
    Ok(Some(avg))
}

fn recompute_ancestor_progress_locked(
    conn: &rusqlite::Connection,
    start_parent_id: &str,
    now: &str,
) -> AppResult<()> {
    let mut cursor = Some(start_parent_id.to_string());
    let mut visited = HashSet::new();

    while let Some(pid) = cursor {
        if !visited.insert(pid.clone()) {
            break;
        }
        let Some((status_raw, next_parent)): Option<(String, Option<String>)> = conn
            .query_row(
                "SELECT status, parent_id FROM work_tasks WHERE id = ?1",
                params![&pid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .db()?
        else {
            break;
        };

        let next_pct = match compute_direct_children_progress(conn, &pid)? {
            Some(avg) => avg,
            None => canonical_leaf_progress(parse_task_status(&status_raw), 0),
        };
        let _updated = conn
            .execute(
                "UPDATE work_tasks SET progress_pct = ?1, updated_at = ?2 WHERE id = ?3",
                params![i64::from(next_pct), now, &pid],
            )
            .db()?;
        cursor = next_parent.filter(|s| !s.trim().is_empty());
    }
    Ok(())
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
        tags: decode_or(&tags_raw, "todo_items.tags_json", Vec::new),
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
        tags: decode_or(&tags_raw, "work_tasks.tags_json", Vec::new),
        acceptance_criteria: decode_or(
            &criteria_raw,
            "work_tasks.acceptance_criteria_json",
            Vec::new,
        ),
        evidence_refs: decode_or(&evidence_raw, "work_tasks.evidence_refs_json", Vec::new),
        linked_run_id: row.get(9)?,
        progress_pct: u8::try_from(pct_i.clamp(0, 100)).unwrap_or(0),
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}
