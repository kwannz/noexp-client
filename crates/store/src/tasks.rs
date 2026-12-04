//! 职责：管理待办清单（`todo_items`）与分层工作任务（`work_tasks`）的 SQLite CRUD、防环校验与自底向上进度聚合。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo::SqliteRepo`、`crate::json_column::decode_or` 与 `kernel` 任务类型。
//! 核心不变量/约束：严禁父子循环引用；含验收标准的工作任务无证据引用禁止标为 `Done`；删除中间节点自动将子任务提升至上级并重算进度。

use std::collections::HashSet;

use kernel::{AppError, AppResult, TodoItem, TodoPriority, WorkTaskItem, WorkTaskStatus};
use rusqlite::{params, Connection, Row};

use crate::json_column::decode_or;
use crate::repo::{
    exec_bool, id_or_new, now_iso, opt_trimmed, query_one, query_opt, query_vec, require_non_empty,
    ts_or_now, RowExt, SqliteRepo,
};
use crate::skills::normalize_tags;
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

const TODO_COLS: &str =
    "id, title, done, priority, tags_json, due_at, linked_task_id, created_at, updated_at";

const WORK_TASK_REPO: SqliteRepo<WorkTaskItem> = SqliteRepo {
    table: "work_tasks",
    pk: "id",
    cols: "id, parent_id, title, description, status, assigned_role, tags_json, acceptance_criteria_json, evidence_refs_json, linked_run_id, progress_pct, created_at, updated_at",
    order_by: "updated_at DESC, id ASC",
    label: "Work task",
    map: map_work_task,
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

fn map_todo(row: &Row<'_>) -> AppResult<TodoItem> {
    Ok(TodoItem {
        id: row.col(0)?,
        title: row.col(1)?,
        done: row.bool_col(2)?,
        priority: parse_todo_priority(&row.col::<String>(3)?),
        tags: decode_or(&row.col::<String>(4)?, "todo_items.tags_json", Vec::new),
        due_at: row.col(5)?,
        linked_task_id: row.col(6)?,
        created_at: row.col(7)?,
        updated_at: row.col(8)?,
    })
}

fn map_work_task(row: &Row<'_>) -> AppResult<WorkTaskItem> {
    Ok(WorkTaskItem {
        id: row.col(0)?,
        parent_id: row.col(1)?,
        title: row.col(2)?,
        description: row.col(3)?,
        status: parse_task_status(&row.col::<String>(4)?),
        assigned_role: row.col(5)?,
        tags: decode_or(&row.col::<String>(6)?, "work_tasks.tags_json", Vec::new),
        acceptance_criteria: decode_or(
            &row.col::<String>(7)?,
            "work_tasks.acceptance_criteria_json",
            Vec::new,
        ),
        evidence_refs: decode_or(
            &row.col::<String>(8)?,
            "work_tasks.evidence_refs_json",
            Vec::new,
        ),
        linked_run_id: row.col(9)?,
        progress_pct: row.col::<i64>(10)?.clamp(0, 100) as u8,
        created_at: row.col(11)?,
        updated_at: row.col(12)?,
    })
}

fn filter_by_tag<T>(items: Vec<T>, tag: Option<&str>, tags_of: fn(&T) -> &[String]) -> Vec<T> {
    let Some(tf) = opt_trimmed(tag).map(str::to_lowercase) else {
        return items;
    };
    items
        .into_iter()
        .filter(|it| tags_of(it).iter().any(|t| t == &tf))
        .collect()
}

fn clean_unique_strings(items: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in items {
        let t = raw.trim();
        if !t.is_empty() && !out.iter().any(|x| x == t) {
            out.push(t.to_string());
        }
    }
    out
}

fn canonical_leaf_progress(status: WorkTaskStatus, requested_pct: u8) -> u8 {
    let clamped = requested_pct.min(100);
    match status {
        WorkTaskStatus::Done => 100,
        WorkTaskStatus::Todo => 0,
        WorkTaskStatus::Review if clamped < 80 => 85,
        WorkTaskStatus::InProgress if clamped == 0 => 50,
        WorkTaskStatus::Review | WorkTaskStatus::InProgress | WorkTaskStatus::Blocked => {
            clamped.min(99)
        }
    }
}

fn ensure_no_task_cycle(
    conn: &Connection,
    task_id: &str,
    proposed_parent_id: &str,
) -> AppResult<()> {
    let (mut cursor, mut visited) = (
        proposed_parent_id.to_string(),
        HashSet::from([task_id.to_string()]),
    );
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
        match query_opt(
            conn,
            "SELECT parent_id FROM work_tasks WHERE id = ?1",
            params![&cursor],
            |r| r.col::<Option<String>>(0),
        )? {
            None => {
                return Err(AppError::NotFound(format!(
                    "Parent work task not found: {cursor}"
                )))
            }
            Some(Some(next)) if !next.trim().is_empty() => cursor = next,
            Some(_) => return Ok(()),
        }
    }
}

