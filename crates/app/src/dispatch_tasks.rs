//! Goal Phase 3 command dispatch: TodoList, Hierarchical Work TaskList (with bottom-up
//! progress rollup & cycle guard), and Version Milestones.

use chrono::Utc;

use kernel::{AppError, AppResult, TodoItem, WorkTaskItem, WorkTaskStatus};
use store::VersionMilestone;

use crate::wiring::AppContext;

impl AppContext {
    // --- TodoList ---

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
        tracing::info!(
            module = "TSK",
            code = "TSK-001",
            todo_id = %saved.id,
            done = saved.done,
            "Saved todo item"
        );
        Ok(saved)
    }

    pub fn delete_todo(&self, todo_id: &str) -> AppResult<bool> {
        self.store.delete_todo(todo_id)
    }

    // --- Hierarchical Work TaskList ---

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
        if let Some(ref role) = task.assigned_role {
            let trimmed = role.trim();
            task.assigned_role = if trimmed.is_empty() {
                None
            } else {
                Some(normalize_task_role_alias(trimmed))
            };
        }
        let saved = self.store.save_work_task(&task)?;
        tracing::info!(
            module = "TSK",
            code = "TSK-010",
            task_id = %saved.id,
            parent_id = saved.parent_id.as_deref().unwrap_or(""),
            progress_pct = saved.progress_pct,
            "Saved work task with hierarchical progress rollup"
        );
        Ok(saved)
    }

    pub fn delete_work_task(&self, task_id: &str) -> AppResult<bool> {
        self.store.delete_work_task(task_id)
    }

    // --- Version Milestones (Persisted Records Only + SemVer Validation; zero hardcoded copy) ---

    pub fn save_version_milestone(
        &self,
        milestone: VersionMilestone,
    ) -> AppResult<VersionMilestone> {
        let version = milestone.version.trim();
        let title = milestone.title.trim();
        if version.is_empty() || title.is_empty() {
            return Err(AppError::InvalidInput(
                "Version milestone version and title cannot be empty".to_string(),
            ));
        }
        let tag = if milestone.tag.trim().is_empty() {
            if version.starts_with('v') {
                version.to_string()
            } else {
                format!("v{version}")
            }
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
        for ch in &milestone.changes {
            let trimmed = ch.trim();
            if !trimmed.is_empty() && !changes.iter().any(|x| x == trimmed) {
                changes.push(trimmed.to_string());
            }
        }
        let normalized = VersionMilestone {
            version: version.trim_start_matches('v').to_string(),
            tag,
            title: title.to_string(),
            summary: milestone.summary.trim().to_string(),
            released_at,
            changes,
        };
        let saved = self.store.save_version_milestone(&normalized)?;
        tracing::info!(
            module = "VER",
            code = "VER-002",
            version = %saved.version,
            tag = %saved.tag,
            "Saved version milestone"
        );
        Ok(saved)
    }
}

pub fn validate_semver_tag(tag: &str) -> AppResult<()> {
    let Some(rest) = tag.strip_prefix('v') else {
        return Err(AppError::InvalidInput(format!(
            "Invalid version tag '{tag}': expected semantic version like v0.1.0"
        )));
    };
    let (core, prerelease) = match rest.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (rest, None),
    };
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
    let lower = raw.trim().to_lowercase();
    match lower.as_str() {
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