fn compute_direct_children_progress(conn: &Connection, parent_id: &str) -> AppResult<Option<u8>> {
    let pcts = query_vec(
        conn,
        "SELECT progress_pct FROM work_tasks WHERE parent_id = ?1",
        params![parent_id],
        |r| Ok(r.col::<i64>(0)?.clamp(0, 100) as u64),
    )?;
    if pcts.is_empty() {
        return Ok(None);
    }
    let (sum, count) = (pcts.iter().sum::<u64>(), pcts.len() as u64);
    Ok(Some(((sum + count / 2) / count).min(100) as u8))
}

fn recompute_ancestor_progress(
    conn: &Connection,
    start_parent_id: &str,
    now: &str,
) -> AppResult<()> {
    let (mut cursor, mut visited) = (Some(start_parent_id.to_string()), HashSet::new());
    while let Some(pid) = cursor.filter(|p| visited.insert(p.clone())) {
        let Some((status_raw, next_parent)) = query_opt(
            conn,
            "SELECT status, parent_id FROM work_tasks WHERE id = ?1",
            params![&pid],
            |r| Ok((r.col::<String>(0)?, r.col::<Option<String>>(1)?)),
        )?
        else {
            break;
        };
        let next_pct = compute_direct_children_progress(conn, &pid)?
            .unwrap_or_else(|| canonical_leaf_progress(parse_task_status(&status_raw), 0));
        conn.execute(
            "UPDATE work_tasks SET progress_pct = ?1, updated_at = ?2 WHERE id = ?3",
            params![i64::from(next_pct), now, &pid],
        )
        .db()?;
        cursor = next_parent.filter(|s| !s.trim().is_empty());
    }
    Ok(())
}

impl SqliteStore {
    pub fn list_todos(&self, include_done: bool, tag: Option<&str>) -> AppResult<Vec<TodoItem>> {
        let sql = format!(
            "SELECT {TODO_COLS} FROM todo_items WHERE (?1 = 1 OR done = 0)
             ORDER BY done ASC, CASE priority WHEN 'urgent' THEN 0 WHEN 'high' THEN 1 WHEN 'medium' THEN 2 ELSE 3 END ASC, updated_at DESC"
        );
        let items =
            self.with_conn(|c| query_vec(c, &sql, params![i64::from(include_done)], map_todo))?;
        Ok(filter_by_tag(items, tag, |it| &it.tags))
    }

    pub fn save_todo(&self, todo: &TodoItem) -> AppResult<TodoItem> {
        let title = require_non_empty(&todo.title, "Todo title cannot be empty")?;
        let id = id_or_new(&todo.id, "todo-");
        let now = now_iso();
        let tags_json = serde_json::to_string(&normalize_tags(&todo.tags))?;
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO todo_items (id, title, done, priority, tags_json, due_at, linked_task_id, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(id) DO UPDATE SET
                    title = excluded.title, done = excluded.done, priority = excluded.priority,
                    tags_json = excluded.tags_json, due_at = excluded.due_at,
                    linked_task_id = excluded.linked_task_id, updated_at = excluded.updated_at",
                params![
                    id, title, i64::from(todo.done), todo_priority_str(todo.priority), tags_json,
                    opt_trimmed(todo.due_at.as_deref()), opt_trimmed(todo.linked_task_id.as_deref()),
                    ts_or_now(&todo.created_at, &now), now,
                ],
            )
            .db()?;
            let sql = format!("SELECT {TODO_COLS} FROM todo_items WHERE id = ?1");
            query_one(c, &sql, params![id], || format!("Todo not found: {id}"), map_todo)
        })
    }

    pub fn delete_todo(&self, todo_id: &str) -> AppResult<bool> {
        self.with_conn(|c| exec_bool(c, "DELETE FROM todo_items WHERE id = ?1", params![todo_id]))
    }

    pub fn list_work_tasks(
        &self,
        status: Option<WorkTaskStatus>,
        assigned_role: Option<&str>,
        tag: Option<&str>,
    ) -> AppResult<Vec<WorkTaskItem>> {
        let items = self.with_conn(|c| {
            WORK_TASK_REPO.list_where(
                c,
                "(?1 IS NULL OR status = ?1) AND (?2 IS NULL OR assigned_role = ?2)",
                params![status.map(task_status_str), opt_trimmed(assigned_role)],
            )
        })?;
        Ok(filter_by_tag(items, tag, |it| &it.tags))
    }

    pub fn get_work_task(&self, task_id: &str) -> AppResult<WorkTaskItem> {
        self.with_conn(|c| WORK_TASK_REPO.get(c, task_id))
    }

    pub fn save_work_task(&self, task: &WorkTaskItem) -> AppResult<WorkTaskItem> {
        let title = require_non_empty(&task.title, "Work task title cannot be empty")?;
        let id = id_or_new(&task.id, "task-");
        let parent_id = opt_trimmed(task.parent_id.as_deref()).map(str::to_owned);
        if parent_id.as_deref() == Some(id.as_str()) {
            return Err(AppError::InvalidInput(
                "Work task cannot be its own parent".into(),
            ));
        }
        let criteria = clean_unique_strings(&task.acceptance_criteria);
        let evidence = clean_unique_strings(&task.evidence_refs);
        if task.status == WorkTaskStatus::Done && !criteria.is_empty() && evidence.is_empty() {
            return Err(AppError::InvalidInput(
                "Cannot mark task Done: acceptance criteria require at least one evidence reference or explicit verification".into(),
            ));
        }
        let now = now_iso();
        let (tags_json, criteria_json, evidence_json) = (
            serde_json::to_string(&normalize_tags(&task.tags))?,
            serde_json::to_string(&criteria)?,
            serde_json::to_string(&evidence)?,
        );
        self.with_conn(|c| {
            if let Some(ref pid) = parent_id {
                ensure_no_task_cycle(c, &id, pid)?;
            }
            let old_parent_id = query_opt(c, "SELECT parent_id FROM work_tasks WHERE id = ?1", params![&id], |r| r.col::<Option<String>>(0))?.flatten();
            let pct = compute_direct_children_progress(c, &id)?
                .unwrap_or_else(|| canonical_leaf_progress(task.status, task.progress_pct));
            c.execute(
                "INSERT INTO work_tasks (
                    id, parent_id, title, description, status, assigned_role, tags_json,
                    acceptance_criteria_json, evidence_refs_json, linked_run_id, progress_pct, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                 ON CONFLICT(id) DO UPDATE SET
                    parent_id = excluded.parent_id, title = excluded.title, description = excluded.description,
                    status = excluded.status, assigned_role = excluded.assigned_role, tags_json = excluded.tags_json,
                    acceptance_criteria_json = excluded.acceptance_criteria_json, evidence_refs_json = excluded.evidence_refs_json,
                    linked_run_id = excluded.linked_run_id, progress_pct = excluded.progress_pct, updated_at = excluded.updated_at",
                params![
                    id, parent_id.as_deref(), title, task.description, task_status_str(task.status),
                    opt_trimmed(task.assigned_role.as_deref()), tags_json, criteria_json, evidence_json,
                    opt_trimmed(task.linked_run_id.as_deref()), i64::from(pct), ts_or_now(&task.created_at, &now), now,
                ],
            )
            .db()?;
            if let Some(ref pid) = parent_id {
                recompute_ancestor_progress(c, pid, &now)?;
            }
            if let Some(ref old_pid) = old_parent_id.as_ref().filter(|_| old_parent_id != parent_id) {
                recompute_ancestor_progress(c, old_pid, &now)?;
            }
            WORK_TASK_REPO.get(c, &id)
        })
    }

    pub fn delete_work_task(&self, task_id: &str) -> AppResult<bool> {
        let now = now_iso();
        self.with_conn(|c| {
            let old_parent = query_opt(
                c,
                "SELECT parent_id FROM work_tasks WHERE id = ?1",
                params![task_id],
                |r| r.col::<Option<String>>(0),
            )?
            .flatten();
            c.execute(
                "UPDATE work_tasks SET parent_id = ?1, updated_at = ?2 WHERE parent_id = ?3",
                params![old_parent.as_deref(), now, task_id],
            )
            .db()?;
            let deleted = WORK_TASK_REPO.delete(c, task_id)?;
            if deleted {
                if let Some(ref pid) = old_parent {
                    recompute_ancestor_progress(c, pid, &now)?;
                }
            }
            Ok(deleted)
        })
    }
}
